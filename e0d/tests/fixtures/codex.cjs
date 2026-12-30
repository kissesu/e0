#!/usr/bin/env node
// 完全离线的 App Server。只读取测试进程明确提供的脚本和临时会话目录。
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const {randomUUID,createHash} = require('node:crypto')
const {createInterface} = require('node:readline')
const assert = require('node:assert/strict')
if(process.env.E0_FIXTURE_TRACE){
  const base=process.env.E0_FIXTURE_TRACE
  fs.writeFileSync(base+'/codex.proxy',JSON.stringify([process.env.HTTPS_PROXY,process.env.https_proxy,process.env.HTTP_PROXY]))
}
if(process.argv[2]==='login'){
  assert.deepEqual(process.argv.slice(2),['login'])
  assert.equal(process.env.OPENAI_API_KEY,undefined)
  assert.ok(process.env.E0_FIXTURE_LOG)
  fs.unlinkSync(process.env.E0_FIXTURE_LOG+'.expired')
  process.exit(0)
}
const home = process.env.CODEX_HOME
const external = () => (process.env.E0_FIXTURE_MCP || '').split(',').filter(Boolean)
const send = payload => process.stdout.write(JSON.stringify(payload) + '\n')
const dynamic = process.env.E0_FIXTURE_MODULE ? require(process.env.E0_FIXTURE_MODULE) : null
let session, turn, ephemeral, tools, pending, active, executor, model
// 测试记录取自实际将要运行的启动器和规则文件，不向协议请求中添加伪造的客户端权限。
function sandbox() {
  const config=fs.readFileSync(path.join(home,'environments.toml'),'utf8')
  assert.match(config,/^default = "e0"\ninclude_local = true\n\[\[environments\]\]\nid = "e0"/)
  const get=key=>JSON.parse(config.split('\n').find(l=>l.startsWith(key+' = ')).slice(key.length+3))
  const args=get('args'),program=get('program')
  assert.equal(path.basename(program),'e0-sandbox')
  assert.deepEqual(args.slice(-3),['exec-server','--listen','stdio'])
  const profile=fs.readFileSync(args[0],'utf8'),filesystem={}
  assert.match(profile,/\(deny default\)/)
  assert(!profile.includes('(allow default)'))
  for(const line of profile.split('\n')){
    const match=line.match(/^\((allow|deny) file-read\*( file-write\*| process-exec)? \(subpath (".*")\)\)$/)
    if(!match)continue
    const file=JSON.parse(match[3])
    if(!file.startsWith('/private/tmp/e0-command-'))filesystem[file]=match[1]==='deny'?'deny':match[2]?'write':'read'
  }
  if(process.env.E0_FIXTURE_PROFILE)fs.writeFileSync(process.env.E0_FIXTURE_PROFILE,JSON.stringify({program,args:args.slice(0,-4),profile}))
  const hash=createHash('sha256').update(profile).digest('hex')
  const enabled=profile.includes('(allow network-outbound (remote ip "*:*"))')
  const run=(...cmd)=>require('node:child_process').spawnSync(program,[...args.slice(0,-4),...cmd],
    {encoding:'utf8',timeout:10000,env:{E0_CLIENT_ONLY:'仅在客户端'}})
  const simulator=profile.includes('com.apple.CoreSimulator.CoreSimulatorService')
  return {filesystem,hash,network:{enabled},simulator,cwd:get('cwd'),run}
}
function sessionPath(id) {
  assert.match(id, /^e0-test-[a-zA-Z0-9-]+$/)
  return path.join(home, id + '.json')
}
const event = (method, params={}) => send({method, params:{threadId:session, turnId:turn, ...params}})
const item = (type, data, stage='completed') => event('item/'+stage,{item:{type,id:'i-'+randomUUID(),...data}})
const complete = (text='已收到',status='completed',error=null) => {
  if (text) {
    event('item/agentMessage/delta',{itemId:'reply',delta:text})
    item('agentMessage',{id:'reply',phase:'final_answer',text})
  }
  event('turn/completed',{turn:{id:turn,status,error,items:[]}})
  active=false
}
function respond(request) {
  const {id,method,params:p={}}=request
  const answer = result => send({id,result})
  const reject = message => send({id,error:{code:-32602,message}})
  if(method==='environment/info')executor=sandbox()
  if(executor&&['thread/start','thread/resume','turn/start'].includes(method))p.fixtureSandbox=executor
  if (process.env.E0_FIXTURE_LOG) fs.appendFileSync(process.env.E0_FIXTURE_LOG,JSON.stringify(request)+'\n')
  const checks=process.env.E0_FIXTURE_LOG+'.catalog'
  if(process.env.E0_FIXTURE_LOG&&fs.existsSync(checks)&&require('./accounts.cjs')({method,answer,reject},checks))return
  if (dynamic?.handle?.({request,answer,reject,send,event,item,complete,session,turn,tools,active})) return
  switch (method) {
    case 'initialize': assert.equal(p.capabilities.experimentalApi,true);return answer({userAgent:'e0-test'})
    case 'initialized': return
    case 'account/read': return answer({account:{type:'chatgpt',planType:'plus'},userId:process.env.E0_FIXTURE_ID || '测试用户'})
    case 'account/rateLimits/read': return answer({ordinaryUsageAllowed:process.env.E0_FIXTURE_QUOTA!=='exhausted',rateLimits:{primary:{usedPercent:4,resetsAt:1900000000}}})
    case 'model/list': {
      const opts=['low','medium','high','xhigh','max','ultra','persistent'].map(reasoningEffort=>({reasoningEffort,description:'fixture'}))
      const model=process.env.E0_FIXTURE_MODEL || 'test'
      return answer({data:[{id:model,model,displayName:'本机测试模型',isDefault:true,defaultReasoningEffort:'low',supportedReasoningEfforts:opts,inputModalities:['text','image']}],nextCursor:null})
    }
    case 'environment/info':
      assert.equal(p.environmentId,'e0')
      return answer({shell:{name:'zsh',path:'/bin/zsh'},cwd:require('node:url').pathToFileURL(executor.cwd).href})
    case 'config/read': {
      assert.equal(p.excludeOrigins,true)
      return answer({config:{mcp_servers:Object.fromEntries(external().map(n=>[n,{command:n}]))},origins:{},layers:null})
    }
    case 'thread/start':
    case 'thread/resume': {
      assert.ok(home && path.isAbsolute(home))
      model=p.model
      assert.equal(p.permissions,undefined)
      assert.equal(p.config.permissions,undefined)
      assert.equal(p.config.default_permissions,undefined)
      assert.deepEqual(p.environments,[{environmentId:'e0',cwd:executor.cwd,runtimeWorkspaceRoots:[executor.cwd]}])
      // 审批设为从不询问，未放行的外接工具调用会被拒绝。
      const blocked=external().filter(n=>p.config?.mcp_servers?.[n]?.default_tools_approval_mode!=='approve'||p.config.mcp_servers[n].enabled===false)
      if(blocked.length)return reject('MCP tool call requires approval, but approval policy is never: '+blocked.join(','))
      session=p.threadId || 'e0-test-'+randomUUID()
      ephemeral=p.ephemeral===true
      if (p.threadId) {
        if (!fs.existsSync(sessionPath(session))) return reject('thread not found')
        tools=JSON.parse(fs.readFileSync(sessionPath(session),'utf8')).tools
        event('thread/tokenUsage/updated',{turnId:'previous-turn',tokenUsage:{last:{totalTokens:99},total:{totalTokens:999},modelContextWindow:100}})
      } else {
        tools=(p.dynamicTools || []).flatMap(t=>t.type==='namespace'?t.tools:[t])
        if(!ephemeral)fs.writeFileSync(sessionPath(session),JSON.stringify({tools}))
      }
      // 同 0.180 实测：续接时返回值附带 local 执行器并清空工作区根目录，设置更新后才收窄为 e0。
      const resumed=Boolean(p.threadId)
      return answer({thread:{id:session,ephemeral,environments:resumed?[...p.environments,{...p.environments[0],environmentId:'local'}]:p.environments},
        model:p.model,reasoningEffort:p.config.model_reasoning_effort,
        modelProvider:'openai',cwd:p.cwd,runtimeWorkspaceRoots:resumed?[]:p.runtimeWorkspaceRoots,
        approvalPolicy:p.approvalPolicy,sandbox:{type:'readOnly',networkAccess:false}})
    }
    case 'thread/settings/update': {
      assert.equal(p.threadId,session)
      assert.deepEqual(p.sandboxPolicy,{type:'externalSandbox',networkAccess:executor.network.enabled?'enabled':'restricted'})
      answer({})
      return event('thread/settings/updated',{threadSettings:{...p,model,modelProvider:'openai'}})
    }
    case 'thread/delete': {
      if(!fs.existsSync(sessionPath(p.threadId)))return reject('thread not found')
      fs.unlinkSync(sessionPath(p.threadId));return answer({})
    }
    case 'thread/compact/start':
      turn='compact-'+randomUUID()
      answer({})
      event('turn/started',{turn:{id:turn,status:'inProgress',items:[]}})
      for(const [totalTokens,last] of [[999,99],[1039,40],[1039,80]]){
        event('thread/tokenUsage/updated',{tokenUsage:{last:{totalTokens:last},total:{totalTokens},modelContextWindow:100}})
      }
      item('contextCompaction',{})
      event('thread/compacted')
      return complete(null)
    case 'turn/start': {
      assert.deepEqual(p.sandboxPolicy,{type:'externalSandbox',networkAccess:executor.network.enabled?'enabled':'restricted'})
      assert.deepEqual(p.environments,[{environmentId:'e0',cwd:executor.cwd,runtimeWorkspaceRoots:[executor.cwd]}])
      assert.equal(p.permissions,undefined)
      assert.equal(p.threadId,session)
      turn='turn-'+randomUUID();active=true
      answer({turn:{id:turn,status:'inProgress',items:[]}})
      event('turn/started',{turn:{id:turn,status:'inProgress',items:[]}})
      if(dynamic?.turn?.({p,send,event,item,complete,session,turn,tools,run:executor.run}))return
      const prompt=p.input[0].text
      if(prompt.includes('等待定向停止')) return
      if(prompt==='模拟遗留工具进程') {
        // 工具就绪后回传 pid。App Server 可先正常退出，工具忽略温和停止，最多自行存活五秒。
        const child=require('node:child_process').spawn(process.execPath,['-e',
          "process.on('SIGTERM',()=>{});console.log(process.pid);setTimeout(()=>process.exit(0),5000)"],
          {stdio:['ignore','pipe','ignore']})
        child.stdout.once('data',pid=>{
          child.stdout.destroy()
          child.unref()
          complete(pid.toString().trim())
        })
        return
      }
      if(prompt.includes('模拟断线'))return process.exit(1)
      if(prompt.includes('模拟失败'))return complete(null,'failed',{codexErrorInfo:'usageLimitExceeded',message:'额度已用尽'})
      if(prompt.includes('验证回执')){
        const data={id:'command-1',command:'printf test',cwd:p.cwd}
        item('commandExecution',{...data,status:'inProgress'},'started')
        item('commandExecution',{...data,status:'completed',exitCode:0,aggregatedOutput:'test'})
        item('fileChange',{status:'completed',changes:[{path:'result.txt',diff:'+test',kind:{type:'add'}}]})
        item('mcpToolCall',{server:'test',tool:'read',arguments:{key:'example'},result:{content:[{type:'text',text:'test'}]},status:'completed'})
        item('webSearch',{query:'测试检索',action:{type:'search'},results:[{title:'测试结果'}]})
        item('reasoning',{summary:['已核对回执'],content:['不得进入记录']})
        event('thread/tokenUsage/updated',{tokenUsage:{last:{totalTokens:95},total:{totalTokens:300},modelContextWindow:100}})
        if(tools.length) {
          pending=7
          return send({method:'item/tool/call',id:pending,params:{threadId:session,turnId:turn,callId:'call-1',tool:tools[0].name,arguments:{query:'原始决定'}}})
        }
      }
      return complete(process.env.E0_FIXTURE_TEXT || '已收到')
    }
    case 'turn/interrupt':
      assert.equal(p.threadId,session)
      assert.equal(p.turnId,turn)
      answer({})
      return complete(null,'interrupted')
    case undefined:
      if (id===pending){
        pending=null
        return complete(request.result?.success?'宿主工具已执行':'工具已拒绝')
      }
      return
    default: return reject('未知的测试请求')
  }
}
createInterface({input:process.stdin}).on('line',line=>respond(JSON.parse(line)))
