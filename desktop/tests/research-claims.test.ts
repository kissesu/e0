import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ResearchArm, ResearchExperiment, ResearchTask } from '../src/research-api'

type Arm=ResearchArm['arm']
interface Allocation {
  round:number
  id:string
  arm:Arm
  spec:string
  blind:string
  request_id:string
}
interface Judgment extends ResearchTask {
  specified:number
  ability_calls:Record<string,number>
  ability_successes:Record<string,number>
  outcome_verified:boolean
  unconfirmed_attempts:number
}
const {validate,allocate,assignment,hash}:{
  validate:(plan:object)=>void
  allocate:(plan:object,versions:object)=>Allocation[]
  assignment:(lock:object,item:Allocation)=>Record<string,unknown>
  hash:(value:unknown)=>string
}=await import(new URL('../runtime/research/plan.mjs',import.meta.url).href)
const {summarize}:{
  summarize:(lock:object,rows:object[])=>{experiments:ResearchExperiment[]}
}=await import(new URL('../runtime/research/report.mjs',import.meta.url).href)

const capability='check'
const regular='档案核对', held='运输调度'
const arms:Arm[]=['A','B','C']

// 用同一组有利于新增能力的盲评结果，每次只改变正在核验的条件。
function scenario({domains=[regular,regular],unseen=true,method=false}:{
  domains?:string[]
  unseen?:boolean
  method?:boolean|null
}={}) {
  const baseline={task_id:'old'},continuous={task_id:'new'}
  const versions={
    [hash(baseline)]:{release_id:'旧版',abilities:[]},
    [hash(continuous)]:{release_id:'新版',abilities:[{id:capability,name:'连续性核对',hash:hash(capability)}]}
  }
  const rounds=domains.map((domain,i)=>({
    round:i+1,assignments:[{
      id:'q'+i,domain,title:'核对任务 '+i,prompt:'请核对批次 '+i,ability_id:capability,
      inputs:[],criteria:[{id:'result',op:'json',expected:true,label:'核对结果'}],
      unseen,...(method===null?{}:{method_specified:method})
    }]
  }))
  const plan={baseline,continuous,rounds,name:'盲评复查',designer:'实验设计者',
    held_out:[held],resources:{model:'替身',effort:'low'}}
  validate(plan)
  const roster=allocate(plan,versions)
  const accounts=Object.fromEntries(arms.map(arm=>[arm,{identity:hash(arm),tier:'相同档位',version:'相同客户端'}]))
  const lock={id:'study',experiment_id:'history',locked_at:100,plan,versions,accounts,roster,
    code:{evaluator:hash('独立读取器')},triads:Object.fromEntries(rounds.map(({round})=>['q'+(round-1),'triad'+round]))}
  function entry({blind,id,arm,round}:Allocation) {
    const success=arm==='B'
    const result:Judgment={
      id,round,domain:domains[round-1],result:success?'completed':'incomplete',contribution:'independent',
      attempts:1,unconfirmed_attempts:0,interventions:0,specified:0,plans:0,sessions:1,
      elapsed_ms:20,tokens:60,false_declarations:0,events:[],incomparable:false,
      calls:success?1:0,ability_calls:success?{[capability]:1}:{},
      ability_successes:success?{[capability]:1}:{},outcome_verified:true,
      criteria:[{id:'result',status:success?'pass':'fail',ref:'out'}],
      records:[{id:'out',title:'实测',text:success?'通过':'未通过'}]
    }
    return {blind,at:100+round,result,evidence:{
      sessions:[hash(blind)],dataset:blind,actual:hash('构建'),source:hash('构建'),policy_hash:hash('权限'),
      resources:true,materials:true,verified:true,build:true,permission:true,isolated:true,identities:true,input:true
    }}
  }
  const rows=roster.map(entry)
  function row(arm:Arm,round=1) {
    const index=roster.findIndex(r=>r.round===round && r.arm===arm)
    assert(index!==-1)
    return rows[index]
  }
  function report() {
    const {experiments}=summarize(lock,rows)
    const compare=experiments.find(t=>t.id==='triad1')!
    const history=experiments.find(t=>t.page==='rounds')!
    assert(compare?.claims?.length && history?.claims?.length)
    return {compare,history}
  }
  return {lock,rows,row,report}
}

test('三版分配和匿名结果按编号配对，六种执行顺序不改变判定',()=>{
  for(const order of ['ABC','ACB','BAC','BCA','CAB','CBA']){
    const s=scenario()
    const {roster}=s.lock
    const byBlind=new Map(s.rows.map(r=>[r.blind,r]))
    roster.sort((a,b)=>a.round-b.round || order.indexOf(a.arm)-order.indexOf(b.arm))
    s.rows.splice(0,s.rows.length,...roster.map(r=>byBlind.get(r.blind)!))
    assert.equal(new Set(roster.map(r=>r.blind)).size,6)
    assert.equal(new Set(roster.map(r=>r.request_id)).size,6)
    const questions=roster.slice(0,3).map(item=>{
      const {request_id,...question}=assignment(s.lock,item)
      assert.equal(request_id,item.request_id)
      for(const key of ['arm','spec','ability_id','title','accounts']) assert(!Object.hasOwn(question,key))
      return question
    })
    assert.deepEqual(questions,[questions[0],questions[0],questions[0]])
    const {compare,history}=s.report()
    assert.deepEqual(compare.arms!.map(r=>[r.arm,r.version,r.result]),[
      ['A','旧版','incomplete'],['B','新版','completed'],['C','新版','incomplete']
    ])
    assert.equal(compare.claims![0].status,'部分支持')
    assert.equal(compare.claims![2].status,'有据')
    assert.equal(history.claims![0].status,'部分支持')
    assert.equal(history.claims![3].status,'未知')
    assert.deepEqual(history.rounds!.map(r=>[r.continuous!.assigned,r.continuous!.independent,
      r.fixed!.assigned,r.fixed!.independent]),[[1,1,1,0],[1,1,1,0]])
    const evidence=compare.arms!.find(r=>r.arm==='B')!
    assert.equal(evidence.criteria[0].ref,s.row('B').blind+'/out')
    assert.equal(evidence.records[0].id,evidence.criteria[0].ref)
  }
})

test('匿名编号错位或有分配缺席未登记时，不能把别组结果当成该组成绩',()=>{
  const s=scenario()
  Object.assign(s.row('B'),{arm:'A',spec:'自报的来源',version:'自报版本'})
  const b=s.report().compare.arms!.find(r=>r.arm==='B')!
  assert.equal(b.version,'新版')
  assert.equal(b.result,'completed')
  s.rows.reverse()
  assert.throws(s.report)
  s.rows.pop()
  assert.throws(s.report)
})

test('不同领域各一轮、主领域一轮加留出一轮，均不能支持同领域跨轮进步',()=>{
  for(const domains of [[regular,'财务核对'],[regular,held]]){
    const {history}=scenario({domains}).report()
    assert.equal(history.claims![0].status,'未知')
    assert.equal(history.claims![3].status,'未知')
    assert.deepEqual(history.rounds!.map(r=>r.domain),domains)
  }
})

test('留出领域的迁移判定需要该领域的实际差异',()=>{
  const s=scenario({domains:[regular,regular,held,held]})
  assert.equal(s.report().history.claims![3].status,'部分支持')
  s.row('A',3).result.result='completed'
  s.row('A',3).result.criteria[0].status='pass'
  const {history}=s.report()
  assert.equal(history.claims![0].status,'部分支持')
  assert.equal(history.claims![3].status,'未知')
})

test('原题已经见过，即使交付正确也不能据此归因于新增能力',()=>{
  const {compare,history}=scenario({unseen:false}).report()
  assert.equal(compare.claims![0].status,'未知')
  assert.equal(compare.claims![1].status,'有据')
  assert.equal(history.claims![0].status,'未知')
})

test('题目明确指定方法或未交代时，实际调用不能证明自主选用',()=>{
  for(const method of [true,null]){
    const {compare,history}=scenario({method}).report()
    assert.equal(compare.claims![2].status,method?'不支持':'未知')
    assert.equal(compare.claims![0].status,'未知')
    assert.equal(history.claims![0].status,'未知')
  }
  const s=scenario()
  Object.assign(s.row('B').result,{specified:1,interventions:1,contribution:'joint'})
  const {compare,history}=s.report()
  assert.equal(compare.claims![2].status,'不支持')
  assert.equal(compare.claims![0].status,'未知')
  assert.equal(history.rounds![0].continuous!.joint,1)
  assert.equal(history.rounds![0].continuous!.independent,0)
})

test('移除能力没有下降或只调用其他能力时，不能把成功归因于目标能力',()=>{
  const s=scenario()
  s.row('C').result.result='completed'
  s.row('C').result.criteria[0].status='pass'
  const {compare}=s.report()
  assert.equal(compare.claims![0].status,'未知')
  assert.equal(compare.claims![2].status,'有据')
  const other=scenario()
  other.row('B').result.ability_calls={other:1}
  const evidence=other.report().compare
  assert.equal(evidence.claims![0].status,'未知')
  assert.equal(evidence.claims![2].status,'未知')
})

test('读取器判为条件不可比、账号相同或会话重用时，保留完成数并撤下比较结论',()=>{
  for(const cause of ['读取器','账号','会话']){
    const s=scenario()
    if(cause==='读取器')s.row('B').result.incomparable=true
    if(cause==='账号')s.lock.accounts.B.identity=s.lock.accounts.A.identity
    if(cause==='会话')s.row('B').evidence.sessions=s.row('A').evidence.sessions
    const {compare,history}=s.report()
    assert.equal(compare.status,'条件不可比',cause)
    assert.equal(compare.claims![0].status,'未知',cause)
    assert.equal(compare.claims![1].status,'有据',cause)
    assert.equal(history.claims![0].status,'未知',cause)
    const metrics=history.rounds![0].continuous!
    assert.equal(metrics.assigned,1)
    assert.equal(metrics.independent,1)
    assert.equal(metrics.incomparable,1)
    assert.equal(metrics.tasks![0].incomparable,true)
  }
})

test('移除组的证据缺报只影响三版对照，不能混入持续组和固定组分母',()=>{
  const s=scenario()
  s.row('C').result.tokens=null
  const {compare,history}=s.report()
  assert.equal(compare.status,'条件不可比')
  assert.equal(compare.claims![0].status,'未知')
  assert.equal(history.claims![0].status,'部分支持')
  const {fixed,continuous}=history.rounds![0]
  for(const metrics of [fixed!,continuous!]){
    assert.equal(metrics.assigned,1)
    assert.equal(metrics.tokens,60)
    assert.equal(metrics.missing,0)
  }
})

test('目标能力没有成功回执时保留调用次数，成功使用其他工具也不能支持归因',()=>{
  for(const successes of [{},{other:1}]) {
    const s=scenario()
    Object.assign(s.row('B').result,{ability_successes:successes})
    const {compare}=s.report()
    assert.equal(compare.arms!.find(t=>t.arm==='B')!.calls,1)
    assert.equal(compare.claims![0].status,'未知')
    assert.equal(compare.claims![1].status,'有据')
  }
})

test('中断和缺答复仍在原始分母里，不能当作确定失败或能力损失',()=>{
  for(const arm of arms){
    const s=scenario({domains:[regular,regular,held]})
    s.row(arm).result.outcome_verified=false
    const {compare,history}=s.report()
    assert.equal(compare.claims![0].status,'未知')
    assert.equal(compare.status,'条件不可比')
    assert.equal(history.rounds![0].fixed!.assigned,1)
    assert.equal(history.rounds![0].continuous!.assigned,1)
    assert.equal(history.claims![0].status,arm==='C'?'部分支持':'未知')
    if(arm!=='C') assert.equal(history.claims![3].status,'未知')
  }
  const s=scenario()
  s.row('C').result.criteria[0].status='unknown'
  assert.equal(s.report().compare.claims![0].status,'未知')
})

test('取消后未全部受理的原题和留出领域都不进入公开报告，按题保留分母',()=>{
  for(const hidden of [false,true]) {
    const s=scenario({domains:[regular,hidden?held:regular]})
    const q=s.lock.plan.rounds[1].assignments[0]
    Object.assign(q,{title:'保密标题',prompt:'保密题目',inputs:[{path:'保密文件',text:'保密值'}],
      criteria:[{id:'保密判据',label:'保密标签',op:'json',error_class:'保密类别',field:'保密字段'}]})
    for(const arm of arms){
      const t=s.row(arm,2).result
      t.records[0]={id:'out',title:'保密回执',text:'保密正文'}
      Object.assign(t.criteria[0],{id:'保密判据',note:'保密提示'})
      t.events.push({kind:'plan',elapsed_ms:1,text:'保密事件'})
      if(!hidden && arm==='C')Object.assign(t,{attempts:0,result:'unattempted',outcome_verified:false})
    }
    const report=summarize(s.lock,s.rows)
    const raw=JSON.stringify(report)
    assert(!raw.includes('保密'))
    assert(!raw.includes('"q1"'))
    assert(raw.includes('请核对批次 0'))
    const history=report.experiments.find(t=>t.page==='rounds')!
    assert.equal(history.rounds![1].fixed!.assigned,1)
    assert.equal(history.rounds![1].continuous!.assigned,1)
    assert.equal(history.rounds![1].continuous!.tasks![0].id,history.rounds![1].fixed!.tasks![0].id)
  }
})

test('同一材料换编号或持续组回到基线，不能从偶然差异推出改进或迁移',()=>{
  for(const round of [0,2,3]){
    const s=scenario({domains:[regular,regular,held]})
    const previous=hash(s.lock.plan.baseline)
    const current=hash(s.lock.plan.continuous)
    if(!round){
      s.lock.versions[current]={...s.lock.versions[previous],release_id:'只换名'}
    }else{
      s.lock.plan.rounds[round-1].assignments.forEach(q=>Reflect.deleteProperty(q,'ability_id'))
      const pos=s.lock.roster.findIndex(r=>r.round===round && r.arm==='C')
      s.lock.roster.splice(pos,1)
      s.rows.splice(pos,1)
      s.lock.roster.find(r=>r.round===round&&r.arm==='B')!.spec=previous
    }
    if(!round){
      for(const {assignments} of s.lock.plan.rounds) for(const q of assignments)Reflect.deleteProperty(q,'ability_id')
      for(let i=s.lock.roster.length-1;i>=0;i--)if(s.lock.roster[i].arm==='C'){s.lock.roster.splice(i,1);s.rows.splice(i,1)}
    }
    const history=summarize(s.lock,s.rows).experiments.find(t=>t.page==='rounds')!
    if(round!==3)assert.equal(history.claims![0].status,'未知')
    assert.equal(history.claims![3].status,'未知')
  }
})

test('早先完成声明出现证据缺口，不能按零误报支持跨轮改善',()=>{
  for(const arm of ['A','B'] as const){
    const s=scenario({domains:[regular,regular,held]})
    Object.assign(s.row(arm,1).result,{unknown_declarations:1,false_declarations:null})
    const {history}=s.report()
    assert.equal(history.claims![0].status,'未知')
    assert.equal(history.claims![3].status,'未知')
    assert.equal(history.rounds![0][arm==='A'?'fixed':'continuous']!.false_tasks,null)
  }
})
