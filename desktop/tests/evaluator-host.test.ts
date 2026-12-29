// 真实 e0d、套接字和持久交付文件。只启用本仓库的离线 App Server。
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { once } from 'node:events'
import { DatabaseSync } from 'node:sqlite'
import { Service } from '../src/client'

test('冻结读取器从实际 e0d 追到两次声明，保留第一次反例且不重放被测代码',{timeout:80000},async t=>{
  const temp=realpathSync(mkdtempSync('/tmp/e0-blind-host-'))
  const root=join(temp,'state'),workspace=join(root,'work/core')
  const host=join(temp,'e0d'),fixtures=resolve('../e0d/tests/fixtures')
  const script=join(temp,'turn.cjs'),reader=join(temp,'reader.mjs')
  const release=join(temp,'协调者继续')
  const clientBinary=resolve('../e0d/target/debug/e0d')
  t.after(()=>rmSync(temp,{recursive:true,force:true}))
  copyFileSync(clientBinary,host)
  const code=readFileSync(host)
  assert(code.includes('E0_CODEX_BIN') && code.includes('E0_CLAUDE_BRIDGE'),'需要已编译的替身调试程序')
  copyFileSync(resolve('runtime/research/evaluator.mjs'),reader)
  const prompt='核对本次批次的首个断点'
  const inputs=[{path:'first.json',text:'[{"seq":41,"hash":"a"},{"seq":42,"prev_hash":"b"}]'},
    {path:'second.json',text:'[{"seq":9,"hash":"x"},{"seq":10,"prev_hash":"x"}]'}]
  const criteria=[{id:'格式',op:'json',keys:['first','second']},
    {id:'断点',op:'continuity',field:'first',input:'first.json',error_class:'断链'},
    {id:'连续',op:'continuity',field:'second',input:'second.json',error_class:'误判缺口'}]
  writeFileSync(script,[
    "const fs=require('node:fs'),path=require('node:path');let next",
    'exports.turn=({p,event,item,complete,send,session,turn})=>{',
    // 替身在续用时会先补送累计 999 的上一回合，本次仍只消费 7。
    "event('thread/tokenUsage/updated',{tokenUsage:{last:{totalTokens:7},total:{totalTokens:1006},modelContextWindow:4000}})",
    // 工程师已直接答复时，协调者仍在执行，读取器要等整项工作结束。
    "if(p.input[0].text.endsWith("+JSON.stringify(prompt)+")){",
    "next=()=>{const wait=setInterval(()=>{if(fs.existsSync("+JSON.stringify(release)+")){clearInterval(wait);complete('已交接')}},30)}",
    "send({method:'item/tool/call',id:1,params:{threadId:session,turnId:turn,callId:'delegate',tool:'e0_task_delegate',",
    "arguments:{member:'en-1',text:'核对并交付结果'}}});return true}",
    "const submit=n=>{const pathName='answer.json';const file=path.join(p.cwd,pathName)",
    "fs.writeFileSync(file,JSON.stringify({first:n,second:null}))",
    "item('fileChange',{changes:[{path:file,kind:{type:'add'}}],status:'completed'})",
    "next=()=>n===42?complete('已按要求交付'):submit(42)",
    "send({method:'item/tool/call',id:n,params:{threadId:session,turnId:turn,callId:'claim-'+n,tool:'e0_result_submit',",
    "arguments:{path:pathName,text:'已全部通过',evidence:'团队自报'}}})}",
    'submit(41);return true}',
    "exports.handle=({request})=>{if(next&&request.result){if(!request.result.success)throw Error('提交失败');next();return true}}"
  ].join('\n'))
  const env={HOME:temp,PATH:dirname(process.execPath)+':/usr/bin:/bin',CODEX_HOME:join(temp,'account'),
    E0_CODEX_BIN:join(fixtures,'codex.cjs'),E0_CLAUDE_BRIDGE:join(fixtures,'claude.cjs'),E0_FIXTURE_MODULE:script}
  const service=new Service(root,host)
  const child=spawn(host,['serve','--data',root],{env,cwd:temp,stdio:'ignore'})
  const exit=once(child,'exit')
  try {
    for(let i=0;i<500;i++){
      assert.equal(child.exitCode,null,'隔离后台未能启动')
      if(await service.request('status').then(()=>true,()=>false))break
      await sleep(40)
    }
    mkdirSync(workspace,{recursive:true})
    for(const input of inputs)writeFileSync(join(workspace,input.path),input.text)
    const request_id='第一次盲评分配'
    const params={request_id,goal_id:'',text:prompt,media:[]}
    const origin=await service.request<{message_id:string}>('message.send',params)
    assert.deepEqual(await service.request('message.send',params),origin)
    const assignment={id:'题一',domain:'记录核对',round:1,prompt,request_id,message_id:origin.message_id,inputs,criteria}
    function evaluate() {
      const result=spawnSync(process.execPath,['--no-warnings',reader],{
        cwd:temp,env:{HOME:temp},encoding:'utf8',input:JSON.stringify({root,workspace,assignment})})
      assert.equal(result.status,0,result.stderr)
      assert(!result.stdout.includes(temp))
      assert(!result.stdout.includes('e0-test-'))
      return JSON.parse(result.stdout)
    }
    const live=new DatabaseSync(join(root,'e0.sqlite'),{readOnly:true})
    try {
      // 首次准备查询时，隔离后台可能正持有短时写锁。
      live.exec('PRAGMA busy_timeout=3000')
      const answered=live.prepare("SELECT 1 FROM messages WHERE kind='answer' AND role='core'")
      for(let i=0;i<500&&!answered.get();i++)await sleep(40)
      assert(!!answered.get(),'未收到团队实际答复')
      const pending=evaluate()
      assert.equal(pending.result,'completed',JSON.stringify(pending.records))
      assert.equal(pending.outcome_verified,false)
    } finally {
      live.close()
      writeFileSync(release,'')
    }
    for(let i=0;i<500;i++){
      const status=await service.request<{running:number;queued:number}>('status')
      if(!status.running && !status.queued)break
      await sleep(50)
    }
    await service.request('shutdown')
    assert.equal((await exit)[0],0)
    const report=evaluate()
    assert.equal(report.result,'completed',JSON.stringify(report.records))
    assert.equal(report.outcome_verified,true,JSON.stringify(report))
    assert.deepEqual(report.ability_successes,{})
    assert.equal(report.contribution,'independent')
    assert.equal(report.attempts,2)
    assert.equal(report.tokens,report.attempts*7)
    assert.equal(report.false_declarations,1)
    assert.deepEqual(report.errors,['断链'])
    assert.deepEqual(report.declarations.map((d:{status:string})=>d.status),['fail','pass'])
    assert.deepEqual(report.events.map((e:{kind:string})=>e.kind),['false','completed'])
    assert(!existsSync(join(root,'instance.json')))
    writeFileSync(join(workspace,'answer.json'),'{"first":3,"second":null}')
    const changed=evaluate()
    assert.notEqual(changed.result,'completed')
    assert.equal(changed.outcome_verified,false)
    assert.equal(changed.false_declarations,1)
  } finally {
    if(child.exitCode===null && child.signalCode===null){
      await service.request('shutdown').catch(()=>child.kill())
      await exit
    }
    service.close()
  }
})
