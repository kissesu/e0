import { BrowserWindow, ipcMain } from 'electron'
import type { Navigate } from './api'
import type { Service } from './client'
import type { ResearchNavigate } from './research-api'
import { checkSender, isolated, restrictPage } from './monitor'
import { present } from './presentation'

type Params = Record<string, unknown>
function text(value: unknown) {
  if (typeof value !== 'string' || /[\r\n\x00]/.test(value)) throw new Error('研究对象无效')
  return value
}

function navigation(p: Params): ResearchNavigate {
  const target: ResearchNavigate = {}
  if (p.page === 'compare' || p.page === 'rounds' || p.page === 'domains' || p.page === 'conditions') target.page = p.page
  for (const key of ['study_id','experiment_id','domain'] as const) {
    if (p[key] !== undefined) target[key] = text(p[key])
  }
  if (typeof p.round === 'number' && Number.isSafeInteger(p.round) && p.round > 0) target.round = p.round
  return target
}

// 研究窗口没有发消息、改授权、发布结果或读实验目录的入口。
export class Research {
  private window?: BrowserWindow
  private route: ResearchNavigate = {}

  constructor(service: Service, private page: string, locate: (to: Navigate) => void, monitor: (to: Params) => void) {
    function bind(owner: Research, name: string, fn: (p: Params) => unknown) {
      ipcMain.handle('research:' + name, (ev,p) => {
        checkSender(ev,owner.window?.webContents,page)
        if (!p || typeof p !== 'object' || Array.isArray(p)) throw new Error('参数无效')
        return fn(p)
      })
    }
    bind(this,'query',p=>service.request('view.read',{scope:'research',study_id:navigation(p).study_id}))
    bind(this,'openMonitor',monitor)
    bind(this,'toCore',p=>locate({project_id:text(p.project_id),
      message_id:p.message_id===undefined ? undefined : text(p.message_id)}))
  }

  open(input: Params) {
    this.route = navigation(input)
    const previous = this.window
    if (previous && !previous.isDestroyed()) {
      if (previous.isMinimized()) previous.restore()
      present(previous,true)
      if (!previous.webContents.isLoadingMainFrame()) previous.webContents.send('research:navigate',this.route)
      return
    }
    const w = new BrowserWindow({
      title:'e0 Next · 研究',width:1440,height:900,minWidth:720,minHeight:540,useContentSize:true,
      backgroundColor:'#f6f8fc',show:false,webPreferences:isolated('research'),
    })
    this.window = w
    restrictPage(w.webContents)
    w.webContents.on('did-finish-load', () => {
      if (w.isDestroyed()) return
      present(w)
      w.webContents.send('research:navigate',this.route)
    })
    w.on('closed', () => { if (this.window === w) this.window = undefined })
    void w.loadURL(this.page)
  }
}
