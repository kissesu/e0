import { contextBridge, ipcRenderer } from 'electron'
import type { WorkspaceAPI } from './api'

const listen = <T>(channel: string, fn: (data: T) => void) => {
  const handler = (_event: Electron.IpcRendererEvent, value: T) => fn(value)
  ipcRenderer.on(channel, handler)
  return () => { ipcRenderer.removeListener(channel, handler) }
}
const api: WorkspaceAPI = {
  read: p => ipcRenderer.invoke('workspace:read',p),
  subscribe: fn => listen('workspace:event',fn),
  onNavigate: fn => listen('workspace:navigate',fn),
  send: p => ipcRenderer.invoke('workspace:send',p),
  control: p => ipcRenderer.invoke('workspace:control',p),
  config: member_id => ipcRenderer.invoke('workspace:config',{member_id}),
  saveConfig: p => ipcRenderer.invoke('workspace:saveConfig',p),
  models: provider => ipcRenderer.invoke('workspace:models',{provider}),
  setModel: p => ipcRenderer.invoke('workspace:setModel',p),
  stage: p => ipcRenderer.invoke('workspace:stage',p),
  discard: id => ipcRenderer.invoke('workspace:discard',{id}),
  media: id => ipcRenderer.invoke('workspace:media',{id}),
  download: id => ipcRenderer.invoke('workspace:download',{id}),
  chooseDirectory: () => ipcRenderer.invoke('workspace:chooseDirectory',{}),
  openArtifact: id => ipcRenderer.invoke('workspace:openArtifact',{id})
}
contextBridge.exposeInMainWorld('e0',api)
