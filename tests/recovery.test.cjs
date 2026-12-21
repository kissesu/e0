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
function harness() {
  const children = [],
    dialogs = [],
    events = [],
    timers = new Map()
  const app = Object.assign(new EventEmitter(), {
    getPath: () => '/模拟',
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
    spawn() {
      const child = Object.assign(new EventEmitter(), {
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
    exports: {},
    __dirname: '/模拟',
    process: { argv: [] },
    owner,
    console: { error: (...args) => events.push(args) },
    require: (k) =>
      ({
        electron: electron,
        'node:child_process': childProcess,
        'node:readline': { createInterface: ({ input }) => input },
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
