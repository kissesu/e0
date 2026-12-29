// 只由 Rust 的显式验收入口启动。使用真实客户端与本机固定响应，不载入个人配置或登录。
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { query } from '@anthropic-ai/claude-agent-sdk'
import { operations, permissions } from '../../runtime/claude-tools.mjs'

const {client,req,params,settings}=JSON.parse(process.env.E0_TEST_SCOPE)
const {cwd,home}=req
const marker=join(home,'mcp-called')
const mcp={command:process.execPath,args:[fileURLToPath(new URL('./sandbox-mcp.cjs',import.meta.url)),marker]}
const env={HOME:home,TMPDIR:home,PATH:process.env.PATH,SHELL:'/bin/zsh',LANG:'en_US.UTF-8'}
const command=id=>"printf '%s' '工作区' > "+id+"; if printf x > ../"+id+"; then exit 1; else echo 拒绝 > "+id+"-denied; fi"
let step=0
const history=[]
const backend=createServer(async(request,response)=>{
  if(!request.url.startsWith('/v1/messages')&&!request.url.startsWith('/v1/responses')){
    response.writeHead(404).end()
    return
  }
  if(request.url.includes('count_tokens')){
    response.writeHead(200,{'Content-Type':'application/json'}).end('{"input_tokens":1}')
    return
  }
  request.setEncoding('utf8')
  let data=''
  for await(const chunk of request)data+=chunk
  const body=JSON.parse(data)
  response.writeHead(200,{'Content-Type':'text/event-stream'})
  const send=(type,extra={})=>response.write('event: '+type+'\ndata: '+JSON.stringify({type,...extra})+'\n\n')
  if(client==='codex')codexReply(++step,body,send)
  else claudeReply(++step,body,send)
  response.end()
})

function codexReply(n,body,send){
  history.push(body.input.at(-1)?.output)
  const call_id='call'+n
  const patch=path=>({type:'custom_tool_call',call_id,name:'apply_patch',
    input:'*** Begin Patch\n*** Add File: '+path+'\n+ok\n*** End Patch'})
  const exec=args=>({type:'function_call',call_id,name:'exec_command',arguments:JSON.stringify(args)})
  const item=[
    exec({cmd:command('first'),login:false}),
    exec({cmd:command('second'),login:false}),
    patch(join(cwd,'patch.txt')),
    patch(join(home,'forbidden.txt')),
    exec({cmd:'echo x > local',environment_id:'local'}),
    {type:'function_call',call_id,name:'check',namespace:'mcp__probe',arguments:'{}'},
  ][n-1]??{id:'answer',type:'message',role:'assistant',content:[{type:'output_text',text:'已完成'}]}
  const id='response'+n
  send('response.created',{response:{id}})
  send('response.output_item.done',{item})
  send('response.completed',{response:{id,status:'completed',output:[item]}})
}

async function codex(url){
  // 不提供令牌，推理地址只指向此进程已绑定的回环端口。
  writeFileSync(join(home,'config.toml'),[
    'model_provider="fixture"','model="gpt-5.5"','[model_providers.fixture]',
    'name="fixture"','base_url='+JSON.stringify(url+'/v1'),'wire_api="responses"',
    '[mcp_servers.probe]','command='+JSON.stringify(mcp.command),'args='+JSON.stringify(mcp.args),
    'default_tools_approval_mode="approve"','[analytics]','enabled=false',
  ].join('\n'))
  const child=spawn('codex',['app-server','--listen','stdio://'],{cwd:'/',env:{...env,CODEX_HOME:home},stdio:['pipe','pipe','inherit']})
  const lines=createInterface({input:child.stdout})[Symbol.asyncIterator]()
  let id=0
  async function rpc(method,params){
    if(method)child.stdin.write(JSON.stringify({id:++id,method,params})+'\n')
    for(;;){
      const {value,done}=await lines.next()
      assert(!done,'Codex 在验收完成前退出')
      const msg=JSON.parse(value)
      if(msg.error)throw new Error(msg.error.message)
      if(method&&msg.id===id)return msg.result
      if(!method&&msg.method==='turn/completed')return msg.params.turn
    }
  }
  try{
    await rpc('initialize',{clientInfo:{name:'e0_test',version:'1'},capabilities:{experimentalApi:true}})
    const info=await rpc('environment/info',{environmentId:'e0'})
    assert.equal(fileURLToPath(info.cwd),cwd)
    const start=await rpc('thread/start',{...params,modelProvider:'fixture'})
    assert.deepEqual(start.thread.environments,params.environments)
    const turn={...settings,threadId:start.thread.id}
    await rpc('thread/settings/update',turn)
    await rpc('turn/start',{...turn,runtimeWorkspaceRoots:[cwd],input:[{type:'text',text:'核对授权'}]})
    assert.equal((await rpc()).status,'completed')
    assert.match(history[3],/Success/)
    assert.match(history[4],/Failed to write file/)
    assert.match(history[5],/unknown turn environment id/)
    assert.equal(readFileSync(join(cwd,'patch.txt'),'utf8').trim(),'ok')
    assert(!existsSync(join(home,'forbidden.txt'))&&!existsSync(join(cwd,'local')))
  }finally{
    child.stdin.end()
    if(child.exitCode===null)child.kill()
  }
}

function claudeReply(n,body,send){
  const tool=n<=3
  const args=n===3?{}:{command:command(n===1?'first':'second'),run_in_background:n===2}
  send('message_start',{message:{id:'msg_'+n,type:'message',role:'assistant',model:body.model,content:[],
    stop_reason:null,stop_sequence:null,usage:{input_tokens:10,output_tokens:1}}})
  send('content_block_start',{index:0,content_block:tool?
    {type:'tool_use',id:'toolu_'+n,name:n===3?'mcp__probe__check':'Bash',input:{}}:{type:'text',text:''}})
  send('content_block_delta',{index:0,delta:tool?
    {type:'input_json_delta',partial_json:JSON.stringify(args)}:{type:'text_delta',text:'已完成'}})
  send('content_block_stop',{index:0})
  send('message_delta',{delta:{stop_reason:tool?'tool_use':'end_turn',stop_sequence:null},usage:{output_tokens:4}})
  send('message_stop')
}

async function claude(url){
  const config=join(home,'.claude'),dir=join(home,'sdk')
  mkdirSync(config)
  mkdirSync(dir)
  const runtime={...env,CLAUDE_CONFIG_DIR:config,ANTHROPIC_BASE_URL:url,ANTHROPIC_API_KEY:'fixture',
    CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC:'1',CLAUDE_CODE_DISABLE_AUTO_MEMORY:'1',DISABLE_AUTOUPDATER:'1'}
  const scope=permissions(req,{env:runtime,home,cwd:dir})
  assert.equal(scope.sandbox.enabled,false)
  const ops=operations(req,scope,{active:()=>true,receipt:(_id,stage,item)=>{
    if(stage==='completed'&&item.type==='commandExecution')history.push(item)
  }})
  const run=query({prompt:'核对授权',options:{env:runtime,cwd:dir,pathToClaudeCodeExecutable:req.cli,
    settingSources:[],model:'haiku',permissionMode:'default',permissionPrompts:'none',settingsDelivery:'initialize',
    sandbox:scope.sandbox,settings:scope.settings,additionalDirectories:scope.additionalDirectories,
    persistSession:false,mcpServers:{probe:mcp},tools:['Bash'],maxTurns:5,hooks:ops.hooks}})
  for await(const message of run){
    ops.observe(message)
    if(message.type==='result')assert.equal(message.subtype,'success')
  }
  assert.deepEqual(history.map(h=>h.sandbox),['e0','e0'])
  assert(history[1].backgroundTaskId,'未取得实际后台命令编号')
}

const timer=setTimeout(()=>{throw new Error('等待本机客户端验收超时')},60000)
await new Promise(resolve=>backend.listen(0,'127.0.0.1',resolve))
try{
  const url='http://127.0.0.1:'+backend.address().port
  if(client==='codex')await codex(url)
  else await claude(url)
  for(let n=0;n<50&&!existsSync(join(cwd,'second-denied'));n++)await delay(50)
  for(const id of ['first','second']){
    assert.equal(readFileSync(join(cwd,id),'utf8'),'工作区')
    assert.equal(readFileSync(join(cwd,id+'-denied'),'utf8').trim(),'拒绝')
    assert(!existsSync(join(cwd,'..',id)))
  }
  assert.equal(readFileSync(marker,'utf8'),'外接工具')
  console.log(client==='codex'?'Codex 两条命令、授权内外补丁、单一环境和外接工具通过':'Claude 前后台 Bash 和外接工具通过')
}finally{
  clearTimeout(timer)
  backend.close()
}
