const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const { EventEmitter } = require('node:events')
const ts = require('typescript')
const js = ts.transpile(require('node:fs').readFileSync('desktop/main.ts', 'utf8'), {
  target: ts.ScriptTarget.ES2022,
  module: ts.ModuleKind.CommonJS,
})

// 使用实际主进程的恢复逻辑。时钟、服务和 Electron 窗口均为进程内替身。
function harness(folder, staged = false) {
  const children = [],
    dialogs = [],
    events = [],
    timers = new Map()
  const app = Object.assign(new EventEmitter(), {
    getPath: () => folder ?? '/模拟',
    setPath() {},
    requestSingleInstanceLock: () => false,
    quit() {},
  })
  const electron = {
    app,
    ipcMain: { handle() {} },
    dialog: {
      showMessageBox(...args) {
        return new Promise((resolve) => dialogs.push({ options: args.at(-1), resolve }))
      },
    },
  }
  const childProcess = {
    spawn(file, args) {
      const child = Object.assign(new EventEmitter(), {
        file,
        args,
        stdout: new EventEmitter(),
        stderr: new EventEmitter(),
        stdin: { end() {} },
        kill() {
          this.killed = true
        },
      })
      children.push(child)
      return child
    },
  }
  const owner = Object.assign(new EventEmitter(), {
    isDestroyed: () => false,
    isVisible: () => true,
    isMinimized: () => false,
    loads: 0,
    async loadFile() {
      this.loads++
    },
    webContents: Object.assign(new EventEmitter(), {
      isCrashed: () => false,
      executeJavaScript: async (code) =>
        vm.runInNewContext(code, {
          document: {
            body: { dataset: { ready: 'yes' }, classList: { contains: () => true } },
            querySelector: () => ({ checkVisibility: () => !owner.blank }),
          },
        }),
    }),
  })
  const context = vm.createContext({
    Buffer,
    exports: {},
    __dirname: staged ? folder + '/Resources/app/dist' : '/模拟',
    process: { argv: staged ? ['--isolated'] : [], resourcesPath: folder },
    owner,
    console: { error: (...args) => events.push(args) },
    require: (k) =>
      ({
        electron: electron,
        'node:fs': folder
          ? require('node:fs')
          : {
              openSync() {
                throw Error('模拟只读目录')
              },
            },
        'node:os': staged ? { tmpdir: () => folder } : require('node:os'),
        'node:child_process': childProcess,
        'node:readline': { createInterface: ({ input }) => input },
        './backup': { installBackup() {} },
        './chat': { installChat() {} },
      })[k] ?? require(k),
    setTimeout(fn, ms) {
      timers.set(fn, ms)
      return fn
    },
    clearTimeout(fn) {
      timers.delete(fn)
    },
  })
  const run = (code) => vm.runInContext(code, context)
  run(js + '\nwin=owner')
  async function tick() {
    const [fn] = timers.keys()
    assert.ok(fn)
    timers.delete(fn)
    await fn()
  }
  return { owner, run, children, timers, dialogs, events, tick, app }
}
test('可见控件连续缺失才重载，渲染崩溃共用重试上限，关闭后停止', async () => {
  const { owner, run, tick, dialogs, timers } = harness()
  run('monitor(win)')
  owner.blank = true
  await tick()
  owner.blank = false
  await tick()
  assert.equal(owner.loads, 1)
  owner.blank = true
  await tick()
  await tick()
  assert.equal(owner.loads, 2)
  owner.webContents.emit('render-process-gone')
  owner.webContents.emit('render-process-gone')
  assert.equal(owner.loads, 3)
  assert.equal(timers.size, 0)
  assert.match(dialogs[0].options.message, /窗口/)
  dialogs[0].resolve({ response: 1 })
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(owner.loads, 4)
  owner.emit('closed')
  assert.equal(timers.size, 0)
})
test('服务退出撤销原会话，错版拒接，重试耗尽可手动恢复，退出取消重启', async () => {
  const { run, children, events, timers, tick, dialogs, app } = harness()
  run("launch();launch();selected='甲'")
  assert.equal(children.length, 1)
  const hello = (version) =>
    children.at(-1).stdout.emit('line', JSON.stringify({ version, token: '模拟', build: '样例构建' }))
  hello(1)
  assert.ok(run('auth'))
  children[0].emit('close')
  assert.equal(run('auth'), undefined)
  assert.equal(run('selected'), '')
  assert.ok(events.flat().includes('样例构建'))
  await tick()
  hello(99)
  assert.ok(children[1].killed)
  assert.equal(run('auth'), undefined)
  for (let i = 1; i <= 3; i++) {
    children[i].emit('close')
    if (i < 3) await tick()
  }
  assert.equal(timers.size, 0)
  assert.match(dialogs[0].options.message, /服务/)
  dialogs[0].resolve({ response: 1 })
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(children.length, 5)
  children[4].emit('close')
  assert.equal(timers.size, 1)
  app.emit('before-quit')
  assert.equal(timers.size, 0)
})

test('数据打不开时由本人选择从备份恢复，切换数据的退出不算故障，新服务就绪后重新载入', async () => {
  const { run, children, timers, tick, dialogs, owner, events } = harness()
  let reloads = 0
  owner.webContents.reload = () => reloads++
  run('launch()')
  for (let i = 0; i <= 3; i++) {
    children[i].emit('close')
    if (i < 3) await tick()
  }
  assert.ok(children.every((child) => child.args.length === 2))
  assert.deepEqual([...dialogs[0].options.buttons], ['退出', '重新连接', '从备份恢复'])
  assert.match(dialogs[0].options.detail, /恢复到新目录，原目录不会改动/)
  dialogs[0].resolve({ response: 2 })
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(children[4].args[2], '--recover')
  const hello = () =>
    children.at(-1).stdout.emit('line', JSON.stringify({ version: 1, token: '模拟', build: '样例构建' }))
  hello()
  assert.equal(reloads, 0)

  // 服务答应切换后自行退出，立即重新启动，不提示故障也不占用重试次数。
  const before = events.length
  run('switching=true;auth=undefined')
  assert.throws(() => run("call('projects','global',{},'请求')"), /正在切换数据/)
  children[4].emit('close')
  assert.equal(children.length, 6)
  assert.equal(timers.size, 0)
  assert.equal(events.length, before)
  assert.equal(reloads, 0)
  hello()
  assert.equal(reloads, 1)
  assert.equal(run('arrived'), true)
  // 之后的意外退出仍按故障处理。
  children[5].emit('close')
  assert.equal(timers.size, 1)
  assert.ok(events.length > before)
})

test('讨论提示只交给讨论通道，握手后通知重新读取，看板提示照常处理', () => {
  const { run, children } = harness()
  run(`
    seen=[]; launch()
    discussion={changed:(list)=>seen.push(['讨论',...list]),restarted:()=>seen.push(['重启'])}
    selected='甲'; port={postMessage:(m)=>seen.push(['看板',m.project]),close(){}}
  `)
  const line = (v) => children[0].stdout.emit('line', JSON.stringify(v))
  // 握手之前的内容不处理。
  line({ discussion: ['甲'] })
  line({ version: 1, token: '模拟', build: '样例构建' })
  line({ discussion: ['甲', '乙'] })
  line({ committed: ['甲'] })
  assert.deepEqual(structuredClone(run('seen')), [['重启'], ['讨论', '甲', '乙'], ['看板', '甲']])
})

test('离线日志限长，不写握手内容，不跟随链接', (t) => {
  const fs = require('node:fs')
  const path = require('node:path')
  const folder = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-i2-'))
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  const file = path.join(folder, 'recovery.log')
  fs.writeFileSync(file, 'a'.repeat(65536))
  const { run, children } = harness(folder)
  run('launch()')
  children[0].stdout.emit(
    'line',
    JSON.stringify({ version: 99, token: '模拟敏感字段', build: '模拟版本' }),
  )
  children[0].emit('close')
  const lines = fs.readFileSync(file, 'utf8')
  assert.doesNotMatch(lines, /模拟/)
  assert.deepEqual(
    lines
      .trim()
      .split('\n')
      .map((x) => JSON.parse(x).event),
    ['服务握手不匹配', '服务就绪前退出'],
  )
  fs.renameSync(file, file + '.old')
  fs.symlinkSync(file + '.old', file)
  run("diagnose('本机服务退出',1)")
  assert.equal(fs.readFileSync(file, 'utf8'), lines)
})

test('A1 打包入口只启动包内服务，拒绝与可执行文件摘要不符的握手', (t) => {
  const fs = require('node:fs')
  const path = require('node:path')
  const folder = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'a1-'))
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  const file = path.join(folder, 'app/runtime/bin/e0d')
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, '服务替身')
  const digest = require('node:crypto').createHash('sha256').update(fs.readFileSync(file)).digest('hex')
  for (const build of ['错版', digest]) {
    const { app, run, children } = harness(folder)
    app.isPackaged = true
    run('launch()')
    const [child] = children
    assert.equal(child.file, file)
    assert.deepEqual([...child.args], [path.join(folder, 'e0-Preview'), '--preview'])
    child.stdout.emit('line', JSON.stringify({ version: 1, token: '模拟', build }))
    assert.equal(Boolean(run('auth')), build === digest)
    assert.equal(Boolean(child.killed), build !== digest)
  }
})

test('W8 开发外壳打开隔离应用层时仍选择包内服务并拒绝错版', (t) => {
  const fs = require('node:fs')
  const path = require('node:path')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-w8-'))
  t.after(() => fs.rmSync(tmp, { recursive: true, force: true }))
  const resources = path.join(tmp, 'Resources')
  fs.mkdirSync(resources)
  const file = require('../desktop/stage.cjs').stage(
    resources,
    path.resolve('target/debug/e0d'),
    path.resolve('dist'),
  )
  const { run, children } = harness(tmp, true)
  run('launch()')
  const [child] = children
  assert.equal(child.file, file)
  assert.equal(child.args[1], '--isolated')
  child.stdout.emit('line', JSON.stringify({ version: 1, token: '模拟', build: '错版' }))
  assert.equal(child.killed, true)
})
