// 由 Rust 验收用例经正式启动器运行，所有截图只写本次临时工作区。
const { app, BrowserWindow } = require('electron')
const { writeFileSync } = require('node:fs')
const { join } = require('node:path')
const assert = require('node:assert/strict')

app.setPath('userData',join(process.cwd(),'electron-user'))
app.dock?.hide()
app.whenReady().then(async()=>{
  const win=new BrowserWindow({width:640,height:480,show:false,webPreferences:{offscreen:true}})
  const painted=new Promise(resolve=>win.webContents.once('paint',resolve))
  await win.loadURL('data:text/html,<body style="background:teal;color:white"><h1>e0</h1>')
  await painted
  assert.equal(await win.webContents.executeJavaScript("document.querySelector('h1').textContent"),'e0')
  const image=await win.webContents.capturePage()
  assert.deepEqual(image.getSize(),{width:640,height:480})
  assert.equal(image.isEmpty(),false)
  writeFileSync('electron.png',image.toPNG())
  console.log('Electron 离屏渲染完成，图形合成状态',app.getGPUFeatureStatus().gpu_compositing)
  win.destroy()
  app.quit()
}).catch(error=>{console.error(error);app.exit(1)})
setTimeout(()=>app.exit(3),20000).unref()
