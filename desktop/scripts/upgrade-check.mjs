// 两个已签名的本机构建，只在临时副本内做兼容性、交接、打断和回退演练。
// node scripts/upgrade-check.mjs <候选包 A> <候选包 B> [离线 debug e0d]
// 带同包 Git 的 A 需要按其 release.json 中的 git_hash 设置 E0_GIT_SHA256 后编译调试程序。
import { strict as assert } from 'node:assert'
import { execFileSync, spawn } from 'node:child_process'
import { createHash, generateKeyPairSync, randomUUID, sign as signChange } from 'node:crypto'
import { appendFileSync, copyFileSync, existsSync, mkdtempSync, readFileSync, readdirSync,
  realpathSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { setTimeout as sleep } from 'node:timers/promises'

const [first, second, debug] = process.argv.slice(2).map(x=>realpathSync(x))
assert(first && second && first!==second, '需要两份独立的签名构建')
const sandbox=realpathSync(mkdtempSync('/tmp/e0-upgrade-check-'))
const app=join(sandbox,'installed.app')
const root=join(sandbox,'state')
const next=join(sandbox,'new.app')
const invalid=join(sandbox,'incompatible.app')
const exe=path=>join(path,'Contents/Resources/e0d')
const resource=(path,name)=>join(path,'Contents/Resources',name)
const release=path=>JSON.parse(readFileSync(resource(path,'release.json'),'utf8'))
const copy=(source,target)=>execFileSync('/usr/bin/ditto',['--norsrc','--noextattr','--noqtn',source,target])
const sign=path=>execFileSync('/usr/bin/codesign',['--force','--sign','-','--timestamp=none',path],{stdio:'pipe'})
const verify=path=>execFileSync('/usr/bin/codesign',['--verify','--strict','--deep',path],{stdio:'pipe'})
const marker=join(root,'upgrade.json')
// 包括升级后的守护和失败回退在内，整个进程树都必须与本机客户端隔离。
const env={HOME:sandbox,PATH:'/usr/bin:/bin',TMPDIR:sandbox,HTTPS_PROXY:'http://127.0.0.1:1'}
const profile='(version 1)(allow default)(deny file-read* (subpath "/opt/homebrew") (subpath "/usr/local"))'
const options={env,cwd:sandbox,encoding:'utf8',stdio:['pipe','pipe','pipe'],timeout:60_000}
const args=(mode,params=[])=>[mode,...params,'--data',root]
const cli=(mode,params=[],input='')=>JSON.parse(execFileSync(exe(app),args(mode,params),{...options,input}))
const rpc=(method,data={})=>cli('rpc',[method],JSON.stringify(data))
const send=data=>rpc('message.send',data)
const request=text=>({request_id:randomUUID(),text,goal_id:'',media:[]})
const upgrade=target=>args('upgrade',['--app',app,'--candidate',target])
const status=()=>{try{return cli('status')}catch{return null}}
const phase=()=>existsSync(marker)?JSON.parse(readFileSync(marker,'utf8')).step:''
let guard,db
const active=new Set()
function launch(arguments_) {
  const child=spawn('/usr/bin/sandbox-exec',['-p',profile,exe(app),...arguments_],{env,cwd:sandbox,stdio:['ignore','pipe','pipe']})
  active.add(child)
  let output='',error=''
  child.stdout.on('data',s=>output+=s)
  child.stderr.on('data',s=>error+=s)
  const done=new Promise(resolve=>child.once('close',(code,signal)=>{
    active.delete(child)
    resolve({code,signal,output,error})
  }))
  return {child,done,get error(){return error}}
}
async function until(fn,description) {
  const limit=Date.now()+60_000
  for (;;) {
    const ok=fn()
    if (ok) return ok
    assert(Date.now()<limit,'等待超时，'+description)
    await sleep(15)
  }
}
async function success(job) {
  const result=await job.done
  assert.equal(result.code,0,result.error)
  return JSON.parse(result.output)
}
const query=(sql,...params)=>db.prepare(sql).get(...params)
async function start() {
  guard=launch(args('guard'))
  const stat=await until(()=>{
    assert.equal(guard.child.exitCode,null,'守护程序启动失败 '+guard.error.trim())
    return status()
  },'初始握手')
  db=new DatabaseSync(join(root,'e0.sqlite'),{readOnly:true})
  db.exec('PRAGMA busy_timeout=3000')
  return stat
}
async function shutdown(){
  if(status()) assert(cli('shutdown').stopping)
  await until(()=>!existsSync(join(root,'instance.json'))&&!existsSync(join(root,'stopped.json')),'宿主明确退出')
  await sleep(650)
  assert(!existsSync(join(root,'instance.json')),'显式关停后宿主重新运行')
  db?.close()
  db=undefined
}
const requiresApproval=()=>!!query("SELECT 1 FROM sqlite_master WHERE type='table' AND name='approval_key'")
let privateKey
function authorize(target) {
  // 兼容首轮安装包。新包只在本次新建的隔离库中替代首次设备登记，所有许可仍须宿主验签。
  if(!requiresApproval()) return
  assert.equal(dirname(realpathSync(target)),sandbox)
  const file=join(root,'e0.sqlite')
  assert.equal(realpathSync(file),file)
  if(!privateKey) {
    const pair=generateKeyPairSync('ec',{namedCurve:'P-256'})
    const {x,y}=pair.publicKey.export({format:'jwk'})
    const pub=Buffer.concat([Buffer.from([4]),Buffer.from(x,'base64url'),Buffer.from(y,'base64url')]).toString('base64')
    const isolated=new DatabaseSync(file)
    try {
      isolated.exec('PRAGMA busy_timeout=3000')
      assert.equal(isolated.prepare("UPDATE approval_key SET public_key=?,generation=1 WHERE generation=0 AND public_key=''").run(pub).changes,1)
    } finally { isolated.close() }
    privateKey=pair.privateKey
  }
  const before=release(app),after=release(target)
  const diff=JSON.stringify({before,after},null,2)
  const pending=rpc('approval.propose',{kind:'kernel',candidate:target,reason:'仅在隔离副本核对换版和回退',diff})
  assert(pending.pending)
  const change=rpc('approval.detail',{id:pending.id})
  assert.deepEqual(change.change,{before:before.build,after,diff})
  const signature=signChange('sha256',Buffer.from(change.payload,'base64'),{key:privateKey,dsaEncoding:'ieee-p1363'}).toString('base64')
  assert(rpc('approval.confirm',{id:pending.id,digest:change.digest,signature}).applied)
}
function noIntermediateFiles() {
  assert(!existsSync(marker))
  assert(!readdirSync(sandbox).some(p=>p.startsWith('.e0-')))
}
// 不打开窗口。用临时签名包中同一主程序的 Node 模式验证进程路径和退出边界。
async function withDesktop(run) {
  const program=execFileSync('/usr/bin/plutil',['-extract','CFBundleExecutable','raw','-o','-',join(app,'Contents/Info.plist')],{encoding:'utf8'}).trim()
  assert(['e0','e0 Next'].includes(program))
  const path=join(app,'Contents/MacOS',program)
  const ready=join(sandbox,randomUUID())
  const child=spawn(path,['-e',
    "require('node:fs').writeFileSync(process.argv[1],'ready');process.stdin.resume()",ready],
    {env:{...env,ELECTRON_RUN_AS_NODE:'1'},cwd:sandbox,stdio:['pipe','ignore','pipe']})
  const exited=new Promise(resolve=>child.once('close',code=>resolve(code)))
  try {
    await until(()=>{
      assert.equal(child.exitCode,null,'签名包主程序未保持运行')
      return existsSync(ready)
    },'隔离主程序就绪')
    const value=await run()
    assert.equal(child.exitCode,null,'升级器不能停止正在使用的桌面进程')
    return value
  } finally {
    child.stdin.end()
    assert.equal(await exited,0)
  }
}
try {
  copy(first,app)
  copy(second,next)
  verify(app)
  verify(next)
  const a=release(app)
  const b=release(next)
  assert.notEqual(a.build,b.build,'需让宿主实际构建不同')
  const original=await start()
  const schema=query('PRAGMA user_version').user_version
  const initial=request('1 小时后提醒我核对原始决定')
  const prior=send(initial)
  await until(()=>query('SELECT count(*) n FROM follows').n===1,'初始本地工作')
  assert.equal(query("SELECT count(*) n FROM events WHERE kind='accepted'").n,0)
  const before=rpc('upgrade.ready').instance
  await withDesktop(async()=>{
    const occupied=await launch(upgrade(next)).done
    assert.notEqual(occupied.code,0)
    assert.match(occupied.error,/先退出 e0/)
    assert.equal(rpc('upgrade.ready').instance,before)
    assert.deepEqual(send(initial),prior)
    noIntermediateFiles()
  })
  console.log('桌面主程序占用时拒绝换版，原宿主与进程均未被停止。')
  if(requiresApproval()) {
    const denied=await launch(upgrade(next)).done
    assert.notEqual(denied.code,0)
    assert.match(denied.error,/缺少对应的内核签名/)
    assert.equal(release(app).build,a.build)
    assert.deepEqual(send(initial),prior)
    noIntermediateFiles()
    console.log('未获内核签名的候选被拒绝，继续使用隔离软件密钥逐次签署清单。')
  }
  const failures=query("SELECT count(*) n FROM release_loads WHERE phase='failed'").n
  copy(second,invalid)
  writeFileSync(resource(invalid,'release.json'),JSON.stringify({...b,data_format:2}))
  sign(invalid)
  verify(invalid)
  authorize(invalid)
  const rejected=await launch(upgrade(invalid)).done
  assert.notEqual(rejected.code,0)
  assert.match(rejected.error,/格式不符|不兼容当前数据格式/)
  assert.equal(query('PRAGMA user_version').user_version,schema)
  assert.equal(release(app).build,a.build)
  assert.equal(status().dataset,original.dataset)
  assert.deepEqual(send(initial),prior)
  assert.equal(query("SELECT count(*) n FROM release_loads WHERE phase='failed'").n,failures+1)
  noIntermediateFiles()
  console.log('不兼容包停在隔离试运行，原实例仍可收件，数据格式未更改。')

  authorize(next)
  const changed=await success(launch(upgrade(next)))
  assert.equal(changed.manifest.build,b.build)
  assert(!changed.reverted)
  assert.equal(changed.evidence.dataset,original.dataset)
  assert.equal(changed.evidence.instance,rpc('upgrade.ready').instance)
  assert.equal(changed.evidence.desktop_loaded,false)
  assert.equal(query("SELECT count(*) n FROM release_loads WHERE phase='desktop'").n,0)
  assert.equal(changed.evidence.hash,query('SELECT hash FROM events WHERE seq=?',changed.evidence.cursor).hash)
  assert.deepEqual(send(initial),prior)
  assert.equal(query('SELECT count(*) n FROM follows').n,1)
  noIntermediateFiles()
  console.log('同卷换版通过。',a.build.slice(0,16),b.build.slice(0,16),'交接位置',changed.evidence.cursor)

  const backup=join(sandbox,'before.app')
  copy(first,backup)
  const pkg=dir=>JSON.parse(readFileSync(resource(dir,'app/package.json'),'utf8')).name
  if(pkg(backup)==='e0-next'&&pkg(app)==='e0'){
    assert.throws(()=>authorize(backup),/应用标识或签名核对失败/)
    assert.equal(status().dataset,original.dataset)
    assert.deepEqual(send(initial),prior)
    noIntermediateFiles()
    console.log('跨标识换版保留数据，新版拒绝旧标识。')
  }else{
  authorize(backup)
  if (schema!==query('PRAGMA user_version').user_version) {
    const incompatible=await launch(upgrade(backup)).done
    assert.notEqual(incompatible.code,0)
    assert.match(incompatible.error,/格式不符|不兼容当前数据格式|数据格式或协议不能无损交接/)
    assert.equal(status().dataset,original.dataset)
    assert.deepEqual(send(initial),prior)
    noIntermediateFiles()
    console.log('跨格式迁移完成，旧包不能读取新库，已阻止降级。')
  } else {
  // 只中断本脚本刚启动的升级器，不对宿主或外部进程按名称发送信号。
  const interrupted=launch(upgrade(backup))
  await until(()=>phase()==='exchanging'&&release(app).build===a.build,'已交换但未更新位置')
  assert(interrupted.child.kill('SIGKILL'))
  assert.equal((await interrupted.done).signal,'SIGKILL')
  const recovered=await withDesktop(()=>success(launch(args('recover-upgrade'))))
  assert.equal(recovered.manifest.build,a.build)
  assert(!recovered.reverted)
  assert.deepEqual(send(initial),prior)
  assert.equal(status().dataset,original.dataset)
  noIntermediateFiles()
  console.log('交换后中断恢复通过，未重复领取已完成工作。')

  authorize(next)
  const broken=launch(upgrade(next))
  await until(()=>phase()==='exchanging'&&release(app).build===b.build,'候选首启前')
  appendFileSync(resource(app,'runtime/claude.mjs'),'\n// 隔离故障演练\n')
  const restored=await success(broken)
  assert(restored.reverted)
  assert.equal(restored.manifest.build,a.build)
  assert.equal(release(app).build,a.build)
  assert.equal(query("SELECT count(*) n FROM release_loads WHERE phase='reverted'").n,1)
  assert.equal(query("SELECT count(*) n FROM events WHERE kind='message.received'").n,1)
  assert.equal(query("SELECT count(*) n FROM events WHERE kind='accepted'").n,0)
  assert.equal(query('SELECT count(*) n FROM follows').n,1)
  assert.deepEqual(send(initial),prior)
  verify(app)
  noIntermediateFiles()
  console.log('破坏桥接内容后原子恢复原程序，原任务、到期提醒和同号响应均完整。')
  }
  }
  await shutdown()

  if(debug) {
    const worker=readFileSync(debug)
    assert(worker.includes('E0_CODEX_BIN')&&worker.includes('E0_CLAUDE_BRIDGE'),'只允许替身版调试程序')
    if(a.git_hash) assert(worker.includes(a.git_hash),'调试程序需要绑定候选包 A 的同包 Git 摘要')
    copyFileSync(debug,exe(app))
    sign(exe(app))
    const fixtureHash=createHash('sha256').update(readFileSync(exe(app))).digest('hex')
    writeFileSync(resource(app,'release.json'),JSON.stringify({...a,build:fixtureHash}))
    sign(app)
    verify(app)
    const fixtures=resolve(import.meta.dirname,'../../e0d/tests/fixtures')
    // 接入离线替身的调试程序会重设 PATH，直接指定同包的 Node 运行时。
    const program=execFileSync('/usr/bin/plutil',['-extract','CFBundleExecutable','raw','-o','-',join(app,'Contents/Info.plist')],{encoding:'utf8'}).trim()
    assert(['e0','e0 Next'].includes(program))
    const electron=join(app,'Contents/MacOS',program)
    function offline(name) {
      const script=join(sandbox,name+'.sh')
      const source=join(fixtures,name+'.cjs')
      assert(!source.includes("'"))
      writeFileSync(script,"#!/bin/sh\nELECTRON_RUN_AS_NODE=1 exec '"+electron+"' '"+source+"' \"$@\"\n",{mode:0o700})
      return script
    }
    env.E0_CODEX_BIN=offline('codex')
    env.E0_CLAUDE_BRIDGE=offline('claude')
    env.E0_FIXTURE_MODULE=join(sandbox,'hold.cjs')
    env.E0_FIXTURE_LOG=join(sandbox,'calls.jsonl')
    env.CODEX_HOME=join(sandbox,'account')
    const go=join(sandbox,'continue')
    writeFileSync(env.E0_FIXTURE_MODULE,
      "const fs=require('node:fs');exports.turn=({complete})=>{"+
      "const poll=setInterval(()=>{if(fs.existsSync("+JSON.stringify(go)+")){clearInterval(poll);complete('原回合已落盘')}},25);return true}")
    await start()
    const originalInstance=rpc('upgrade.ready').instance
    authorize(next)
    const previous=send(request('验证交接前重新打开桌面'))
    const accepted=()=>query("SELECT count(*) n FROM events WHERE kind='accepted'").n
    await until(()=>accepted()===1,'第一项替身长回合')
    const paused=launch(upgrade(next))
    await until(()=>phase()==='waiting','等待原回合时再打开原桌面')
    await withDesktop(async()=>{
      writeFileSync(go,'继续')
      const result=await paused.done
      assert.notEqual(result.code,0)
      assert.match(result.error,/先退出 e0/)
      assert.equal(rpc('upgrade.ready').instance,originalInstance)
      assert.equal(query('SELECT state FROM tasks WHERE id=?',previous.task_id).state,'done')
      noIntermediateFiles()
    })
    rmSync(go)
    console.log('长回合期间重开原桌面，宿主完成原工作后取消换版并恢复领取。')
    authorize(next)
    const activeJob=send(request('验证长回合'))
    await until(()=>accepted()===2,'替身开始下一项长回合')
    const inFlight=launch(upgrade(next))
    await until(()=>phase()==='waiting','停止领取')
    const queued=request('2 小时后提醒我核对后续工作')
    const received=send(queued)
    assert.equal(query("SELECT count(*) n FROM attempts WHERE task_id=?",received.task_id).n,0)
    assert.equal(status().running,1)
    assert.equal(status().queued,1)
    writeFileSync(go,'继续')
    const applied=await success(inFlight)
    assert.equal(applied.manifest.build,b.build)
    await until(()=>query('SELECT count(*) n FROM follows').n===2,'新程序处理待办')
    assert.equal(query("SELECT build FROM attempts WHERE task_id=?",activeJob.task_id).build,fixtureHash)
    assert.equal(query("SELECT build FROM attempts WHERE task_id=?",received.task_id).build,b.build)
    assert.deepEqual(send(queued),received)
    assert.equal(accepted(),2)
    assert.equal(readFileSync(env.E0_FIXTURE_LOG,'utf8').trim().split('\n')
      .map(line=>JSON.parse(line)).filter(row=>row.method==='turn/start').length,2)
    noIntermediateFiles()
    await shutdown()
    console.log('替身长回合在原程序内完成，切换期间收件的工作由新构建接手，两项模型调用均只受理一次。')
  }
} finally {
  db?.close()
  writeFileSync(join(sandbox,'continue'),'继续')
  if (existsSync(marker)) {
    try {await success(launch(args('recover-upgrade')))} catch {}
  }
  if(existsSync(join(root,'instance.json'))) {
    const identity=JSON.parse(readFileSync(join(root,'instance.json'),'utf8'))
    assert.equal(identity.directory,root)
    cli('shutdown')
  }
  await until(()=>!existsSync(join(root,'instance.json')) && !active.size,'临时进程退出')
  rmSync(sandbox,{recursive:true})
}
