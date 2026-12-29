// 每个进程只承接一次查询。父进程登记会话后明确派发，工具回调走同一条管道。
import { randomUUID } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { createInterface } from 'node:readline'
import { setTimeout as delay } from 'node:timers/promises'
import { query } from '@anthropic-ai/claude-agent-sdk'
import { account, check, Failure, ledger, models, workspace } from './claude-account.mjs'
import { operations, permissions } from './claude-tools.mjs'

delete process.env.ELECTRON_RUN_AS_NODE
delete process.env.CLAUDE_CODE_PROJECT_DIR_NAME
const lines=createInterface({input:process.stdin,crlfDelay:Infinity})
const gate=Promise.withResolvers(),end=Promise.withResolvers(),pending=new Map()
const controller=new AbortController()
let current,ready=false,dispatched=false,accepted=false,closed=false,stopped,timer,saveDispatch
let phase='start_failed'
function emit(kind,data={}){
  if(!closed)process.stdout.write(JSON.stringify({kind,...data})+'\n')
}
function interrupt(reason=new Failure('interrupted','回合已停止')){
  if(stopped||closed)return
  stopped=reason
  gate.resolve(false)
  for(const wait of pending.values())wait.resolve({ok:false,error:'回合已停止'})
  if(current&&dispatched){
    current.interrupt().catch(()=>{})
    timer=setTimeout(()=>controller.abort(),2500)
  }else controller.abort()
}
function active(){return accepted&&!closed&&!stopped}
function call(id,name,args){
  check(active()&&!pending.has(id),'协作请求未受理或已重复','sandbox')
  const wait=Promise.withResolvers()
  pending.set(id,wait)
  emit('call',{id,name,args})
  return wait.promise.finally(()=>pending.delete(id))
}
function image(path){
  const b=readFileSync(path)
  const type=b.subarray(0,8).equals(Buffer.from('89504e470d0a1a0a','hex'))?'png':
    b.subarray(0,3).equals(Buffer.from('ffd8ff','hex'))?'jpeg':
    ['GIF87a','GIF89a'].includes(b.toString('ascii',0,6))?'gif':
    b.toString('ascii',0,4)==='RIFF'&&b.toString('ascii',8,12)==='WEBP'?'webp':null
  check(type,'图片格式无法识别')
  return {type:'image',source:{type:'base64',media_type:'image/'+type,data:b.toString('base64')}}
}
// 仅成员回合复用已核对身份的这一次回包，两个窗口独立取值，不扫描会话。
async function observeWindows(client,frame){
  try{
    const stats=await client.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET?.({skipBehaviors:true})
    if(stopped||!stats?.rate_limits_available)return
    for(const rateLimitType of ['five_hour','seven_day']){
      const window=stats.rate_limits?.[rateLimitType]
      const usedPercent=window?.utilization_precise??window?.utilization
      const resetsAt=Date.parse(window?.resets_at)
      if(Number.isFinite(usedPercent)&&Number.isFinite(resetsAt))
        frame('limits',{limits:{primary:{rateLimitType,usedPercent,resetsAt:Math.floor(resetsAt/1000)}}})
    }
  }catch{ /* 额度观测不影响回合交付 */ }
}
function usageOf(result){
  const raw=result.usage
  if(!Number.isSafeInteger(raw?.input_tokens)||!Number.isSafeInteger(raw?.output_tokens))return null
  const delta={inputTokens:raw.input_tokens,outputTokens:raw.output_tokens}
  if(Number.isSafeInteger(raw.cache_read_input_tokens))delta.cachedInputTokens=raw.cache_read_input_tokens
  if(Number.isSafeInteger(raw.cache_creation_input_tokens))delta.cacheWriteInputTokens=raw.cache_creation_input_tokens
  delta.totalTokens=Object.values(delta).reduce((a,b)=>a+b,0)
  return {delta,modelUsage:result.modelUsage,estimatedCostUSD:result.total_cost_usd}
}
async function checkTools(tools){
  if(!tools.length)return
  for(let i=0;i<30;i++){
    const servers=await current.mcpServerStatus()
    const server=servers.find(s=>s.name==='e0')
    if(server&&server.status!=='pending'){
      check(server.status==='connected'&&server.source==='sdk'&&
        tools.every(t=>server.tools?.some(row=>row.name===t.name)),
        '未连接到本次登记的成员协作工具','sandbox')
      return
    }
    await delay(100,undefined,{signal:controller.signal})
  }
  throw new Failure('sandbox','等待成员协作工具连接超时')
}
function checkModel(selected,actual,effort){
  check([selected.id,selected.resolved_model].filter(Boolean).includes(actual.model),
    '实际模型与所选模型不符','model_unavailable')
  check(effort==='default'||actual.effort===undefined||actual.effort===effort,
    '实际思考档位与所选档位不符','model_unavailable')
}
async function main(req){
  phase=req.session?'resume_failed':'start_failed'
  const ctx=workspace(req)
  if(req.op==='delete'){
    const state=await ledger(ctx,req.session)
    await state.remove()
    return emit('deleted',{session:req.session})
  }
  const run=req.op==='run'
  check(run||req.op==='catalog','不支持的 Claude 桥接操作')
  const auth=await account(req.cli,ctx)
  const identity=auth.summary.identity
  const catalog=items=>emit('catalog',{account:auth.summary,available:true,models:items,limits:null})
  if(!run&&!identity)return catalog([])
  check(identity,'请在本机 Claude Code 登录 Claude.ai','not_logged_in')
  check(!req.identity||req.identity===identity,'Claude 登录身份已变化','account_changed')
  if(stopped)throw stopped
  const session=req.session??randomUUID(),turn=randomUUID()
  const persistent=run&&!req.ephemeral
  const state=persistent?await ledger(ctx,session):null
  if(req.session){
    check(state?.created,'此成员没有登记该 Claude 会话','resume_failed')
    check(state.entry.identity===identity,'Claude 会话的身份已变化','account_changed')
  }
  const missing=await state?.missing()
  const frame=(kind,details)=>emit(kind,{session,turn,...details})
  const receipt=(action,stage,item)=>frame('receipt',{action,stage,item})
  // 保留客户端默认工具、技能、插件、MCP、配置来源和附加目录的项目指令策略。
  // 可写的任务树不充当受信任配置根，避免其中的钩子在命令沙箱外执行。
  const options={
    env:ctx.env,cwd:ctx.cwd,pathToClaudeCodeExecutable:req.cli,abortController:controller,
    persistSession:persistent&&!missing,includePartialMessages:true,permissionMode:'default',permissionPrompts:'none',
    stderr:()=>{},settingsDelivery:'initialize'
  }
  let ops,content
  if(run&&!missing){
    if(req.model==='')req.model='default'
    check(req.model&&req.effort,'请选择 Claude 模型和思考档位','model_unavailable')
    const scope=permissions(req,ctx)
    ops=operations(req,scope,{active,call,receipt})
    content=[{type:'text',text:req.prompt},...req.images.map(image)]
    const register=async input=>{
      try{
        check(input.session_id===session,'官方会话与成员登记不符','resume_failed')
        if(persistent&&input.transcript_path)check(input.transcript_path===state.entry.transcript,
          'Claude 会话路径与本成员不符','resume_failed')
      }catch(error){interrupt(error)}
      return {}
    }
    Object.assign(options,{
      systemPrompt:{type:'preset',preset:'claude_code',append:'本回合的工作目录为 '+req.cwd+'。执行命令和相对文件操作时以这里为起点。'},
      ...(state?.entry.sent?{resume:session}:{sessionId:session}),
      model:req.model,...(req.effort==='default'?{}:{effort:req.effort}),
      settings:scope.settings,sandbox:scope.sandbox,additionalDirectories:scope.additionalDirectories,
      hooks:{...ops.hooks,SessionStart:[{hooks:[register]}]},mcpServers:ops.mcpServers
    })
  }
  // 不在初始化阶段传入消息。等结果后才结束输入流，保留中断和 MCP 的反向通道。
  let compacting=!!(req.session&&req.compact),boundary=false,included=false,extra=false,actualModel
  const compacted=Promise.withResolvers()
  async function* input(){
    if(!await gate.promise||stopped)return
    if(compacting){
      yield {type:'user',uuid:randomUUID(),message:{role:'user',content:'/compact'},parent_tool_use_id:null}
      await Promise.race([compacted.promise,end.promise])
      if(stopped||closed)return
    }
    yield {type:'user',uuid:turn,message:{role:'user',content},parent_tool_use_id:null}
    await end.promise
  }
  current=query({prompt:input(),options})
  const init=await current.initializationResult()
  check(auth.matches(init.account),'SDK 登录身份或计费方式与本机 Claude Code 不符','account_changed')
  const list=models(await current.supportedModels())
  if(!run)return catalog(list)
  emit('identity',{identity,limits:null})
  if(missing){
    check(req.identity===identity,'无法核对原会话身份','resume_failed')
    throw new Failure('session_missing','原 Claude 会话已不存在，请从本地确认记录重建')
  }
  const selected=list.find(m=>m.id===req.model)
  check(selected?.efforts.some(e=>e.id===req.effort),'当前 Claude 客户端未提供所选模型或档位','model_unavailable')
  check(init.settings_applied&&init.hooks_applied&&init.hook_on_failure_supported&&!init.resumes_deferred_tool,
    'Claude Code 没有确认本次授权或仍有未决工具操作','sandbox')
  await checkTools(req.tools)
  if(stopped)throw stopped
  state?.save({identity})
  saveDispatch=()=>state?.save({sent:true})
  ready=true
  emit('session',{session,model:selected.id,effort:req.effort,version:init.claude_code_version})
  // 官方进程先就绪。只有父进程回传 dispatch 且本地持久标记写入后才允许输入。
  if(!await gate.promise||stopped)throw stopped
  const responses=new Set()
  for await(const msg of current){
    if(msg.parent_tool_use_id==null&&msg.session_id)check(msg.session_id===session,'Claude 返回了其他会话的事件','resume_failed')
    if(msg.type==='system'&&msg.subtype==='init'){
      check(msg.session_id===session&&msg.cwd===ctx.cwd&&msg.permissionMode==='default','运行目录或权限与本次授权不符','sandbox')
      checkModel(selected,msg,req.effort)
      actualModel=msg.model===selected.id?selected.resolved_model??msg.model:msg.model
      if(!accepted&&!stopped){
        accepted=true
        phase='turn_unknown'
        frame('accepted',{images:req.images.length,model:msg.model,effort:msg.effort??null,
          tools:msg.tools,agents:msg.agents,skills:msg.skills,plugins:msg.plugins?.map(p=>p.name),
          mcp_servers:msg.mcp_servers?.map(({name,source,status})=>({name,source,status})),version:msg.claude_code_version})
        void observeWindows(current,frame)
      }
    }else if(msg.type==='system'&&msg.subtype==='compact_boundary'){
      boundary=true
      frame('compacted',{native_id:msg.uuid})
    }else if(msg.type==='system'&&msg.subtype==='session_writes_lost'){
      throw new Failure('turn_unknown','Claude 会话写入中断，请核对已发生的操作')
    }else if(msg.type==='stream_event'&&active()&&!msg.parent_tool_use_id&&msg.event?.delta?.type==='text_delta'){
      frame('delta',{text:msg.event.delta.text})
    }else if(msg.type==='assistant'||msg.type==='user'){
      if(msg.type==='assistant'&&msg.message?.id)responses.add(msg.message.id)
      ops.observe(msg)
      if(msg.error==='rate_limit')interrupt(new Failure('quota','Claude 额度不足，请等待恢复'))
      if(msg.error==='authentication_failed')interrupt(new Failure('not_logged_in','Claude 登录已失效'))
    }else if(msg.type==='rate_limit_event'){
      const {status,resetsAt,rateLimitType,utilization,isUsingOverage,overageInUse,overageStatus,overageResetsAt}=msg.rate_limit_info
      const overage=isUsingOverage===true||overageInUse===true
      extra||=overage
      included||=isUsingOverage===false||overageInUse===false
      // 订阅和付费超额可以有不同的恢复时间。未使用超额时，不因其单独受限而停下。
      const secondary=overageStatus?{status:overageStatus,rateLimitType:'overage',resetsAt:overageResetsAt}:undefined
      frame('limits',{limits:{primary:{status,resetsAt,rateLimitType,utilization},secondary,overage}})
      if(status==='rejected'||(overage&&overageStatus==='rejected'))
        interrupt(new Failure('quota','Claude 额度已用尽，等待恢复'))
    }else if(msg.type==='result'){
      const usage=usageOf(msg)
      if(usage&&responses.size)usage.modelResponses=responses.size
      responses.clear()
      if(usage){
        usage.model=actualModel
        // 回执覆盖多次请求时，混合或没有额度证据都无法按金额拆分。
        if(included!==extra)usage.billing=included?'subscription':'extra'
        frame('usage',{usage})
      }
      included=extra=false
      if(stopped)throw stopped
      check(accepted&&msg.session_id===session,'未收到所派发回合的受理回执',phase)
      check(msg.subtype==='success'&&!msg.is_error&&typeof msg.result==='string','Claude 未确认本次回合成功','native_error')
      if(compacting){
        check(boundary,'未收到 Claude 原生压缩完成记录','resume_failed')
        compacting=false
        compacted.resolve()
        continue
      }
      return frame('result',{identity,usage,text:msg.result,native_id:msg.uuid})
    }
  }
  throw new Failure(phase,'Claude 连接结束，未收到最终回执')
}
function finish(error){
  if(closed)return
  const reason=stopped??error
  if(reason){
    const code=reason instanceof Failure?reason.code:phase
    const message=reason instanceof Failure?reason.message:'Claude 客户端未完成初始化或回合已断开'
    emit('failed',{code,message})
  }
  closed=true
  clearTimeout(timer)
  gate.resolve(false);end.resolve()
  current?.close()
  lines.close()
  process.stdin.destroy()
}
let started=false
lines.on('line',line=>{
  try{
    const req=JSON.parse(line)
    if(!started){
      started=true
      main(req).then(()=>finish(),finish)
    }else if(req.op==='dispatch'&&ready&&!dispatched&&!stopped){
      phase='dispatch_unknown'
      saveDispatch()
      dispatched=true
      gate.resolve(true)
    }else if(req.op==='interrupt')interrupt()
    else if(req.op==='reply'&&pending.has(req.id))pending.get(req.id).resolve(req)
    else if(!stopped)throw new Failure('native_error','收到次序不符的桥接请求')
  }catch(error){finish(error)}
})
lines.on('close',()=>{if(!closed&&ready)interrupt()})
process.on('SIGTERM',()=>interrupt())
