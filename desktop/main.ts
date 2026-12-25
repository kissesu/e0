import {
  app,
  dialog,
  BrowserWindow,
  ipcMain,
  nativeTheme,
  MessageChannelMain,
  MessagePortMain,
} from 'electron'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { createConnection } from 'node:net'
import { spawn, ChildProcessWithoutNullStreams } from 'node:child_process'
import { createInterface } from 'node:readline'
import { tmpdir } from 'node:os'
import {
  mkdtempSync,
  realpathSync,
  readFileSync,
  openSync,
  closeSync,
  fstatSync,
  ftruncateSync,
  writeSync,
  constants,
} from 'node:fs'
import { createHash, randomUUID } from 'node:crypto'
import { installBackup } from './backup'
import { installChat } from './chat'
const file = join(__dirname, 'index.html')
const isolated = process.argv.includes('--isolated')
if (
  isolated &&
  realpathSync(tmpdir())
    .split('/')
    .some((part) => ['e0-Preview', 'e0-Preview-Backups', 'e0-Window'].includes(part))
) {
  throw Error('拒绝在预览数据目录内启动隔离测试')
}
const root = isolated
  ? mkdtempSync(join(tmpdir(), 'e0-test-'))
  : join(app.getPath('appData'), 'e0-Preview')
app.setPath(
  'userData',
  isolated ? mkdtempSync(join(tmpdir(), 'e0-test-window-')) : join(app.getPath('appData'), 'e0-Window'),
)
type Auth = { owner: string; token: string; path: string; version: number; epoch: number }
let auth: Auth | undefined, proc: ChildProcessWithoutNullStreams | undefined
let win: BrowserWindow | null = null,
  port: MessagePortMain | undefined,
  selected = '',
  generation = 0
let quitting = false,
  retries = 0
let build = '服务未就绪'
let restart: ReturnType<typeof setTimeout> | undefined
// 数据打不开时由本人选择从备份恢复。服务仍先尝试正常打开，打不开才只提供备份与恢复。
let recovering = false
// 切换数据时服务自行退出，不算故障。新服务就绪后重新载入窗口，页面不沿用切换前的内容。
let switching = false,
  arrived = false
// 端口只传合并后的可见变更提示。每个窗口最多保留一个未确认批次。
let dirty = false,
  waiting = false,
  pulling = false
let pending: { receipt: string; cursor: string } | undefined
let deadline: ReturnType<typeof setTimeout> | undefined
function arm() {
  deadline ??= setTimeout(() => disconnect('offline'), 15000)
}
function flush() {
  if (!port || !dirty || waiting) return
  waiting = true
  dirty = false
  arm()
  port.postMessage({ project: selected })
}
let discussion: ReturnType<typeof installChat> | undefined
let loginAttempt: { project: string; ticket: string; cancel: () => void } | undefined
function closeStream() {
  loginAttempt?.cancel()
  clearTimeout(deadline)
  deadline = undefined
  pending = undefined
  waiting = dirty = pulling = false
  generation++
  const old = port
  port = undefined
  selected = ''
  old?.close()
}
function disconnect(state: string) {
  const frame = win && !win.webContents.isCrashed() ? win.webContents.mainFrame : undefined
  closeStream()
  if (frame?.url === pathToFileURL(file).href) frame.send('stream-state', state)
}
function committed(msg: { committed?: string[]; invalidate?: string[] }) {
  if (msg.invalidate?.includes(selected)) return disconnect('revoked')
  if (msg.committed?.includes(selected)) {
    dirty = true
    flush()
  }
}
// 服务不可用时仍能诊断。只记录固定事件，不复制握手、标准错误或页面内容。
function diagnose(event: string, attempt: number) {
  try {
    const fd = openSync(
      join(app.getPath('userData'), 'recovery.log'),
      constants.O_APPEND |
        constants.O_CREAT |
        constants.O_WRONLY |
        constants.O_NOFOLLOW |
        constants.O_NONBLOCK,
      0o600,
    )
    try {
      const stat = fstatSync(fd)
      if (!stat.isFile() || stat.nlink !== 1) return
      const line = JSON.stringify({ time: new Date().toISOString(), event, attempt }) + '\n'
      if (stat.size + Buffer.byteLength(line) > 65536) ftruncateSync(fd, 0)
      writeSync(fd, line)
    } finally {
      closeSync(fd)
    }
  } catch {
    console.error('离线诊断日志写入失败')
  }
}
// 允许开发用 Electron 从临时 Resources/app 的正式清单启动。
const staged = isolated && __dirname.endsWith('/Resources/app/dist')
function matchesService(path: string, build: string) {
  if (!app.isPackaged && !staged) return true
  try {
    return createHash('sha256').update(readFileSync(path)).digest('hex') === build
  } catch {
    return false
  }
}
function launch() {
  if (quitting || proc) return
  clearTimeout(restart)
  let readyAt = 0
  const service = app.isPackaged
    ? join(process.resourcesPath, 'app/runtime/bin/e0d')
    : staged
      ? join(__dirname, '../runtime/bin/e0d')
      : join(__dirname, '../target/debug/e0d')
  const extra = recovering ? ['--recover'] : []
  const child = spawn(service, [root, isolated ? '--isolated' : '--preview', ...extra], { stdio: 'pipe' })
  proc = child
  child.stderr.on('data', (data) => process.stderr.write(data))
  child.on('error', () => diagnose('服务启动失败', retries))
  const lines = createInterface({ input: child.stdout })
  lines.on('line', (line) => {
    if (child !== proc) return
    let msg
    try {
      msg = JSON.parse(line)
    } catch {
      diagnose('服务消息格式错误', retries)
      child.kill()
      return
    }
    if (msg?.token) {
      if (
        msg.version !== 1 ||
        typeof msg.build !== 'string' ||
        auth ||
        !matchesService(service, msg.build)
      ) {
        diagnose('服务握手不匹配', retries)
        child.kill()
        return
      }
      build = msg.build.slice(0, 12)
      readyAt = Date.now()
      auth = msg
      discussion?.restarted()
      if (switching) {
        switching = false
        arrived = true
        win?.webContents.reload()
      }
      return
    }
    if (!auth || !msg) return
    if (msg.discussion) discussion?.changed(msg.discussion)
    else committed(msg)
  })
  child.once('close', () => {
    if (child !== proc) return
    auth = undefined
    proc = undefined
    if (quitting) return
    disconnect('offline')
    if (switching && readyAt) return launch()
    diagnose(readyAt ? '本机服务退出' : '服务就绪前退出', retries)
    console.error('本机服务退出', build)
    if (readyAt && Date.now() - readyAt >= 30000) retries = 0
    if (++retries <= 3) {
      restart = setTimeout(launch, 700 * retries)
      return
    }
    void dialog
      .showMessageBox({
        type: 'error',
        message: '本机服务连续退出，已停止自动启动',
        detail:
          '窗口数据目录下可查看 recovery.log。请核对预览版与数据版本、可用空间及其他写者。保留原数据目录，排除故障后重试。数据无法打开时，可以从备份恢复到新目录，原目录不会改动。构建 ' +
          build,
        buttons: ['退出', '重新连接', '从备份恢复'],
        defaultId: 0,
        cancelId: 0,
      })
      .then(({ response }) => {
        if (quitting) return
        if (response !== 1 && response !== 2) return app.quit()
        if (response === 2) recovering = true
        retries = 0
        launch()
      })
  })
}
function call(
  cmd: string,
  project: string,
  body: unknown,
  request: string,
  proof: { owner?: string } = {},
): Promise<unknown> {
  const credentials = auth
  if (!credentials)
    throw Error(switching ? '正在切换数据，完成后自动连接' : '服务正在连接，请稍后重试')
  const data =
    JSON.stringify({
      token: credentials.token,
      version: credentials.version,
      epoch: credentials.epoch,
      cmd,
      project,
      body,
      request,
      ...proof,
    }) + '\n'
  // 讨论可带 5 万字正文和项目状态，上限与 e0d 一致。
  if (Buffer.byteLength(data) > (cmd === 'discuss' ? 524288 : 131072)) throw Error('请求过长')
  return new Promise((resolve, reject) => {
    const s = createConnection(credentials.path, () => s.write(data))
    let raw = ''
    s.setEncoding('utf8')
    s.setTimeout(
      cmd === 'loginCodex'
        ? 140000
        : cmd === 'discussionModels'
          ? 20000
          : [
                'ask',
                'reviseQuestion',
                'accounts',
                'bindRepository',
                'discuss',
                'discussionTask',
                'runCheck',
              ].includes(cmd)
            ? 13000
            : 5000,
      () => s.destroy(Error('请求超时，保留原请求号')),
    )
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
  'reserveSubmission',
  'ackSubmission',
  'edit',
  'domain',
  'role',
  'skill',
  'checkAcceptance',
  'botModel',
  'turnEvents',
  'history',
  'ask',
  'checkQuota',
  'interrupt',
  'project',
  'projects',
  'installation',
  'watch',
  'nextBatch',
  'ackBoard',
  'create',
  'read',
  'ready',
  'reopen',
  'note',
  'goal',
  'reviewGoal',
  'revokeGoal',
  'remember',
  'memoryPolicy',
  'memorySearch',
  'lesson',
  'maintenance',
  'correct',
  'forget',
  'finding',
  'adopt',
  'dismiss',
  'pause',
  'bot',
  'bindRepository',
  'unbindRepository',
  'checks',
  'saveCheck',
  'removeCheck',
  'runCheck',
  'cancelCheck',
  'prepareTask',
  'reviewTask',
  'executeTask',
  'retryCleanup',
  'evidence',
  'settings',
  'accounts',
  'cancelAccounts',
  'loginCodex',
  'rewind',
  'setPreference',
  'profile',
  'reviseQuestion',
  'cancel',
  'draft',
  'saveDraft',
])
// 这些操作点击后直接提交，由主进程附上来源凭证。只接受列出的参数，页面不能夹带其他字段。
const guarded: Record<string, string[]> = {
  bindRepository: ['path'],
  unbindRepository: [],
  prepareTask: ['id', 'rev', 'execute', 'provider', 'model'],
  executeTask: ['id', 'rev', 'attempt', 'provider', 'model', 'supplement', 'citation'],
  reviewTask: ['id', 'rev', 'attempt', 'candidate', 'provider', 'model'],
  retryCleanup: ['id', 'rev', 'attempt', 'candidate'],
  reopen: ['id', 'rev', 'attempt', 'candidate'],
  pause: ['enabled', 'rev'],
  ask: ['id', 'rev', 'provider', 'model', 'question'],
  reviseQuestion: ['id', 'messageRev', 'question'],
  lesson: ['id', 'head', 'op', 'target'],
  correct: ['id', 'text'],
  forget: ['id', 'kind'],
  saveCheck: ['id', 'rev', 'name', 'command', 'timeout', 'output', 'env', 'files'],
  removeCheck: ['id', 'rev'],
  runCheck: ['id', 'ref', 'baseline'],
}
// 连点产生的相同请求合并为一次提交，共用同一结果。提问的编号由页面预留，不在此合并。
const inflight = new Map<string, Promise<unknown>>()
let choosing = false

ipcMain.handle('e0', async (e, cmd, project, body, request) => {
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
    port.once('close', () => {
      if (generation === g) disconnect('offline')
    })
    e.senderFrame.postMessage('updates', null, [channel.port2])
    return
  }
  const globalSubmission = project === 'global' && ['reserveSubmission', 'ackSubmission'].includes(cmd)
  if (
    !globalSubmission &&
    !['projects', 'project', 'installation'].includes(cmd) &&
    (!port || selected !== project || project === 'global')
  )
    throw Error('请先选择项目')
  const g = generation
  if (
    cmd === 'cancelAccounts' &&
    loginAttempt?.project === project &&
    loginAttempt?.ticket === body.ticket
  ) {
    loginAttempt?.cancel()
    return
  }
  if (cmd === 'loginCodex') {
    const credentials = auth
    if (
      !credentials?.owner ||
      loginAttempt ||
      typeof body.ticket !== 'string' ||
      Object.keys(body).length !== 1
    )
      throw Error('登录繁忙或参数错误')
    const ticket = body.ticket
    let cancelled = false
    const attempt = {
      project,
      ticket,
      cancel: () => {
        if (cancelled) return
        cancelled = true
        if (credentials === auth)
          void call('cancelAccounts', project, { ticket }, randomUUID()).catch(() => {})
      },
    }
    loginAttempt = attempt
    try {
      const result = await call(cmd, project, { ticket }, request, { owner: credentials.owner })
      return g === generation && !cancelled ? result : null
    } catch {
      attempt.cancel()
      throw Error('登录未完成')
    } finally {
      loginAttempt = undefined
    }
  }
  if (cmd === 'nextBatch') {
    if (body.after != null && (typeof body.after !== 'string' || body.after.length > 128))
      throw Error('游标无效')
    if (pending || pulling) throw Error('请先确认上一批动态')
    pulling = waiting = true
    dirty = false
    arm()
    try {
      const view = (await call('read', project, { after: body.after }, request)) as { cursor: string }
      if (g !== generation) throw Error('订阅已变化')
      pending = { receipt: randomUUID(), cursor: view.cursor }
      return { ...view, receipt: pending.receipt }
    } catch (error) {
      if (g === generation) disconnect(String(error).includes('未找到项目') ? 'revoked' : 'offline')
      throw error
    } finally {
      if (g === generation) pulling = false
    }
  }
  if (cmd === 'ackBoard') {
    if (!pending || pulling || pending.receipt !== body.receipt || pending.cursor !== body.cursor)
      throw Error('消费确认不匹配')
    pulling = true
    try {
      await call(cmd, project, { cursor: pending.cursor }, request)
      if (g !== generation) throw Error('订阅已变化')
      pending = undefined
      waiting = false
      clearTimeout(deadline)
      deadline = undefined
      flush()
      return
    } finally {
      if (g === generation) pulling = false
    }
  }
  if (cmd === 'bindRepository' || cmd === 'unbindRepository') {
    // 仓库只由系统目录框选定，页面不能传入路径。讨论读取同一目录，回复期间不更换。
    if (Object.keys(body).length) throw Error('参数无效')
    const settled = () => {
      if (discussion?.busy(project)) throw Error('项目讨论正在回复，请等待结束或停止后再更改仓库')
    }
    settled()
    if (cmd === 'bindRepository') {
      const owner = win,
        credentials = auth
      if (!credentials?.owner || choosing) throw Error('服务未连接或已在选择目录')
      choosing = true
      let pick
      try {
        pick = await dialog.showOpenDialog(owner, {
          title: '选择项目仓库',
          message: '选择本机 Git 仓库的根目录。e0 只读取信息，不改动仓库。',
          buttonLabel: '核对并绑定',
          properties: ['openDirectory'],
        })
      } finally {
        choosing = false
      }
      if (g !== generation || owner !== win || credentials !== auth) throw Error('窗口或项目已变化')
      if (pick.canceled || !pick.filePaths[0]) return null
      settled()
      body = { path: pick.filePaths[0] }
    }
  }
  const allowed: string[] | undefined = guarded[cmd]
  if (allowed && Object.keys(body).some((k) => !allowed.includes(k))) throw Error('参数无效')
  if (allowed) {
    if (!auth?.owner) throw Error('服务正在连接，请稍后重试')
    const proof = { owner: auth.owner }
    const key = JSON.stringify([g, cmd, project, body])
    let sent = cmd === 'ask' ? undefined : inflight.get(key)
    if (!sent) {
      sent = call(cmd, project, body, request, proof)
      if (cmd !== 'ask') {
        inflight.set(key, sent)
        const settle = () => inflight.delete(key)
        sent.then(settle, settle)
      }
    }
    const frame = e.senderFrame
    const result = await sent
    if (g !== generation || frame !== e.sender.mainFrame) throw Error('窗口或项目已变化，已丢弃旧响应')
    return result
  }
  const res = await call(cmd, project, body, request)
  if (g !== generation) throw Error('项目已切换，已丢弃旧响应')
  if (cmd === 'installation')
    return {
      ...(res as object),
      desktop: app.getVersion(),
      electron: process.versions.electron,
      node: process.versions.node,
    }
  if (cmd === 'projects') return { ...(res as object), isolated, desktop: app.getVersion() }
  return res
})
// 同时检查脚本已就绪和当前页面的可见控件。离线时允许只显示连接状态。
const usable = `(() => {
  const visible = selector => document.querySelector(selector)?.checkVisibility({
    visibilityProperty:true, opacityProperty:true
  })
  return document.body?.dataset.ready === 'yes' && visible('#online') &&
    (!document.body.classList.contains('connected') || visible('#name') || visible('#projects'))
})()`
function monitor(owner: BrowserWindow) {
  const page = owner.webContents
  let failures = 0,
    reloads = 0,
    healthy = 0,
    navigation = 0
  let timer: ReturnType<typeof setTimeout>
  let paused = false,
    shown = false
  owner.once('show', () => {
    shown = true
  })
  const active = () => !quitting && owner === win && !owner.isDestroyed()
  function schedule() {
    clearTimeout(timer)
    if (active() && !paused) timer = setTimeout(probe, 2500)
  }
  function load() {
    void owner.loadFile(file).catch(() => {
      if (active()) console.error('窗口加载失败', build)
    })
    schedule()
  }
  function recover(reason: string) {
    if (!active() || paused) return
    navigation++
    clearTimeout(timer)
    closeStream()
    diagnose(reason, reloads)
    console.error(reason, build)
    healthy = failures = 0
    if (++reloads <= 2) return load()
    paused = true
    void dialog
      .showMessageBox(owner, {
        type: 'error',
        message: '窗口连续加载失败',
        detail: reason + ' · 构建 ' + build,
        buttons: ['退出', '重新加载'],
        defaultId: 0,
        cancelId: 0,
      })
      .then(({ response }) => {
        if (!active()) return
        if (response !== 1) return app.quit()
        paused = false
        reloads = 0
        load()
      })
  }
  async function probe() {
    if (!active()) return
    if (owner.isMinimized() || (shown && !owner.isVisible())) return schedule()
    const attempt = navigation
    let timeout: ReturnType<typeof setTimeout> | undefined
    const ok = await Promise.race([
      page.executeJavaScript(usable).catch(() => false),
      new Promise<boolean>((resolve) => {
        timeout = setTimeout(() => resolve(false), 2500)
      }),
    ])
    clearTimeout(timeout)
    if (!active() || attempt !== navigation) return
    if (ok) {
      failures = 0
      if (++healthy >= 12) reloads = 0
    } else {
      healthy = 0
      if (++failures >= 2) return recover('窗口白屏或无响应')
    }
    schedule()
  }
  page.on('did-start-navigation', () => {
    navigation++
    schedule()
  })
  page.on('render-process-gone', () => recover('渲染进程退出'))
  owner.on('closed', () => clearTimeout(timer))
  load()
}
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
    // macOS 侧栏使用系统磨砂材质，页面内画布区域保持不透明。
    ...(process.platform === 'darwin'
      ? { vibrancy: 'sidebar' as const, visualEffectState: 'followWindow' as const, backgroundColor: '#00000000' }
      : { backgroundColor: '#131719' }),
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
  monitor(win)
}
app.on('activate', () => {
  if (app.isReady()) windowOpen()
})
app.on('before-quit', () => {
  quitting = true
  clearTimeout(restart)
  proc?.stdin.end('\n')
})
app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit()
})
if (!app.requestSingleInstanceLock()) app.quit()
else {
  app.on('second-instance', windowOpen)
  void app.whenReady().then(() => {
    // 界面为深色设计，系统材质也固定用深色外观。
    nativeTheme.themeSource = 'dark'
    if (process.platform === 'darwin') app.dock?.setIcon(join(__dirname, 'e0.png'))
    launch()
    discussion = installChat(
      () => win,
      root,
      pathToFileURL(file).href,
      // 发送讨论和转为任务同样要求来源凭证，窗口已由讨论通道核对。
      async (cmd, project, body) => call(cmd, project, body, randomUUID(), { owner: auth?.owner }),
    )
    installBackup(
      () => win,
      pathToFileURL(file).href,
      async (cmd, body) => call(cmd, 'global', body, randomUUID(), { owner: auth?.owner }),
      () => {
        switching = true
        auth = undefined
        disconnect('offline')
      },
      () => {
        const first = arrived
        arrived = false
        return first
      },
    )
    windowOpen()
  })
}
