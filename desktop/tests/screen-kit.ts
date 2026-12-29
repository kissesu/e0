// 仅在隔离测试中调整被测 BrowserWindow 尺寸。含抽屉的截图按该主窗 ID 采集，避开其他窗口。
import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {readFile,unlink,writeFile} from 'node:fs/promises'
import {join} from 'node:path'
import type {ElectronApplication,Page} from 'playwright-core'

export const size=(w:number,h:number)=>[
  "const electron=require('electron'),sized=Object.create(electron)",
  "Object.defineProperty(sized,'BrowserWindow',{value:new Proxy(electron.BrowserWindow,{",
  "construct(target,[options]){return new target({...options,enableLargerThanScreen:true,width:"+w+",height:"+h+"})}",
  "})})",
  "const Module=require('node:module'),load=Module._load",
  "Module._load=function(name,owner,...rest){return name==='electron'&&owner.filename===__dirname+'/main.cjs'?sized:load.call(this,name,owner,...rest)}",
  "electron.app.on('browser-window-created',(_,win)=>win.setContentSize("+w+","+h+"))",
].join('\n')

// 页面缩放后，DOM 坐标仍是 CSS 像素。截图和目标尺寸按 Electron 内容区核对。
export async function captureContent(app:ElectronApplication,p:Page,w:number,h:number,path:string){
  const frame=await (await app.browserWindow(p)).evaluate(async win=>{
    const [width,height]=win.getContentSize()
    const image=await win.webContents.capturePage()
    return {width,height,jpg:image.resize({width,height,quality:'best'}).toJPEG(92).toString('base64')}
  })
  assert.deepEqual([frame.width,frame.height],[w,h])
  await writeFile(path,Buffer.from(frame.jpg,'base64'))
}

export async function captureWindow(app:ElectronApplication,p:Page,w:number,h:number,path:string){
  const media=await (await app.browserWindow(p)).evaluate(win=>win.getMediaSourceId())
  const id=media.match(/^window:(\d+):/)?.[1]
  assert(id&&Number(id)>0)
  const png=path+'.png'
  execFileSync('/usr/sbin/screencapture',['-x','-o','-l',id,png])
  const bytes=await readFile(png)
  assert.equal(bytes.readUInt32BE(16)*h,bytes.readUInt32BE(20)*w)
  execFileSync('/usr/bin/sips',['-s','format','jpeg','-s','formatOptions','92','--resampleHeightWidth',String(h),String(w),png,'--out',path])
  await unlink(png)
}

export async function saveHistory(home:string){
  const fixture=process.env.E0_HISTORY_FIXTURE
  const key=crypto.randomUUID()
  await writeFile(join(home,'.history'),key,{mode:0o600})
  const env={...process.env,E0_HISTORY_DIR:home,E0_HISTORY_KEY:key,E0_HISTORY_CASE:''}
  if(fixture)execFileSync(fixture,['workspace_history','--ignored','--exact'],{env,stdio:'inherit'})
  else execFileSync('cargo',['test','--offline','--locked','--test','feedback','workspace_history','--','--ignored','--exact'],{cwd:'../e0d',env,stdio:'inherit'})
}
