import {reader} from './appearance-preload'
import { contextBridge, ipcRenderer } from 'electron'
import type { ResearchAPI, ResearchNavigate } from './research-api'

let pending: ResearchNavigate | undefined
let navigate: ((target: ResearchNavigate) => void) | undefined
ipcRenderer.on('research:navigate', (_event, target: ResearchNavigate) => {
  if (navigate) navigate(target)
  else pending = target
})

const research: ResearchAPI = {
  ...reader('research'),
  close: () => ipcRenderer.invoke('research:close',{}),
  query: (target = {}) => ipcRenderer.invoke('research:query',target),
  openMonitor: (target = {}) => ipcRenderer.invoke('research:openMonitor',target),
  toCore: target => ipcRenderer.invoke('research:toCore',target),
  onNavigate: listener => {
    navigate = listener
    if (pending) {
      listener(pending)
      pending = undefined
    }
    return () => { if (navigate === listener) navigate = undefined }
  },
}
contextBridge.exposeInMainWorld('research', research)
