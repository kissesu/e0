import { contextBridge, ipcRenderer } from 'electron'
import type { DiscussionAPI } from './monitor-api'

const discussion: DiscussionAPI = {
  init: () => ipcRenderer.invoke('discussion:init', {}),
  send: params => ipcRenderer.invoke('discussion:send', params),
  continue: params => ipcRenderer.invoke('discussion:continue', params),
  close: () => ipcRenderer.invoke('discussion:close', {}),
}
contextBridge.exposeInMainWorld('discussion', discussion)
