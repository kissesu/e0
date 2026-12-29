import {reader} from './appearance-preload'
import { contextBridge, ipcRenderer } from 'electron'
import type { MonitorAPI, MonitorCursor, MonitorHead, MonitorNavigate, MonitorQuery } from './monitor-api'

// 首屏的定位可以早于 React 订阅。只在当前窗口暂存最后一次未消费的导航。
let pending: MonitorNavigate | undefined
let target: ((to: MonitorNavigate) => void) | undefined
ipcRenderer.on('monitor:navigate', (_event, to: MonitorNavigate) => {
  if (target) target(to)
  else pending = to
})

// 只让渲染进程重读已有的只读查询，不传用量或工作区操作接口。
ipcRenderer.on('monitor:meter',()=>window.dispatchEvent(new Event('meter-updated')))

const monitor: MonitorAPI = {
  ...reader('monitor'),
  drawer: p => ipcRenderer.invoke('monitor:drawer',p),
  context: () => ipcRenderer.invoke('monitor:context',{}),
  openResearch: (to = {}) => ipcRenderer.invoke('monitor:openResearch',to),
  researchLinks: () => ipcRenderer.invoke('monitor:researchLinks',{}),
  query: (params: MonitorQuery | { kind: 'business' }) => ipcRenderer.invoke('monitor:query', params),
  annotate: params => ipcRenderer.invoke('monitor:annotate', params),
  toCore: params => ipcRenderer.invoke('monitor:toCore', params),
  onNavigate: listener => {
    target = listener
    if (pending) {
      listener(pending)
      pending = undefined
    }
    return () => { if (target === listener) target = undefined }
  },
  subscribe: (start, listener) => {
    let active = true
    let since = start.disconnected_since
    let cursor: MonitorCursor = {dataset:start.dataset, cursor:start.cursor, note_cursor:start.note_cursor}
    const poll = async () => {
      while (active) {
        let result: MonitorHead
        try {
          result = await ipcRenderer.invoke('monitor:subscribe', since ? {...cursor,disconnected_since:since} : cursor)
        } catch {
          if (active && !since) {
            since = Date.now()
            listener({disconnected_since:since})
          }
          await new Promise(resolve => setTimeout(resolve, 850))
          continue
        }
        if (!active) return
        since = undefined
        cursor = {dataset:result.dataset, cursor:result.cursor, note_cursor:result.note_cursor}
        listener(result)
      }
    }
    void poll()
    return () => { active = false }
  },
}
contextBridge.exposeInMainWorld('monitor', monitor)
