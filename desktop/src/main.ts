import { app, BrowserWindow, dialog, ipcMain, Notification, powerMonitor, shell, Menu, nativeTheme, screen, type Rectangle } from 'electron'
import { basename, join, resolve } from 'node:path'
import { randomUUID } from 'node:crypto'
import { spawn } from 'node:child_process'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { realpath, writeFile } from 'node:fs/promises'
import { pathToFileURL } from 'node:url'
import { setTimeout as delay } from 'node:timers/promises'
import type { Event, LoginAction, LoginStatus, Notice, Navigate, NotificationAccess } from './api'
import { awayFromMac, deliverNotices, loginItem, notificationAccess } from './background'
import { presence } from './presence'
import { inspect, keepCode, transfer } from './local'
import type { DesktopStatus } from './api'
import { Service } from './client'
import { Research } from './research'
import { Monitor, checkSender, restrictPage } from './monitor'
import { PersonalAppearance } from './appearance'
import { fitWindow, present, testing } from './presentation'

const directory = !app.isPackaged && process.env.E0_DATA_DIR
  ? resolve(process.env.E0_DATA_DIR) : join(app.getPath('appData'), 'e0')
const executable = app.isPackaged
  ? join(process.resourcesPath,'e0d') : join(__dirname,'../../e0d/target/debug/e0d')
const page = pathToFileURL(join(__dirname,'index.html')).href
const profile = join(directory,'desktop')
mkdirSync(profile,{recursive:true,mode:0o700})
app.setPath('userData',profile)
app.setPath('sessionData',profile)
app.setName('e0')
nativeTheme.themeSource='light'
let quitting=false
let background:DesktopStatus['status']='starting'
let loginState:LoginStatus='development'
async function updateLogin(action:LoginAction|'startup'){
  if(!app.isPackaged||process.env.CFFIXED_USER_HOME)return 'development'
  let next:LoginStatus
  try{next=await loginItem(profile,action)}
  catch(e){
    console.error('登录启动项操作失败',e)
    if(action==='settings')throw Error('无法打开系统设置。请进入「通用 → 登录项与扩展」。')
    if(action==='disable')throw Error('未能撤销登录启动项，请重新检查。')
    next='failed'
  }
  if(action!=='settings'&&loginState!==next){
    loginState=next
    broadcast({seq:0,kind:'desktop.login',data:{status:next}})
  }
  return loginState
}
function updateBackground(status:DesktopStatus['status']) {
  if(background===status)return
  background=status
  broadcast({seq:0,kind:'desktop.background',data:{status}})
}
let service:Service
let appearance:PersonalAppearance
const starting=new WeakMap<BrowserWindow,{show:()=>void;ready:Promise<void>}>()
const windows=new Set<BrowserWindow>()
const notifications=new Set<Notification>()
let access:NotificationAccess|undefined
let noticesBlocked=false
async function checkNotifications(request=false) {
  if(process.env.CFFIXED_USER_HOME)return false
  const next=await notificationAccess(request).catch(e=>{
    console.error('无法查询通知权限',e)
    return 'failed' as const
  })
  if(next==='development')return false
  if(next!==access){
    access=next
    broadcast({seq:0,kind:'desktop.notifications',data:{}})
  }
  return next==='granted'
}

// 暂存归属只由主进程生成。窗口关闭时等待本窗口已发出的上传和收件事务。
const uploads=new WeakMap<BrowserWindow,{id:string;pending:Set<Promise<unknown>>}>()
function track(w:BrowserWindow, work:Promise<unknown>) {
  const state=uploads.get(w)
  if (!state) return work
  state.pending.add(work)
  return work.finally(()=>state.pending.delete(work))
}
let confirming:{owner:BrowserWindow,controller:AbortController}|undefined
function releaseWorkspace(w:BrowserWindow) {
  if(confirming?.owner===w)confirming.controller.abort()
  const state=uploads.get(w)
  if (!state) return
  uploads.delete(w)
  void Promise.allSettled(state.pending)
    .then(()=>service.request('media.release',{window_id:state.id}))
    .catch(()=>{ /* 应用退出或宿主失联时，由下一次独占启动回收。 */ })
}

const placement=join(profile,'window.json')
const minimum={minWidth:720,minHeight:540}
function workspaceBounds() {
  const initial={width:1440,height:900}
  if(windows.size)return initial
  try{
    const saved:Rectangle=JSON.parse(readFileSync(placement,'utf8'))
    if(![saved.x,saved.y,saved.width,saved.height].every(Number.isInteger)||
      saved.width<minimum.minWidth||saved.height<minimum.minHeight)return initial
    // 屏幕被移除或可用区域改变时，让窗口回到当前桌面。副屏坐标可以是负数。
    const area=screen.getDisplayMatching(saved).workArea
    const width=Math.min(saved.width,area.width),height=Math.min(saved.height,area.height)
    const x=Math.max(area.x,Math.min(saved.x,area.x+area.width-width))
    const y=Math.max(area.y,Math.min(saved.y,area.y+area.height-height))
    return {x,y,width,height}
  }catch{return initial}
}

function saveBounds(w:BrowserWindow) {
  try{writeFileSync(placement,JSON.stringify(w.getNormalBounds()),{mode:0o600})}
  catch{ /* 窗口位置未保存也能正常退出。 */ }
}

function workspace(target?:Navigate, background=false) {
  const w=new BrowserWindow({
    title:'e0',...workspaceBounds(),...minimum,useContentSize:true,
    backgroundColor:appearance.color,show:false,titleBarStyle:'hidden',trafficLightPosition:{x:22,y:22},
    webPreferences:{preload:join(__dirname,'preload.cjs'),sandbox:true,contextIsolation:true,backgroundThrottling:!testing,
      nodeIntegration:false,webSecurity:true,webviewTag:false,spellcheck:false}
  })
  fitWindow(w)
  windows.add(w)
  w.on('close',()=>{if(!quitting&&windows.size===1)saveBounds(w)})
  w.on('closed',()=>{windows.delete(w);releaseWorkspace(w)})
  w.webContents.on('did-navigate',()=>releaseWorkspace(w))
  w.webContents.on('render-process-gone',()=>releaseWorkspace(w))
  restrictPage(w.webContents)
  // 外框与背景均已绘制才显示窗口。渲染异常时仍允许用户在四秒后操作窗口。
  let finish:()=>void
  const ready=new Promise<void>(resolve=>{finish=resolve})
  const show=()=>{
    if(!starting.delete(w))return
    clearTimeout(fallback)
    if(!w.isDestroyed()){
      present(w,false,background)
      if(target)w.webContents.send('workspace:navigate',target)
    }
    finish()
  }
  const fallback=setTimeout(show,4000)
  starting.set(w,{show,ready})
  w.once('closed',show)
  void w.loadURL(page)
  return w
}

function locate(target?:Navigate) {
  const w=[...windows].find(w=>!w.isDestroyed())
  if(!w)return workspace(target)
  const focus=()=>{
    if(w.isDestroyed())return
    if(w.isMinimized())w.restore()
    present(w,true)
    if(target)w.webContents.send('workspace:navigate',target)
  }
  const pending=starting.get(w)
  if(pending)void pending.ready.then(focus)
  else focus()
  return w
}
function broadcast(value:Event) {
  for (const w of windows) if(!w.isDestroyed())w.webContents.send('workspace:event',value)
}

const conversations=new WeakMap<BrowserWindow,string>()
function away(){
  return awayFromMac(powerMonitor.getSystemIdleState(180),windows.size)
}
async function deliver() {
  const pending=await service.request<Notice[]>('notices.pending',{away:away()})
  const blocked=await deliverNotices(pending,[...windows].map(w=>({
    focused:!w.isDestroyed()&&w.isFocused()&&w.isVisible(),conversation:conversations.get(w)})),
    ()=>checkNotifications(),
    async(n,visible)=>(await service.request<{claimed:boolean}>('notice.receipt',{
      message_id:n.message_id,receipt:visible?'visible':'notified'})).claimed,
    n=>{
      const title={answer:'答复',reminder:'到期提醒',decision:'待决定',failure:'确认失败'}[n.kind]
      const notice=new Notification({title:'e0 · '+title,body:n.text.slice(0,130),silent:false})
      notifications.add(notice)
      notice.once('click',()=>locate({message_id:n.message_id,goal_id:n.goal_id}))
      notice.once('close',()=>notifications.delete(notice))
      notice.show()
    })
  if(blocked!==noticesBlocked){
    noticesBlocked=blocked
    broadcast({seq:0,kind:'desktop.notifications',data:{}})
  }
}

type Status={dataset:string,cursor:number,exchange_ready?:number}
// macOS 关闭所有窗口后，若已有通过校验的换版请求，让出当前应用。普通关窗仍接收提醒。
async function yieldForUpgrade() {
  if (!app.isPackaged || quitting || BrowserWindow.getAllWindows().length) return
  const ready=await service.request<Status>('status').catch(()=>null)
  if (ready?.exchange_ready && !quitting && !BrowserWindow.getAllWindows().length) app.quit()
}
type Batch=Status & {events:Event[],offset:number}
async function subscribe(start:Status,monitor:Monitor) {
  let {dataset,cursor}=start
  let offset=0
  let recovered=false
  while(!quitting) {
    try {
      if(recovered) {
        await service.reconnect()
        const next=await service.request<Status>('status')
        if(next.dataset!==dataset || next.cursor<cursor){dataset=next.dataset;cursor=next.cursor}
        offset=0
        updateBackground('active')
        broadcast({seq:cursor,kind:'reconnect',data:{}})
        await deliver()
        recovered=false
      }
      const batch:Batch=await service.request('events.subscribe',{dataset,cursor,offset})
      if(batch.dataset!==dataset){recovered=true;continue}
      for(const event of batch.events){
        if(event.kind==='meter.updated')monitor.refreshMeter()
        broadcast(event)
      }
      if(batch.events.some(e=>e.kind==='message.delivered'))await deliver()
      if(batch.events.some(e=>['improvement.verified','improvement.rebuilt','approval.applied','goal.resume'].includes(e.kind))) void yieldForUpgrade()
      cursor=batch.cursor
      offset=batch.offset
    }catch{
      if(quitting)return
      recovered=true
      if(background==='stopping')updateBackground('stopped')
      else if(background!=='stopped') updateBackground(await transfer(directory)!=null?'upgrading':'disconnected')
      await delay(850)
      // 明确停止宿主后保留窗口，等待新版本握手，由用户打开应用时按需拉起。
    }
  }
}

interface Media {name:string,type:string,data:string}
function bind(connected:Promise<void>) {
  const research:Research=new Research(service,page,appearance,locate,async to=>{
    const owner=locate()
    await starting.get(owner)?.ready
    if(!owner.isDestroyed())await monitor.open(owner,to)
  })
  const monitor:Monitor=new Monitor(service,page,appearance,to=>research.open(to))
  const operation=(name:string,fn:(w:BrowserWindow,p:Record<string,unknown>)=>unknown)=>{
    ipcMain.handle('workspace:'+name,async(ev,p)=>{
      const window=BrowserWindow.fromWebContents(ev.sender)
      if (!window||!windows.has(window))throw new Error('窗口来源不符')
      checkSender(ev,window.webContents,page)
      if (!p||typeof p!=='object'||Array.isArray(p)) throw new Error('参数无效')
      // 首帧和外观只依赖本机窗口。发给宿主的请求等启动握手与遗留附件清理完成。
      if(!['ready','appearance','identify'].includes(name)&&!(name==='system'&&background==='upgrading')){
        await connected
        if(window.isDestroyed())throw new Error('工作区已关闭')
      }
      return fn(window,p)
    })
  }
  const relay=(name:string,method:string,required:string[]=[])=>operation(name,(w,p)=>{
    if(required.some(k=>typeof p[k]!=='string'))throw new Error('参数类型不符')
    if(name==='send'&&(!Array.isArray(p.media)||p.media.length>6||p.media.some(id=>typeof id!=='string')))
      throw new Error('每条消息最多带 6 件媒体')
    if(name==='read'&&p.before!==undefined) {
      if(p.kind==='activity'){
        const position=p.before as {at?:unknown;position?:unknown;id?:unknown}|null
        if(!Number.isSafeInteger(position?.at)||typeof position?.id!=='string'||
          (position.position!==undefined&&!Number.isSafeInteger(position.position)))throw new Error('无效的活动位置')
      }else if(!Number.isSafeInteger(p.before))throw new Error('无效的消息位置')
    }
    const work=service.request(method,name==='read'?{...p,scope:'workspace'}:p)
    return name==='send' ? track(w,work) : work
  })
  operation('ready',w=>starting.get(w)?.show())
  operation('appearance',w=>appearance.read(w.webContents))
  operation('editLook',(_w,p)=>appearance.edit(p))
  operation('choosePicture',w=>appearance.choose(w))
  operation('openResearch',(_w,p)=>research.open(p))
  operation('identify',(_w,p)=>monitor.identify(p))
  operation('openMonitor',(w,p)=>monitor.open(w,p))
  operation('drawerFrame',(w,p)=>monitor.position(w,p))
  operation('system',async()=>({...await inspect(service,background),loginItem:loginState,notifications:access,noticesBlocked}))
  operation('keepCode',(w,p)=>keepCode(w,service,p.action,p.code))
  operation('background',async(_w,p)=>{
    if(p.action==='stop' && background==='active'){
      updateBackground('stopping')
      try {await service.request('shutdown')}
      catch(e){updateBackground('disconnected');throw e}
    } else if(p.action==='start' && (background==='stopped'||background==='disconnected')){
      updateBackground('starting')
      try{await service.ensure();updateBackground('active')}
      catch(e){updateBackground('disconnected');throw e}
    } else throw new Error('宿主状态已改变')
  })
  relay('read','view.read')
  operation('openConfig',async(_w,{member_id})=>{
    if(typeof member_id!=='string'||!/^[a-zA-Z0-9_-]*$/.test(member_id))throw new Error('配置对象无效')
    await service.request('config.read',{member_id})
    const base=join(await realpath(directory),'groups','core')
    const file=member_id?join(base,'members',member_id,'AGENT.md'):join(base,'GROUP.md')
    if(await realpath(file)!==file)throw new Error('只能在本机打开核心群配置原件')
    const error=await shell.openPath(file)
    if(error)throw new Error(error)
  })
  relay('config','config.read',['member_id'])
  relay('saveConfig','config.save',['member_id','rev','text'])
  relay('models','models.list',['provider'])
  let signingIn=false
  operation('login',async(w,{provider})=>{
    if(provider!=='codex'&&provider!=='claude')throw new Error('未知的本机客户端')
    if(signingIn)throw new Error('另一个窗口正在登录，请在浏览器完成验证')
    signingIn=true
    try{
      await new Promise<void>((done,fail)=>{
        // 登录页、授权码和标准输出不经过渲染进程，也不转发到桌面日志。
        const child=spawn(executable,['login',provider],{stdio:'ignore',timeout:300_000})
        const cancel=()=>{child.kill()}
        w.once('closed',cancel)
        child.once('error',()=>fail(new Error('无法启动本机登录程序')))
        child.once('close',code=>{
          w.removeListener('closed',cancel)
          if(code===0)done()
          else fail(new Error('登录未完成。请核对本机是否已安装官方客户端，或在客户端登录后重新核对'))
        })
      })
      return await service.request('models.recheck',{provider})
    }finally{signingIn=false}
  })
  relay('setModel','model.set',['provider','model','effort'])
  relay('send','message.send',['request_id','text','goal_id'])
  operation('conversation',(w,p)=>{
    if(typeof p.goal==='string')conversations.set(w,p.goal)
    else conversations.delete(w)
  })
  operation('loginItem',(_w,{action})=>{
    if(action!=='status'&&action!=='enable'&&action!=='disable'&&action!=='settings')
      throw Error('不支持的登录启动操作')
    return updateLogin(action)
  })
  operation('notifications',async(w,{action})=>{
    if(!w.isVisible()||!w.isFocused())throw Error('请在当前窗口设置通知。')
    if(action==='settings')return shell.openExternal('x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=local.e0')
    if(action!=='status'&&action!=='request')throw Error('不支持的通知操作')
    if(await checkNotifications(action==='request'&&access==='default'))await deliver()
  })
  operation('phone',(_w,p)=>{
    if(typeof p.action!=='string'||!['status','begin','cancel','disable','revoke'].includes(p.action))
      throw Error('不支持的手机访问操作。')
    return service.request('phone.'+p.action,{id:p.id})
  })
  operation('phoneSetup',async(_w,{step})=>{
    if(step!=='login'&&step!=='funnel')throw Error('无效的手机访问步骤')
    // 只从受信的本机宿主读取本次官方地址，渲染层不能指定网址。
    const link=await service.request<{url:string}>('phone.link',{step})
    const url=new URL(link.url)
    if(url.protocol!=='https:'||url.username||url.password||url.port||
      !(url.hostname==='tailscale.com'||url.hostname.endsWith('.tailscale.com')))
      throw Error('Tailscale 返回的授权地址无效')
    await shell.openExternal(url.href)
  })
  relay('approval','approval.detail',['id'])
  relay('reject','approval.reject',['id'])
  relay('propose','approval.propose',['kind','reason'])
  operation('confirm',async (w,p)=>{
    if(!testing&&(!w.isVisible()||!w.isFocused()))throw new Error('请在当前窗口确认。')
    if(confirming||quitting)throw new Error('另一窗口正在进行本机确认，或应用正在退出。')
    const controller=new AbortController()
    confirming={owner:w,controller}
    try { return await presence(service,p,controller.signal) }
    finally {
      confirming=undefined
      if(quitting)app.quit()
    }
  })
  relay('control','work.control',['request_id','action','id'])
  relay('discard','media.discard',['id'])
  operation('chooseDirectory',async w=>{
    const result=await dialog.showOpenDialog(w,{properties:['openDirectory']})
    return result.canceled?null:realpath(result.filePaths[0])
  })
  operation('stage',(w,p)=>{
    if(typeof p.name!=='string'||typeof p.type!=='string'||!(p.bytes instanceof ArrayBuffer)||
      p.bytes.byteLength>32*1024*1024)throw new Error('媒体无效或大于 32 MiB')
    const state=uploads.get(w)??{id:randomUUID(),pending:new Set<Promise<unknown>>()}
    uploads.set(w,state)
    return track(w,service.request('media.stage',{window_id:state.id,name:p.name,type:p.type,data:Buffer.from(p.bytes).toString('base64')}))
  })
  relay('analysis','media.result',['id','receipt'])
  operation('media',async (_w,p)=>{
    const {name,type,data}=await service.request<Media>('media.read',{id:p.id})
    return {name,type,bytes:Uint8Array.from(Buffer.from(data,'base64')).buffer}
  })
  operation('reveal',async(w,p)=>{
    const {data,name}=await service.request<Media>('media.read',{id:p.id})
    const file=await dialog.showSaveDialog(w,{title:'导出原件并在访达中显示',defaultPath:join(app.getPath('downloads'),basename(name))})
    if(!file.canceled&&file.filePath){
      await writeFile(file.filePath,Buffer.from(data,'base64'),{mode:0o600})
      shell.showItemInFolder(file.filePath)
    }
  })
  operation('download',async(w,p)=>{
    const {data,name}=await service.request<Media>('media.read',{id:p.id})
    const file=await dialog.showSaveDialog(w,{defaultPath:join(app.getPath('downloads'),basename(name))})
    if(!file.canceled&&file.filePath)await writeFile(file.filePath,Buffer.from(data,'base64'))
  })
  operation('openArtifact',async (_w,p)=>{
    const {path}=await service.request<{path:string}>('artifact.open',{id:p.id})
    if(!/\.(txt|md|png|jpeg|jpg|gif|webp|wav|mp3|mp4|pdf|csv|mov)$/i.test(path)){
      shell.showItemInFolder(path)
      return
    }
    const error=await shell.openPath(path)
    if(error)throw new Error(error)
  })
  return monitor
}

async function run() {
  await app.whenReady()
  appearance=new PersonalAppearance(directory)
  service=new Service(directory,executable)
  Menu.setApplicationMenu(Menu.buildFromTemplate([
    {label:'e0',submenu:[{label:'隐藏 e0',role:'hide'},{label:'退出 e0',role:'quit'}]},
    {label:'文件',submenu:[{label:'新建窗口',accelerator:'CmdOrCtrl+N',click:()=>workspace()},{label:'关闭窗口',role:'close'}]},
    {label:'编辑',submenu:[{label:'撤销',role:'undo'},{label:'重做',role:'redo'},{type:'separator'},
      {label:'剪切',role:'cut'},{label:'复制',role:'copy'},{label:'粘贴',role:'paste'},{label:'全选',role:'selectAll'}]},
    {label:'窗口',submenu:[{label:'最小化',role:'minimize'},{label:'缩放',role:'zoom'},{label:'切换全屏',role:'togglefullscreen'}]}
  ]))
  if(await transfer(directory)!=null)background='upgrading'
  const connected=service.ensure().then(async()=>{
    await service.request('media.release',{startup:true})
    updateBackground('active')
  })
  const monitor=bind(connected)
  workspace(undefined,process.argv.includes('--background'))
  await connected
  const status=await service.request<Status>('status')
  void updateLogin('startup')
  await checkNotifications()
  app.on('browser-window-focus',()=>{
    if(loginState==='requires-approval')void updateLogin('status')
    void checkNotifications().then(allowed=>{
      if(allowed&&noticesBlocked&&background==='active')return deliver()
    }).catch(e=>console.error('无法发送提醒',e))
  })
  const pulse=()=>{
    if(background==='active'&&!quitting)void service.request('notices.pending',{away:away(),pulse:true})
      .catch(e=>console.error('无法同步桌面活动状态',e))
  }
  setInterval(pulse,3000).unref()
  powerMonitor.on('lock-screen',pulse).on('unlock-screen',pulse).on('resume',pulse)
  app.on('window-all-closed',pulse)
  await deliver()
  void subscribe(status,monitor)
  app.on('activate',()=>locate())
  app.on('second-instance',()=>locate())
}
app.on('before-quit',event=>{
  const current=[...windows].find(w=>w.isFocused())??windows.values().next().value
  if(current)saveBounds(current)
  quitting=true
  // 先撤销未返回的系统验证，等未登记的密钥引用清理完再退出。
  if(confirming) {
    event.preventDefault()
    confirming.controller.abort()
  } else service?.close()
})
app.on('window-all-closed',()=>{
  if(process.platform!=='darwin')app.quit()
  else void yieldForUpgrade()
})
if(!app.requestSingleInstanceLock())app.quit()
else run().catch(e=>{
  console.error('无法打开 e0',e instanceof Error?e.message:String(e))
  app.exit(1)
})
