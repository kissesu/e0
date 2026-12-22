import {
  app,
  systemPreferences,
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
import { installChat } from './chat'
const file = join(__dirname, 'index.html')
const isolated = process.argv.includes('--isolated')
if (
  isolated &&
  realpathSync(tmpdir())
    .split('/')
    .some((part) => ['e0-Preview', 'e0-Window'].includes(part))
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
let stopVision: (() => void) | undefined
let discussion: ReturnType<typeof installChat> | undefined
let loginAttempt: { project: string; ticket: string; cancel: () => void } | undefined
function closeStream() {
  loginAttempt?.cancel()
  stopVision?.()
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
  const child = spawn(service, [root, isolated ? '--isolated' : '--preview'], { stdio: 'pipe' })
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
      return
    }
    if (auth && msg) committed(msg)
  })
  child.once('close', () => {
    if (child !== proc) return
    auth = undefined
    proc = undefined
    if (quitting) return
    disconnect('offline')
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
          '窗口数据目录下可查看 recovery.log。请核对预览版与数据版本、可用空间及其他写者。保留原数据目录，排除故障后重试。构建 ' +
          build,
        buttons: ['退出', '重新连接'],
        defaultId: 0,
        cancelId: 0,
      })
      .then(({ response }) => {
        if (quitting) return
        if (response !== 1) return app.quit()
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
  proof: { loginOwner?: string; preview?: string; ticket?: string; window?: number } = {},
): Promise<unknown> {
  const credentials = auth
  if (!credentials) throw Error('服务正在连接，请稍后重试')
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
  if (Buffer.byteLength(data) > 131072) throw Error('请求过长')
  return new Promise((resolve, reject) => {
    const s = createConnection(credentials.path, () => s.write(data))
    let raw = ''
    s.setEncoding('utf8')
    s.setTimeout(
      cmd === 'loginCodex'
        ? 140000
        : ['ask', 'reviseQuestion', 'accounts', 'bindRepository'].includes(cmd)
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
  ...(isolated
    ? [
        'sessions',
        'openSession',
        'stagePart',
        'queueMessage',
        'turnEvents',
        'sessionHistory',
        'messageReceipt',
        'readPart',
        'editMessage',
        'cancelMessage',
      ]
    : []),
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
  'vision',
  'recurrence',
  'adopt',
  'dismiss',
  'pilot',
  'pause',
  'bot',
  'bindRepository',
  'unbindRepository',
  'prepareTask',
  'reviewTask',
  'executeTask',
  'run',
  'permit',
  'approve',
  'mergeOnly',
  'accept',
  'retryCleanup',
  'evidence',
  'actions',
  'actionRule',
  'settings',
  'accounts',
  'cancelAccounts',
  'loginCodex',
  'rewind',
  'setPreference',
  'macStatus',
  'profile',
  'reviseQuestion',
  'reject',
  'cancel',
  'draft',
  'saveDraft',
])
const effects = new Map([
  ['vision', '允许一次隔离样例画面验证并回写原卡、关联发现和候选？'],
  ['bindRepository', '将项目绑定到所选仓库、当前分支与提交'],
  ['unbindRepository', '解除项目与仓库的绑定，不改动仓库'],
  ['reviewTask', '发送候选差异至独立模型，只读复核，通过后进行文本测试'],
  ['executeTask', '发送任务至所选模型，仅允许一次文本追加并生成候选，不合入'],
  ['prepareTask', '在临时仓库登记独占工作树，保留现场和预留额度，不启动模型'],
  ['permit', '仅允许测试当前候选，不授权合入'],
  ['approve', '批准当前样例快进合入与签收，随后检查回收'],
  ['mergeOnly', '仅快进合入样例，后继仍需等待签收'],
  ['accept', '核对样例主线并签收，解除后继等待并检查回收'],
  ['retryCleanup', '重新检查并回收样例工作树'],
  ['reopen', '重新打开任务，后继可能停止或需要重新验证'],
  ['actionRule', '更改动作许可、命令登记或恢复内置保护规则'],
  ['lesson', '确认项目经验操作'],
  ['forget', '遗忘此项目记忆来源'],
  ['correct', '撤回原偏好并保存纠正内容'],
  ['ask', '发送问题给外部模型，可能产生费用'],
  ['reviseQuestion', '替换待发送给外部模型的问题，可能产生费用'],
  ['pilot', '开启自主运行，自动推进本项目的隔离演练待办'],
  ['pause', '恢复项目，待处理的演练和模型请求可能继续执行'],
])
let confirming = false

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
    const credentials = auth,
      owner = win,
      frame = e.senderFrame
    if (
      !credentials?.owner ||
      confirming ||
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
      confirming = true
      let choice
      try {
        choice = await dialog.showMessageBox(owner, {
          type: 'question',
          message: '为 e0 登录 ChatGPT？',
          detail:
            '使用官方浏览器登录。重新登录会更换 e0 使用的账号，不影响终端。凭据由 Codex 存入系统钥匙串。此次操作不发送任务，也不授权付费。',
          buttons: ['取消', '继续登录'],
          defaultId: 0,
          cancelId: 0,
        })
      } finally {
        confirming = false
      }
      if (
        choice.response !== 1 ||
        cancelled ||
        g !== generation ||
        owner !== win ||
        credentials !== auth ||
        frame !== e.sender.mainFrame ||
        frame.url !== pathToFileURL(file).href
      )
        return null
      const result = await call(cmd, project, { ticket }, request, { loginOwner: credentials.owner })
      return g === generation && !cancelled ? result : null
    } catch {
      attempt.cancel()
      throw Error('登录未完成')
    } finally {
      loginAttempt = undefined
    }
  }
  if (cmd === 'macStatus') {
    if (process.platform !== 'darwin') return null
    return {
      screen: systemPreferences.getMediaAccessStatus('screen'),
      trusted: systemPreferences.isTrustedAccessibilityClient(false),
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
    if (Object.keys(body).length) throw Error('确认参数无效')
    const settled = () => {
      if (discussion?.busy(project)) throw Error('项目讨论正在回复，请等待结束或停止后再更改仓库')
    }
    settled()
    if (cmd === 'bindRepository') {
      const owner = win,
        credentials = auth
      if (!credentials?.owner || confirming) throw Error('服务未连接或已有待确认操作')
      confirming = true
      let pick
      try {
        pick = await dialog.showOpenDialog(owner, {
          title: '选择项目仓库',
          message: '选择本机 Git 仓库的根目录。e0 只读取信息，不改动仓库。',
          buttonLabel: '核对并绑定',
          properties: ['openDirectory'],
        })
      } finally {
        confirming = false
      }
      if (g !== generation || owner !== win || credentials !== auth) throw Error('确认窗口或项目已变化')
      if (pick.canceled || !pick.filePaths[0]) return null
      settled()
      body = { path: pick.filePaths[0] }
    }
  }
  if (cmd === 'vision' && !isolated) throw Error('仅限隔离测试窗口')
  if (cmd === 'pause' && body.enabled === true) stopVision?.()
  const effect = effects.get(cmd)
  let proof = {}
  if (
    effect &&
    !(cmd === 'pilot' && body.enabled === false) &&
    !(cmd === 'pause' && body.enabled === true)
  ) {
    const owner = win,
      credentials = auth,
      frame = e.senderFrame
    if (!credentials?.owner || confirming) throw Error('服务未连接或已有待确认操作')
    const allowed =
      cmd === 'vision'
        ? ['id', 'rev', 'attempt', 'candidate', 'delivery']
        : ['bindRepository', 'unbindRepository'].includes(cmd)
          ? ['path']
          : cmd === 'reviewTask'
            ? ['id', 'rev', 'attempt', 'candidate', 'provider', 'model']
            : cmd === 'executeTask'
              ? ['id', 'rev', 'attempt', 'provider', 'model', 'supplement', 'source', 'citation']
              : cmd === 'actionRule'
                ? ['op', 'id', 'seq', 'rule']
                : cmd === 'prepareTask'
                  ? ['id', 'rev']
                  : ['pilot', 'pause'].includes(cmd)
                    ? ['enabled', 'rev']
                    : cmd === 'ask'
                      ? ['id', 'rev', 'provider', 'model', 'question']
                      : cmd === 'reviseQuestion'
                        ? ['id', 'messageRev', 'question']
                        : cmd === 'lesson'
                          ? ['id', 'head', 'op', 'target']
                          : cmd === 'correct'
                            ? ['id', 'text']
                            : cmd === 'forget'
                              ? ['id', 'kind']
                              : ['id', 'rev', 'attempt', 'candidate']
    if (Object.keys(body).some((k) => !allowed.includes(k))) throw Error('确认参数无效')
    function checkWindow() {
      if (
        g !== generation ||
        credentials !== auth ||
        owner !== win ||
        frame !== e.sender.mainFrame ||
        frame?.url !== pathToFileURL(file).href
      )
        throw Error('确认窗口或项目已变化')
    }
    confirming = true
    try {
      const preview = (await call(cmd, project, body, request, { preview: credentials.owner })) as {
        ticket: string
        detail: string
        permitMessage?: string
        cached?: unknown
      }
      checkWindow()
      if ('cached' in preview) return preview.cached
      if (!preview.ticket) throw Error('缺少确认目标')
      // 用户在界面上的点击即为同意，不再逐次弹系统确认框。
      proof = { ticket: preview.ticket }
      if (cmd === 'vision') {
        const { openExercise } = await import('./vision')
        checkWindow()
        const test = await openExercise()
        let grant: string | undefined
        const stop = () => {
          test.revoke()
          if (!test.win.isDestroyed()) test.win.destroy()
        }
        stopVision = stop
        const timeout = setTimeout(stop, 10000)
        try {
          checkWindow()
          const result = (await call(cmd, project, body, request, {
            ...proof,
            window: test.win.id,
          })) as { grant: string }
          grant = result.grant
          if (!grant) throw Error('没有画面授权')
          checkWindow()
          const token = await test.grant(true)
          checkWindow()
          const frame = await test.capture(token)
          checkWindow()
          const receipt = await call('visionFrame', project, { grant, ...frame }, randomUUID())
          grant = undefined
          checkWindow()
          return receipt
        } finally {
          clearTimeout(timeout)
          stopVision = undefined
          stop()
          if (grant && auth === credentials)
            await call('visionStop', project, { grant }, randomUUID()).catch(() => {})
        }
      }
    } finally {
      confirming = false
    }
  }
  const res = await call(cmd, project, body, request, proof)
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
      async (p) => ((await call('repository', p, {}, randomUUID())) as { path: string } | null)?.path,
    )
    windowOpen()
  })
}
