// 备份与恢复的窗口通道。复制、校验和切换都由 e0d 完成，目录只由系统目录框选定，页面不能传入路径。
import { BrowserWindow, dialog, ipcMain } from 'electron'

export function installBackup(
  getWin: () => BrowserWindow | null,
  pageUrl: string,
  call: (cmd: string, body: object) => Promise<unknown>,
  // 服务答应切换后会自行退出，由主进程重新启动并重新载入窗口。
  leaving: () => void,
  // 切换后的首次载入返回 true，页面据此说明结果。
  arrived: () => boolean,
) {
  let choosing = false
  async function choose(title: string, message: string, buttonLabel: string) {
    const win = getWin()
    if (!win || choosing) throw Error('窗口已变化或已在选择目录')
    choosing = true
    try {
      const pick = await dialog.showOpenDialog(win, {
        title,
        message,
        buttonLabel,
        properties: ['openDirectory', 'createDirectory'],
      })
      if (win !== getWin()) throw Error('窗口已变化')
      return pick.canceled ? undefined : pick.filePaths[0]
    } finally {
      choosing = false
    }
  }
  ipcMain.handle('backup', async (e, op: unknown, name: unknown) => {
    const win = getWin()
    if (!win || e.sender !== win.webContents || e.senderFrame?.url !== pageUrl)
      throw Error('窗口无权操作')
    if (name !== undefined && (typeof name !== 'string' || !/^[\w-]{1,64}$/.test(name)))
      throw Error('名称无效')
    switch (op) {
      case 'arrived':
        return arrived()
      case 'status':
        return call('backupStatus', {})
      case 'progress':
        return call('backupProgress', {})
      case 'create':
        return call('createBackup', {})
      case 'export': {
        const path = await choose(
          '导出备份',
          '选择保存位置。会在其中新建一个备份文件夹，内容没有加密，请放在只有本人能访问的地方。',
          '导出到这里',
        )
        return path ? call('exportBackup', { path }) : null
      }
      case 'prepare': {
        if (name) return call('prepareRestore', { name })
        const path = await choose('从文件夹恢复', '选择以前导出的 e0 备份文件夹。', '校验并恢复')
        return path ? call('prepareRestore', { path }) : null
      }
      case 'discard':
        return call('discardRestore', {})
      case 'switch':
        await call('switchRestore', { name })
        leaving()
        return
    }
    throw Error('未知操作')
  })
}
