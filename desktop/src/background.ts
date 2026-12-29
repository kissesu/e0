import { existsSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import type { LoginAction, LoginStatus, Notice, NotificationAccess } from './api'

async function manage(action:LoginAction){
  const helper=join(process.resourcesPath,'runtime/e0-login.app/Contents/MacOS/e0-login')
  const {stdout}=await promisify(execFile)(helper,[action],{timeout:10000})
  return stdout.trim()
}

// 首次成功登记以后只读系统状态，尊重用户关闭登录启动的选择。
export async function loginItem(profile:string,action:LoginAction|'startup',invoke=manage):Promise<LoginStatus>{
  const seen=join(profile,'login-agent')
  const command=action==='startup'?(existsSync(seen)?'status':'enable'):action
  const result=await invoke(command)
  if(result!=='enabled'&&result!=='disabled'&&result!=='requires-approval')throw Error('系统未返回登录项状态')
  if(command==='disable'&&result!=='disabled')throw Error('未能撤销登录启动项')
  if(command==='enable'&&result==='disabled')return 'failed'
  if(command==='enable'||command==='disable')writeFileSync(seen,'1',{mode:0o600})
  return result
}

export function awayFromMac(idle:string,openWindows:number){
  return !openWindows||idle==='locked'||idle==='idle'
}
export function showingConversation(goal:string,windows:{focused:boolean;conversation?:string}[]){
  return windows.some(w=>w.focused&&w.conversation===goal)
}

export function notificationAccess(request=false):Promise<NotificationAccess|'development'>{
  return new Promise(resolve=>require(join(__dirname,'permissions.node')).notifications(request,resolve))
}

// 前台已读不需要权限。后台未获准时既不构造通知，也不把消息记作已通知。
export type PendingNotice=Notice|{kind:'egress';message_id:'model.egress';goal_id:'';text:string}
export async function deliverNotices(pending:PendingNotice[],windows:{focused:boolean;conversation?:string}[],
  allowed:()=>Promise<boolean>,claim:(n:PendingNotice,visible:boolean)=>Promise<boolean>,notify:(n:PendingNotice)=>void){
  let granted:boolean|undefined
  for(const n of pending){
    const visible=n.kind!=='egress'&&showingConversation(n.goal_id,windows)
    if(!visible&&!(granted??=await allowed()))continue
    if(await claim(n,visible)&&!visible)notify(n)
  }
  return granted===false
}
