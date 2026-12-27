import { app, type BrowserWindow } from 'electron'

// 仅隔离验收走页面协议。窗口可见，系统鼠标事件交给下方正在使用的窗口。
export const testing = !app.isPackaged && !!process.env.E0_DATA_DIR && process.env.E0_BACKGROUND_TEST === '1'
if (testing && process.platform === 'darwin') app.setActivationPolicy('accessory')

export function present(window: BrowserWindow, activate = false, background = false) {
  if (testing) window.setIgnoreMouseEvents(true)
  if (testing || background) {
    if (!window.isVisible()) window.showInactive()
    return
  }
  window.show()
  if (activate) window.focus()
}
