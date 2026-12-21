const { test } = require('node:test')
const assert = require('node:assert/strict')
const ts = require('typescript')
const fs = require('node:fs')
const vm = require('node:vm')

// 加载实际桥与主进程处理器，替换窗口、原生对话框和套接字边界。
function harness() {
  let handle, api
  const calls = [],
    dialogs = []
  const frame = {
    postMessage() {},
    url: require('node:url').pathToFileURL(__dirname + '/../desktop/index.html').href,
  }
  const sender = { mainFrame: frame }
  const electron = {
    app: {
      getPath: () => '/模拟',
      setPath() {},
      on() {},
      requestSingleInstanceLock: () => false,
      quit() {},
    },
    MessageChannelMain: class {
      port1 = { close() {} }
      port2 = {}
    },
    ipcMain: { handle: (_, fn) => (handle = fn) },
    ipcRenderer: { on() {}, invoke: (_, ...args) => handle({ sender, senderFrame: frame }, ...args) },
    contextBridge: { exposeInMainWorld: (_, value) => (api = value) },
    dialog: {
      showMessageBox: (_, options) => new Promise((resolve) => dialogs.push({ options, resolve })),
    },
  }
  function load(name, extra = '') {
    const js = ts.transpileModule(fs.readFileSync('desktop/' + name + '.ts', 'utf8'), {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    }).outputText
    vm.runInNewContext(js + extra, {
      require: (k) => (k === 'electron' ? electron : require(k)),
      __dirname: __dirname + '/../desktop',
      exports: {},
      process: { argv: [] },
      crypto,
      Buffer,
      sender,
      calls,
      AbortController,
      setTimeout,
      clearTimeout,
    })
  }
  load(
    'main',
    `
 win={webContents:sender}; selected='p'; port={close(){}};auth={owner:'owner'};
 call=async (...args)=>{calls.push(args);return args[4]?.preview? {ticket:'private',detail:'项目甲 任务乙'}:{receipt:'ok'}}
 `,
  )
  load('preload')
  return { api, calls, dialogs, handle, sender }
}
test('页面直接调用不能自行批准', async () => {
  const { api, calls } = harness()
  await assert.rejects(api.approve('p', { id: 't', attempt: 'a', candidate: 'c', confirmed: true }))
  assert.equal(calls.length, 0)
})
const nextTurn = () => new Promise((resolve) => setImmediate(resolve))
const target = { id: 't', attempt: 'a', candidate: 'c', rev: 1 }
test('合法参数直调仍等待原生决定，拒绝和暂缓不消费，禁止并发弹窗', async () => {
  const { api, calls, dialogs } = harness()
  for (const response of [0, 1, 2]) {
    const result = api.permit('p', target, 'request')
    await nextTurn()
    assert.equal(calls.length, response + 1)
    assert.equal(calls.at(-1)[4].preview, 'owner')
    const dialog = dialogs.at(-1)
    assert.match(dialog.options.message, /仅允许测试/)
    assert.match(dialog.options.detail, /项目甲/)
    assert.notEqual(dialog.options.defaultId, 2)
    await assert.rejects(api.approve('p', target), /待确认/)
    dialog.resolve({ response })
    if (response === 2) assert.equal((await result).receipt, 'ok')
    else await assert.rejects(result, /拒绝|暂缓/)
  }
  assert.equal(calls.length, 4)
  assert.equal(calls[3][4].ticket, 'private')
})
test('伪造窗口、跨项目和确认期间更换主框架均不转发决定', async () => {
  const { api, calls, dialogs, handle, sender } = harness()
  await assert.rejects(
    handle({ sender: {}, senderFrame: sender.mainFrame }, 'approve', 'p', target, 'r'),
    /窗口/,
  )
  await assert.rejects(api.approve('other', target), /选择项目/)
  assert.equal(calls.length, 0)
  const pending = api.mergeOnly('p', target)
  await nextTurn()
  sender.mainFrame = { ...sender.mainFrame }
  dialogs[0].resolve({ response: 2 })
  await assert.rejects(pending, /已变化/)
  assert.equal(calls.length, 1)
})
test('订阅切换使正在显示的确认失效', async () => {
  const { api, calls, dialogs } = harness()
  const pending = api.approve('p', target)
  await nextTurn()
  await api.watch('global')
  dialogs[0].resolve({ response: 2 })
  await assert.rejects(pending, /已变化/)
  assert.equal(calls.length, 1)
})
