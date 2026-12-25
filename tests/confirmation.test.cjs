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
        if (k === './backup') return { installBackup() {} }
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
 stream.offline=()=>{auth=undefined}
 call=async (...args)=>{calls.push(args);
 if(args[0]==='projects')return {projects:[{id:'p'}]}
 if(args[0]==='read')return {project:'p',cursor:'c'}
 if(args[4]?.owner)await stream.hold
 return {receipt:'ok'}}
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
// 提交停在服务端，用来在结果返回前改变窗口状态。
function hold(stream) {
  let release
  stream.hold = new Promise((resolve) => (release = resolve))
  return release
}
test('合法参数一次提交，连点合并为同一请求，不弹确认也不挡住其他操作', async () => {
  const { api, calls, stream, dialogs } = harness()
  const release = hold(stream)
  const result = api.retryCleanup('p', target, 'request')
  const again = api.retryCleanup('p', target, 'second')
  await nextTurn()
  assert.deepEqual(structuredClone(calls), [
    ['retryCleanup', 'p', target, 'request', { owner: 'owner' }],
  ])
  // 目标或修订不同就是另一项操作，由服务端各自核对。
  const other = api.reopen('p', target, 'reopen')
  const stale = api.retryCleanup('p', { ...target, rev: 2 }, 'stale')
  await nextTurn()
  assert.deepEqual(structuredClone(calls.slice(1)), [
    ['reopen', 'p', target, 'reopen', { owner: 'owner' }],
    ['retryCleanup', 'p', { ...target, rev: 2 }, 'stale', { owner: 'owner' }],
  ])
  release()
  for (const reply of [result, again, other, stale]) assert.equal((await reply).receipt, 'ok')
  assert.equal(calls.length, 3)
  // 已有结果后再次点击是新的请求，由服务端按当前状态决定。
  await api.retryCleanup('p', target, 'later')
  assert.equal(calls.length, 4)
  // 提问沿用页面预留的请求号，由服务端按请求号去重。
  const body = { id: 't', rev: 1, provider: 'codex', model: 'm', question: '问' }
  await Promise.all([api.ask('p', body, 'one'), api.ask('p', body, 'one')])
  assert.deepEqual(structuredClone(calls.slice(4)), [
    ['ask', 'p', body, 'one', { owner: 'owner' }],
    ['ask', 'p', body, 'one', { owner: 'owner' }],
  ])
  assert.equal(dialogs.length, 0)
})
test('伪造窗口、跨项目和更换主框架均不转发决定，迟到结果不返回新页面', async () => {
  const { api, calls, handle, sender, stream } = harness()
  await assert.rejects(
    handle({ sender: {}, senderFrame: sender.mainFrame }, 'retryCleanup', 'p', target, 'r'),
    /窗口/,
  )
  for (const senderFrame of [undefined, { ...sender.mainFrame }]) {
    await assert.rejects(handle({ sender, senderFrame }, 'retryCleanup', 'p', target, 'r'), /窗口/)
  }
  await assert.rejects(api.retryCleanup('other', target), /选择项目/)
  // 页面自报的来源凭证按夹带处理，不会带到服务端。
  await assert.rejects(api.retryCleanup('p', { ...target, owner: 'owner' }), /参数无效/)
  assert.equal(calls.length, 0)
  const release = hold(stream)
  const pending = api.retryCleanup('p', target)
  await nextTurn()
  sender.mainFrame = { ...sender.mainFrame }
  release()
  await assert.rejects(pending, /已变化/)
  assert.equal(calls.length, 1)
})
test('订阅切换后丢弃在途结果，不与新订阅的点击合并', async () => {
  const { api, calls, stream } = harness()
  const release = hold(stream)
  const pending = api.retryCleanup('p', target)
  await nextTurn()
  await api.watch('global')
  await assert.rejects(api.retryCleanup('p', target), /选择项目/)
  await api.watch('p')
  const next = api.retryCleanup('p', target)
  await nextTurn()
  release()
  await assert.rejects(pending, /已变化/)
  assert.equal((await next).receipt, 'ok')
  assert.equal(calls.filter((x) => x[0] === 'retryCleanup').length, 2)
})

test('慢窗口仅存一批，普通读取和冒认不放行，超时后旧批次无效', async () => {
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
test('提交期间撤权先于更新，旧端口、在途操作和在途批次同时失效', async () => {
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
test('经验拆合与分享一次提交，拒绝夹带原文和跨项目提交', async () => {
  const { api, calls } = harness()
  const item = { op: 'share', id: '经验', head: '修订', target: '乙' }
  await assert.rejects(api.lesson('p', { ...item, text: '原话' }), /参数无效/)
  await assert.rejects(api.lesson('other', item), /选择项目/)
  assert.equal(calls.length, 0)
  await api.lesson('p', item, 'share')
  await api.lesson('p', { ...item, op: 'move' }, 'move')
  assert.deepEqual(structuredClone(calls), [
    ['lesson', 'p', item, 'share', { owner: 'owner' }],
    ['lesson', 'p', { ...item, op: 'move' }, 'move', { owner: 'owner' }],
  ])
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
  await assert.rejects(api.bindRepository('p'), /已在选择目录/)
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
    ['bindRepository', 'p', { path: '/仓库' }, 'request', { owner: 'owner' }],
    ['unbindRepository', 'p', {}, 'other', { owner: 'owner' }],
  ])

  const switched = api.bindRepository('p')
  await nextTurn()
  await api.watch('p')
  dialogs[3].resolve({ canceled: false, filePaths: ['/仓库'] })
  await assert.rejects(switched, /已变化/)
  assert.equal(calls.filter((x) => x[0] === 'bindRepository').length, 1)
})

test('验证命令登记、运行、停止和移除一次提交，不弹许可，限当前项目，拒绝夹带参数', async () => {
  const { api, calls, dialogs, stream } = harness()
  const check = { name: '测试', command: 'true', timeout: 60, output: 64, env: [], files: [] }
  const source = { owner: 'owner' }
  // 会在本机执行命令的操作附上来源凭证。读取和停止不需要，随时可用。
  const steps = [
    ['saveCheck', check, source],
    ['saveCheck', { ...check, id: 'c', rev: 1 }, source],
    ['checks', {}],
    ['runCheck', { id: 'c', baseline: true, ref: 'main' }, source],
    ['cancelCheck', { id: 'r' }],
    ['removeCheck', { id: 'c', rev: 2 }, source],
  ]
  for (const [cmd, body, owner] of steps) {
    await assert.rejects(api[cmd]('other', body), /选择项目/)
    if (owner)
      for (const extra of [{ owner: 'owner' }, { path: '/越界' }, { result: 'pass' }])
        await assert.rejects(api[cmd]('p', { ...body, ...extra }), /参数无效/)
    assert.equal((await api[cmd]('p', body, cmd)).receipt, 'ok')
    assert.deepEqual(structuredClone(calls.splice(0)), [
      [cmd, 'p', body, cmd, ...(owner ? [owner] : [])],
    ])
  }
  // 连点只运行一次。
  const release = hold(stream)
  const runs = ['one', 'two'].map((request) => api.runCheck('p', { id: 'c', baseline: true }, request))
  await nextTurn()
  release()
  for (const run of runs) assert.equal((await run).receipt, 'ok')
  assert.equal(calls.length, 1)
  assert.equal(dialogs.length, 0)
})

test('工作树操作禁止页面指定写入位置或跨项目提交，讨论、开始、重试和恢复都一次提交', async () => {
  const { api, calls, dialogs } = harness()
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
    ['prepareTask', { id: 't', rev: 1, execute: true, provider: 'codex', model: 'fixture' }],
    ['reopen', target],
    ['pause', { enabled: true, rev: 1 }],
    ['pause', { enabled: false, rev: 2 }],
    ['ask', { id: 't', rev: 1, provider: 'claude', model: 'fixture', question: '合成提问' }],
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
    // 正文、请求号和来源凭证在同一次提交中交给服务端，没有第二步，也不弹窗。
    assert.equal((await api[cmd]('p', body, 'request')).receipt, 'ok')
    assert.deepEqual(structuredClone(calls.splice(0)), [[cmd, 'p', body, 'request', { owner: 'owner' }]])
  }
  assert.equal(dialogs.length, 0)
  // 停止和取消不需要来源凭证，随时可用。
  for (const cmd of ['cancel', 'interrupt']) {
    await api[cmd]('p', target, 'stop')
    assert.deepEqual(structuredClone(calls.splice(0)), [[cmd, 'p', target, 'stop']])
  }
})
test('服务未连接时不提交，登录 ChatGPT 点击后直接打开官方登录，页面只能传登录编号', async () => {
  const { api, calls, dialogs, stream } = harness()
  await assert.rejects(api.loginCodex('p', { ticket: 'n', owner: 'owner' }), /参数错误/)
  await assert.rejects(api.loginCodex('other', { ticket: 'n' }), /选择项目/)
  assert.equal(calls.length, 0)
  const release = hold(stream)
  const login = api.loginCodex('p', { ticket: 'n' }, 'login')
  await nextTurn()
  assert.deepEqual(structuredClone(calls.splice(0)), [
    ['loginCodex', 'p', { ticket: 'n' }, 'login', { owner: 'owner' }],
  ])
  await assert.rejects(api.loginCodex('p', { ticket: 'n2' }), /登录繁忙/)
  // 一次点击即取消，迟到的登录结果不再返回。
  await api.cancelAccounts('p', { ticket: 'n' })
  assert.equal(calls[0][0], 'cancelAccounts')
  release()
  assert.equal(await login, null)
  assert.equal(dialogs.length, 0)
  stream.offline()
  await assert.rejects(api.retryCleanup('p', target), /正在连接/)
  assert.equal(calls.filter((x) => x[0] === 'retryCleanup').length, 0)
})
