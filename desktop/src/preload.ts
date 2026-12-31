import {reader} from './appearance-preload'
import { contextBridge, ipcRenderer, webFrame } from 'electron'
import type { WorkspaceAPI, Navigate } from './api'

// 面板的最小、最大宽度按窗口计，内容仍随页面一起缩放。
const scale = () => document.documentElement.style.setProperty('--page-scale', String(webFrame.getZoomFactor()))
window.addEventListener('DOMContentLoaded', scale, {once:true})
window.addEventListener('resize', scale)

const listen = <T>(channel: string, fn: (data: T) => void) => {
  const handler = (_event: Electron.IpcRendererEvent, value: T) => fn(value)
  ipcRenderer.on(channel, handler)
  return () => { ipcRenderer.removeListener(channel, handler) }
}
let pending: Navigate | undefined
let navigate: ((to: Navigate) => void) | undefined
listen<Navigate>('workspace:navigate', to => {
  if (navigate) navigate(to)
  else pending = to
})
const api: WorkspaceAPI = {
  ...reader('workspace'),
  ready:()=>ipcRenderer.invoke('workspace:ready',{}),
  editLook:patch=>ipcRenderer.invoke('workspace:editLook',patch),
  choosePicture:()=>ipcRenderer.invoke('workspace:choosePicture',{}),
  openResearch: (to = {}) => ipcRenderer.invoke('workspace:openResearch',to),
  identify: profile => ipcRenderer.invoke('workspace:identify',profile),
  openMonitor: (to = {}) => ipcRenderer.invoke('workspace:openMonitor',
    Object.keys(to).length?to:{restore:localStorage.getItem('e0.drawer.page')}),
  onDrawer: fn => listen('workspace:drawer',fn),
  drawerFrame: frame => ipcRenderer.invoke('workspace:drawerFrame',frame),
  system: () => ipcRenderer.invoke('workspace:system',{}),
  background: action => ipcRenderer.invoke('workspace:background',{action}),
  keepCode: (action,code) => ipcRenderer.invoke('workspace:keepCode',{action,code}),
  reveal: id => ipcRenderer.invoke('workspace:reveal',{id}),
  handoffs: p => ipcRenderer.invoke('workspace:read',{...p,kind:'handoffs'}),
  changes: p => ipcRenderer.invoke('workspace:read',{...p,kind:'changes'}),
  activity: p => ipcRenderer.invoke('workspace:read',{...p,kind:'activity'}),
  attempts: (task_id,goal_id) => ipcRenderer.invoke('workspace:read',{kind:'attempts',task_id,goal_id}),
  meter: () => ipcRenderer.invoke('workspace:read',{kind:'meter'}),
  checklist: task_id => ipcRenderer.invoke('workspace:read',{kind:'checklist',task_id}),
  flow: task_id => ipcRenderer.invoke('workspace:read',{kind:'flow',task_id}),
  read: p => ipcRenderer.invoke('workspace:read',p),
  subscribe: fn => listen('workspace:event',fn),
  onNavigate: fn => {
    navigate = fn
    if (pending) {
      fn(pending)
      pending = undefined
    }
    return () => { if (navigate === fn) navigate = undefined }
  },
  send: p => ipcRenderer.invoke('workspace:send',p),
  approval: id => ipcRenderer.invoke('workspace:approval',{id}),
  loginItem: action => ipcRenderer.invoke('workspace:loginItem',{action}),
  notifications: action => ipcRenderer.invoke('workspace:notifications',{action}),
  conversation: goal => ipcRenderer.invoke('workspace:conversation',{goal}),
  phone: (action,id) => ipcRenderer.invoke('workspace:phone',{action,id}),
  connectPhone: (login,host) => ipcRenderer.invoke('workspace:phoneSetup',{login,host}),
  confirm: p => ipcRenderer.invoke('workspace:confirm',p),
  reject: id => ipcRenderer.invoke('workspace:reject',{id}),
  propose: p => ipcRenderer.invoke('workspace:propose',p),
  control: p => ipcRenderer.invoke('workspace:control',p),
  openConfig: member_id => ipcRenderer.invoke('workspace:openConfig',{member_id}),
  config: member_id => ipcRenderer.invoke('workspace:config',{member_id}),
  saveConfig: p => ipcRenderer.invoke('workspace:saveConfig',p),
  login: provider => ipcRenderer.invoke('workspace:login',{provider}),
  models: (provider,force=false) => ipcRenderer.invoke('workspace:models',{provider,force}),
  setModel: p => ipcRenderer.invoke('workspace:setModel',p),
  stage: p => ipcRenderer.invoke('workspace:stage',p),
  discard: id => ipcRenderer.invoke('workspace:discard',{id}),
  analysis: (id,receipt) => ipcRenderer.invoke('workspace:analysis',{id,receipt}),
  media: id => ipcRenderer.invoke('workspace:media',{id}),
  download: id => ipcRenderer.invoke('workspace:download',{id}),
  chooseDirectory: () => ipcRenderer.invoke('workspace:chooseDirectory',{}),
  openArtifact: id => ipcRenderer.invoke('workspace:openArtifact',{id})
}
contextBridge.exposeInMainWorld('e0',api)
