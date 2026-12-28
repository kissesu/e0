// 隔离换版验收。--live 使用真实 Codex 低档回合。--offline 只替代修复回合和输入。
// 在独立库中模拟一次“指定源码”签名，其余沿用实际的签名应用、问题收集、修复、验证和交接。
import { strict as assert } from 'node:assert'
import { execFileSync, spawn } from 'node:child_process'
import { generateKeyPairSync, randomUUID, sign } from 'node:crypto'
import { existsSync, mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { setTimeout as sleep } from 'node:timers/promises'

const [mode,source,rollback]=process.argv.slice(2)
const live=mode==='--live'
assert((live||mode==='--offline')&&source,'请传入 --offline 或 --live 及独立的已签名源目录。仅 --live 消耗订阅。')
const repo=realpathSync(source)
assert(repo.startsWith('/private/tmp/e0-'),'只允许本次临时验收仓库')
const base=join(repo,'desktop/release/e0 Next.app')
const initial=JSON.parse(readFileSync(join(base,'Contents/Resources/release.json')))
const git=(...args)=>execFileSync('git',args,{cwd:repo,encoding:'utf8'}).trim()
assert.equal(initial.commit,git('rev-parse','HEAD'))
assert.equal(git('status','--porcelain','-uno'),'')
const scratch=realpathSync(mkdtempSync('/tmp/e0-improve-'))
const root=join(scratch,'state')
const app=join(scratch,'test.app')
const exe=join(app,'Contents/Resources/e0d')
console.log('本次临时目录',scratch)
const run=(bin,args,input='')=>execFileSync(bin,args,{input,stdio:['pipe','pipe','pipe'],encoding:'utf8',cwd:scratch,timeout:60000})
const rpc=(method,params={})=>JSON.parse(run(exe,['rpc',method,'--data',root],JSON.stringify(params)))
const pause=async (poll,label,wait=90000)=>{
  const deadline=Date.now()+wait
  do {
    const current=poll()
    if(current)return current
    await sleep(300)
  }while(Date.now()<deadline)
  throw new Error('等待超时，'+label)
}
const instance=()=>existsSync(join(root,'instance.json'))
const connected=()=>{try{return rpc('status').dataset}catch{return null}}
let db,guard
const fixture=()=>execFileSync('cargo',['test','--locked','--offline','--lib','offline_improvement_fixture','--','--ignored','--nocapture'],{
  cwd:join(import.meta.dirname,'../../e0d'),stdio:'inherit',env:{...process.env,E0_IMPROVE_SOURCE:repo,E0_IMPROVE_FIXTURE:scratch}
})
const boot=async()=>{
  guard=spawn(exe,['guard','--data',root],{cwd:scratch,stdio:['ignore','ignore','inherit']})
  return pause(connected,'独立应用握手')
}
const stop=async()=>{
  db?.close()
  db=undefined
  if(guard)await pause(()=>{
    // 若测试在移交期间报错，等到新后台取得写入权后再关闭隔离库。
    if(existsSync(join(root,'upgrade.json')))return false
    if(!instance()&&guard.exitCode!==null)return true
    if(connected())rpc('shutdown')
    return false
  },'验收守护及后台退出')
}
const one=(sql,...args)=>db.prepare(sql).get(...args)
const rows=(sql,...args)=>db.prepare(sql).all(...args)
const send=async text=>{
  const task=rpc('message.send',{request_id:randomUUID(),goal_id:'',text,media:[]}).task_id
  await pause(()=>{
    const {state}=one('SELECT state FROM tasks WHERE id=?',task)
    if(['failed','stopped','unknown'].includes(state))throw new Error('本次提醒未完成，'+state)
    return state==='done'
  },'测试输入 '+task,150000)
  return task
}
const current=()=>one('SELECT id,issue,stage,reason,initial_commit,commit_id,check_task,fix_task,fix_group,check_group,comparison,baseline,cleaned FROM improvement_runs ORDER BY rowid DESC LIMIT 1')
let last=''
const waitStage=target=>pause(()=>{
  const row=current()
  if(row && last!==row.stage){
    last=row.stage
    console.log(new Date().toISOString(),row.id,last)
  }
  if(['failed','cancelled','awaiting'].includes(row?.stage))throw new Error(row.reason||'预期外的受保护变更')
  return row?.stage===target && row.cleaned && connected() && row
},'等待 '+target,1500000)
const usage=()=>rows("SELECT a.id,a.effort,a.state,a.provider,(SELECT sum(json_extract(data,'$.usage.delta.totalTokens')) FROM events WHERE kind='usage' AND attempt_id=a.id) tokens FROM attempts a WHERE EXISTS(SELECT 1 FROM events e WHERE e.attempt_id=a.id AND e.kind='accepted')")
try{
  run('/usr/bin/ditto',['--norsrc','--noextattr','--noqtn',base,app])
  run('/usr/bin/codesign',['--verify','--strict','--deep',app])
  const preview=JSON.parse(run(exe,['replay','reminder.comma']))
  assert.equal(preview.handled,false,'原版已修复，不能作为原失败条件')
  if(!live)fixture()
  const dataset=await boot()
  db=new DatabaseSync(join(root,'e0.sqlite'))
  db.exec('PRAGMA trusted_schema=OFF; PRAGMA busy_timeout=8000')
  assert.equal(one('SELECT dataset FROM settings').dataset,dataset)
  assert.equal(one('SELECT effort FROM settings').effort,'low')
  let issue
  if(live){
    assert.equal(one('SELECT count(*) n FROM tasks').n,0)
    const before=await send('每 7 分钟提醒我核对记录')
    const failed=await send('3 分钟后，提醒我核对第二次记录')
    const signal=one("SELECT p.id,s.id signal FROM problems p JOIN problem_signals s ON s.id=p.first_signal JOIN events e ON e.id=s.receipt WHERE e.kind='local.reminder' AND e.task_id=? AND p.state='open'",failed)
    assert(signal)
    assert(!current())
    console.log('原任务和实际未接手记录',before,failed,signal)
    const {privateKey,publicKey}=generateKeyPairSync('ec',{namedCurve:'P-256'})
    const {x,y}=publicKey.export({format:'jwk'})
    const pub=Buffer.concat([Buffer.from([4]),Buffer.from(x,'base64url'),Buffer.from(y,'base64url')]).toString('base64')
    assert.equal(db.prepare("UPDATE approval_key SET public_key=?,generation=1 WHERE generation=0 AND public_key=''").run(pub).changes,1)
    const pending=rpc('approval.propose',{kind:'source',rev:1,reason:'仅在本轮隔离源码副本中验证自我改进',value:{directory:repo}})
    assert(pending.pending && !current())
    const change=rpc('approval.detail',{id:pending.id})
    assert.equal(change.change.after.directory,repo)
    const signature=sign('sha256',Buffer.from(change.payload,'base64'),{key:privateKey,dsaEncoding:'ieee-p1363'}).toString('base64')
    assert(rpc('approval.confirm',{id:pending.id,digest:change.digest,signature}).applied)
    console.log('软件签名一次',pending.id)
    issue=signal.id
  }else{
    issue=current().issue
    console.log('离线替身已提交修复，实际复跑和换版开始',issue)
  }
  if(!live&&process.env.E0_SCREENS){
    const desktop=join(import.meta.dirname,'..')
    execFileSync(join(desktop,'node_modules/.bin/tsx'),['tests/handoff-screens.ts',scratch,'before'],{
      cwd:desktop,stdio:'inherit',timeout:990000,
    })
  }
  const adopted=await waitStage('observing')
  assert.equal(adopted.issue,issue)
  assert.notEqual(adopted.fix_group,adopted.check_group)
  const proof=rows('SELECT receipt,kind,status,passed,revision FROM improvement_checks WHERE run=?',adopted.id)
  assert(proof.every(r=>r.passed===1&&r.revision===(r.kind==='baseline'?adopted.initial_commit:adopted.commit_id)))
  for(const kind of ['baseline','original','normal','history','build'])assert(proof.some(r=>r.kind===kind))
  const actual=JSON.parse(readFileSync(join(app,'Contents/Resources/release.json')))
  assert.equal(actual.commit,adopted.commit_id)
  assert.notEqual(actual.build,initial.build)
  assert.equal(one("SELECT count(*) n FROM events WHERE kind='approval.applied'").n,1)
  assert.equal(one("SELECT count(*) n FROM goal_memory WHERE goal_id='e0-self' AND task_id=?",adopted.check_task).n,1)
  assert.equal(one("SELECT count(*) n FROM release_loads WHERE phase='confirmed'").n,1)
  assert.equal(connected(),dataset)
  console.log('独立复跑及实际换版',JSON.stringify({adopted,proof,initial:initial.build,loaded:actual.build}))
  const follow=await send('3 分钟后，提醒我核对第三次记录')
  assert.equal(one("SELECT count(*) n FROM events WHERE task_id=? AND kind='local.handled'",follow).n,1)
  assert.equal(one("SELECT count(*) n FROM events WHERE task_id=? AND kind='accepted'",follow).n,0)
  const result=await pause(()=>{
    const after=JSON.parse(current().comparison)
    return after.total>0&&after
  },'复发核对')
  assert.equal(result.succeeded,1)
  assert.equal(result.recurrences,0)
  console.log('换版后',follow,result)
  await pause(()=>one("SELECT count(*) n FROM groups WHERE goal_id='e0-self' AND status='released'").n===2,'清理两群')
  for(const group of [adopted.fix_group,adopted.check_group]){
    assert(!existsSync(join(root,'work',group)))
    assert(!existsSync(join(root,'groups',group)))
  }
  assert(!existsSync(join(root,'improvements',adopted.id)))
  console.log('两群均已释放，提交差异',run('git',['--git-dir='+join(root,'improvements/revisions.git'),'diff',adopted.initial_commit,adopted.commit_id,'--stat']).trim())
  assert.equal(git('status','--porcelain','-uno'),'')
  if(!live&&process.env.E0_SCREENS){
    const desktop=join(import.meta.dirname,'..')
    execFileSync(join(desktop,'node_modules/.bin/tsx'),['tests/handoff-screens.ts',scratch],{
      cwd:desktop,stdio:'inherit',timeout:90000,
    })
  }
  if(rollback==='--inject-rollback'){
    console.log('以下仅在停机的隔离库中注入同类复发信号。')
    await stop()
    fixture()
    assert.equal(await boot(),dataset)
    db=new DatabaseSync(join(root,'e0.sqlite'),{readOnly:true})
    db.exec('PRAGMA busy_timeout=8000')
    await waitStage('reverted')
    assert.equal(one("SELECT count(*) n FROM events WHERE kind='improvement.regressed' AND json_extract(data,'$.run')=?",adopted.id).n,1)
    assert.equal(one("SELECT count(*) n FROM release_loads WHERE phase='confirmed'").n,2)
    assert.equal(JSON.parse(current().comparison).recurrences,1)
    const recovered=JSON.parse(readFileSync(join(app,'Contents/Resources/release.json')))
    assert.equal(recovered.source_hash,initial.source_hash)
    assert.equal(JSON.parse(run(exe,['replay','reminder.comma'])).handled,false)
    assert.equal(connected(),dataset)
    console.log('原提交回切',recovered.commit,recovered.build)
  }
}finally{
  if(db){
    console.log(live?'真实客户端用量':'离线验收的原生客户端调用',JSON.stringify(usage()))
    console.log('验收阶段',JSON.stringify(current()))
  }
  await stop()
  if(!instance()&&!existsSync(join(root,'upgrade.json')))rmSync(scratch,{recursive:true,force:true})
}
