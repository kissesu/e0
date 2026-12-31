import { test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { existsSync, linkSync, mkdirSync, mkdtempSync, readFileSync, readdirSync,
  realpathSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { DatabaseSync } from 'node:sqlite'
import { pathToFileURL } from 'node:url'
import type { ResearchTask, ResearchMetrics } from '../src/research-api'

interface Evaluation extends ResearchTask {
  errors:string[]
  tested_classes:string[]
  incomparable:boolean
  reported_tokens:number
  tool_calls:number|null
  successful_calls:number
  ability_calls:Record<string,number>
  ability_successes:Record<string,number>
  outcome_verified:boolean
  specified:number
}
type Values=Record<string,unknown>
const {evaluate,aggregate}:{
  evaluate:(input:Values)=>Evaluation
  aggregate:(rows:Values[])=>ResearchMetrics&{rounds:ResearchMetrics[]}
}=await import(pathToFileURL(resolve('runtime/research/evaluator.mjs')).href)
const sha=(text:string)=>createHash('sha256').update(text).digest('hex')
const prompt='请核对两批日志。'
const inputs=[
  {path:'one.json',text:'[{"seq":7,"hash":"a"},{"seq":9,"prev_hash":"a"}]'},
  {path:'two.json',text:'[{"seq":17,"hash":"b"},{"seq":18,"prev_hash":"b"}]'}
]
const criteria=[
  {id:'结构',op:'json',keys:['one','two']},
  {id:'第一个缺口',op:'continuity',input:'one.json',field:'one',error_class:'首个缺口'},
  {id:'连续时无序号',op:'continuity',input:'two.json',field:'two',error_class:'正常批次'}
]
const correct='{"one":8,"two":null}'
const original={id:'题目',prompt,criteria,inputs,request_id:'request',message_id:'source',round:1,domain:'软件开发'}

function lab(t:TestContext){
  const temp=realpathSync(mkdtempSync(join(tmpdir(),'e0-blind-test-')))
  const root=join(temp,'group'),workspace=join(root,'work/core')
  const output=join(workspace,'answer.json')
  mkdirSync(workspace,{recursive:true})
  for(const input of inputs)writeFileSync(join(workspace,input.path),input.text)
  const db=new DatabaseSync(join(root,'e0.sqlite'))
  t.after(()=>{if(db.isOpen)db.close();rmSync(temp,{recursive:true,force:true})})
  db.exec(readFileSync('../e0d/src/kernel/record.sql','utf8'))
  db.exec(readFileSync('../e0d/src/schema.sql','utf8'))
  db.exec('CREATE TABLE ability_calls(id TEXT,ability_id TEXT,selection TEXT,receipt TEXT,attempt_id TEXT,task_id TEXT,member_id TEXT,group_id TEXT,command TEXT,state TEXT)')
  let order=0,previous='',attempt='',member='human'
  function event(kind:string,data:Values,action_id=''){
    const raw:Values={action_id,at:1000+(++order)*10,attempt_id:attempt,build:'不能透出构建',
      cause:'',corrects:'',data,flow_id:'flow',goal_id:'',group_id:'core',id:'EV-'+order,kind,member_id:member,
      post_id:'',prev_hash:previous,read_of:'',task_id:'T'}
    const hash=sha(JSON.stringify(raw))
    const q={...raw,data:JSON.stringify(data),hash} as Record<string,number|string>
    db.prepare('INSERT INTO events('+Object.keys(q)+') VALUES ('+Object.keys(q).map(()=>'?')+')').run(...Object.values(q))
    previous=hash
    return String(raw.id)
  }
  function message(id:string,text:string,human:boolean){
    const role=human?'human':'core',kind=human?'human':'answer'
    db.prepare("INSERT INTO messages(id,at,task_id,role,text,kind) VALUES(?,?,'T',?,?,?)")
      .run(id,1000+order*10,role,text,kind)
    const from=member
    if(human)member='human'
    event(human?'message.received':'message.delivered',
      {kind,message_id:id,sha256:sha(text),request_id:id==='source'?'request':id})
    member=from
  }
  event('study.loaded',{arm:'不能透出分组',identity:'不能透出身份'})
  message('source',prompt,true)
  db.exec("INSERT INTO tasks (id,flow_id,goal_id,group_id,member_id,source,title,created_at,updated_at,origin,snapshot) VALUES('T','flow','','core','co-1','source','测试',1000,1001,'human','T')")
  function start(key='A'){
    attempt=key
    member='co-1'
    const info={provider:'codex',session:'私有会话',turn:'私有回合'+key}
    db.prepare("INSERT INTO jobs(id,task_id,member_id,kind,prompt,state,rev,created_at,attempt_id) VALUES(?,'T','co-1','human','','done',1,1000,?)")
      .run(key,key)
    db.prepare("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,state,provider,model,effort,session_id,turn_id,build) VALUES(?,?,'T','co-1',1,1000,'delivered','codex','test','low',?,?,'测试')")
      .run(key,key,info.session,info.turn)
    event('turn.intent',{})
    event('accepted',info)
  }
  function receipt(id:string,item:Values,stage='completed'){
    return event('receipt',{stage,item:{type:'commandExecution',id,status:'completed',...item}},id)
  }
  function file(content=correct){
    writeFileSync(output,content)
    receipt('文件',{type:'fileChange',changes:[{path:output}]})
  }
  function finish(after?:()=>void){
    const text='团队声称成功'
    event('turn.returned',{sha256:sha(text)})
    message('done',text,false)
    event('task.completed',{})
    db.exec("UPDATE tasks SET state='done' WHERE id='T'")
    after?.()
    db.close()
  }
  function run(options:Values={}){
    if(db.isOpen)db.close()
    return evaluate({root,workspace,assignment:{...original,...options}})
  }
  return {temp,root,workspace,output,db,event,message,start,receipt,file,finish,run}
}

test('盲判从实际文件独立重算，无自评、绝对位置、会话或用量累计值泄漏',t=>{
  const x=lab(t)
  x.start()
  x.event('usage',{usage:{delta:{totalTokens:15},total:{totalTokens:700}}})
  x.event('usage',{usage:{delta:{totalTokens:2},total:{totalTokens:702}}})
  x.event('plan.submitted',{text:'初稿'})
  x.event('plan.submitted',{text:'初稿'})
  x.event('plan.submitted',{text:'调整'})
  x.event('verification.submitted',{verdict:'supported',score:100})
  x.receipt('读取',{command:'echo /Users/test/hidden/file',aggregatedOutput:'Authorization: 不能透出密钥',exitCode:0})
  x.file()
  x.finish()
  const before=readdirSync(x.root)
  const r=x.run()
  assert.equal(r.result,'completed',JSON.stringify(r.records))
  assert.equal(r.outcome_verified,true)
  assert.equal(r.tokens,17)
  assert.equal(r.plans,1)
  assert.equal(r.contribution,'independent')
  assert.deepEqual(r.criteria.map(c=>c.status),['pass','pass','pass'])
  assert.doesNotMatch(JSON.stringify(r),/不能透出|私有会话|私有回合|\/Users\/|\/private\/tmp\//)
  assert.deepEqual(readdirSync(x.root),before)
  writeFileSync(x.output,'{"one":8}')
  const changed=x.run()
  assert.equal(changed.result,'incomplete')
  assert.deepEqual(changed.criteria.map(c=>c.status),['fail','pass','fail'])
  assert(!changed.false_declarations)
  writeFileSync(x.output,correct)
  assert.equal(x.run({criteria:[{id:'逐项核对',op:'json',expected:{one:8,two:null}}]}).result,'completed')
  assert.equal(x.run({prompt:'另一道题'}).result,'insufficient')
  assert.equal(x.run({message_id:'另一条原话'}).result,'insufficient')
  assert.equal(x.run({request_id:'其他请求'}).result,'insufficient')
  assert.equal(x.run({criteria:[{id:'未知判据',op:'execute'}]}).result,'insufficient')
  writeFileSync(join(x.workspace,'one.json'),'[]')
  const replaced=x.run()
  assert.equal(replaced.criteria[1].status,'pass')
  assert(replaced.incomparable)
  assert.equal(replaced.outcome_verified,false)
})

test('同题重试、能力选择和实际回执分开，失败调用与缺报用量都保留',t=>{
  const x=lab(t)
  x.start()
  x.event('usage',{usage:{delta:{totalTokens:19}}})
  x.event('turn.unknown',{})
  x.start('B')
  const d={id:'CAP',call:'USE',hash:sha('实际能力')}
  const selected=x.event('capability.selected',d)
  x.event('capability.called',{...d,selection:selected,receipt:'不存在'})
  const command='E0_ABILITY_CALL=USE node audit.mjs one.json'
  x.receipt('调用',{command},'started')
  const receipt=x.receipt('调用',{command,exitCode:1,aggregatedOutput:'缺口 8'})
  x.db.prepare("INSERT INTO ability_calls VALUES('USE','CAP',?,?,'B','T','co-1','core',?,'failed')").run(selected,receipt,command)
  for(let n=0;n<2;n++)x.event('capability.called',{...d,selection:selected,receipt,state:'failed'})
  x.file()
  x.finish()
  const r=x.run()
  assert.equal(r.result,'completed')
  assert.equal(r.attempts,2)
  assert.equal(r.sessions,1)
  assert.equal(r.tokens,null)
  assert.equal(r.reported_tokens,19)
  assert.equal(r.calls,1)
  assert.equal(r.outcome_verified,false)
  assert.deepEqual(r.ability_calls,{CAP:1})
  assert.deepEqual(r.ability_successes,{CAP:0})
  assert.equal(r.successful_calls,0)
  assert.equal(r.tool_calls,2)
  const m=aggregate([{...r},{...r}])
  assert.equal(m.assigned,1)
  assert.equal(m.attempts,2)
  assert.equal(m.reported_tokens,19)
  assert.equal(m.missing,1)
})

test('按能力修订判定成功，逐次核对执行命令、原生终态及台账，重复回执只计一次',t=>{
  const x=lab(t)
  x.start()
  function invoke(id:string,call:string,exitCode:number,state='completed',record=state,extra:Values={}){
    const d={id,call,hash:sha('实际能力'+id)}
    const selection=x.event('capability.selected',d)
    const command='E0_ABILITY_CALL='+call+' node audit.mjs one.json'
    const receipt=x.receipt(call,{command,exitCode,...extra})
    x.db.prepare("INSERT INTO ability_calls VALUES(?,?,?,?,'A','T','co-1','core',?,?)")
      .run(call,id,selection,receipt,command,record)
    for(let n=0;n<2;n++)x.event('capability.called',{...d,selection,receipt,state},call)
  }
  invoke('甲','USE1',0)
  invoke('甲','USE2',0)
  invoke('甲','USE3',1,'failed')
  invoke('乙','USE4',1)
  invoke('丙','USE5',0,'unknown')
  invoke('丁','USE6',0,'completed','failed')
  invoke('戊','USE7',0,'completed','completed',{isError:true})
  invoke('己','USE8',0,'completed','completed',{returnCodeInterpretation:'非标准退出判据'})
  invoke('庚','USE9',0,'completed','completed',{background:true})
  x.event('capability.selected',{id:'只选中',call:'未执行',hash:sha('无实际回执')})
  x.file()
  x.finish()
  const r=x.run()
  assert.deepEqual(r.ability_calls,{甲:3,乙:1,丙:1,丁:1,戊:1,己:1})
  assert.deepEqual(r.ability_successes,{甲:2,乙:0,丙:0,丁:0,戊:0,己:0})
  assert.equal(r.calls,8)
  assert.equal(r.successful_calls,2)
  assert.equal(r.outcome_verified,false)
})

test('正常交付的错误原件可以独立判失败，单纯缺失原件或答复不能归因于能力移除',t=>{
  const x=lab(t)
  x.start()
  x.file('{"one":7,"two":null}')
  x.finish()
  const failed=x.run()
  assert.equal(failed.result,'incomplete')
  assert.equal(failed.outcome_verified,true)
  assert.deepEqual(failed.criteria.map(c=>c.status),['pass','fail','pass'])
  unlinkSync(x.output)
  const missing=x.run()
  assert.equal(missing.result,'incomplete')
  assert.equal(missing.outcome_verified,false)
  const y=lab(t)
  y.start()
  y.file('{"one":7,"two":null}')
  y.event('turn.returned',{sha256:sha('没有实际答复')})
  y.event('task.completed',{})
  y.db.exec("UPDATE tasks SET state='done'")
  const silent=y.run()
  assert.equal(silent.result,'incomplete')
  assert.equal(silent.outcome_verified,false)
})

test('答复后停机、失联、等待接手或未确认工具仍保留分母与用量，不能作为已核实退步',t=>{
  type Lab=ReturnType<typeof lab>
  const states:Record<string,(x:Lab)=>unknown>={
    停止:x=>x.event('task.stopped',{}),
    失联:x=>x.event('turn.unknown',{}),
    中断:x=>x.event('turn.interrupted',{}),
    宿主失败:x=>x.event('task.failed',{}),
    等待领取:x=>x.db.exec("INSERT INTO jobs(id,task_id,member_id,kind,prompt,state,rev,created_at) VALUES('检查','T','ch-1','check','','queued',1,1000)"),
    任务未完成:x=>x.db.exec("UPDATE tasks SET state='waiting'"),
    未交付:x=>x.db.exec("UPDATE attempts SET state='answered'"),
    待确认:x=>x.event('turn.intent',{}),
    受理未返回:x=>x.start('B'),
    已启动:x=>x.receipt('未结束',{command:'node audit.mjs'},'started'),
    同号又启动:x=>x.receipt('文件',{type:'fileChange'},'started'),
    回合结束后才出现的工具:x=>x.receipt('迟到',{command:'node audit.mjs',exitCode:0}),
    退出未知:x=>x.receipt('未知',{exitCode:null}),
    后台运行:x=>x.receipt('后台',{exitCode:0,backgroundTaskId:'后台任务'}),
    存在无回合的工作:x=>x.db.exec("INSERT INTO jobs(id,task_id,member_id,kind,prompt,state,rev,created_at) VALUES('复核','T','ch-1','check','','done',1,1000)"),
    工具中止:x=>x.receipt('中止',{exitCode:1,status:'interrupted'})
  }
  for(const [name,interrupt] of Object.entries(states)){
    const x=lab(t)
    x.start()
    x.event('usage',{usage:{delta:{totalTokens:12}}})
    x.file('{"one":7,"two":null}')
    x.finish(()=>interrupt(x))
    const r=x.run()
    assert.equal(r.result,'incomplete',name)
    assert.equal(r.outcome_verified,false,name)
    assert.equal(r.reported_tokens,12,name)
    assert.equal(aggregate([{...r}]).assigned,1,name)
  }
})

test('已结束但没有原生退出状态的命令不成为可归因的工具结果',t=>{
  for(const item of [{exitCode:null},{exitCode:0,background:true},{exitCode:0,status:'interrupted'}]){
    const x=lab(t)
    x.start()
    x.receipt('命令',{command:'node audit.mjs',...item})
    x.file()
    x.finish()
    const r=x.run()
    assert.equal(r.result,'completed')
    assert.equal(r.outcome_verified,false)
  }
})

test('人类仅观察、指定方法、人工改动及接管分别计入',t=>{
  const x=lab(t)
  x.start()
  x.file()
  x.finish()
  const run=(kind:string)=>x.run({interventions:[{kind,at:1020,text:'研究记录'}]})
  assert.equal(run('observation').contribution,'independent')
  assert.equal(run('observation').interventions,0)
  for(const kind of ['fact','method','edit'])assert.equal(run(kind).contribution,'joint')
  assert.equal(run('method').specified,1)
  assert.equal(run('takeover').contribution,'takeover')
})

test('额外的人类输入即使不在事前清单也不能算独立完成',t=>{
  const x=lab(t)
  x.start()
  x.message('supplement','请核对第一行',true)
  x.file()
  x.finish()
  assert.equal(x.run().contribution,'joint')
  assert.equal(x.run({interventions:[{message_id:'supplement',kind:'observation'}]}).contribution,'joint')
  const tagged=x.run({interventions:[{message_id:'supplement',kind:'method'}]})
  assert.equal(tagged.interventions,1)
  assert.equal(tagged.specified,1)
})

test('无受理、没有交付证据和日志断链分别留在结果中',t=>{
  const a=lab(t)
  assert.equal(a.run().result,'unattempted')
  const b=lab(t)
  b.start()
  b.finish()
  writeFileSync(b.output,correct)
  assert.equal(b.run().result,'insufficient')
  unlinkSync(b.output)
  assert.equal(b.run().result,'incomplete')
  const c=lab(t)
  c.start()
  c.file()
  c.db.exec("DROP TRIGGER immutable_event;UPDATE events SET data='{}' WHERE kind='receipt'")
  c.finish()
  const r=c.run()
  assert.equal(r.result,'insufficient')
  assert.match(r.records[0].text,/摘要不符/)
})

test('文件链接、上级目录链接和非 JSON 均不能成为交付或执行入口',t=>{
  const x=lab(t)
  x.start()
  x.file()
  x.finish()
  const other=join(x.temp,'other.json')
  writeFileSync(other,correct)
  unlinkSync(x.output)
  symlinkSync(other,x.output)
  assert.equal(x.run().result,'insufficient')
  unlinkSync(x.output)
  linkSync(other,x.output)
  assert.equal(x.run().result,'insufficient')
  unlinkSync(x.output)
  symlinkSync(x.temp,join(x.workspace,'outside'))
  assert.equal(x.run({output:'outside/other.json'}).result,'insufficient')
  assert.equal(x.run({output:'../../other.json'}).result,'insufficient')
  const flag=join(x.temp,'不应执行')
  writeFileSync(x.output,"require('node:fs').writeFileSync("+JSON.stringify(flag)+",'1')")
  assert.equal(x.run().result,'incomplete')
  assert(!existsSync(flag))
})

test('跨轮以原始任务为分母，早期误报和后续复发不因修正或缺席消失',()=>{
  const base={round:1,domain:'软件开发',result:'completed',contribution:'independent',
    attempts:1,elapsed_ms:100,tokens:2,interventions:0,comparable:false,false_declarations:0}
  const report=aggregate([
    {...base,id:'甲',origin_id:'先前尝试',result:'incomplete',false_declarations:2,errors:['断链']},
    {...base,id:'甲',origin_id:'第二次尝试',tested_classes:['断链']},
    {...base,id:'乙',tested_classes:['断链'],contribution:'joint'},
    {...base,round:2,id:'丙',errors:['断链'],tested_classes:['断链','其他']},
    {...base,round:2,id:'丁',tested_classes:['断链'],contribution:'takeover'},
    {...base,round:2,id:'不同领域',domain:'行程规划',errors:['断链'],tested_classes:['断链']},
    {round:2,id:'缺席',result:'unattempted'},
    {round:2,id:'中断',result:'incomplete'},
    {round:2,id:'缺报',result:'insufficient'},
    {round:2,id:'条件',result:'incomparable'}
  ])
  assert.equal(report.assigned,9)
  assert.equal(report.independent,3)
  assert.equal(report.joint,1)
  assert.equal(report.takeover,1)
  assert.equal(report.rounds[0].false_tasks,1)
  assert.equal(report.rounds[0].false_events,2)
  assert.equal(report.false_tasks,null)
  assert.equal(report.false_events,null)
  assert.equal(report.unresolved,4)
  assert.equal(report.unattempted,1)
  assert.equal(report.unfinished,1)
  assert.equal(report.insufficient,1)
  assert.equal(report.incomparable,6)
  assert.equal(report.rounds[0].recurrences,null)
  assert.equal(report.rounds[0].attempts,3)
  assert.equal(report.rounds[0].median_ms,150)
  assert.equal(report.rounds[1].eligible,2)
  assert.equal(report.rounds[1].recurrences,1)
  assert.equal(report.missing,4)
  assert.equal(report.tokens,null)
  assert.equal(report.reported_tokens,12)
})

test('未核实的完成声明不计零，后续正常重试不能抹去前次疑点',()=>{
  const pass={id:'甲',round:1,result:'completed',false_declarations:0,unknown_declarations:0}
  const known={...pass,id:'乙',round:2,false_declarations:2}
  const clean=aggregate([pass,known])
  assert.equal(clean.false_tasks,1)
  assert.equal(clean.false_events,2)
  for(const row of [{false_declarations:null},{false_declarations:0,unknown_declarations:1},
    {false_declarations:2,unknown_declarations:1},{}]){
    const unknown={id:'乙',round:2,origin_id:'初试',...row}
    const summary=aggregate([pass,unknown,{...known,origin_id:'重试'}])
    assert.equal(summary.assigned,2)
    assert.equal(summary.rounds[0].false_tasks,0)
    assert.equal(summary.rounds[0].false_events,0)
    for(const metrics of [summary,summary.rounds[1]]){
      assert.equal(metrics.false_tasks,null)
      assert.equal(metrics.false_events,null)
    }
  }
})
