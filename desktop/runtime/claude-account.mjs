import { createHash, randomUUID } from 'node:crypto'
import { execFile } from 'node:child_process'
import { appendFileSync, existsSync, lstatSync, mkdirSync, readFileSync, realpathSync, renameSync, rmSync, unlinkSync, writeFileSync } from 'node:fs'
import { isAbsolute, join, resolve } from 'node:path'
import { promisify } from 'node:util'
import { deleteSession, getSessionInfo } from '@anthropic-ai/claude-agent-sdk'

export class Failure extends Error {
  constructor(code,message) { super(message); this.code=code }
}
export function check(condition,message,code='native_error'){
  if(!condition) throw new Failure(code,message)
}

// 不自行读取登录文件或钥匙串。保留官方配置目录的原有未设置状态。
export function cliEnvironment(){
  const env={...process.env}
  for(const key of ['ELECTRON_RUN_AS_NODE','CLAUDECODE','CLAUDE_CODE_SESSION_ID','CLAUDE_CODE_REMOTE_SESSION_ID',
    'CLAUDE_CODE_SHELL_PREFIX','CLAUDE_CODE_PROJECT_DIR_NAME','CLAUDE_CODE_RESUME_INTERRUPTED_TURN','CLAUDE_CODE_DISABLE_NESTED_SESSION_ID',
    'ANTHROPIC_API_KEY','ANTHROPIC_AUTH_TOKEN','ANTHROPIC_BASE_URL','CLAUDE_CODE_OAUTH_TOKEN',
    'CLAUDE_CODE_USE_BEDROCK','CLAUDE_CODE_USE_VERTEX','CLAUDE_CODE_USE_FOUNDRY']){
    delete env[key]
  }
  return env
}
const hash=value=>createHash('sha256').update(JSON.stringify(value)).digest('hex')
const UUID=/^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i

export function workspace(req) {
  check(isAbsolute(req.cli) && isAbsolute(req.home),'缺少本机 Claude Code 路径或成员目录')
  const home=resolve(req.home)
  const cwd=join(home,'cwd')
  mkdirSync(cwd,{recursive:true,mode:0o700})
  check(realpathSync(cwd)===cwd,'成员目录不能经过链接','sandbox')
  if(req.session!=null) check(UUID.test(req.session),'Claude 会话标识无效','resume_failed')
  return {home,cwd,env:cliEnvironment()}
}

export async function account(cli,ctx){
  let raw
  try{
    const opts={env:ctx.env,cwd:ctx.cwd,encoding:'utf8',timeout:15000}
    const {stdout}=await promisify(execFile)(cli,['auth','status','--json'],opts)
      .catch(e=>{if(e.code===1&&e.stdout) return e; throw e})
    raw=JSON.parse(stdout)
  }catch{ throw new Failure('not_logged_in','无法核对本机 Claude Code 的登录状态') }
  const valid=raw.loggedIn===true&&raw.authMethod==='claude.ai'&&raw.apiProvider==='firstParty'&&!!raw.email
  const key=valid?hash([raw.authMethod,raw.email.toLowerCase(),raw.orgId??raw.storedLoginOrganizationUuid??'']):null
  return {
    summary:{type:'claude.ai',logged_in:!!key,identity:key,plan:valid?raw.subscriptionType??null:null},
    matches(info){
      return !!key&&info?.apiProvider==='firstParty'&&info.email?.toLowerCase()===raw.email.toLowerCase()
        &&(!info.organization||!raw.orgName||[raw.orgName,raw.orgId].includes(info.organization))
        &&(!info.apiKeySource||['none','oauth'].includes(info.apiKeySource))
    }
  }
}

const effortText={
  low:['低','优先快速处理简单问题'],medium:['中','平衡响应速度与推理深度'],
  high:['高','为复杂问题投入更多推理'],xhigh:['极高','深入分析需要多步判断的问题'],
  max:['最大推理','使用当前模型支持的最高推理深度'],default:['原生默认','由 Claude Code 选择该模型的默认思考方式']
}
export function models(rows){
  return rows.map(m=>{
    const levels=['default',...m.supportedEffortLevels??[]]
    return {id:m.value,name:m.displayName,resolved_model:m.resolvedModel??null,default:m.value==='default',
      default_effort:'default',inputs:['text','image'],
      efforts:levels.map(id=>{
        const [label,description]=effortText[id]??[id,'当前客户端未提供已核对的中文说明']
        return {id,label,description}
      })}
  })
}

// 台账只保存本成员的会话位置、身份摘要和发送标记，官方会话由 SDK 读写。
export async function ledger(ctx,id){
  check(UUID.test(id),'无效的 Claude 会话标识')
  const file=join(ctx.home,id+'.json')
  const config=ctx.env.CLAUDE_CONFIG_DIR||join(ctx.env.HOME,'.claude')
  const key=hash([ctx.env.CLAUDE_CONFIG_DIR??null,ctx.env.HOME])
  const created=existsSync(file)
  const entry=created?readFile(file):{session:id,cwd:ctx.cwd,config:key,sent:false}
  // 由 SDK 映射项目键，兼容长路径和文件系统规范化。这个空的只读适配器不获取或复制任何正文。
  let projectKey
  await getSessionInfo(id,{dir:ctx.cwd,sessionStore:{async load(session){
    projectKey=session.projectKey
    return null
  }}})
  check(projectKey&&/^[a-zA-Z0-9_-]+$/.test(projectKey),'无法确认成员会话目录','resume_failed')
  const projects=join(config,'projects'),project=join(projects,projectKey)
  const transcript=join(project,id+'.jsonl'),children=join(project,id)
  const digest=hash([key,ctx.cwd,id]),deleted=join(ctx.home,'deleted')
  check(!entry.transcript||entry.transcript===transcript,'登记的会话位置与 SDK 不一致','resume_failed')
  entry.transcript=transcript
  function status(){
    const dir=lstatSync(project,{throwIfNoEntry:false})
    const main=lstatSync(transcript,{throwIfNoEntry:false})
    const sub=lstatSync(children,{throwIfNoEntry:false})
    check((!dir||dir.isDirectory())&&(!main||main.isFile())&&(!sub||sub.isDirectory()),
      'Claude 会话目录或文件类型异常','resume_failed')
    return {main,sub}
  }
  async function absent(){
    const {main,sub}=status()
    if(main||sub)return false
    const info=await getSessionInfo(id,{dir:ctx.cwd})
    return !info&&!status().main&&!status().sub
  }
  function readFile(path){
    check(lstatSync(path).isFile(),'Claude 会话台账无效','resume_failed')
    const row=JSON.parse(readFileSync(path,'utf8'))
    check(row.session===id&&row.cwd===ctx.cwd&&row.config===key,'会话位置已变化，请核对登录环境','resume_failed')
    return row
  }
  function save(patch){
    Object.assign(entry,patch)
    const tmp=file+'.'+randomUUID()+'.new'
    try{
      writeFileSync(tmp,JSON.stringify(entry),{mode:0o600,flag:'wx'})
      renameSync(tmp,file)
    }finally{rmSync(tmp,{force:true})}
  }
  return {
    entry,save,created,
    async missing(){
      if(!created||!entry.sent)return false
      try{
        if(status().main)return false
        check(existsSync(projects)&&await absent(),'暂时无法确认原会话的位置','resume_failed')
        return true
      }catch{throw new Failure('resume_failed','无法确认原会话是否可续接')}
    },
    async remove(){
      const record=lstatSync(deleted,{throwIfNoEntry:false})
      check(!record||record.isFile(),'清理记录不是普通文件','resume_failed')
      if(!created){
        check(record&&readFileSync(deleted,'utf8').split('\n').includes(digest)&&await absent(),
          '该成员没有登记此会话','resume_failed')
        return
      }
      status()
      try{await deleteSession(id,{dir:ctx.cwd})}
      catch{
        // SDK 可能已经删掉主文件，尚未来得及删除子目录就中断。只处理本成员这个编号的残留。
        const {main,sub}=status()
        check(!main||main.size===0,'无法确认 Claude 会话已清理','resume_failed')
        if(main)unlinkSync(transcript)
        if(sub)rmSync(children,{recursive:true})
      }
      check(await absent(),'Claude 会话文件仍在使用','resume_failed')
      appendFileSync(deleted,digest+'\n',{mode:0o600})
      unlinkSync(file)
    }
  }
}
