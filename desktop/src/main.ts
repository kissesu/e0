import { app, BrowserWindow, dialog, ipcMain, Notification, shell, Menu, nativeTheme } from 'electron'
import { basename, join, resolve } from 'node:path'
import { randomUUID } from 'node:crypto'
import { mkdirSync } from 'node:fs'
import { writeFile } from 'node:fs/promises'
import { pathToFileURL } from 'node:url'
import { setTimeout as delay } from 'node:timers/promises'
import type { Event, Notice, Navigate } from './api'
import { presence } from './presence'
import { Service } from './client'
import { Research } from './research'
import { Monitor, checkSender, restrictPage } from './monitor'
import { present, testing } from './presentation'

const directory = !app.isPackaged && process.env.E0_DATA_DIR
  ? resolve(process.env.E0_DATA_DIR) : join(app.getPath('appData'), 'e0-next')
const executable = app.isPackaged
  ? join(process.resourcesPath,'e0d') : join(__dirname,'../../e0d/target/debug/e0d')
const page = pathToFileURL(join(__dirname,'index.html')).href
const profile = join(directory,'desktop')
mkdirSync(profile,{recursive:true,mode:0o700})
app.setPath('userData',profile)
app.setPath('sessionData',profile)
app.setName('e0 Next')
nativeTheme.themeSource='light'
let quitting=false
let service:Service
const windows=new Set<BrowserWindow>()
const notifications=new Set<Notification>()

// 暂存归属只由主进程生成。窗口关闭时等待本窗口已发出的上传和收件事务。
const uploads=new WeakMap<BrowserWindow,{id:string;pending:Set<Promise<unknown>>}>()
function track(w:BrowserWindow, work:Promise<unknown>) {
  const state=uploads.get(w)
  if (!state) return work
  state.pending.add(work)
  return work.finally(()=>state.pending.delete(work))
}
function releaseUploads(w:BrowserWindow) {
  const state=uploads.get(w)
  if (!state) return
  uploads.delete(w)
  void Promise.allSettled(state.pending)
    .then(()=>service.request('media.release',{window_id:state.id}))
    .catch(()=>{ /* 应用退出或服务失联时，由下一次独占启动回收。 */ })
}

function workspace(target?:Navigate, background=false) {
  const w=new BrowserWindow({
    title:'e0 Next',width:1440,height:900,minWidth:720,minHeight:540,useContentSize:true,
    backgroundColor:'#f6f8fc',show:false,
    webPreferences:{preload:join(__dirname,'preload.cjs'),sandbox:true,contextIsolation:true,backgroundThrottling:!testing,
      nodeIntegration:false,webSecurity:true,webviewTag:false,spellcheck:false}
  })
  windows.add(w)
  w.on('closed',()=>{windows.delete(w);releaseUploads(w)})
  w.webContents.on('did-navigate',()=>releaseUploads(w))
  w.webContents.on('render-process-gone',()=>releaseUploads(w))
  restrictPage(w.webContents)
  w.webContents.on('did-finish-load',()=>{
    if(w.isDestroyed())return
    present(w,false,background)
    if(target)w.webContents.send('workspace:navigate',target)
  })
  void w.loadURL(page)
  return w
}

function locate(target?:Navigate) {
  const w=[...windows].find(w=>!w.isDestroyed())
  if(!w){workspace(target);return}
  if(w.isMinimized())w.restore()
  present(w,true)
  if(target)w.webContents.send('workspace:navigate',target)
}
function broadcast(value:Event) {
  for (const w of windows) if(!w.isDestroyed())w.webContents.send('workspace:event',value)
}

async function deliver() {
  if (testing) return
  const pending=await service.request<Notice[]>('notices.pending')
  for(const n of pending) {
    const visible=BrowserWindow.getAllWindows().some(w=>w.isFocused()&&w.isVisible())
    if(!visible) {
      if(!Notification.isSupported())continue
      const title={reminder:'到期提醒',decision:'待你决定',failure:'确认失败'}[n.kind]
      const notice=new Notification({title:'e0 Next · '+title,body:n.text.slice(0,130),silent:false})
      notifications.add(notice)
      notice.once('click',()=>locate({message_id:n.message_id,goal_id:n.goal_id}))
      notice.once('close',()=>notifications.delete(notice))
      notice.show()
    }
    await service.request('notice.receipt',{message_id:n.message_id,receipt:visible?'visible':'notified'})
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
async function subscribe(start:Status) {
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
        broadcast({seq:cursor,kind:'reconnect',data:{}})
        await deliver()
        recovered=false
      }
      const batch:Batch=await service.request('events.subscribe',{dataset,cursor,offset})
      if(batch.dataset!==dataset){recovered=true;continue}
      for(const event of batch.events)broadcast(event)
      if(batch.events.some(e=>e.kind==='message.delivered'))await deliver()
      if(batch.events.some(e=>['improvement.verified','improvement.rebuilt','approval.applied','goal.resume'].includes(e.kind))) void yieldForUpgrade()
      cursor=batch.cursor
      offset=batch.offset
    }catch{
      if(quitting)return
      recovered=true
      await delay(850)
      // 明确停止服务后保留窗口，等待新版本握手，由用户打开应用时按需拉起。
    }
  }
}

interface Media {name:string,type:string,data:string}
function bind() {
  const research: Research = new Research(service,page,locate,to=>monitor.open(to))
  const monitor: Monitor = new Monitor(service,page,locate,to=>research.open(to))
  const operation=(name:string,fn:(w:BrowserWindow,p:Record<string,unknown>)=>unknown)=>{
    ipcMain.handle('workspace:'+name,(ev,p)=>{
      const window=BrowserWindow.fromWebContents(ev.sender)
      if (!window||!windows.has(window))throw new Error('窗口来源不符')
      checkSender(ev,window.webContents,page)
      if (!p||typeof p!=='object'||Array.isArray(p)) throw new Error('参数无效')
      return fn(window,p)
    })
  }
  const relay=(name:string,method:string,required:string[]=[])=>operation(name,(w,p)=>{
    if(required.some(k=>typeof p[k]!=='string'))throw new Error('参数类型不符')
    if(name==='send'&&(!Array.isArray(p.media)||p.media.length>6||p.media.some(id=>typeof id!=='string')))
      throw new Error('每条消息最多带 6 件媒体')
    if(name==='read' && p.before!==undefined && !Number.isSafeInteger(p.before))
      throw new Error('无效的消息位置')
    const work=service.request(method,name==='read'?{...p,scope:'workspace'}:p)
    return name==='send' ? track(w,work) : work
  })
  operation('openResearch',(_w,p)=>research.open(p))
  operation('openMonitor',(_w,p)=>monitor.open(p))
  relay('read','view.read')
  relay('config','config.read',['member_id'])
  relay('saveConfig','config.save',['member_id','rev','text'])
  relay('models','models.list',['provider'])
  relay('setModel','model.set',['provider','model','effort'])
  relay('send','message.send',['request_id','text','goal_id'])
  relay('approval','approval.detail',['id'])
  relay('reject','approval.reject',['id'])
  relay('propose','approval.propose',['kind','reason'])
  operation('confirm',(_w,p)=>presence(service,p))
  relay('control','work.control',['request_id','action','id'])
  relay('discard','media.discard',['id'])
  operation('chooseDirectory',async w=>{
    const result=await dialog.showOpenDialog(w,{properties:['openDirectory']})
    return result.canceled?null:result.filePaths[0]
  })
  operation('stage',(w,p)=>{
    if(typeof p.name!=='string'||typeof p.type!=='string'||!(p.bytes instanceof ArrayBuffer)||
      p.bytes.byteLength>32*1024*1024)throw new Error('媒体无效或大于 32 MiB')
    const state=uploads.get(w)??{id:randomUUID(),pending:new Set<Promise<unknown>>()}
    uploads.set(w,state)
    return track(w,service.request('media.stage',{window_id:state.id,name:p.name,type:p.type,data:Buffer.from(p.bytes).toString('base64')}))
  })
  operation('media',async (_w,p)=>{
    const {name,type,data}=await service.request<Media>('media.read',{id:p.id})
    return {name,type,bytes:Uint8Array.from(Buffer.from(data,'base64')).buffer}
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
}

async function run() {
  await app.whenReady()
  service=new Service(directory,executable)
  bind()
  Menu.setApplicationMenu(Menu.buildFromTemplate([
    {label:'e0 Next',submenu:[{label:'隐藏 e0 Next',role:'hide'},{label:'退出 e0 Next',role:'quit'}]},
    {label:'文件',submenu:[{label:'新建窗口',accelerator:'CmdOrCtrl+N',click:()=>workspace()},{label:'关闭窗口',role:'close'}]},
    {label:'编辑',submenu:[{label:'撤销',role:'undo'},{label:'重做',role:'redo'},{type:'separator'},
      {label:'剪切',role:'cut'},{label:'复制',role:'copy'},{label:'粘贴',role:'paste'},{label:'全选',role:'selectAll'}]},
    {label:'窗口',submenu:[{label:'最小化',role:'minimize'},{label:'缩放',role:'zoom'},{label:'切换全屏',role:'togglefullscreen'}]}
  ]))
  await service.ensure()
  await service.request('media.release',{startup:true})
  const status=await service.request<Status>('status')
  workspace(undefined,process.argv.includes('--background'))
  await deliver()
  void subscribe(status)
  app.on('activate',()=>locate())
  app.on('second-instance',()=>locate())
}
app.on('before-quit',()=>{quitting=true;service?.close()})
app.on('window-all-closed',()=>{
  if(process.platform!=='darwin')app.quit()
  else void yieldForUpgrade()
})
if(!app.requestSingleInstanceLock())app.quit()
else run().catch(e=>{
  if (testing) console.error('无法打开 e0 Next',e instanceof Error?e.message:String(e))
  else dialog.showErrorBox('无法打开 e0 Next',e instanceof Error?e.message:String(e))
  app.exit(1)
})
