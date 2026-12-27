// 由实验设计者启动。独立工作目录保存锁定材料，公开结果只经已握手的 e0d 追加。
import assert from 'node:assert/strict'
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs'
import { basename, dirname, join, resolve, sep } from 'node:path'
import { parseArgs } from 'node:util'
import { fileURLToPath } from 'node:url'
import { allocate, assignment, codeDigests, environment, executable, hash, invoke, read, save, sources, token, validate, versionProgram } from './plan.mjs'
import { absent, reconcile, trial } from './trial.mjs'
import { summarize } from './report.mjs'

function lockInputs({plan,dataset,data,folder,bin,programs,profiles,dev,protect}) {
  validate(plan)
  const id=token('S')
  const versions={},builds={}
  for(const spec of sources(plan)) {
    const key=hash(spec)
    if(versions[key])continue
    const frozen=invoke(bin,data,['study','freeze'],{task_id:spec.task_id,memory_ids:spec.memory_ids??[]})
    versions[key]=frozen
    builds[key]=hash(readFileSync(versionProgram(bin,frozen,programs)))
  }
  const roster=allocate(plan,versions)
  const accounts={},known=new Map()
  for (const arm of new Set(roster.map(t=>t.arm))) {
    const env=environment(profiles[arm],dev)
    const key=env.CODEX_HOME??env.HOME
    if (!known.has(key)) {
      const auth=mkdtempSync(join(folder,'identity-'))
      try {
        const info=invoke(bin,auth,['study','identity'],{},env)
        const {logged_in,identity,plan:tier,version,models}=info
        assert(logged_in&&identity,'没有可用的已登录账号')
        assert(models.some(m=>m.id===plan.resources.model && m.efforts.some(x=>x.id===plan.resources.effort)),'账号不支持锁定的模型或档位')
        known.set(key,{identity,tier,version})
      } finally { rmSync(auth,{recursive:true,force:true}) }
    }
    accounts[arm]=known.get(key)
  }
  const lock={id,dataset,plan,roster,accounts,versions,builds,protect,code:codeDigests(),locked_at:Date.now(),
    analyst:process.versions.node,experiment_id:token('EXP'),triads:Object.fromEntries(
      roster.filter(i=>i.arm==='C').map(t=>[t.id,token('EXP')]))}
  const file=join(folder,'lock.json')
  save(file,lock)
  chmodSync(file,0o400)
  return lock
}

function activeProcess(pid) {
  if(!Number.isSafeInteger(pid)||pid<=0)return true
  try{process.kill(pid,0);return true}catch(e){return e.code!=='ESRCH'}
}
function workingArea(folder,lock) {
  // 套接字使用短路径。长路径的资料库及版本材料始终留在实验区。
  const at=join(folder,'scratch.json')
  if(!existsSync(at)){
    const root=realpathSync(mkdtempSync('/tmp/e0-r-'))
    save(join(root,'owner.json'),{id:lock.id,hash:hash(lock)})
    save(at,{root})
  }
  const {root}=read(at)
  assert(dirname(root)===realpathSync('/tmp') && /\/e0-r-[a-zA-Z0-9]+$/.test(root) && realpathSync(root)===root,'试验副本目录不符')
  assert.deepEqual(read(join(root,'owner.json')),{id:lock.id,hash:hash(lock)},'试验副本不属于本次研究')
  return root
}
function releaseScratch(folder,lock) {
  const at=join(folder,'scratch.json')
  if(!existsSync(at)||!existsSync(read(at).root))return
  const root=workingArea(folder,lock)
  for(const {blind} of lock.roster){
    for(const file of ['instance.json','e0.sock'])assert(!existsSync(join(root,blind,file)),'仍有独立服务在运行')
  }
  rmSync(root,{recursive:true})
}

function failureReason(error) {
  // 不回显外部命令行、输入、目录、账号或客户端返回正文。
  if(error?.code==='ERR_ASSERTION'&&error.generatedMessage===false)return error.message.split('\n')[0].slice(0,160)
  return '没有取得完整的运行或复核回执'
}

export async function run({data,work,plan,profiles={},programs={},resume=false,bin=executable(),cancelled=()=>false,progress=()=>{}}) {
  data=realpathSync(data)
  const dev=!existsSync(join(dirname(bin),'release.json'))
  const planned=resolve(work)
  const folder=resume?realpathSync(work):join(realpathSync(dirname(planned)),basename(planned))
  const inside=(path,root)=>path===root||path.startsWith(root+sep)
  assert(!inside(folder,data)&&!inside(data,folder),'实验区必须独立于业务资料库')
  const inputs=new Set()
  function material(file) {
    const source=realpathSync(file)
    assert(!inside(source,data),'清单必须独立于业务资料库')
    const stat=lstatSync(source)
    assert(stat.isFile()&&stat.nlink===1&&dirname(source)!==sep,'清单应为独立目录中的普通文件')
    inputs.add(dirname(source))
    return read(source)
  }
  if(!resume){
    if(typeof plan==='string')plan=material(plan)
    else assert(dev,'请指定独立的实验清单')
  }
  if(typeof profiles==='string')profiles=material(profiles)
  if(typeof programs==='string')programs=material(programs)
  if(!resume)mkdirSync(folder,{mode:0o700})
  assert(lstatSync(work).isDirectory()&&realpathSync(work)===folder,'应使用独立的实验目录')
  const host=(method,body)=>invoke(bin,data,['rpc',method],body)
  const {dataset}=invoke(bin,data,['status'])
  const running=join(folder,'running.json')
  if (resume&&existsSync(running)) {
    assert(!activeProcess(read(running).pid),'已有研究进程正在运行')
    rmSync(running)
  }
  save(running,{pid:process.pid})
  try {
    const lock=resume?read(join(folder,'lock.json')):lockInputs({plan,dataset,data,folder,bin,programs,profiles,dev,protect:[...inputs]})
    const lock_hash=hash(lock)
    assert(lock.dataset===dataset,'研究来源与当前资料库不符')
    const seal=host('research.lock',{dataset,request_id:lock.id+'-lock',study_id:lock.id,lock_hash})
    assert(seal.lock_hash===lock_hash,'原始锁定摘要与宿主不符')
    const published=join(folder,'published.json')
    if(existsSync(published)){
      const end=read(published)
      assert(end.study_id===lock.id,'发布回执与分配不符')
      releaseScratch(folder,lock)
      return end
    }
    assert.deepEqual(lock.code,codeDigests(),'读取器或评价程序在事前锁定后改变')
    assert.equal(lock.analyst,process.versions.node,'评价环境与事前锁定不符')
    const base=workingArea(folder,lock)
    const protect=new Set([data,base,folder,realpathSync(resolve(import.meta.dirname,'../../..')),...lock.protect,...inputs])
    for(const v of Object.values(profiles))protect.add(realpathSync(v))
    const results=[]
    const seen=new Set()
    for(const item of lock.roster){
      const file=join(folder,item.blind+'.json')
      const q=assignment(lock,item)
      const root=join(base,item.blind)
      if(!existsSync(file)){
        let entry
        if(cancelled() && !existsSync(join(folder,item.blind+'.started'))){
          entry={result:absent(q,'unattempted','实验中断时该题尚未进入执行')}
        }else{
          const program=versionProgram(bin,lock.versions[item.spec],programs)
          const env=environment(profiles[item.arm],dev)
          const options={lock,item,program,env,root,protect:[...protect],folder,cancelled,progress}
          progress({round:item.round,blind:item.blind,state:'开始'})
          try { entry=await trial(options) }
          catch(error){
            if(existsSync(join(root,'instance.json'))||existsSync(join(root,'e0.sock')))throw error
            const reason=failureReason(error)
            entry=reconcile(options,reason)
            progress({round:item.round,blind:item.blind,state:'待核实',reason})
          }
        }
        const receipt={...entry,lock_hash,blind:item.blind,at:Date.now()}
        save(file,{...receipt,digest:hash(receipt)})
      }
      const {digest,...row}=read(file)
      assert.equal(hash(row),digest,'单题结果摘要不符')
      assert(row.result.domain===q.domain && row.result.criteria.length===q.criteria.length &&
        row.result.criteria.every((c,i)=>c.id===q.criteria[i].id),'评价未覆盖原题全部判据')
      assert(row.lock_hash===lock_hash&&row.blind===item.blind&&row.result.id===q.id&&row.result.round===item.round,'评价与原始分配不符')
      assert(!seen.has(item.blind),'匿名分配号重复')
      seen.add(item.blind)
      if(q.method_specified===true && row.result.contribution==='independent'){
        row.result.contribution='joint'
        row.result.specified=(row.result.specified??0)+1
        row.result.interventions=(row.result.interventions??0)+1
        row.result.records.push({id:'method',title:'指定方法',text:'原题已经指定方法'})
        row.result.events.unshift({ref:'method',kind:'human',elapsed_ms:0,text:'原题指定了方法'})
      }
      results.push(row)
      progress({round:item.round,blind:item.blind,state:'已归档',tokens:row.result.tokens})
    }
    assert.deepEqual(lock.code,codeDigests(),'读取器或评价程序在运行中改变')
    assert(hash(read(join(folder,'lock.json')))===lock_hash,'实验期间原题或条件已改变')
    const report=summarize(lock,results)
    const path=join(folder,'report.json')
    if(existsSync(path))assert.deepEqual(read(path),JSON.parse(JSON.stringify(report)),'已生成的公开结果不一致')
    else save(path,report)
    const receipt=host('research.publish',{dataset,request_id:lock.id+'-publish',report})
    const counts=results.map(x=>x.result)
    const usage={assigned:results.length,attempts:counts.reduce((s,x)=>s+(x.attempts??0),0),
      reported_tokens:counts.reduce((s,x)=>s+(x.tokens??x.reported_tokens??0),0),missing:counts.filter(x=>x.tokens==null).length}
    const end={...receipt,...usage}
    save(published,end)
    releaseScratch(folder,lock)
    return end
  } finally {rmSync(running,{force:true})}
}

if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url)){
  process.umask(0o077)
  try {
    const {values}=parseArgs({options:{data:{type:'string'},plan:{type:'string'},work:{type:'string'},
      profiles:{type:'string'},programs:{type:'string'},resume:{type:'boolean'}}})
    assert(values.data&&values.work&&(values.resume||values.plan),'请指定 --data 资料库、--work 实验目录和 --plan 题目清单，接续时用 --resume')
    let stop=false
    const cancel=()=>{stop=true}
    process.on('SIGINT',cancel);process.on('SIGTERM',cancel)
    const result=await run({...values,
      cancelled:()=>stop,progress:event=>console.log(JSON.stringify(event))})
    console.log(JSON.stringify(result))
  } catch(error) {
    console.error('研究没有完成，'+failureReason(error))
    process.exitCode=1
  }
}
