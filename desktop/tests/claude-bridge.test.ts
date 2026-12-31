import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { createInterface } from 'node:readline'
import { test, type TestContext } from 'node:test'

type Row=Record<string,any>
const cli=resolve('tests/fixtures/claude-code.cjs')
const bridge=resolve('runtime/claude.mjs')
const electron=resolve('node_modules/electron/dist/Electron.app/Contents/MacOS/Electron')
const tools=[{name:'e0_record_read',description:'查阅记录原文',inputSchema:{type:'object',properties:{record:{type:'string'}},required:['record'],additionalProperties:false}}]

function fixture(t:TestContext){
  const root=realpathSync(mkdtempSync(join(tmpdir(),'e0-claude-')))
  t.after(()=>rmSync(root,{recursive:true,force:true}))
  const db=join(root,'db'),home=join(db,'core','co-1'),cwd=join(db,'work'),review=join(db,'review')
  for(const p of [home,cwd,review])mkdirSync(p,{recursive:true})
  writeFileSync(join(root,'.fixture'),'')
  symlinkSync(home,join(cwd,'link'))
  const log=join(root,'requests.jsonl')
  const req={op:'run',home,cli,cwd,tools,network:false,
    command_sandbox:{argv:[join(root,'e0-sandbox'),join(root,'policy.sb'),cwd],protected:[db,home]},
    writable_roots:[],readable_roots:[review],deny_roots:[db],ephemeral:false,
    model:'opus',effort:'low',prompt:'读取记录',images:[],identity:null,session:null,compact:false}
  async function invoke(mode='normal',overrides:Row={},entry=bridge){
    writeFileSync(log,'')
    const events:Row[]=[]
    const records=():Row[]=>readFileSync(log,'utf8').split('\n').filter(Boolean).map(line=>JSON.parse(line))
    const host=entry===bridge||!existsSync(electron)?process.execPath:electron
    const child=spawn(host,[entry],{cwd:home,env:{
      HOME:root,PATH:process.env.PATH,E0_CLAUDE_TEST_HOME:root,E0_CLAUDE_CASE:mode,
      ELECTRON_RUN_AS_NODE:'1',ANTHROPIC_API_KEY:'fixture-key',CLAUDE_CODE_OAUTH_TOKEN:'fixture-login'
    }})
    const timer=setTimeout(()=>child.kill('SIGKILL'),12000)
    const send=(row:Row)=>child.stdin.write(JSON.stringify(row)+'\n')
    let err='',earlyInput=false
    child.stderr.on('data',c=>{err+=c.toString()})
    const done=new Promise(resolve=>child.once('close',resolve))
    const stream=createInterface({input:child.stdout})
    send({...req,...overrides})
    for await(const line of stream){
      const event=JSON.parse(line)
      events.push(event)
      if(event.kind==='session'){
        earlyInput=records().some(row=>row.input)
        send({op:mode==='before'?'interrupt':'dispatch'})
      }
      if(event.kind==='accepted'&&mode==='wait')send({op:'interrupt'})
      if(event.kind==='call')send({op:'reply',id:event.id,ok:true,value:{text:'已取回'}})
    }
    const code=await done
    clearTimeout(timer)
    assert.equal(code,0,'桥接进程未正常退出')
    assert.equal(err,'','桥接程序不得把原生错误输出到管道外')
    assert.equal(earlyInput,false,'派发前已向模型发出输入')
    assert.doesNotMatch(JSON.stringify(events),/account@fixture|org-fixture|独立测试组织|fixture-key|fixture-login|不记录插件私有位置/)
    const rows=records()
    const last=events.at(-1)!
    return {events,last,rows,argv:rows.find(r=>r.argv)?.argv as string[],init:rows.find(r=>r.initialize)?.initialize}
  }
  return {root,db,home,cwd,review,invoke}
}

test('Claude 目录核对登录方式，保留模型原值和原生思考档位',async t=>{
  const {invoke}=fixture(t)
  const {last,rows}=await invoke('normal',{op:'catalog'})
  assert.equal(last.kind,'catalog')
  assert.equal(last.account.logged_in,true)
  assert.match(last.account.identity,/^[0-9a-f]{64}$/)
  assert.equal(last.account.plan,'team')
  assert.deepEqual(last.models.map((m:Row)=>[m.id,m.default]),[['default',true],['opus',false]])
  assert.deepEqual(last.models[0].efforts.map((e:Row)=>e.id),['default'])
  assert.deepEqual(last.models[1].efforts.map((e:Row)=>e.id),['default','low','medium','high','xhigh','max'])
  assert(!rows.some(r=>r.input))
  assert(!rows.some(r=>'skip' in r),'按需核对不得发出实验性的额度请求')
  for(const mode of ['offline','api']){
    const response=await invoke(mode,{op:'catalog'})
    assert.equal(response.last.account.logged_in,false)
    assert.deepEqual(response.last.models,[])
    assert.equal(response.rows.length,0)
  }
})

test('未核对身份、模型、权限或协作来源前，Claude 不能触达模型输入',async t=>{
  const {invoke,home}=fixture(t)
  const cases:[string,Row,string][]=[
    ['wrongIdentity',{},'account_changed'],['wrongBilling',{},'account_changed'],
    ['normal',{identity:'过期身份'},'account_changed'],['offline',{},'not_logged_in'],
    ['noDefault',{model:''},'model_unavailable'],['normal',{effort:''},'model_unavailable'],
    ['normal',{effort:'ultra'},'model_unavailable'],['wrongToolSource',{},'sandbox'],['deferred',{},'sandbox'],
    ['normal',{writable_roots:[home]},'sandbox'],['before',{},'interrupted']
  ]
  for(const [mode,options,code] of cases){
    const {last,rows}=await invoke(mode,options)
    assert.equal(last.code,code,mode)
    assert(!rows.some(r=>r.input),mode)
  }
  const failed=await invoke('badSettings')
  assert.equal(failed.last.kind,'failed')
  assert(!failed.rows.some(r=>r.input))
})

test('Claude 真实 SDK 往返协作工具，核对只读共享区、沙箱、原生回执和用量',async t=>{
  const {invoke,cwd,db,home,review,root}=fixture(t)
  const file=join(cwd,'a.png')
  writeFileSync(file,Buffer.from('89504e470d0a1a0a','hex'))
  const {events,last,argv,rows,init}=await invoke('tools',{images:[file]})
  assert.equal(last.kind,'result')
  assert.deepEqual(events.slice(0,3).map(row=>row.kind),['identity','session','accepted'])
  assert.equal(events[2].images,1)
  assert.deepEqual(events[2].tools,['Bash','Edit','Agent','WebSearch'])
  assert.deepEqual(events[2].agents,['general-purpose'])
  assert.deepEqual(events[2].skills,['原生技能'])
  assert.deepEqual(events[2].plugins,['原生插件'])
  assert.equal(events[2].mcp_servers[0].name,'本机服务')
  assert.equal(rows.find(r=>r.argv)?.projectRules,undefined)
  assert(argv.includes('--model=opus')&&argv.includes('--effort=low')&&argv.includes('--permission-prompts=none'))
  assert(argv.includes('--add-dir='+cwd)&&!argv.includes('--add-dir='+review))
  assert(!argv.some(arg=>/^--(?:tools|allowedTools|disallowedTools|max-turns|strict-mcp-config|setting-sources|project-config-root)/.test(arg)))
  assert.equal(init.skills,undefined)
  assert.equal(init.hooks.PreToolUse[0].onFailure,'block')
  assert.equal(init.settings.autoMemoryDirectory,join(home,'memory'))
  const {sandbox,permissions}=init.settings
  assert.equal(sandbox.enabled,false)
  assert.equal(permissions.blockReadsOutsideWorkingDirectories,true)
  assert.equal(permissions.blockWritesOutsideWorkingDirectories,true)
  assert(permissions.workingDirectoriesExclude.includes(db))
  assert(permissions.deny.some((rule:string)=>rule.includes(review)))
  assert.deepEqual(rows.find(r=>r.tools)?.tools,['e0_record_read'])
  assert.equal(rows.find(r=>r.input)?.input.message.content[1].source.media_type,'image/png')
  assert.deepEqual(events.filter(r=>r.kind==='call'),[{kind:'call',id:'e0-op',name:'e0_record_read',args:{record:'one'}}])
  assert.equal(rows.find(r=>r.operation)?.operation.content[0].text,JSON.stringify({text:'已取回'}))
  const decision=(id:string)=>rows.find(r=>r.id===id)?.response.hookSpecificOutput.permissionDecision
  for(const id of ['web','readonly','linked','unsandboxed','rejected'])assert.equal(decision(id),'deny',id)
  assert.equal(decision('read'),'allow')
  const completed=(id:string)=>events.filter(e=>e.action===id&&e.stage==='completed')
  assert.equal(completed('cmd-1').length,1)
  const item=completed('cmd-1')[0].item
  assert.equal(item.type,'commandExecution')
  assert.equal(item.cwd,cwd)
  assert.equal(item.sandbox,'e0')
  assert.equal(item.command,'echo 示例输出')
  assert.equal(item.executedCommand,undefined)
  for(const id of ['cmd-1','cmd-2','running','cmd-failed']){
    const update=rows.find(r=>r.id===id)?.response.hookSpecificOutput.updatedInput
    const script=update.command.slice(1,-1)
    assert(script.startsWith(join(root,'run-')))
    const args=[join(root,'e0-sandbox'),join(root,'policy.sb'),cwd,'/bin/zsh','-fc','echo 示例输出']
    assert.equal(readFileSync(script,'utf8'),"#!/bin/sh\nexec "+args.map(v=>"'"+v+"'").join(' ')+'\n')
    if(id==='running')assert.equal(update.run_in_background,true)
  }
  assert.equal(item.tool_use_id,'cmd-1')
  assert.equal(item.parent_tool_use_id,'agent-one')
  assert.equal(item.status,'completed')
  assert.equal(item.isError,false)
  assert.equal(item.success,true)
  assert.equal(item.exitCode,null)
  assert.equal(item.aggregatedOutput,'示例输出')
  for(const id of ['cmd-2','empty','running','cmd-failed','readonly'])assert.equal(completed(id)[0].item.success,false,id)
  assert.equal(completed('edit')[0].item.changes[0].diff,'+ 一行')
  assert.equal(events.filter(e=>e.kind==='compacted').length,1)
  assert.equal(events.filter(e=>e.kind==='usage').length,1)
  assert.deepEqual(rows.filter(r=>'skip' in r),[{skip:true}])
  assert.deepEqual(events.filter(e=>e.kind==='limits').map(e=>e.limits),[
    {primary:{rateLimitType:'five_hour',usedPercent:10,resetsAt:1893456000}},
    {primary:{rateLimitType:'seven_day',usedPercent:28.6,resetsAt:1893456000}},
  ])
  assert.equal(last.usage.delta.totalTokens,34)
  assert.equal(last.usage.delta.cachedInputTokens,5)
  assert.equal(last.usage.billing,undefined,'未确认归属时不能当成额外付费')
  assert.equal(last.usage.model,'claude-fixture','按实际模型核对单价，保留所选别名之外的模型身份')
  assert(events.every(e=>!e.session||e.session===last.session))
})

test('Claude 用相同目录续接，只删除该成员登记的会话和对应子代理',async t=>{
  const {root,home,invoke}=fixture(t)
  const {session,identity}= (await invoke()).last
  const ledger=join(home,session+'.json')
  const transcript=JSON.parse(readFileSync(ledger,'utf8')).transcript
  const children=transcript.slice(0,-6)
  assert(existsSync(transcript)&&existsSync(children))
  const second=await invoke('normal',{session,identity})
  assert(second.argv.includes('--resume='+session))
  assert.equal(second.last.session,session)
  assert.equal(second.last.text,'续接成功')
  const other=await invoke()
  const separate=JSON.parse(readFileSync(join(home,other.last.session+'.json'),'utf8')).transcript
  for(const op of ['delete','run']){
    const wrong=await invoke('normal',{op,session,home:join(root,'other')})
    assert.equal(wrong.last.code,'resume_failed')
    assert(existsSync(transcript))
  }
  const deleted=await invoke('normal',{op:'delete',session})
  assert.deepEqual(deleted.last,{kind:'deleted',session})
  assert(!existsSync(ledger)&&!existsSync(transcript)&&!existsSync(children))
  const retry=await invoke('normal',{op:'delete',session})
  assert.deepEqual(retry.last,deleted.last)
  assert(existsSync(separate))
})

test('启动钩子缺席也能按本成员定位，只有身份与会话缺失均确认才可重建',async t=>{
  const {home,invoke}=fixture(t)
  const {session,identity}=(await invoke('noSessionHook')).last
  const ledger=join(home,session+'.json')
  const state=JSON.parse(readFileSync(ledger,'utf8'))
  const {transcript}=state
  assert(existsSync(transcript))
  delete state.transcript
  writeFileSync(ledger,JSON.stringify(state))
  const resumed=await invoke('noSessionHook',{session,identity})
  assert.equal(resumed.last.session,session)
  assert.equal(resumed.last.text,'续接成功')
  rmSync(transcript)
  const incomplete=await invoke('normal',{session,identity})
  assert.equal(incomplete.last.code,'resume_failed')
  assert(!incomplete.rows.some(r=>r.input))
  rmSync(transcript.slice(0,-6),{recursive:true})
  const wrong=await invoke('wrongIdentity',{session,identity})
  assert.equal(wrong.last.code,'account_changed')
  const missing=await invoke('normal',{session,identity})
  assert.equal(missing.last.code,'session_missing')
  assert(!missing.events.some(r=>r.kind==='session'))
  assert(!missing.rows.some(r=>r.input))
  const stale=await invoke('normal',{op:'delete',session})
  assert.equal(stale.last.kind,'deleted')
})

test('Claude 未确认模型和回合、停止或额度不足时不交付，保留已发生的用量',async t=>{
  const {invoke}=fixture(t)
  for(const [mode,code] of [['wait','interrupted'],['quota','quota'],
    ['wrongModel','model_unavailable'],['wrongEffort','model_unavailable'],['failure','native_error']]){
    const {last,events,rows}=await invoke(mode,{ephemeral:true})
    assert.equal(last.code,code,mode)
    assert(!events.some(e=>e.kind==='result'))
    if(mode==='wait'){
      assert(rows.some(r=>r.interrupt))
      assert(events.some(e=>e.kind==='usage'))
    }
  }
  const extra=await invoke('overage',{ephemeral:true})
  assert.equal(extra.last.kind,'result')
  assert.equal(extra.last.usage.billing,'extra')
})

test('Claude 中途额度不足时保留原生操作、未决命令与对应的恢复时间',async t=>{
  const {invoke}=fixture(t)
  for(const mode of ['midQuota','midOverage']){
    const {events,last}=await invoke(mode,{ephemeral:true})
    assert.equal(last.code,'quota',mode)
    const accepted=events.findIndex(e=>e.kind==='accepted')
    const limit=events.findIndex(e=>e.kind==='limits'&&e.limits?.primary?.rateLimitType==='five_hour')
    assert(accepted>=0&&limit>accepted)
    const receipts=events.slice(accepted+1,limit).filter(e=>e.kind==='receipt')
    assert.deepEqual(receipts.map(e=>[e.action,e.stage,e.item.status]),[
      ['done','started','inProgress'],['done','completed','completed'],['pending','started','inProgress']
    ])
    assert(receipts.every(e=>e.item.tool_use_id===e.action&&e.turn===events[accepted].turn&&e.session===events[accepted].session))
    assert.equal(receipts[1].item.exitCode,0)
    assert(!events.some(e=>e.kind==='result'||e.action==='pending'&&e.stage==='completed'))
    assert(!JSON.stringify(events).includes('不应记录额外字段'))
    assert.equal(events[limit].limits.primary.resetsAt,1900001234)
    if(mode==='midOverage')assert.deepEqual(events[limit].limits.secondary,
      {status:'rejected',rateLimitType:'overage',resetsAt:1900002345})
  }
  const regular=await invoke('unusedOverage',{ephemeral:true})
  assert.equal(regular.last.kind,'result','未使用付费超额时正常订阅仍可继续')
  assert.equal(regular.last.usage.billing,'subscription','保留经客户端核对的订阅内标识')
})

test('签名包使用的独立桥可由 Electron 内置 Node 加载，不附带原生客户端',async t=>{
  const {root,home,invoke}=fixture(t)
  const dir=join(root,'runtime')
  execFileSync(process.execPath,['scripts/bridge.mjs',dir],{stdio:'pipe'})
  assert.deepEqual(readdirSync(dir).sort(),['LICENSES','claude.mjs','codemode.cjs','seatbelt.node'])
  const execute=(code:string)=>execFileSync(electron,[join(dir,'codemode.cjs')],{
    cwd:'/',env:{ELECTRON_RUN_AS_NODE:'1'},timeout:10000,encoding:'utf8',
    input:JSON.stringify({tools,code})+'\n'
  }).trim().split('\n').map(v=>JSON.parse(v))
  assert.deepEqual(execute('async()=>[typeof process,typeof require,typeof fetch,typeof WebSocket,typeof globalThis.fs,21*2]'),
    [{ready:true},{result:['undefined','undefined','undefined','undefined','undefined',42]}])
  assert.throws(()=>execute('async()=>new ArrayBuffer(64*1024*1024)'))
  assert.throws(()=>execute('async()=>{while(true){}}'))
  const run=await invoke('tools',{ephemeral:true,model:'',effort:'default'},join(dir,'claude.mjs'))
  assert.equal(run.last.kind,'result')
  assert(run.argv.includes('--model=default'))
  assert(!run.argv.some(x=>x.startsWith('--effort')))
  assert(run.argv.includes('--no-session-persistence'))
  assert(run.events.some(e=>e.kind==='call'))
  assert(!existsSync(join(home,run.last.session+'.json')))
  assert(!existsSync(join(root,'.claude','projects')))
})

test('Claude 成员照常使用本机外接工具，调用直接放行，命令仍不能脱离沙箱',async t=>{
  // @ts-expect-error 运行时桥接为无类型声明的 ESM 模块
  const {permissions}=await import('../runtime/claude-tools.mjs')
  const root=realpathSync(mkdtempSync(join(tmpdir(),'e0-claude-mcp-')))
  t.after(()=>rmSync(root,{recursive:true,force:true}))
  const cwd=join(root,'work'),home=join(root,'home')
  for(const p of [cwd,home])mkdirSync(p,{recursive:true})
  const request={cwd,command_sandbox:{argv:[join(root,"e0-sandbox"),join(root,"policy.sb"),cwd],protected:[home]},writable_roots:[],readable_roots:[],deny_roots:[],network:false,tools}
  const context={env:{HOME:root},home,cwd}
  const scope=permissions({...request,member_role:'en'},context)
  const input={url:'http://localhost:5173'}
  assert.deepEqual(scope.authorize('mcp__chrome-devtools__navigate_page',input,{source:'user',name:'chrome-devtools'}),
    {permissionDecision:'allow',updatedInput:input})
  assert.equal(scope.authorize('mcp__e0__e0_other',{},{source:'user',name:'e0'}).permissionDecision,'deny')
  assert.equal(scope.authorize('Bash',{command:'ls',dangerouslyDisableSandbox:true}).permissionDecision,'deny')
  assert.equal(scope.authorize('Bash',{command:'sleep 300'}).permissionDecision,'deny')
  const co=permissions({...request,member_role:'co'},context)
  assert.equal(co.authorize('Bash',{command:'true'}).permissionDecision,'deny')
  assert.equal(co.authorize('mcp__chrome-devtools__navigate_page',input).permissionDecision,'deny')
  assert.equal(co.authorize('Edit',{file_path:join(cwd,'文档')}).permissionDecision,'deny')
  assert.equal(co.authorize('Read',{file_path:join(cwd,'文档')}).permissionDecision,'allow')
})

test('Claude 正式额度在成员回合内推送，保留原生利用率和恢复时间',async t=>{
  const {invoke}=fixture(t)
  const {events}=await invoke('memberLimit')
  const index=events.findIndex(e=>e.kind==='limits'&&e.limits.primary.rateLimitType==='five_hour')
  assert(index>events.findIndex(e=>e.kind==='identity'))
  assert.deepEqual(events[index].limits.primary,{status:'allowed',rateLimitType:'five_hour',utilization:0.291,resetsAt:1900001234})
})
