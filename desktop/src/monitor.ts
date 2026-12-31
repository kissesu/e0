import type { PersonalAppearance } from './appearance'
import { app, BrowserWindow, ipcMain, WebContentsView } from 'electron'
import type { IpcMainInvokeEvent, WebContents, WebPreferences } from 'electron'
import { join } from 'node:path'
import type { Service } from './client'
import { fitWindow, testing } from './presentation'
import type { MonitorNavigate } from './monitor-api'
import type { ResearchNavigate } from './research-api'
import { researchNavigation, researchReader } from './research'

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
  if(typeof p.entry==='string')to.entry=p.entry
  if (p.page === 'network' || p.page === 'groups' || p.page === 'board' || p.page === 'abilities' || p.page === 'versions') to.page = p.page
  for (const key of ['goal_id','task_id','event_id','group_id','ability_id'] as const) {
    if (p[key] !== undefined) to[key] = id(p[key])
  }
  return to
}
// 同一工作区的两个抽屉页面各有独立的渲染进程、预加载脚本和 IPC 权限。
type Mode='monitor'|'research'
interface Panel {
  owner:BrowserWindow
  view:WebContentsView
  mode:Mode
  label?:string
  route:MonitorNavigate|ResearchNavigate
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
  // 缩放后 innerHeight 会丢失小数。底边至少贴住原生窗口，下滑时仍可移出窗口。
  const bottom=Math.max(height,Math.round((frame.y+frame.height)*scale))
  const h=Math.max(1,Math.min(height-min,bottom-y))
  view.setBounds({x:0,y,width,height:h})
}

export class Monitor {
  private panels=new Map<BrowserWindow,Panel>()
  private views=new Set<Panel>()
  private profile: {name:string;color:number;image?:string}={name:'e0',color:0}

  refreshMeter() {
    for(const {view,mode} of this.views) {
      if(mode==='monitor'&&!view.webContents.isDestroyed())view.webContents.send('monitor:meter')
    }
  }

  identify(p:Params) {
    const name=typeof p.name==='string'?Array.from(p.name.trim()).slice(0,12).join(''):''
    const image=typeof p.image==='string'&&p.image.length<512_000&&/^data:image\/jpeg;base64,[A-Za-z0-9+/=]+$/.test(p.image)?p.image:undefined
    this.profile={name:name||'e0',color:typeof p.color==='number'&&Number.isInteger(p.color)?p.color:0,image}
  }

  constructor(service: Service, private page: string, appearance:PersonalAppearance) {
    const bind=(name:string,operation:(params:Params,panel:Panel)=>unknown,mode:Mode='monitor')=>{
      ipcMain.handle(mode+':'+name,(event,params)=>{
        const panel=[...this.views].find(v=>v.mode===mode&&v.view.webContents===event.sender)
        if(!panel||panel.owner.isDestroyed())throw new Error('抽屉视图已关闭')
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
      if(p.close===true)panel.owner.webContents.send('workspace:drawer',{kind:'hide',visit:typeof p.visit==='string'?p.visit:undefined})
      else {
        const page=navigation(p).page
        if(!page)throw new Error('未知的团队页面')
        if(typeof p.label==='string')panel.label=p.label
        panel.owner.webContents.send('workspace:drawer',{kind:'page',page})
        panel.ready=true
        this.reveal(panel)
      }
    })
    for(const mode of ['monitor','research'] as const)bind('appearance',(_p,panel)=>appearance.read(panel.view.webContents),mode)
    bind('openResearch',(p,{owner,label})=>this.show(owner,'research',{...researchNavigation(p),fromTeam:label||'团队'}))
    bind('query',researchReader(service),'research')
    bind('openMonitor',(p,{owner})=>this.open(owner,p),'research')
    bind('close',(_p,{owner})=>owner.webContents.send('workspace:drawer',{kind:'hide'}),'research')
    const toWorkspace=(p:Record<string,unknown>,{owner}:Panel)=>{
      const goal_id=id(p.goal_id)
      if(p.card===true){
        owner.webContents.send('workspace:drawer',{kind:'hide',visit:{goal_id}})
        return
      }
      owner.webContents.send('workspace:drawer',{kind:'hide'})
      owner.webContents.send('workspace:navigate',{goal_id,message_id:p.message_id===undefined?undefined:id(p.message_id)})
    }
    bind('toCore',toWorkspace,'research')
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
      const references=list(p.references??[])
      if(!p.discuss&&!references.length)return toWorkspace(p,panel)
      const goal_id=id(p.goal_id)
      const owner=panel.owner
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
    if(!panel.waiting||panel.owner.isDestroyed()||!this.views.has(panel))return
    panel.waiting=false
    const {owner,mode}=panel
    const current=this.panels.get(owner)
    if(current!==panel){
      this.panels.set(owner,panel)
      if(current?.active){
        current.view.setVisible(false)
        current.active=false
        this.position(owner,{visible:true,...current.frame})
      }
    }
    owner.webContents.send('workspace:drawer',{kind:'show',mode})
  }

  open(owner:BrowserWindow,input:Params) {
    const route=navigation(input)
    const restore=!Object.keys(route).length&&input.restore?navigation({page:input.restore}):{}
    return this.show(owner,'monitor',route,restore)
  }

  openResearch(owner:BrowserWindow,input:Params) {
    return this.show(owner,'research',researchNavigation(input))
  }

  private show(owner:BrowserWindow,mode:Mode,route:Panel['route'],restore:MonitorNavigate={}) {
    let previous:Panel|undefined
    for(const item of this.views)if(item.owner===owner){
      item.waiting=false
      if(item.mode===mode)previous=item
    }
    if(previous) {
      if(mode==='research'||Object.keys(route).length){
        previous.route=route
        if(!previous.view.webContents.isLoadingMainFrame())previous.view.webContents.send(mode+':navigate',route)
      }
      previous.waiting=true
      if(previous.ready)this.reveal(previous)
      return
    }
    const view=new WebContentsView({webPreferences:isolated(mode)})
    const panel:Panel={owner,view,mode,route:{...restore,...route},active:false,ready:false,waiting:true}
    this.views.add(panel)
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
      if(!this.views.delete(panel))return
      const selected=this.panels.get(owner)===panel
      if(selected)this.panels.delete(owner)
      owner.off('resize',resize)
      owner.off('closed',release)
      if(!owner.isDestroyed()){
        owner.webContents.off('did-start-navigation',release)
        owner.contentView.removeChildView(view)
        if(selected)owner.webContents.send('workspace:drawer',{kind:'hide'})
      }
      if(!contents.isDestroyed())contents.close()
    }
    owner.once('closed',release)
    owner.webContents.once('did-start-navigation',release)
    contents.once('render-process-gone',release)
    contents.once('destroyed',release)
    contents.on('did-finish-load',()=>{
      if(!contents.isDestroyed())contents.send(mode+':navigate',panel.route)
      if(mode==='research'){panel.ready=true;this.reveal(panel);return}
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
