const { test } = require('node:test')
const assert = require('node:assert/strict')
const ts = require('typescript')
const fs = require('node:fs')
const vm = require('node:vm')

// 加载实际桥与主进程处理器，替换窗口、原生对话框和套接字边界。
function harness() {
  let handle, api
  const stream = { messages: [], states: [], ports: [] }
  const calls = [],
    dialogs = []
  const frame = {
    postMessage() {},
    send: (_, state) => stream.states.push(state),
    url: require('node:url').pathToFileURL(__dirname + '/../desktop/index.html').href,
  }
  const sender = { mainFrame: frame, isCrashed: () => false }
  const electron = {
    app: {
      getPath: () => '/模拟',
      setPath() {},
      on() {},
      requestSingleInstanceLock: () => false,
      quit() {},
    },
    MessageChannelMain: class {
      port1 = {
        close() {
          this.closed = true
        },
        once(_, fn) {
          this.drop = fn
        },
        postMessage(msg) {
          stream.messages.push(msg)
        },
      }
      constructor() {
        stream.ports.push(this.port1)
      }
      port2 = {}
    },
    ipcMain: { handle: (_, fn) => (handle = fn) },
    ipcRenderer: { on() {}, invoke: (_, ...args) => handle({ sender, senderFrame: frame }, ...args) },
    contextBridge: { exposeInMainWorld: (_, value) => (api = value) },
    dialog: {
      showMessageBox: (_, options) => new Promise((resolve) => dialogs.push({ options, resolve })),
      showOpenDialog: (_, options) => new Promise((resolve) => dialogs.push({ options, resolve })),
    },
  }
  function load(name, extra = '') {
    const js = ts.transpileModule(fs.readFileSync('desktop/' + name + '.ts', 'utf8'), {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    }).outputText
    vm.runInNewContext(js + extra, {
      require: (k) => {
        if (k === './chat') return { installChat() {} }
        return k === 'electron' ? electron : require(k)
      },
      __dirname: __dirname + '/../desktop',
      exports: {},
      process: { argv: [] },
      crypto,
      Buffer,
      sender,
      calls,
      AbortController,
      stream,
      setTimeout(fn, ms) {
        stream.timeout = fn
        stream.ms = ms
        return 1
      },
      clearTimeout() {
        stream.timeout = undefined
      },
    })
  }
  load(
    'main',
    `
 win={webContents:sender}; selected='p'; port={close(){}};auth={owner:'owner'};
 discussion={busy:()=>stream.busy};
 stream.commit=committed
 call=async (...args)=>{calls.push(args);
 if(args[0]==='projects')return {projects:[{id:'p'}]}
 if(args[0]==='read')return {project:'p',cursor:'c'}
 if(args[4]?.preview)await stream.hold
 return args[4]?.preview? {ticket:stream.ticket ?? 'private',detail:'项目甲 任务乙'}:{receipt:'ok'}}
 `,
  )
  load('preload')
  return { api, calls, dialogs, handle, sender, stream }
}
test('旧流水线、手工会话和画面演示的入口不再存在，页面不能夹带确认标记', async () => {
  const { api, calls, handle, sender } = harness()
  const frame = sender.mainFrame
  for (const cmd of [
    ...['run', 'permit', 'approve', 'mergeOnly', 'accept', 'reject', 'pilot'],
    ...['vision', 'visionFrame', 'visionStop', 'recurrence', 'sessions', 'openSession'],
    ...['stagePart', 'queueMessage', 'editMessage', 'cancelMessage', 'sessionHistory'],
    ...['messageReceipt', 'readPart', 'dispatchMessage', 'sessionEvent'],
  ]) {
    assert.equal(api[cmd], undefined)
    await assert.rejects(handle({ sender, senderFrame: frame }, cmd, 'p', target, 'r'), /请求无效/)
  }
  await assert.rejects(api.retryCleanup('p', { ...target, confirmed: true }), /参数无效/)
  assert.equal(calls.length, 0)
})
const nextTurn = () => new Promise((resolve) => setImmediate(resolve))
const target = { id: 't', attempt: 'a', candidate: 'c', rev: 1 }
// 核对目标期间停在服务端，用来在签发票据前后改变窗口状态。
function hold(stream) {
  let release
  stream.hold = new Promise((resolve) => (release = resolve))
  return release
}
test('合法参数直调先由服务核对目标再提交票据，核对期间拒绝其他确认', async () => {
  const { api, calls, stream, dialogs } = harness()
  const release = hold(stream)
  const result = api.retryCleanup('p', target, 'request')
  await nextTurn()
  assert.deepEqual(structuredClone(calls), [
    ['retryCleanup', 'p', target, 'request', { preview: 'owner' }],
  ])
  await assert.rejects(api.reopen('p', target), /待确认/)
  assert.equal(calls.length, 1)
  release()
  assert.equal((await result).receipt, 'ok')
  assert.deepEqual(structuredClone(calls.slice(1)), [
    ['retryCleanup', 'p', target, 'request', { ticket: 'private' }],
  ])
  assert.equal(dialogs.length, 0)
})
test('伪造窗口、跨项目和核对期间更换主框架均不转发决定', async () => {
  const { api, calls, handle, sender, stream } = harness()
  await assert.rejects(
    handle({ sender: {}, senderFrame: sender.mainFrame }, 'retryCleanup', 'p', target, 'r'),
    /窗口/,
  )
  await assert.rejects(api.retryCleanup('other', target), /选择项目/)
  assert.equal(calls.length, 0)
  const release = hold(stream)
  const pending = api.retryCleanup('p', target)
  await nextTurn()
  sender.mainFrame = { ...sender.mainFrame }
  release()
  await assert.rejects(pending, /已变化/)
  assert.equal(calls.length, 1)
})
test('订阅切换使正在核对的确认失效', async () => {
  const { api, calls, stream } = harness()
  const release = hold(stream)
  const pending = api.retryCleanup('p', target)
  await nextTurn()
  await api.watch('global')
  release()
  await assert.rejects(pending, /已变化/)
  assert.equal(calls.length, 1)
})

test('慢窗口仅存一批，普通读取和冒认不放行，超时后旧确认无效', async () => {
  const { api, stream, calls } = harness()
  await api.watch('p')
  stream.commit({ committed: ['q'] })
  assert.equal(stream.messages.length, 0)
  stream.commit({ committed: ['p'] })
  const batch = await api.nextBatch('p')
  for (let i = 0; i < 10000; i++) stream.commit({ committed: ['p'] })
  await api.read('p')
  await assert.rejects(api.nextBatch('p'), /上一批/)
  await assert.rejects(api.ackBoard('p', { cursor: 'c', receipt: '假' }), /不匹配/)
  assert.equal(stream.messages.length, 1)
  assert.deepEqual(Object.keys(stream.messages[0]), ['project'])
  assert.equal(calls.filter((x) => x[0] === 'ackBoard').length, 0)
  await api.ackBoard('p', batch)
  assert.equal(stream.messages.length, 2)
  const stale = await api.nextBatch('p')
  assert.equal(stream.ms, 15000)
  stream.timeout()
  assert.equal(stream.ports[0].closed, true)
  assert.deepEqual(stream.states, ['offline'])
  await api.watch('p')
  await assert.rejects(api.ackBoard('p', stale), /不匹配/)
  stream.ports[0].drop()
  stream.ports[1].drop()
  await assert.rejects(api.read('p'), /选择项目/)
  assert.deepEqual(stream.states, ['offline', 'offline'])
})
test('确认期间撤权先于更新，旧端口、待确认操作和在途批次同时失效', async () => {
  const { api, stream, calls } = harness()
  await api.watch('p')
  const batch = await api.nextBatch('p')
  const release = hold(stream)
  const pending = api.retryCleanup('p', target)
  await nextTurn()
  stream.commit({ invalidate: ['p'], committed: ['p'] })
  release()
  await assert.rejects(pending, /已变化/)
  await assert.rejects(api.ackBoard('p', batch), /选择项目/)
  assert.equal(stream.messages.length, 0)
  assert.equal(stream.ports[0].closed, true)
  assert.deepEqual(stream.states, ['revoked'])
  assert.equal(calls.filter((x) => x[0] === 'retryCleanup').length, 1)
})
test('经验拆合与分享先核对再提交，拒绝夹带原文和跨项目提交', async () => {
  const { api, calls, stream } = harness()
  const item = { op: 'share', id: '经验', head: '修订', target: '乙' }
  await assert.rejects(api.lesson('p', { ...item, text: '原话' }), /确认参数/)
  await assert.rejects(api.lesson('other', item), /选择项目/)
  assert.equal(calls.length, 0)
  stream.ticket = ''
  await assert.rejects(api.lesson('p', item), /缺少确认目标/)
  assert.equal(calls.length, 1)
  stream.ticket = undefined
  await api.lesson('p', { ...item, op: 'move' })
  assert.equal(calls.at(-1)[4].ticket, 'private')
})

test('仓库只由系统目录框选定，页面不能传路径，取消和讨论回复中均不提交', async () => {
  const { api, calls, dialogs, stream } = harness()
  for (const body of [{ path: '/临时' }, { base: '伪造' }]) {
    await assert.rejects(api.bindRepository('p', body), /参数无效/)
    await assert.rejects(api.unbindRepository('p', body), /参数无效/)
  }
  await assert.rejects(api.bindRepository('other'), /选择项目/)
  stream.busy = true
  await assert.rejects(api.bindRepository('p'), /正在回复/)
  await assert.rejects(api.unbindRepository('p'), /正在回复/)
  stream.busy = false
  assert.equal(dialogs.length, 0)

  const cancelled = api.bindRepository('p')
  await nextTurn()
  assert.deepEqual([...dialogs[0].options.properties], ['openDirectory'])
  await assert.rejects(api.bindRepository('p'), /待确认/)
  dialogs[0].resolve({ canceled: true, filePaths: [] })
  assert.equal(await cancelled, null)

  const late = api.bindRepository('p')
  await nextTurn()
  stream.busy = true
  dialogs[1].resolve({ canceled: false, filePaths: ['/仓库'] })
  await assert.rejects(late, /正在回复/)
  stream.busy = false
  assert.equal(calls.length, 0)

  const bound = api.bindRepository('p', {}, 'request')
  await nextTurn()
  dialogs[2].resolve({ canceled: false, filePaths: ['/仓库'] })
  assert.equal((await bound).receipt, 'ok')
  assert.equal((await api.unbindRepository('p', {}, 'other')).receipt, 'ok')
  assert.deepEqual(structuredClone(calls), [
    ['bindRepository', 'p', { path: '/仓库' }, 'request', { preview: 'owner' }],
    ['bindRepository', 'p', { path: '/仓库' }, 'request', { ticket: 'private' }],
    ['unbindRepository', 'p', {}, 'other', { preview: 'owner' }],
    ['unbindRepository', 'p', {}, 'other', { ticket: 'private' }],
  ])

  const switched = api.bindRepository('p')
  await nextTurn()
  await api.watch('p')
  dialogs[3].resolve({ canceled: false, filePaths: ['/仓库'] })
  await assert.rejects(switched, /已变化/)
})

test('工作树确认禁止页面指定写入位置或跨项目消费', async () => {
  const { api, calls, stream } = harness()
  await assert.rejects(api.prepareTask('p', { id: 't', rev: 1, path: '/越界' }), /参数无效/)
  await assert.rejects(
    api.executeTask('p', { id: 't', rev: 1, attempt: 'a', writer: '伪造' }),
    /参数无效/,
  )
  await assert.rejects(
    api.reviewTask('p', { id: 't', rev: 1, attempt: 'a', candidate: 'c', verdict: 'pass' }),
    /参数无效/,
  )
  await assert.rejects(api.prepareTask('other', { id: 't', rev: 1 }), /选择项目/)
  assert.equal(calls.length, 0)
  for (const [cmd, body] of [
    ['prepareTask', { id: 't', rev: 1 }],
    [
      'reviewTask',
      { id: 't', rev: 1, attempt: 'a', candidate: 'c', provider: 'claude', model: 'reviewer' },
    ],
    [
      'executeTask',
      {
        id: 't',
        rev: 1,
        attempt: 'a',
        citation: { id: 'm', kind: 'manual', rev: 1, policy: 1, access: '本轮' },
      },
    ],
    ['executeTask', { id: 't', rev: 1, attempt: 'a', provider: 'codex', model: 'fixture' }],
  ]) {
    // 先由服务核对目标并签发票据，再用同一正文和请求号提交，两步不能合并或夹带对方的凭证。
    const preview = [cmd, 'p', body, 'request', { preview: 'owner' }]
    assert.equal((await api[cmd]('p', body, 'request')).receipt, 'ok')
    assert.deepEqual(structuredClone(calls.splice(0)), [
      preview,
      [cmd, 'p', body, 'request', { ticket: 'private' }],
    ])
    // 服务没有签发票据时停在核对，不提交。
    stream.ticket = ''
    await assert.rejects(api[cmd]('p', body, 'request'), /缺少确认目标/)
    assert.deepEqual(structuredClone(calls.splice(0)), [preview])
    stream.ticket = undefined
  }
})
