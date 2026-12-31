import { randomUUID } from 'node:crypto'
import { existsSync, lstatSync, realpathSync, writeFileSync } from 'node:fs'
import { dirname, isAbsolute, join, resolve, sep } from 'node:path'
import { isDeepStrictEqual } from 'node:util'
import { createSdkMcpServer, tool } from '@anthropic-ai/claude-agent-sdk'
import { z } from 'zod'
import { check } from './claude-account.mjs'

const inside=(path,base)=>path===base||path.startsWith(base+sep)
const array=(values=[])=>[...new Set(values)]
const writeFiles=['Write','Edit','MultiEdit','NotebookEdit']
const readFiles=['Read','Grep','Glob','LSP']
const quote=s=>"'"+s.replaceAll("'","'\\''")+"'"
const prefix='mcp__e0__'
const rule=(verb,path)=>verb+'(/'+path+'/**)'

function directory(path){
  check(isAbsolute(path)&&realpathSync(path)===path&&lstatSync(path).isDirectory()
    &&!/[?*[\]()\n]/.test(path),'工作目录无效或包含模式字符','sandbox')
  return path
}
function canonical(path){
  let parent=path
  while(!existsSync(parent)){
    if(lstatSync(parent,{throwIfNoEntry:false})?.isSymbolicLink())return ''
    parent=dirname(parent)
  }
  return realpathSync(parent)+path.slice(parent.length)
}

export function permissions(req,ctx){
  const {argv,protected:protectedDirs}=req.command_sandbox??{}
  check(Array.isArray(argv)&&argv.length>=3&&argv.every(a=>typeof a==='string'&&!a.includes('\0'))&&
    isAbsolute(argv[0])&&isAbsolute(argv[1])&&argv[2]===req.cwd&&Array.isArray(protectedDirs),
    '缺少本回合的 e0 命令沙箱','sandbox')
  const writes=array([req.cwd,...req.writable_roots??[]]).map(directory)
  const reads=array(req.readable_roots).map(directory)
  const blocked=array(req.deny_roots).map(directory)
  const identities=array([join(ctx.env.HOME,'.claude'),join(ctx.env.HOME,'.codex'),
    ctx.env.CLAUDE_CONFIG_DIR,ctx.env.CODEX_HOME].filter(Boolean)).map(p=>existsSync(p)?realpathSync(p):p)
  for(const path of [...writes,...reads]){
    check(![...blocked,ctx.home,...identities].some(p=>inside(p,path))&&
      ![ctx.home,...identities].some(p=>inside(path,p)),
      '授权目录不可覆盖身份或宿主记录','sandbox')
  }
  check(!writes.some(w=>reads.some(r=>inside(w,r)||inside(r,w))),'授权与只读范围交叠','sandbox')
  const workspace=[ctx.cwd,...writes]
  const assets=identities.flatMap(p=>['skills','agents','plugins','commands','rules','bin'].map(d=>join(p,d)))
    .filter(p=>existsSync(p)&&!lstatSync(p).isSymbolicLink())
  const readOnly=[ctx.cwd,...reads]
  const settings={
    autoMemoryDirectory:join(ctx.home,'memory'),
    ...(req.ephemeral?{autoMemoryEnabled:false}:{}),
    permissions:{
      blockReadsOutsideWorkingDirectories:true,blockWritesOutsideWorkingDirectories:true,
      workingDirectoriesAsGiven:workspace,workingDirectoriesExclude:protectedDirs,
      blockReadsExemptPaths:[...reads,...assets],
      allow:reads.map(p=>rule('Read',p)),
      deny:readOnly.map(p=>rule('Edit',p)),
      disableBypassPermissionsMode:'disable'
    }
  }
  // 官方前缀还会包裹 stdio MCP，故只用已确认的阻断式钩子接管 Bash。
  const sandbox={enabled:false}
  const written=p=>writes.some(w=>inside(p,w))
  function authorize(name,input,source){
    const allow=updatedInput=>({permissionDecision:'allow',updatedInput})
    const deny=reason=>({permissionDecision:'deny',permissionDecisionReason:reason})
    if(name.startsWith(prefix)){
      return source?.source==='sdk'&&source.name==='e0'&&req.tools.some(t=>name===prefix+t.name)
        ?allow(input):deny('当前成员未获此协作操作')
    }
    if(req.member_role==='co'&&!readFiles.includes(name))return deny('协调者只可读代码、协作和申请 e0_check')
    if(req.member_role&&['Bash','PowerShell','BashOutput'].includes(name))return deny('请用 e0_command 执行短命令，长时间检查请用 e0_check')
    // 本机为客户端配置的外接工具（浏览器、后台操控电脑等）照常可用。回合不向人类征询，调用直接放行并留回执。
    if(name.startsWith('mcp__'))return allow(input)
    if(['WebSearch','WebFetch'].includes(name))return req.network?allow(input):deny('当前范围未授权联网')
    if(name==='PowerShell')return deny('请使用 e0 沙箱内的 Bash 命令')
    if(name==='Bash'){
      if(input.dangerouslyDisableSandbox)return deny('命令不能脱离本次沙箱')
      if(typeof input.command!=='string'||input.command.includes('\0'))return deny('无效的命令')
      // SDK 会对改写后的每个参数再做路径检查。保留文件工具限制，只交给它本回合的启动脚本。
      // 外层逐项单引号引用，工作目录由启动器设置。管道、重定向、替换都在沙箱内解析。
      const script=join(dirname(argv[1]),'run-'+randomUUID())
      const args=[...argv,'/bin/zsh','-fc',input.command].map(quote).join(' ')
      writeFileSync(script,'#!/bin/sh\nexec '+args+'\n',{mode:0o700,flag:'wx'})
      return allow({...input,command:quote(script)})
    }
    if(writeFiles.includes(name)||readFiles.includes(name)){
      const field=Object.hasOwn(input,'notebook_path')?'notebook_path':Object.hasOwn(input,'file_path')?'file_path':'path'
      const file=resolve(req.cwd,input[field]??'.')
      const actual=canonical(file)
      const allowed=p=>written(p)||(!writeFiles.includes(name)&&[...reads,...assets].some(r=>inside(p,r)))
      if(!actual||!allowed(file)||!allowed(actual))return deny('文件不在本次授权范围内')
      return allow({...input,[field]:file})
    }
    return {}
  }
  return {settings,sandbox,additionalDirectories:writes,authorize}
}

function receipt(type,args,result,details,err){
  const explicitError=!!err||result?.interrupted===true||result?.isError===true||result?.is_error===true
  const item={...details,tool:type,arguments:args}
  if(type==='Bash'){
    const stdout=result?.stdout??''
    const stderr=result?.stderr??''
    const code=Number.isInteger(result?.exitCode)?result.exitCode:null
    Object.assign(item,{type:'commandExecution',command:args.command,exitCode:code,stdout,stderr,
      aggregatedOutput:[stdout,stderr,err].filter(Boolean).join('\n'),interrupted:result?.interrupted,
      returnCodeInterpretation:result?.returnCodeInterpretation,backgroundTaskId:result?.backgroundTaskId})
  }else if(writeFiles.includes(type)){
    item.type='fileChange'
    item.changes=[{path:result?.filePath??args.file_path??args.notebook_path,
      kind:result?.type??'update',diff:result?.gitDiff?.patch??result?.structuredPatch??null,staged:result?.staged}]
  }else{
    item.type=type.startsWith(prefix)?'dynamicToolCall':type.startsWith('mcp__')?'mcpToolCall':
      ['WebSearch','WebFetch'].includes(type)?'webSearch':'tool_use'
    if(item.type==='dynamicToolCall'){item.server='e0';item.tool=type.slice(prefix.length)}
    if(item.type==='mcpToolCall')item.server=type.split('__')[1]
    if(item.type==='webSearch')item.query=args.query??args.url
    if(item.type!=='dynamicToolCall')item.result=result
  }
  if(result===undefined&&!err)return {...item,status:'inProgress'}
  const failed=explicitError||result?.staged===true||(item.exitCode!=null&&item.exitCode!==0)
  const pending=!!item.backgroundTaskId||(!failed&&result==null)||
    (!failed&&type==='Bash'&&item.exitCode==null&&typeof result?.stdout!=='string')
  return {...item,status:failed?'failed':pending?'inProgress':'completed',
    success:!failed&&!pending&&!item.returnCodeInterpretation,isError:failed,error:err||undefined}
}

export function operations(req,scope,bridge){
  const started=new Map(),done=new Set(),parents=new Map()
  const mcp=req.tools.map(op=>{
    const schema=z.fromJSONSchema(op.inputSchema)
    check(/^e0_[a-z_]+$/.test(op.name)&&schema.shape,'协作工具的定义无效')
    return tool(op.name,op.description,schema.shape,async args=>{
      const entry=Array.from(started.values()).find(c=>c.authorized&&!c.consumed&&c.name===prefix+op.name&&isDeepStrictEqual(c.args,args))
      check(entry,'没有收到此协作操作的原生请求','sandbox')
      entry.consumed=true
      const reply=await bridge.call(entry.id,op.name,args)
      if(op.name==='e0_check'&&reply.ok&&reply.value?.screenshot){
        const {screenshot,...report}=reply.value
        const [header,data]=screenshot.split(',')
        return {content:[{type:'text',text:JSON.stringify(report)},{type:'image',mimeType:header.slice(5,-7),data}]}
      }
      return {isError:!reply.ok,content:[{type:'text',text:reply.ok?JSON.stringify(reply.value??null):reply.error}]}
    },{alwaysLoad:!op.deferLoading})
  })
  const output=(entry,result,error)=>{
    if(done.has(entry.id))return
    const item=receipt(entry.name,entry.args,result,{...entry.details,parent_tool_use_id:parents.get(entry.id)},error)
    const stage=result===undefined&&!error?'started':'completed'
    if(stage==='completed'){done.add(entry.id);started.delete(entry.id)}
    bridge.receipt(entry.id,stage,item)
  }
  const before=async input=>{
    const {tool_use_id:id,tool_name:name,tool_input:args,mcp_server:source}=input
    check(id&&name&&args,'工具请求不完整','sandbox')
    const decision=bridge.active()?scope.authorize(name,args,source):
      {permissionDecision:'deny',permissionDecisionReason:'当前回合尚未派发或已经停止'}
    const details={id,tool_use_id:id,cwd:req.cwd,agent_id:input.agent_id}
    if(name==='Bash'&&decision.permissionDecision==='allow')details.sandbox='e0'
    const entry={id,name,args,details,authorized:decision.permissionDecision==='allow'}
    const previous=started.get(id)
    started.set(id,entry)
    if(!previous)output(entry)
    if(decision.permissionDecision==='deny')output(entry,null,decision.permissionDecisionReason)
    return {hookSpecificOutput:{hookEventName:'PreToolUse',...decision}}
  }
  const after=async input=>{
    const entry=started.get(input.tool_use_id)
    if(entry)output(entry,input.tool_response??null,input.error)
    return {}
  }
  const hooks={
    PreToolUse:[{hooks:[before],onFailure:'block'}],
    PostToolUse:[{hooks:[after]}],PostToolUseFailure:[{hooks:[after]}]
  }
  function observe(message){
    const content=message.message?.content
    if(!Array.isArray(content))return
    for(const block of content){
      if(block.type==='tool_use'&&block.id){
        parents.set(block.id,message.parent_tool_use_id)
        if(!started.has(block.id)&&!done.has(block.id)){
          const entry={id:block.id,name:block.name,args:block.input,details:{id:block.id,
            tool_use_id:block.id,cwd:req.cwd,agent_id:message.agent_id}}
          started.set(block.id,entry);output(entry)
        }
      }
      if(block.type==='tool_result'){
        const entry=started.get(block.tool_use_id)
        if(entry)output(entry,message.tool_use_result??{content:block.content},
          block.is_error?String(block.content??'工具执行失败'):undefined)
      }
    }
  }
  return {hooks,observe,mcpServers:mcp.length?{e0:createSdkMcpServer({name:'e0',tools:mcp})}:{}}
}
