import { app, type BrowserWindow } from 'electron'

// 仅隔离验收走页面协议。窗口可见，系统鼠标事件交给下方正在使用的窗口。
export const testing = !app.isPackaged && !!process.env.E0_DATA_DIR && process.env.E0_BACKGROUND_TEST === '1'
if (testing && process.platform === 'darwin') app.setActivationPolicy('accessory')

// 抽屉沿用主窗口的比例，不能按抽屉自身高度再缩一次。
export function fitWindow(window: BrowserWindow, contents = window.webContents) {
  contents.setZoomMode('isolated')
  const fit=()=>{
    const [width,height]=window.getContentSize()
    const scale=Math.max(.9,Math.min(1.5,width/1440,height/900))
    contents.setZoomFactor(scale)
    // 顶栏中心在页面第 29 像素，系统按钮半径固定为 7 点。抽屉不调整主窗口按钮。
    if(process.platform==='darwin'&&contents===window.webContents){
      window.setWindowButtonPosition({x:22,y:Math.round(29*scale)-7})
    }
  }
  // 初次导航会重新应用页面的初始倍率。在页面提交时以系统实际给出的内容区为准。
  contents.on('did-navigate',fit)
  window.on('resize',fit)
  contents.once('destroyed',()=>window.off('resize',fit))
}

export function present(window: BrowserWindow, activate = false, background = false) {
  if (testing) window.setIgnoreMouseEvents(true)
  if (testing || background) {
    if (!window.isVisible()) window.showInactive()
    return
  }
  window.show()
  if (activate) window.focus()
}
