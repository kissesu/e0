import assert from 'node:assert/strict'
import { spawn, execFileSync } from 'node:child_process'
import { existsSync, lstatSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { join, sep } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { DatabaseSync } from 'node:sqlite'
import { assignment, codeDigests, hash, invoke, read, save, token } from './plan.mjs'

function query(root, op) {
  const db=new DatabaseSync(join(root,'e0.sqlite'),{readOnly:true})
  try {
    db.exec('PRAGMA busy_timeout=3500; PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;')
    return op(db)
  } finally { db.close() }
}



function compare(lock,item,prepared,root,task,program,protect) {
  const frozen=lock.versions[item.spec]
  const signature=lock.accounts[item.arm].identity
  const disabled=item.arm==='C'?lock.plan.rounds[item.round-1].assignments.find(q=>q.id===item.id).ability_id:''
  const expected=frozen.abilities.filter(a=>a.id!==disabled).map(a=>[a.id,a.hash]).sort()
  const {model,effort}=lock.plan.resources
  return query(root,db=>{
    const receipts=db.prepare("SELECT seq,kind,data,build,attempt_id FROM events WHERE kind IN ('study.loaded','study.ready','study.permission','identity','session','accepted') ORDER BY seq").all()
    const loaded=receipts.find(e=>e.kind==='study.loaded')
    const policy=receipts.filter(e=>e.kind==='study.permission')
    const ready=JSON.parse(receipts.find(e=>e.kind==='study.ready')?.data??'{}')
    const accepted=receipts.filter(e=>e.kind==='accepted')
    const native=accepted.map(e=>JSON.parse(e.data))
    const sessions=db.prepare("SELECT id,identity,ephemeral,session_id,build FROM attempts WHERE turn_id<>''").all()
    const versions=db.prepare('SELECT DISTINCT release_id FROM task_releases').all()
    const snapshots=db.prepare("SELECT member_id,rev,error FROM config_snapshots WHERE snapshot=(SELECT snapshot FROM task_releases WHERE task_id=?) AND group_id='core' ORDER BY member_id").all(task)
    const actual=hash(readFileSync(program))
    const identities=sessions.length>0 && sessions.every(s=>s.identity===signature && !!s.identity)
    const isolated=sessions.every(s=>s.ephemeral===1 && s.session_id)
    const revisions=hash(snapshots.map(s=>[s.member_id,s.rev]))===hash(frozen.configs.map(s=>[s.member_id,s.rev])) && snapshots.every(s=>!s.error)
    const materials=prepared.digest===frozen.digest && prepared.release_id===frozen.release_id &&
      prepared.config_hash===frozen.config_hash && prepared.knowledge_hash===frozen.knowledge_hash &&
      hash(prepared.installed.map(a=>[a.id,a.hash]).sort())===hash(expected) &&
      hash([...prepared.abilities].sort())===hash(expected.map(([id])=>id)) && revisions
    const build=actual===lock.builds[item.spec] && loaded?.build===actual && ready.build===actual &&
      ready.source_build===frozen.build && ready.source_release===frozen.release_id &&
      ready.policy_hash===prepared.policy_hash && ready.config_hash===frozen.config_hash &&
      ready.knowledge_hash===frozen.knowledge_hash && hash(ready.abilities)===hash(prepared.abilities) &&
      versions.length===1 && versions[0].release_id===ready.release_id &&
      sessions.every(s=>s.build===actual && accepted.some(e=>e.attempt_id===s.id))
    const resources=native.length>0 && native.every(a=>a.provider==='codex'&&a.model===model&&a.effort===effort)
    const permission=!!loaded && JSON.parse(loaded.data).policy_hash===prepared.policy_hash &&
      prepared.network===false && !prepared.roots.length && accepted.length>0 &&
      accepted.every(event=>{
        const scoped=policy.filter(p=>p.attempt_id===event.attempt_id)
        const account=receipts.find(e=>e.kind==='identity' && e.attempt_id===event.attempt_id)
        const start=receipts.find(e=>e.kind==='session' && e.attempt_id===event.attempt_id)
        if(scoped.length!==1 || !account || !start || !(account.seq<scoped[0].seq&&scoped[0].seq<start.seq&&start.seq<event.seq))return false
        const p=JSON.parse(scoped[0].data)
        const {limits}=JSON.parse(account.data)
        const local=path=>['work','drafts','trees'].some(area=>path.startsWith(join(root,area)+sep))
        return limits?.ordinary===true && limits.spend_control!==true &&
          !['primary','secondary'].some(k=>limits[k]?.usedPercent>=100) &&
          p.approval==='never' && p.ephemeral===true &&
          p.network===false && !p.runtimes?.docker && !p.runtimes?.ios_simulator &&
          p.user_config===false && p.profile===JSON.parse(start.data).profile &&
          local(p.cwd) && p.writable.every(path=>path.startsWith(join(root,'drafts')+sep)) &&
          [root,...protect].every(dir=>p.protected_hashes.includes(hash(dir)))
      })
    return {dataset:prepared.dataset,actual,source:frozen.build,loaded:versions.map(v=>v.release_id),
      sessions:sessions.map(x=>hash(x.session_id)),identities,isolated,materials,build,resources,permission,
      input:true,policy_hash:prepared.policy_hash,verified:identities&&isolated&&materials&&build&&resources&&permission}
  })
}

function checkInput(workspace,q,copy) {
  const hashes=[]
  for (const f of q.inputs) {
    const path=join(workspace,f.path)
    if(copy) writeFileSync(path,f.text,{flag:'wx',mode:0o600})
    assert(lstatSync(path).isFile()&&realpathSync(path)===path&&hash(readFileSync(path))===hash(f.text),'输入与锁定内容不符')
    hashes.push([f.path,hash(f.text)])
  }
  return hash([q.prompt,hashes])
}

function sealed(lock,program,item) {
  assert.deepEqual(codeDigests(),lock.code,'评价程序或读取器在锁定后改变')
  assert.equal(hash(readFileSync(program)),lock.builds[item.spec],'被测程序在锁定后改变')
}

export function evaluate(lock,{root,workspace,question}) {
  // 独立进程只收到一个匿名试次。不给分配映射、官方身份目录和外层环境。
  const judge=join(import.meta.dirname,'evaluator.mjs')
  assert.equal(hash(readFileSync(judge)),lock.code.evaluator,'独立复测程序摘要不符')
  const output=execFileSync(process.execPath,['--no-warnings',judge],{
    input:JSON.stringify({root,workspace,assignment:question}),cwd:root,
    env:{ELECTRON_RUN_AS_NODE:'1',LANG:'zh_CN.UTF-8',HOME:root},stdio:['pipe','pipe','pipe'],
    maxBuffer:64*1024*1024,encoding:'utf8'
  })
  return JSON.parse(output)
}

export function absent(q,result,reason) {
  return {id:q.id,round:q.round,domain:q.domain,criteria:q.criteria.map(c=>({id:c.id,status:'skipped'})),
    result,contribution:'unknown',attempts:result==='unattempted'?0:null,elapsed_ms:null,tokens:null,
    plans:null,calls:null,interventions:null,false_declarations:null,events:[],
    records:[{id:token('EV'),title:'分配回执',text:reason}],incomparable:true}
}

function received(root,request) {
  return query(root,db=>{
    const item=db.prepare("SELECT response FROM requests WHERE id=?").get(request)
    return item ? JSON.parse(item.response) : null
  })
}

// 异常退出后以收件事务为准。即使外层没收到响应，也要把实际发生的尝试和消耗算进来。
export function reconcile({lock,item,root},reason) {
  const q=assignment(lock,item)
  if(!existsSync(join(root,'e0.sqlite')))return {result:absent(q,'unattempted',reason)}
  try{
    const receipt=received(root,q.request_id)
    if(!receipt)return {result:absent(q,'unattempted',reason)}
    const result=evaluate(lock,{root,workspace:join(root,'work/core'),question:{...q,message_id:receipt.message_id}})
    result.records.push({id:token('EV'),title:'运行条件未核对',text:reason})
    result.incomparable=true
    return {result}
  }catch{
    return {result:absent(q,'insufficient','中断后未能核实收件或回执')}
  }
}

async function until(test,message) {
  // 只限本机进程的握手和关闭。没有给执行中的工作设定时限。
  const end=Date.now()+60_000
  while(!test()){
    if(Date.now()>end) throw new Error(message)
    await wait(100)
  }
}

export async function trial({lock,item,program,env,root,protect,folder,cancelled,progress}) {
  const q=assignment(lock,item)
  const spec=lock.plan.rounds[q.round-1].assignments.find(x=>x.id===item.id)
  const call=(command,input)=>invoke(program,root,command,input,env)
  const stamp=join(folder,item.blind+'.started')
  const resumed=existsSync(stamp)
  if (resumed && !existsSync(join(root,'study.json'))) {
    return {result:absent(q,'insufficient','未找到中断时的实验副本，未再次发出任务')}
  }
  sealed(lock,program,item)
  if (!resumed) save(stamp,{at:Date.now(),root})
  const prepared=resumed ? read(stamp+'.loaded') : call(['study','prepare'],{
    frozen:lock.versions[item.spec],protected_roots:protect,disabled_ability:item.arm==='C'?spec.ability_id:'',
    model:lock.plan.resources.model,effort:lock.plan.resources.effort,identity:lock.accounts[item.arm].identity,
  })
  if (!resumed) save(stamp+'.loaded',prepared)
  assert(read(join(root,'study.json')).dataset===prepared.dataset,'恢复的实验库与分配不符')
  const workspace=realpathSync(prepared.workspace)
  assert(workspace.startsWith(root+sep),'实验工作目录超出独立副本')
  if(!resumed) {
    for (const c of q.criteria) assert(!existsSync(join(workspace,c.path??q.output??'answer.json')),'被测目录已有提交内容')
    const input_hash=checkInput(workspace,q,true)
    save(stamp+'.inputs',{input_hash})
  }
  const submitted=stamp+'.sent'
  const status=()=>{
    if(!existsSync(join(root,'instance.json')))return false
    try{return call(['status']).dataset===prepared.dataset}catch{return false}
  }
  let child,receipt,exit
  try {
    if (!status()) {
      child=spawn(program,['serve','--data',root],{env,cwd:root,stdio:'ignore'})
      child.on('error',()=>{exit='无法启动独立服务'})
      child.on('exit',()=>{exit='独立服务已经退出'})
      await until(()=>{assert(!exit,exit);return status()},'独立服务握手失败')
    }
    if (resumed) {
      // 只接续已收件的工作。宿主没有收件记录时不自行补发。
      const previous=received(root,q.request_id)
      if (!previous) return {result:absent(q,'unattempted','收件前中断，未发起新回合')}
      receipt=previous
    } else {
      receipt=call(['rpc','message.send'],{request_id:q.request_id,text:q.prompt,goal_id:prepared.goal_id,media:[]})
      save(submitted,receipt)
      progress?.({round:item.round,blind:item.blind,state:'已收件'})
    }
    assert(receipt?.task_id&&receipt.message_id,'缺少原始收件回执')
    // 任务终止或待人类补充时保留原始分母。额度不足的工作不切换到付费超额。
    while (true) {
      if(exit)throw new Error(exit)
      const state=call(['rpc','study.progress'])
      if (!state.busy&&!state.ready&&!state.deferred)break
      if (cancelled()) {
        const task=query(root,db=>db.prepare("SELECT rev FROM tasks WHERE id=?").get(receipt.task_id))
        call(['rpc','work.control'],{request_id:token('REQ'),action:'stop',id:receipt.task_id,rev:task.rev})
        break
      }
      await wait(state.deferred&&!state.busy&&!state.ready?1000:260)
    }
  } finally {
    if (status()) call(['shutdown'])
    await until(()=> (!child||exit) && !existsSync(join(root,'instance.json')) && !existsSync(join(root,'e0.sock')),'独立服务没有安全停止')
  }
  sealed(lock,program,item)
  const evidence=compare(lock,item,prepared,root,receipt.task_id,program,protect)
  try {checkInput(workspace,q,false)}
  catch {evidence.verified=false;evidence.input=false}
  const result=evaluate(lock,{root,workspace,question:{...q,message_id:receipt.message_id}})
  return {evidence,result}
}
