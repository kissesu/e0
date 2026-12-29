import { existsSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import type { App } from 'electron'
import type { LoginStatus } from './api'

const agent={type:'agentService',serviceName:'local.e0.guard.plist'} as const

// Electron 在 macOS 13 以上按 agentService 调用 SMAppService。首次运行后以系统状态为准，
// 用户从「登录项」移除的服务不能在下一次打开窗口时又被登记。
export function loginItem(app:Pick<App,'isPackaged'|'getLoginItemSettings'|'setLoginItemSettings'>,
  profile:string,enabled?:boolean):LoginStatus{
  if(!app.isPackaged||process.env.CFFIXED_USER_HOME)return 'development'
  const seen=join(profile,'login-agent')
  const status=()=>app.getLoginItemSettings(agent).status
  const initial=status()
  if(enabled===undefined&&existsSync(seen))return initial
  // macOS 首次查询尚无系统记录的代理也可能返回 not-found。登记后再判断是否缺失。
  if(enabled!==undefined||initial==='not-registered'||initial==='not-found'){
    app.setLoginItemSettings({...agent,openAtLogin:enabled??true})
  }
  const result=status()
  if(enabled===false?result!=='not-registered':result==='not-found'||result==='not-registered')
    throw new Error('无法更新登录启动项。请在「系统设置 → 通用 → 登录项」中检查 e0。')
  writeFileSync(seen,'1',{mode:0o600})
  return result
}

export function awayFromMac(idle:string,openWindows:number){
  return !openWindows||idle==='locked'||idle==='idle'
}
export function showingConversation(goal:string,windows:{focused:boolean;conversation?:string}[]){
  return windows.some(w=>w.focused&&w.conversation===goal)
}
