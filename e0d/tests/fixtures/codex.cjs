#!/usr/bin/env node
// 完全离线的 App Server。只读取测试进程明确提供的脚本和临时会话目录。
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const {randomUUID} = require('node:crypto')
const {createInterface} = require('node:readline')
const assert = require('node:assert/strict')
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
let session, turn, ephemeral, tools, pending, active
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
    case 'config/read': {
      assert.equal(p.excludeOrigins,true)
      return answer({config:{mcp_servers:Object.fromEntries(external().map(n=>[n,{command:n}]))},origins:{},layers:null})
    }
    case 'thread/start':
    case 'thread/resume': {
      assert.ok(home && path.isAbsolute(home))
      // 真实客户端刷新登录后不带会话选择重建配置，只定义权限表会使回合中途失败。
      if(p.config?.default_permissions!==p.permissions)
        return reject('failed to load workspace requirements: config defines `[permissions]` profiles but does not set `default_permissions`')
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
      const profile=p.config?.permissions?.[p.permissions]
      const writableRoots=Object.keys(profile.filesystem).filter(root=>root!==p.cwd&&profile.filesystem[root]==='write')
      const sandbox={type:'workspaceWrite',writableRoots,networkAccess:profile.network.enabled,excludeTmpdirEnvVar:true,excludeSlashTmp:true}
      return answer({thread:{id:session,ephemeral},model:p.model,reasoningEffort:p.config.model_reasoning_effort,
        modelProvider:'openai',cwd:p.cwd,runtimeWorkspaceRoots:p.runtimeWorkspaceRoots,
        approvalPolicy:p.approvalPolicy,sandbox,activePermissionProfile:{id:p.permissions}})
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
      assert.equal(p.threadId,session)
      turn='turn-'+randomUUID();active=true
      answer({turn:{id:turn,status:'inProgress',items:[]}})
      event('turn/started',{turn:{id:turn,status:'inProgress',items:[]}})
      if(dynamic?.turn?.({p,send,event,item,complete,session,turn,tools}))return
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
