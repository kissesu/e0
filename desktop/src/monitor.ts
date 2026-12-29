import type { PersonalAppearance } from './appearance'
import { app, BrowserWindow, ipcMain, WebContentsView } from 'electron'
import type { IpcMainInvokeEvent, WebContents, WebPreferences } from 'electron'
import { join } from 'node:path'
import type { Service } from './client'
import { fitWindow, testing } from './presentation'
import type { MonitorNavigate } from './monitor-api'

type Params = Record<string, unknown>
type Destination = {goal_id: string; references: string[]; draft?:string; name?:string; labels?:Record<string,string>}

export function isolated(name: 'monitor' | 'research'): WebPreferences {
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
  if (p.page === 'network' || p.page === 'groups' || p.page === 'board' || p.page === 'abilities' || p.page === 'versions') to.page = p.page
  for (const key of ['goal_id','task_id','event_id','group_id','ability_id'] as const) {
    if (p[key] !== undefined) to[key] = id(p[key])
  }
  return to
}
// 一个工作区只持有自己的观测视图。渲染进程隔离，始终按主框架身份校验 IPC。
interface Panel {
  owner:BrowserWindow
  view:WebContentsView
  route:MonitorNavigate
  ready:boolean
  active:boolean
  waiting:boolean
  frame?:{y:number;height:number}
}

// 页面按 CSS 像素报告抽屉，原生子视图的位置和大小使用窗口坐标。
function placePanel({owner,view,frame}:Panel) {
  if(!frame)return
  const [width,height]=owner.getContentSize()
  const scale=owner.webContents.getZoomFactor()
  const min=Math.round(80*scale)
  const y=Math.max(min,Math.min(height,Math.round(frame.y*scale)))
  const h=Math.max(1,Math.min(height-min,Math.round((frame.y+frame.height)*scale)-y))
  view.setBounds({x:0,y,width,height:h})
}

export class Monitor {
  private panels=new Map<BrowserWindow,Panel>()
  private profile: {name:string;color:number;image?:string}={name:'人类',color:0}

  refreshMeter() {
    for(const {view} of this.panels.values()) {
      if(!view.webContents.isDestroyed())view.webContents.send('monitor:meter')
    }
  }

  identify(p:Params) {
    const name=typeof p.name==='string'?p.name.trim().slice(0,12):''
    const image=typeof p.image==='string'&&p.image.length<512_000&&/^data:image\/jpeg;base64,[A-Za-z0-9+/=]+$/.test(p.image)?p.image:undefined
    this.profile={name:name||'人类',color:typeof p.color==='number'&&Number.isInteger(p.color)?p.color:0,image}
  }

  constructor(service: Service, private page: string, appearance:PersonalAppearance, openResearch: (p: Params) => void) {
    const bind=(name:string,operation:(params:Params,panel:Panel)=>unknown)=>{
      ipcMain.handle('monitor:'+name,(event,params)=>{
        const panel=[...this.panels.values()].find(v=>v.view.webContents===event.sender)
        if(!panel||panel.owner.isDestroyed())throw new Error('观测视图已关闭')
        checkSender(event,panel.view.webContents,page)
        if(!params||typeof params!=='object'||Array.isArray(params))throw new Error('参数无效')
        return operation(params,panel)
      })
    }
    bind('context',(_p,panel)=>{
      const pid=panel.view.webContents.getOSProcessId()
      const info=app.getAppMetrics().find(row=>row.pid===pid)
      return {profile:this.profile,cpu:info?.cpu.percentCPUUsage,memory:info?.memory.workingSetSize}
    })
    bind('drawer',(p,panel)=>{
      if(p.close===true)panel.owner.webContents.send('workspace:drawer',{kind:'hide'})
      else {
        const page=navigation(p).page
        if(!page)throw new Error('未知的观测页面')
        panel.owner.webContents.send('workspace:drawer',{kind:'page',page})
        panel.ready=true
        this.reveal(panel)
      }
    })
    bind('appearance',(_p,panel)=>appearance.read(panel.view.webContents))
    bind('openResearch',openResearch)
    bind('researchLinks',() => service.request('view.read',{scope:'research',links:true}))
    bind('query', p => {
      if (typeof p.kind !== 'string') throw new Error('缺少查询类型')
      // 停机中仍会响应 status。固定查一次无引用的总对话定位，不读正文或拉起宿主。
      if (p.kind === 'business') return service.request<Destination>('view.read',{
        scope:'discussion',goal_id:'',references:[],
      }).then(answer => answer.goal_id === '' && answer.references?.length === 0, () => false)
      return service.request('view.read',{...p,scope:'monitor'})
    })
    bind('subscribe', p => {
      if (!Number.isSafeInteger(p.cursor) || typeof p.dataset !== 'string' ||
          (p.note_cursor !== undefined && !Number.isSafeInteger(p.note_cursor))) throw new Error('无效的监控位置')
      return service.request('events.subscribe',{
        scope:'monitor',dataset:p.dataset,cursor:p.cursor,note_cursor:p.note_cursor,
        disconnected_since:Number.isSafeInteger(p.disconnected_since)?p.disconnected_since:undefined,
      })
    })
    bind('annotate', p => {
      if (!['note','correction'].includes(String(p.kind)) || typeof p.text !== 'string') throw new Error('标注无效')
      return service.request('monitor.annotate',{
        request_id:id(p.request_id),event_id:id(p.event_id),kind:p.kind,text:p.text,
      })
    })
    bind('toCore',async (p,panel)=>{
      const goal_id=id(p.goal_id)
      const references=list(p.references??[])
      const owner=panel.owner
      if(!p.discuss&&!references.length) {
        owner.webContents.send('workspace:drawer',{kind:'hide'})
        owner.webContents.send('workspace:navigate',{goal_id,message_id:p.message_id===undefined?undefined:id(p.message_id)})
        return
      }
      const target=await service.request<Destination>('view.read',{scope:'discussion',goal_id,references})
      if(!panel.active||this.panels.get(owner)!==panel)return
      if(p.discuss!==true){
        owner.webContents.send('workspace:drawer',{kind:'hide'})
        owner.webContents.send('workspace:navigate',{goal_id,references:target.references})
        return
      }
      // 以透明的真实内容快照占位，工作区输入框才可位于原生子视图上方。观测端没有任何发送通道。
      const image=await panel.view.webContents.capturePage()
      if(!panel.active||this.panels.get(owner)!==panel)return
      owner.webContents.send('workspace:drawer',{kind:'discuss',image:image.toDataURL(),
        destination:{...target,draft:typeof p.draft==='string'?p.draft.slice(0,4096):undefined}})
    })
  }

  private reveal(panel:Panel){
    if(!panel.waiting||panel.owner.isDestroyed()||this.panels.get(panel.owner)!==panel)return
    panel.waiting=false
    panel.owner.webContents.send('workspace:drawer',{kind:'show'})
  }

  open(owner:BrowserWindow,input:Params) {
    const route=navigation(input)
    const previous=this.panels.get(owner)
    if(previous) {
      if(Object.keys(route).length){
        previous.route=route
        if(!previous.view.webContents.isLoadingMainFrame())previous.view.webContents.send('monitor:navigate',route)
      }
      previous.waiting=true
      if(previous.ready)this.reveal(previous)
      return
    }
    if(!Object.keys(route).length&&input.restore)route.page=navigation({page:input.restore}).page
    const view=new WebContentsView({webPreferences:isolated('monitor')})
    const panel:Panel={owner,view,route,active:false,ready:false,waiting:true}
    this.panels.set(owner,panel)
    const contents=view.webContents
    fitWindow(owner,contents)
    const resize=()=>placePanel(panel)
    owner.on('resize',resize)
    restrictPage(contents)
    const [width,height]=owner.getContentSize()
    view.setBackgroundColor('#00000000')
    view.setBounds({x:0,y:height,width,height:Math.max(1,Math.round(height*.78-20*contents.getZoomFactor()))})
    owner.contentView.addChildView(view)
    view.setVisible(false)
    const release=()=>{
      if(this.panels.get(owner)!==panel)return
      this.panels.delete(owner)
      owner.off('resize',resize)
      owner.off('closed',release)
      if(!owner.isDestroyed()){
        owner.webContents.off('did-start-navigation',release)
        owner.contentView.removeChildView(view)
        owner.webContents.send('workspace:drawer',{kind:'hide'})
      }
      if(!contents.isDestroyed())contents.close()
    }
    owner.once('closed',release)
    owner.webContents.once('did-start-navigation',release)
    contents.once('render-process-gone',release)
    contents.once('destroyed',release)
    contents.on('did-finish-load',()=>{
      if(!contents.isDestroyed())contents.send('monitor:navigate',panel.route)
      // 宿主不可用时也让人看到连接状态和重试入口。
      setTimeout(()=>{panel.ready=true;this.reveal(panel)},1100).unref()
    })
    return contents.loadURL(this.page).catch(error=>{release();throw error})
  }

  position(owner:BrowserWindow,p:Params){
    const panel=this.panels.get(owner)
    if(!panel)return
    const {view}=panel
    if(p.visible!==true){
      panel.active=false
      panel.waiting=false
      view.setVisible(false)
      if(!testing)owner.webContents.focus()
      return
    }
    if(!Number.isFinite(p.y)||!Number.isFinite(p.height))throw new Error('抽屉位置无效')
    panel.frame={y:Number(p.y),height:Number(p.height)}
    placePanel(panel)
    if(!panel.active){
      view.setVisible(true)
      panel.active=true
      if(!testing)view.webContents.focus()
    }
  }
}
