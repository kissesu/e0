import { app, BrowserWindow, ipcMain, MessageChannelMain, MessagePortMain } from 'electron'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { createConnection } from 'node:net'
import { spawn, ChildProcessWithoutNullStreams } from 'node:child_process'
import { createInterface } from 'node:readline'
import { tmpdir } from 'node:os'
import { mkdtempSync } from 'node:fs'
import { randomUUID } from 'node:crypto'
const file = join(__dirname, 'index.html')
const isolated = process.argv.includes('--isolated')
const root = isolated
  ? mkdtempSync(join(tmpdir(), 'rota-v2-test-'))
  : join(app.getPath('appData'), 'Rota-v2-Preview')
app.setPath(
  'userData',
  isolated
    ? mkdtempSync(join(tmpdir(), 'rota-v2-test-window-'))
    : join(app.getPath('appData'), 'Rota-v2-Window'),
)
type Auth = { token: string; path: string; version: number; epoch: number }
let auth: Auth | undefined, proc: ChildProcessWithoutNullStreams | undefined
let win: BrowserWindow | null = null,
  port: MessagePortMain | undefined,
  selected = '',
  generation = 0
let quitting = false,
  retries = 0
let high = 0,
  awaiting = 0
function flush() {
  if (port && high > 0 && !awaiting) {
    awaiting = high
    port.postMessage({ project: selected, seq: high })
  }
}
function closeStream() {
  high = 0
  awaiting = 0
  generation++
  port?.close()
  port = undefined
  selected = ''
}
function report(state: string) {
  port?.postMessage({ state })
}
function launch() {
  const child = spawn(join(__dirname, '../target/debug/rotad'), [root], { stdio: 'pipe' })
  proc = child
  child.stderr.on('data', (data) => process.stderr.write(data))
  child.on('error', (e) => console.error(e.message))
  const lines = createInterface({ input: child.stdout })
  lines.on('line', (line) => {
    if (child !== proc) return
    const msg = JSON.parse(line)
    if (msg.token) {
      auth = msg
      report('online')
      return
    }
    if (msg.committed?.[selected]) {
      high = Math.max(high, msg.committed[selected])
      flush()
    }
  })
  child.once('close', () => {
    if (child !== proc) return
    auth = undefined
    proc = undefined
    report('offline')
    if (!quitting && retries++ < 3) setTimeout(launch, 700 * retries)
  })
}
function call(cmd: string, project: string, body: unknown, request: string): Promise<unknown> {
  const credentials = auth
  if (!credentials) throw Error('服务正在连接，请稍后重试')
  const data = JSON.stringify({ ...credentials, cmd, project, body, request }) + '\n'
  if (Buffer.byteLength(data) > 131072) throw Error('请求过长')
  return new Promise((resolve, reject) => {
    const s = createConnection(credentials.path, () => s.write(data))
    let raw = ''
    s.setEncoding('utf8')
    s.setTimeout(5000, () => s.destroy(Error('请求超时，保留原请求号')))
    s.on('data', (chunk) => {
      raw += chunk
      if (raw.length > 4_000_000) s.destroy(Error('响应超出上限'))
    })
    s.on('error', reject)
    s.on('end', () => {
      try {
        if (credentials !== auth) throw Error('服务已重启，请重新读取')
        const result = JSON.parse(raw)
        if (!result.ok) throw Error(result.error)
        resolve(result.data)
      } catch (e) {
        reject(e)
      }
    })
  })
}
const commands = new Set([
  'edit',
  'domain',
  'history',
  'ask',
  'interrupt',
  'project',
  'projects',
  'watch',
  'create',
  'read',
  'ready',
  'reopen',
  'note',
  'goal',
  'remember',
  'forget',
  'adopt',
  'dismiss',
  'pilot',
  'pause',
  'bot',
  'run',
  'permit',
  'approve',
  'mergeOnly',
  'accept',
  'retryCleanup',
  'evidence',
  'profile',
  'reviseQuestion',
  'reject',
  'cancel',
  'draft',
  'saveDraft',
])
ipcMain.handle('rota', async (e, cmd, project, body, request) => {
  if (
    !win ||
    e.sender !== win.webContents ||
    !e.senderFrame ||
    e.senderFrame !== win.webContents.mainFrame ||
    e.senderFrame.url !== pathToFileURL(file).href
  )
    throw Error('窗口无权操作')
  if (
    !commands.has(cmd) ||
    typeof project !== 'string' ||
    typeof request !== 'string' ||
    !body ||
    typeof body !== 'object' ||
    Array.isArray(body)
  )
    throw Error('请求无效')
  if (cmd === 'watch') {
    closeStream()
    const g = generation
    if (project !== 'global') {
      const data = (await call('projects', 'global', {}, randomUUID())) as {
        projects: Array<{ id: string }>
      }
      if (!data.projects.some((v) => v.id === project)) throw Error('未找到项目')
    }
    if (g !== generation) return
    const channel = new MessageChannelMain()
    selected = project
    port = channel.port1
    e.senderFrame.postMessage('updates', null, [channel.port2])
    return
  }
  if (!['projects', 'project'].includes(cmd) && (!port || selected !== project || project === 'global'))
    throw Error('请先选择项目')
  const g = generation
  const res = await call(cmd, project, body, request)
  if (g !== generation) throw Error('项目已切换，已丢弃旧响应')
  if (cmd === 'read') {
    const cursor = (res as { cursor: number }).cursor
    if (cursor >= awaiting) {
      awaiting = 0
      if (cursor >= high) high = 0
      flush()
    }
  }
  return res
})
function windowOpen() {
  if (win) {
    win.focus()
    return
  }
  win = new BrowserWindow({
    width: 1470,
    height: 924,
    minWidth: 1024,
    minHeight: 700,
    show: false,
    titleBarStyle: 'hiddenInset',
    backgroundColor: '#131719',
    webPreferences: {
      preload: join(__dirname, 'preload.js'),
      contextIsolation: true,
      sandbox: true,
      nodeIntegration: false,
    },
  })
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }))
  win.webContents.on('will-navigate', (e) => e.preventDefault())
  win.webContents.on('did-start-navigation', closeStream)
  win.webContents.session.setPermissionRequestHandler((_c, _p, done) => done(false))
  win.on('closed', () => {
    closeStream()
    win = null
  })
  win.once('ready-to-show', () => win?.show())
  void win.loadFile(file)
}
app.on('activate', () => {
  if (app.isReady()) windowOpen()
})
app.on('before-quit', () => {
  quitting = true
  proc?.stdin.end('\n')
})
app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit()
})
if (!app.requestSingleInstanceLock()) app.quit()
else {
  app.on('second-instance', windowOpen)
  void app.whenReady().then(() => {
    launch()
    windowOpen()
  })
}
