#!/usr/bin/env node
// 离线 Claude Code。只在测试自己创建的 HOME 中写合成会话，不运行模型或工具命令。
const fs=require('node:fs'),path=require('node:path'),readline=require('node:readline')
const {randomUUID}=require('node:crypto')
const {HOME,E0_CLAUDE_CASE:mode}=process.env
if(process.env.E0_CLAUDE_TEST_HOME!==HOME||!fs.existsSync(path.join(HOME,'.fixture')))process.exit(41)
const log=row=>fs.appendFileSync(path.join(HOME,'requests.jsonl'),JSON.stringify(row)+'\n')
const args=process.argv.slice(2)
const send=row=>process.stdout.write(JSON.stringify(row)+'\n')
const flag=k=>args.find(arg=>arg.startsWith(k+'='))?.slice(k.length+1)??null
const sensitive=['ELECTRON_RUN_AS_NODE','ANTHROPIC_API_KEY','CLAUDE_CODE_OAUTH_TOKEN','CLAUDE_CONFIG_DIR']
if(sensitive.some(k=>process.env[k]!==undefined)){log({error:'子进程环境包含多余变量'});process.exit(42)}
const user={email:'account@fixture.invalid',authMethod:'claude.ai',apiProvider:'firstParty',
  orgName:'独立测试组织',orgId:'org-fixture',subscriptionType:'team'}
const local=mode==='localUsage'
const model=local?'claude-sonnet-4-6':'claude-fixture'
if(local&&fs.existsSync(path.join(HOME,'change-account'))){
  user.email='other@fixture.invalid'
  user.subscriptionType='max'
}
if(args[0]==='auth'&&args[1]==='status'&&args[2]==='--json'){
  send({...user,loggedIn:mode!=='offline',...(mode==='api'?{authMethod:'api_key'}:{})})
  process.exitCode=mode==='offline'?1:0
  return
}
log({argv:args,cwd:process.cwd(),projectRules:process.env.CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD})
const resumed=flag('--resume')
const sid=resumed??flag('--session-id')??randomUUID()
const project=path.join(HOME,'.claude','projects',process.cwd().replace(/[^A-Za-z0-9]/g,'-'))
const transcript=path.join(project,sid+'.jsonl')
const frame=message=>send({...message,session_id:sid,uuid:randomUUID()})
const pending=new Map()
let init,mid=0
function callback(request){
  const id=randomUUID()
  return new Promise(resolve=>{
    pending.set(id,resolve)
    send({type:'control_request',request_id:id,request})
  })
}
async function mcp(method,params){
  const response=await callback({subtype:'mcp_message',server_name:'e0',
    message:{jsonrpc:'2.0',id:++mid,method,params}})
  return response?.mcp_response?.result
}
async function hook(name,input={}){
  const callback_id=init.hooks[name][0].hookCallbackIds[0]
  const data={hook_event_name:name,session_id:sid,cwd:process.cwd(),transcript_path:transcript,...input}
  const result=await callback({subtype:'hook_callback',callback_id,input:data,tool_use_id:data.tool_use_id})
  log({hook:name,id:data.tool_use_id,response:result})
  return result?.hookSpecificOutput
}
async function control({request_id,request}){
  const reply=response=>send({type:'control_response',response:{subtype:'success',request_id,response}})
  if(request.subtype==='initialize'){
    init=request
    log({initialize:request})
    reply({
      commands:[],agents:[],output_style:'default',available_output_styles:['default'],
      models:[...(mode==='noDefault'?[]:[{value:'default',displayName:'当前默认',resolvedModel:model}]),
        {value:'opus',displayName:'可选模型',resolvedModel:model,supportedEffortLevels:['low','medium','high','xhigh','max']}],
      account:{...user,apiKeySource:mode==='wrongBilling'?'apiKeyHelper':'none',organization:user.orgName,
        email:mode==='wrongIdentity'?'other@fixture.invalid':user.email},
      claude_code_version:'2.1.352',settings_applied:mode!=='badSettings',hooks_applied:true,
      hook_on_failure_supported:true,resumes_deferred_tool:mode==='deferred'||undefined
    })
  }else if(request.subtype==='mcp_status'){
    await mcp('initialize',{protocolVersion:'2025-06-18',clientInfo:{name:'测试客户端',version:'1'},capabilities:{}})
    const list=await mcp('tools/list',{})
    log({tools:list?.tools?.map(t=>t.name)})
    reply({mcpServers:[{name:'e0',source:mode==='wrongToolSource'?'user':'sdk',status:'connected',tools:list?.tools??[]}]})
  }else if(request.subtype==='get_usage'){
    log({skip:request.skip_behaviors})
    if(mode==='tools')reply({rate_limits_available:true,rate_limits:{
      seven_day:{utilization:29,utilization_precise:28.6,resets_at:'2030-01-01T00:00:00Z'},
      seven_day_opus:{utilization:75},five_hour:{utilization:10,resets_at:'2030-01-01T00:00:00Z'}},behaviors:'不得传递'})
    else if(mode!=='wait')reply({rate_limits_available:false})
  }else if(request.subtype==='interrupt'){
    log({interrupt:true})
    reply({still_queued:[]})
    result(false)
  }else{
    log({unsupported:request.subtype})
    reply({})
  }
}
function result(ok){
  frame({type:'result',subtype:ok?'success':'error_during_execution',is_error:!ok,
    result:ok?(resumed?'续接成功':'已完成'):undefined,num_turns:1,duration_ms:25,total_cost_usd:0,
    usage:{input_tokens:13,cache_creation_input_tokens:7,cache_read_input_tokens:5,output_tokens:9},
    modelUsage:{}})
}
async function run(user){
  log({input:user})
  if(mode!=='noSessionHook')await hook('SessionStart',{source:resumed?'resume':'startup'})
  if(!args.includes('--no-session-persistence')){
    fs.mkdirSync(project,{recursive:true})
    if(resumed&&!fs.existsSync(transcript)){result(false);return}
    const child=path.join(project,sid,'subagents')
    fs.mkdirSync(child,{recursive:true})
    fs.writeFileSync(path.join(child,'agent-one.jsonl'),'{}\n')
    fs.appendFileSync(transcript,JSON.stringify({...user,sessionId:sid,cwd:process.cwd()})+'\n')
  }
  frame({type:'system',subtype:'init',model:mode==='wrongModel'?'意外模型':model,
    effort:mode==='wrongEffort'?'medium':flag('--effort'),tools:['Bash','Edit','Agent','WebSearch'],
    skills:['原生技能'],plugins:[{name:'原生插件',path:'不记录插件私有位置'}],mcp_servers:[{name:'本机服务',source:'user',status:'connected'}],
    agents:['general-purpose'],claude_code_version:'2.1.352',cwd:process.cwd(),permissionMode:'default'})
  if(mode==='wait')return
  if(local){
    const release=path.join(HOME,'release-limit')
    log({waiting:true})
    for(let i=0;i<1200&&!fs.existsSync(release);i++)await new Promise(resolve=>setTimeout(resolve,20))
    if(!fs.existsSync(release))return result(false)
    log({nativeAt:Date.now()})
    frame({type:'rate_limit_event',rate_limit_info:{status:'allowed',rateLimitType:'five_hour',
      utilization:0.291,resetsAt:Math.floor(Date.now()/1000)+14400,isUsingOverage:false}})
    if(fs.existsSync(transcript))fs.appendFileSync(transcript,JSON.stringify({type:'assistant',cwd:process.cwd(),timestamp:new Date().toISOString(),
      requestId:'isolated-request',sessionId:sid,message:{id:'isolated-reply',model,
        usage:{input_tokens:13,cache_creation_input_tokens:7,cache_read_input_tokens:5,output_tokens:9}}})+'\n')
  }
  if(mode==='memberLimit')frame({type:'rate_limit_event',rate_limit_info:{status:'allowed',
    rateLimitType:'five_hour',utilization:0.291,resetsAt:1900001234,isUsingOverage:false}})
  if(mode==='unusedOverage')frame({type:'rate_limit_event',rate_limit_info:{status:'allowed',
    rateLimitType:'five_hour',isUsingOverage:false,overageStatus:'rejected',overageResetsAt:1900002345}})
  if(mode==='midQuota'||mode==='midOverage'){
    const cmd={tool_use_id:'done',tool_name:'Bash',tool_input:{command:'echo first'}}
    await hook('PreToolUse',cmd)
    await hook('PostToolUse',{...cmd,tool_response:{exitCode:0,stdout:'first',stderr:''}})
    await hook('PreToolUse',{...cmd,tool_use_id:'pending',tool_input:{command:'echo next'}})
    const extra=mode==='midOverage'
    frame({type:'rate_limit_event',rate_limit_info:{status:extra?'allowed':'rejected',
      rateLimitType:'five_hour',resetsAt:1900001234,utilization:1,
      ...(extra?{isUsingOverage:true,overageStatus:'rejected',overageResetsAt:1900002345}:{}),
      details:'不应记录额外字段'}})
    if(!extra)return
  }
  if(mode==='quota'||mode==='overage'){
    frame({type:'rate_limit_event',rate_limit_info:{status:mode==='quota'?'rejected':'allowed',
      rateLimitType:'five_hour',resetsAt:1000000,isUsingOverage:mode==='overage'}})
    if(mode==='quota')return
  }
  if(mode==='tools'){
    const cmd={tool_use_id:'cmd-1',tool_name:'Bash',tool_input:{command:'echo 示例输出'}}
    const summary={stdout:'示例输出',stderr:'',interrupted:false}
    frame({type:'assistant',parent_tool_use_id:'agent-one',message:{role:'assistant',content:[
      {type:'tool_use',id:'cmd-1',name:'Bash',input:cmd.tool_input}]}})
    await hook('PreToolUse',cmd)
    await hook('PostToolUse',{...cmd,tool_response:summary})
    frame({type:'user',parent_tool_use_id:'agent-one',message:{role:'user',content:[
      {type:'tool_result',tool_use_id:'cmd-1',content:'示例输出'}]},tool_use_result:summary})
    for(const [id,ret] of [['cmd-2',{...summary,exitCode:1}],['empty',null],['running',{...summary,backgroundTaskId:'pending'}]]){
      const c={...cmd,tool_use_id:id,tool_input:{...cmd.tool_input,run_in_background:id==='running'}}
      await hook('PreToolUse',c)
      await hook('PostToolUse',{...c,tool_response:ret})
    }
    const bad={...cmd,tool_use_id:'cmd-failed'}
    await hook('PreToolUse',bad)
    await hook('PostToolUseFailure',{...bad,error:'不在可写范围'})
    const edit={tool_use_id:'edit',tool_name:'Edit',tool_input:{file_path:'file.md'}}
    await hook('PreToolUse',edit)
    await hook('PostToolUse',{...edit,tool_response:{gitDiff:{patch:'+ 一行'}}})
    const read={tool_use_id:'read',tool_name:'Read',tool_input:{file_path:path.join(HOME,'db','review','file.md')}}
    await hook('PreToolUse',read)
    await hook('PreToolUse',{...read,tool_name:'Write',tool_use_id:'readonly'})
    await hook('PreToolUse',{...read,tool_name:'Write',tool_use_id:'linked',tool_input:{file_path:'link/file.md'}})
    await hook('PreToolUse',{...cmd,tool_use_id:'unsandboxed',tool_input:{command:'pwd',dangerouslyDisableSandbox:true}})
    await hook('PreToolUse',{tool_name:'WebSearch',tool_use_id:'web',tool_input:{query:'合成查询'}})
    const tool={tool_name:'mcp__e0__e0_record_read',tool_input:{record:'one'},mcp_server:{name:'e0',source:'sdk'}}
    await hook('PreToolUse',{...tool,mcp_server:{name:'e0',source:'user'},tool_use_id:'rejected'})
    await hook('PreToolUse',{...tool,tool_use_id:'e0-op'})
    const confirmed=await mcp('tools/call',{name:'e0_record_read',arguments:tool.tool_input})
    log({operation:confirmed})
    await hook('PostToolUse',{...tool,tool_use_id:'e0-op',tool_response:confirmed})
    frame({type:'system',subtype:'compact_boundary'})
  }
  frame({type:'stream_event',event:{type:'content_block_delta',delta:{type:'text_delta',text:'已'}}})
  result(mode!=='failure')
}
readline.createInterface({input:process.stdin,crlfDelay:Infinity}).on('line',line=>{
  const msg=JSON.parse(line)
  if(msg.type==='control_request')void control(msg)
  if(msg.type==='control_response'){
    const response=msg.response
    const resolve=pending.get(response.request_id)
    if(!resolve)return
    pending.delete(response.request_id)
    if(response.subtype==='error')log({callback_error:response.error})
    resolve(response.response)
  }
  if(msg.type==='user')void run(msg)
})
