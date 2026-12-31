import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { once } from 'node:events'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { setTimeout as sleep } from 'node:timers/promises'
import { DatabaseSync } from 'node:sqlite'
import type { ResearchView, ResearchLink } from '../src/research-api'

const read=(file:string)=>JSON.parse(readFileSync(file,'utf8'))
const debug=realpathSync(resolve('../e0d/target/debug/e0d'))

// 构建真实的临时来源版本，按能力登记和独立复核的正常路径装载。账号和原生回合全部来自替身。
test('研究分配、三组盲评、故障接续、跨轮和独立查询在同一隔离资料库贯通',{timeout:220000},async t=>{
  assert(readFileSync(debug).includes('E0_CODEX_BIN'),'只允许运行可接入替身的调试程序')
  const dir=realpathSync(mkdtempSync(join(tmpdir(),'e0-eval-')))
  const data=join(dir,'source'),work=join(dir,'trial'),question=join(dir,'plan.json')

  const args=['test','--offline','--locked','--test','capabilities','study::export_source','--','--ignored','--exact']
  execFileSync('cargo',args,{cwd:resolve('../e0d'),stdio:'pipe',env:{...process.env,E0_STUDY_FIXTURE:data,CARGO_BUILD_JOBS:'2'}})
  const {before,after,ability_id}=read(join(data,'fixture.json'))
  // 研究对启动时的宿主和五份脚本逐项核对摘要。避免开发目录并发编译后才换掉发出后续 RPC 的程序。
  const snapshot=join(dir,'snapshot')
  const bin=join(snapshot,'e0d/target/debug'),scripts=join(snapshot,'desktop/runtime/research')
  mkdirSync(bin,{recursive:true})
  mkdirSync(scripts,{recursive:true})
  const binary=join(bin,'e0d'),runner=join(scripts,'run.mjs')
  copyFileSync(debug,binary)
  for(const module of ['run','plan','trial','evaluator','report']){
    copyFileSync(resolve('runtime/research',module+'.mjs'),join(scripts,module+'.mjs'))
  }
  const client=join(dir,'client')
  writeFileSync(client,['#!/bin/sh','if test "$1" = "--version"; then echo "codex-cli 0.180.0"; exit 0; fi',
    'exec "$E0_FIXTURE_NODE" "$E0_FIXTURE_CLIENT" "$@"'].join('\n')+'\n',{mode:0o700})
  const actor=join(dir,'turn.cjs')
  writeFileSync(actor,[
    "const fs=require('node:fs'),path=require('node:path')",
    "exports.turn=({p,event,item,complete})=>{",
    "const file=path.join(p.cwd,'answer.json')",
    "event('thread/tokenUsage/updated',{tokenUsage:{last:{totalTokens:7},total:{totalTokens:7},modelContextWindow:4000}})",
    "fs.writeFileSync(file,JSON.stringify({first:42,second:null}))",
    "item('fileChange',{changes:[{path:file,kind:{type:'add'}}],status:'completed'})",
    "complete('已按约定交付');return true}",
  ].join('\n'))
  mkdirSync(join(dir,'account'))
  const env={HOME:dir,CODEX_HOME:join(dir,'account'),PATH:process.env.PATH,
    E0_CODEX_BIN:client,E0_FIXTURE_NODE:process.execPath,E0_FIXTURE_MODULE:actor,
    E0_FIXTURE_CLIENT:resolve('../e0d/tests/fixtures/codex.cjs')}
  const service=spawn(binary,['serve','--data',data],{env,cwd:dir,stdio:'ignore'})
  const exit=once(service,'exit')
  const call=(args:string[],fields={})=>JSON.parse(execFileSync(binary,[...args,'--data',data],{
    env,input:JSON.stringify(fields),encoding:'utf8',stdio:'pipe'}))
  t.after(async()=>{
    if(service.exitCode===null){
      try{call(['shutdown'])}catch{service.kill('SIGTERM')}
    }
    await exit
    rmSync(dir,{recursive:true,force:true})
  })
  for(let n=0;n<200&&!existsSync(join(data,'e0.sock'));n++)await sleep(60)
  const {dataset}=call(['status'])
  const base={title:'交付核对',domain:'软件开发',method_specified:false,unseen:true,
    inputs:[{path:'sample.json',text:'[{"seq":41,"hash":"a"},{"seq":42,"prev_hash":"b"}]'}],
    criteria:[{id:'格式',op:'json',label:'字段',keys:['first','second']},
      {id:'断点',op:'continuity',field:'first',label:'复算首处断点',input:'sample.json',error_class:'漏检'}]}
  const plan={name:'核对两次独立交付',designer:'离线试验',resources:{model:'test',effort:'low'},
    baseline:{task_id:before},continuous:{task_id:after},held_out:['行程规划'],
    rounds:[{round:1,assignments:[{...base,id:'one',prompt:'核对第一批记录',ability_id}]},
      {round:2,assignments:[{...base,id:'two',prompt:'核对另一个批次',method_specified:true,
        inputs:[{path:'sample.json',text:'[{"seq":41,"hash":"a"},{"seq":43,"prev_hash":"a"}]'}]}]}]}
  writeFileSync(question,JSON.stringify(plan))
  const operation=(args:string[])=>execFileSync(process.execPath,['--no-warnings',runner,'--data',data,'--work',work,...args],{
    env,encoding:'utf8',stdio:'pipe'})
  const rpc=(name:string,fields:Record<string,unknown>)=>call(['rpc',name],fields)
  assert.equal((rpc('view.read',{scope:'research'}) as ResearchView).studies.length,0)
  // 即使路径经由链接解析到业务库，清单和锁定材料也不能交给日常成员。
  const nested=join(data,'work','core','private')
  assert.throws(()=>execFileSync(process.execPath,['--no-warnings',runner,'--data',data,'--work',nested,'--plan',question],
    {env,stdio:'pipe'}),/实验区必须独立于业务资料库/)
  assert(!existsSync(nested))
  const internal=join(data,'work','core','question.json')
  writeFileSync(internal,JSON.stringify(plan))
  assert.throws(()=>operation(['--plan',internal]),/清单必须独立于业务资料库/)
  assert(!existsSync(work))
  const first = [
    "import {run} from "+JSON.stringify(runner),
    "let archived=0",
    "const [data,work,path]=process.argv.slice(1)",
    "await run({data,work,plan:path,progress(e){",
    " if(e.state==='已归档') archived++",
    " if(archived===1 && e.state==='已收件') process.kill(process.pid,'SIGKILL')",
    "}})",
  ].join('\n')
  const interrupted=spawn(process.execPath,['--no-warnings','--input-type=module','-e',first,data,work,question],{
    env,stdio:'ignore'})
  const [code,signal]=await once(interrupted,'exit')
  assert.equal(signal,'SIGKILL','应在第二份收件后中断，退出码 '+code)
  const beforePublication=rpc('view.read',{scope:'research'})
  assert.deepEqual(beforePublication.experiments,[])
  assert.deepEqual(rpc('view.read',{scope:'research',links:true}),[])
  const scratch=read(join(work,'scratch.json')).root
  assert(existsSync(scratch))
  const locked=read(join(work,'lock.json'))
  assert(locked.protect.includes(dir))
  const second=join(work,locked.roster[1].blind)
  assert(existsSync(second+'.started.sent'))
  assert(!existsSync(second+'.json'))
  const resumed=operation(['--resume'])
  const result=JSON.parse(resumed.trim().split('\n').at(-1)!)
  assert.equal(result.assigned,5)
  assert.equal(result.attempts,5)
  assert.equal(result.reported_tokens,35)
  assert.equal(result.missing,0)
  assert(!existsSync(scratch))
  assert.deepEqual(JSON.parse(operation(['--resume'])),result)
  const report:ResearchView=rpc('view.read',{scope:'research',study_id:result.study_id})
  assert.deepEqual(report.sources?.map(t=>t.task_id),[after])
  const [triad,history]=report.experiments
  assert.deepEqual(triad.arms?.map(a=>[a.arm,a.result,a.contribution]),['A','B','C'].map(a=>[a,'completed','independent']))
  assert.equal(triad.status,'条件不可比')
  assert.equal(triad.claims?.[0].status,'未知')
  assert.equal(history.rounds?.length,2)
  assert.equal(history.rounds?.[0].fixed?.independent,1)
  assert.equal(history.rounds?.[1].continuous?.joint,1)
  assert.equal(history.rounds?.[1].continuous?.incomparable,1)
  assert.equal(history.rounds?.[1].fixed?.eligible,0)
  assert.equal(history.rounds?.[1].fixed?.recurrences,null)
  assert.equal(report.domains.find(d=>d.held_out)?.status,'计划中')
  const links:ResearchLink[]=rpc('view.read',{scope:'research',links:true})
  assert.equal(links.length,2)
  assert.equal(links[0].ability_id,ability_id)
  assert.equal(links[0].versions.length,2)
  assert(!JSON.stringify(links).includes('prompt'))
  assert(!JSON.stringify(report).includes(locked.accounts.A.identity))
  for (const r of locked.roster) {
    const item=read(join(work,r.blind+'.json'))
    assert(item.evidence?.verified,JSON.stringify(item.evidence))
    assert.equal(item.result.attempts,1)
    assert.equal(item.result.outcome_verified,true)
  }
  const published=read(join(work,'report.json'))
  assert.throws(()=>rpc('research.publish',{request_id:'changed',dataset,report:{...published,lock_hash:'a'.repeat(64)}}))
  assert.throws(()=>rpc('research.publish',{request_id:'withheld',dataset,report:{...published,experiments:[{...triad,published:false}]}}))
  const records=new DatabaseSync(join(data,'e0.sqlite'),{readOnly:true})
  try{
    const kinds=records.prepare("SELECT kind FROM events WHERE kind LIKE 'research.%' ORDER BY seq").all()
    assert.deepEqual(kinds.map(e=>e.kind),['research.locked','research.published'])
  }finally{records.close()}
  if(process.env.E0_SCREENS){
    call(['shutdown'])
    await exit
    await (await import('./research-screens')).studies(t,data)
  }
})
