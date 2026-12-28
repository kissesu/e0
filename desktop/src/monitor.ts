import { app, BrowserWindow, ipcMain, WebContentsView } from 'electron'
import type { IpcMainInvokeEvent, WebContents, WebPreferences } from 'electron'
import { join } from 'node:path'
import type { Service } from './client'
import { present, testing } from './presentation'
import type { Navigate } from './api'
import type { DiscussionDraft, MonitorNavigate } from './monitor-api'

type Params = Record<string, unknown>
type Destination = {goal_id: string; references: string[]; draft?:string; name?:string; labels?:Record<string,string>}
type Discussion = Destination & {view: WebContentsView; sending: boolean}
type Operation = (params: Params) => unknown

export function isolated(name: 'monitor' | 'discussion' | 'research'): WebPreferences {
  return {
    preload:join(__dirname, name + '-preload.cjs'), partition:'e0-' + name,
    sandbox:true, contextIsolation:true, nodeIntegration:false, webSecurity:true,
    webviewTag:false, spellcheck:false, backgroundThrottling:!testing,
  }
}

export function restrictPage(contents: WebContents) {
  contents.setWindowOpenHandler(() => ({action:'deny'}))
  contents.on('will-navigate', event => event.preventDefault())
  contents.on('will-attach-webview', event => event.preventDefault())
  contents.session.setPermissionRequestHandler((_web,_permission,callback) => callback(false))
  contents.session.setPermissionCheckHandler(() => false)
}

export function checkSender(event: IpcMainInvokeEvent, contents: WebContents | undefined, page: string) {
  if (!contents || contents.isDestroyed() || event.sender !== contents ||
      event.senderFrame !== contents.mainFrame || event.senderFrame.url !== page)
    throw new Error('窗口来源不符')
}

function id(value: unknown): string {
  if (typeof value !== 'string' || /[\r\n\x00]/.test(value)) throw new Error('对象编号无效')
  return value
}
function list(input: unknown): string[] {
  if (!Array.isArray(input)) throw new Error('引用应为一组对象编号')
  return [...new Set(input.map(id))]
}
function navigation(p: Params): MonitorNavigate {
  const to: MonitorNavigate = {}
  if (p.page === 'groups' || p.page === 'board' || p.page === 'abilities' || p.page === 'versions') to.page = p.page
  for (const key of ['goal_id','task_id','event_id','group_id','ability_id'] as const) {
    if (p[key] !== undefined) to[key] = id(p[key])
  }
  return to
}
function compose(params: Params, opened: Discussion): DiscussionDraft {
  const references = list(params.references)
  if (references.some(key => !opened.references.includes(key))) throw new Error('引用不在本次讨论内')
  if (typeof params.text !== 'string') throw new Error('请输入消息')
  return {text:params.text, references}
}

// 观测与 F1 分开注册、分开校验。消息正文永远来自人类正在编辑的工作区弹层。
export class Monitor {
  private window?: BrowserWindow
  private discussion?: Discussion
  private route: MonitorNavigate = {}
  private profile: {name:string;color:number;image?:string}={name:'人类',color:0}

  identify(p:Params) {
    const name=typeof p.name==='string'?p.name.trim().slice(0,12):''
    const image=typeof p.image==='string'&&p.image.length<512_000&&/^data:image\/jpeg;base64,[A-Za-z0-9+/=]+$/.test(p.image)?p.image:undefined
    this.profile={name:name||'人类',color:typeof p.color==='number'&&Number.isInteger(p.color)?p.color:0,image}
  }

  constructor(service: Service, private page: string, private locate: (to: Navigate) => void, openResearch: (p: Params) => void) {
    const bind = (scope:'monitor'|'discussion', name:string, operation:Operation) => {
      ipcMain.handle(scope + ':' + name, (event, params) => {
        const contents = scope === 'monitor' ? this.window?.webContents : this.discussion?.view.webContents
        checkSender(event, contents, page)
        if (!params || typeof params !== 'object' || Array.isArray(params)) throw new Error('参数无效')
        return operation(params)
      })
    }

    bind('monitor','context',()=>{
      const pid=this.window!.webContents.getOSProcessId()
      const info=app.getAppMetrics().find(row=>row.pid===pid)
      return {profile:this.profile,cpu:info?.cpu.percentCPUUsage,memory:info?.memory.workingSetSize}
    })
    bind('monitor','openResearch',openResearch)
    bind('monitor','researchLinks',() => service.request('view.read',{scope:'research',links:true}))
    bind('monitor','query', p => {
      if (typeof p.kind !== 'string') throw new Error('缺少查询类型')
      // 停机中仍会响应 status。固定查一次无引用的总对话定位，不读正文或拉起后台。
      if (p.kind === 'business') return service.request<Destination>('view.read',{
        scope:'discussion',goal_id:'',references:[],
      }).then(answer => answer.goal_id === '' && answer.references?.length === 0, () => false)
      return service.request('view.read',{...p,scope:'monitor'})
    })
    bind('monitor','subscribe', p => {
      if (!Number.isSafeInteger(p.cursor) || typeof p.dataset !== 'string' ||
          (p.note_cursor !== undefined && !Number.isSafeInteger(p.note_cursor))) throw new Error('无效的监控位置')
      return service.request('events.subscribe',{
        scope:'monitor',dataset:p.dataset,cursor:p.cursor,note_cursor:p.note_cursor,
        disconnected_since:Number.isSafeInteger(p.disconnected_since)?p.disconnected_since:undefined,
      })
    })
    bind('monitor','annotate', p => {
      if (!['note','correction'].includes(String(p.kind)) || typeof p.text !== 'string') throw new Error('标注无效')
      return service.request('monitor.annotate',{
        request_id:id(p.request_id),event_id:id(p.event_id),kind:p.kind,text:p.text,
      })
    })
    bind('monitor','toCore', async p => {
      const w = this.window!
      const goal_id = id(p.goal_id)
      const references = list(p.references ?? [])
      if (!p.discuss && !references.length) {
        this.locate({goal_id,message_id:p.message_id === undefined ? undefined : id(p.message_id)})
        return
      }
      const target = await service.request<Destination>('view.read',{scope:'discussion',goal_id,references})
      if (w !== this.window || w.isDestroyed()) return
      if (p.discuss === true) this.discuss(w,{...target,draft:typeof p.draft==='string'?p.draft.slice(0,4096):undefined})
      else this.locate({goal_id,references:target.references})
    })
    bind('discussion','init', () => {
      const {goal_id,references,name,draft,labels} = this.discussion!
      return {goal_id,references,name,draft,labels}
    })
    bind('discussion','send', async p => {
      const draft = this.discussion!
      if (draft.sending) throw new Error('消息正在发送')
      const input = compose(p,draft)
      draft.sending = true
      try {
        return await service.request('message.send',{
          ...input,goal_id:draft.goal_id,request_id:id(p.request_id),media:[],
        })
      } finally { draft.sending = false }
    })
    bind('discussion','continue', p => {
      const draft = this.discussion!
      const {text,references} = compose(p,draft)
      this.locate({goal_id:draft.goal_id,references,draft:text})
      this.dismiss()
    })
    bind('discussion','close', () => this.dismiss())
  }

  open(input: Params) {
    this.route = navigation(input)
    const previous = this.window
    if (previous && !previous.isDestroyed()) {
      if (previous.isMinimized()) previous.restore()
      present(previous,true)
      if (!previous.webContents.isLoadingMainFrame()) previous.webContents.send('monitor:navigate',this.route)
      return
    }
    const w = new BrowserWindow({
      title:'e0 Next · 观测区',width:1440,height:900,minWidth:720,minHeight:540,useContentSize:true,
      backgroundColor:'#f6f8fc',show:false,titleBarStyle:'hidden',trafficLightPosition:{x:22,y:22},webPreferences:isolated('monitor'),
    })
    this.window = w
    restrictPage(w.webContents)
    w.webContents.on('did-finish-load', () => {
      if (w.isDestroyed()) return
      present(w)
      w.webContents.send('monitor:navigate',this.route)
    })
    w.on('resize', () => this.position())
    w.on('closed', () => {
      this.dismiss()
      if (this.window === w) this.window = undefined
    })
    void w.loadURL(this.page)
  }

  private position() {
    if (!this.discussion || !this.window || this.window.isDestroyed()) return
    const [width,height] = this.window.getContentSize()
    this.discussion.view.setBounds({
      x:Math.max(0,Math.floor(width/2)-360),y:Math.max(0,height-386),width:Math.min(width,720),height:Math.min(height,386),
    })
  }

  private discuss(w: BrowserWindow, target: Destination) {
    if (this.discussion) {
      if (!testing) this.discussion.view.webContents.focus()
      return
    }
    const view = new WebContentsView({webPreferences:isolated('discussion')})
    this.discussion = {...target,view,sending:false}
    restrictPage(view.webContents)
    view.setBackgroundColor('#00000000')
    w.contentView.addChildView(view)
    this.position()
    view.webContents.once('did-finish-load', () => {
      if (!testing && this.discussion?.view === view) view.webContents.focus()
    })
    void view.webContents.loadURL(this.page)
  }

  private dismiss() {
    const draft = this.discussion
    if (!draft) return
    this.discussion = undefined
    if (this.window && !this.window.isDestroyed()) this.window.contentView.removeChildView(draft.view)
    if (!draft.view.webContents.isDestroyed()) draft.view.webContents.close()
  }
}
