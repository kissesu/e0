import { app, clipboard, dialog, type BrowserWindow } from 'electron'
import { basename, dirname, join } from 'node:path'
import { readFile, realpath, writeFile } from 'node:fs/promises'
import type { Service } from './client'
import type { ApprovalStatus, DesktopStatus, View } from './api'
import { device } from './presence'

export async function transfer(directory:string) {
  try {
    const marker=JSON.parse(await readFile(join(directory,'upgrade.json'),'utf8'))
    const step=String(marker.step)
    const index=({preparing:0,draining:0,waiting:0,stopping:1,exchanging:1,starting:2,
      reverting:1,restoring:2,confirmed:3,reverted:3} as Record<string,number>)[step]
    if(typeof index!=='number')return
    // 只有进度和版本标识进入渲染进程。移交点和试运行材料留在后台。
    const build=(v:unknown)=>typeof v==='string'&&/^[a-z0-9._+-]{1,128}$/i.test(v)?v:undefined
    return {step:index,phase:step,previousBuild:build(marker.previous?.build),candidateBuild:build(marker.next?.build),
      reverting:['reverting','restoring','reverted'].includes(step)}
  } catch {return undefined}
}

export async function inspect(service:Service,status:DesktopStatus['status']):Promise<DesktopStatus> {
  const {directory,build}=service
  const progress=await transfer(directory)
  const result:DesktopStatus={directory,build,status:progress==null?status:'upgrading',...progress}
  if(status==='active'){
    const approval=await service.request<ApprovalStatus>('approval.status').catch(()=>undefined)
    if(approval)Object.assign(result,await device(service,approval.key.public_key))
  }
  return result
}

// 仅由一次显示面板中的显式操作调用。恢复码不经业务 RPC、日志、历史记录或广播。
export async function keepCode(w:BrowserWindow,service:Service,action:unknown,code:unknown) {
  if(typeof code!=='string'||!/^[A-F0-9]{8}(-[A-F0-9]{8}){5}$/.test(code))throw new Error('恢复码格式无效')
  if(action==='copy'){
    await clipboard.writeText(code)
    setTimeout(()=>{
      void clipboard.readText().then(current=>current===code?clipboard.clear():undefined).catch(()=>undefined)
    },60_000).unref()
    return true
  }
  if(action!=='save')throw new Error('请选择恢复码的保存方式')
  const chosen=await dialog.showSaveDialog(w,{title:'将恢复码另存到私人位置',defaultPath:'e0 Next 恢复码.txt',
    filters:[{name:'纯文本',extensions:['txt']}]})
  if(chosen.canceled||!chosen.filePath)return false
  const view=await service.request<View>('view.read',{scope:'workspace'})
  const excluded=[service.directory,app.getAppPath(),...view.default_grant.roots,
    ...view.goals.flatMap(g=>g.grant.roots),view.approval?.policies.source.value.directory]
  const directory=await realpath(dirname(chosen.filePath))
  for(const entry of excluded) {
    if(!entry)continue
    const root=await realpath(entry).catch(()=>entry)
    const parent=directory.normalize('NFD').toLowerCase()+'/'
    if(parent.startsWith(root.normalize('NFD').toLowerCase().replace(/\/$/,'')+'/'))
      throw new Error('请选用团队无法访问的私人目录')
  }
  try {
    await writeFile(join(directory,basename(chosen.filePath)),code+'\n',{flag:'wx',mode:0o600})
  }catch{throw new Error('请选用可写的私人目录和新的文件名')}
  return true
}
