const { test } = require('node:test')
const assert = require('node:assert/strict')
const ts = require('typescript')
const fs = require('node:fs')
const vm = require('node:vm')

// 加载实际桥与主进程处理器，替换窗口、原生对话框和套接字边界。
function harness(vision) {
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
        if (k === './vision') return vision
        if (k === './chat') return { installChat() {} }
        if (k === 'node:fs' && vision) return { ...fs, mkdtempSync: () => '/模拟' }
        return k === 'electron' ? electron : require(k)
      },
      __dirname: __dirname + '/../desktop',
      exports: {},
      process: { argv: vision ? ['--isolated'] : [] },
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
 if(args[0]==='vision'&&args[4]?.ticket)return {grant:'内部授权'}
 if(args[0]==='projects')return {projects:[{id:'p'}]}
 if(args[0]==='read')return {project:'p',cursor:'c'}
 return args[4]?.preview? {ticket:stream.ticket ?? 'private',detail:'项目甲 任务乙',permitMessage:stream.permitMessage}:{receipt:'ok'}}
 `,
  )
  load('preload')
  return { api, calls, dialogs, handle, sender, stream }
}
test('页面直接调用不能自行批准', async () => {
  const { api, calls } = harness()
  await assert.rejects(api.approve('p', { id: 't', attempt: 'a', candidate: 'c', confirmed: true }))
  assert.equal(calls.length, 0)
})
const nextTurn = () => new Promise((resolve) => setImmediate(resolve))
const target = { id: 't', attempt: 'a', candidate: 'c', rev: 1 }
test('W9 普通卡拒绝签收不提交票据，再次确认只提交新票据', async () => {
  const { api, calls, dialogs, stream } = harness()
  stream.permitMessage = '快进临时仓库 main 并签收，随后检查回收'
  for (const [request, response] of [
    ['首次', 0],
    ['重试', 2],
  ]) {
    stream.ticket = request + '票据'
    const pending = api.approve('p', target, request)
    await nextTurn()
    assert.equal(calls.length, dialogs.length)
    assert.deepEqual(structuredClone(calls.at(-1).slice(0, 4)), ['approve', 'p', target, request])
    assert.equal(calls.at(-1)[4].preview, 'owner')
    const dialog = dialogs.at(-1)
    assert.equal(dialog.options.message, stream.permitMessage)
    assert.equal(dialog.options.defaultId, 0)
    dialog.resolve({ response })
    if (response === 0) {
      await assert.rejects(pending, /已拒绝操作/)
      assert.equal(calls.length, 1)
    } else {
      assert.equal((await pending).receipt, 'ok')
      assert.equal(calls.length, 3)
      assert.equal(calls[2][3], request)
      assert.equal(calls[2][4].ticket, stream.ticket)
    }
  }
})
test('准测弹窗按服务确认目标区分样例与普通候选', async () => {
  const { api, dialogs, stream } = harness()
  for (const message of ['仅允许测试当前样例候选，不授权合入', '仅允许测试当前候选，不授权合入']) {
    stream.permitMessage = message
    const result = api.permit('p', target, 'request')
    await nextTurn()
    const dialog = dialogs.at(-1)
    assert.equal(dialog.options.message, message)
    dialog.resolve({ response: 0 })
    await assert.rejects(result)
  }
})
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
  const { api, stream, dialogs, calls } = harness()
  await api.watch('p')
  const batch = await api.nextBatch('p')
  const pending = api.approve('p', target)
  await nextTurn()
  stream.commit({ invalidate: ['p'], committed: ['p'] })
  dialogs[0].resolve({ response: 2 })
  await assert.rejects(pending, /已变化/)
  await assert.rejects(api.ackBoard('p', batch), /选择项目/)
  assert.equal(stream.messages.length, 0)
  assert.equal(stream.ports[0].closed, true)
  assert.deepEqual(stream.states, ['revoked'])
  assert.equal(calls.filter((x) => x[0] === 'approve').length, 1)
})
test('普通窗口拒绝演练暂存和队列入口，页面无发送或伪造事件通道', async () => {
  const { api, calls } = harness()
  for (const cmd of [
    'sessions',
    'openSession',
    'stagePart',
    'queueMessage',
    'editMessage',
    'cancelMessage',
  ])
    await assert.rejects(api[cmd]('p', {}), /请求无效/)
  assert.equal(api.dispatchMessage, undefined)
  assert.equal(api.sessionEvent, undefined)
  assert.equal(calls.length, 0)
})

test('经验拆合与分享走原生确认，拒绝夹带原文和跨项目提交', async () => {
  const { api, calls, dialogs } = harness()
  const item = { op: 'share', id: '经验', head: '修订', target: '乙' }
  await assert.rejects(api.lesson('p', { ...item, text: '原话' }), /确认参数/)
  await assert.rejects(api.lesson('other', item), /选择项目/)
  assert.equal(calls.length, 0)
  const pending = api.lesson('p', item)
  await nextTurn()
  assert.match(dialogs[0].options.message, /经验/)
  dialogs[0].resolve({ response: 0 })
  await assert.rejects(pending, /拒绝/)
  assert.equal(calls.length, 1)
  const move = api.lesson('p', { ...item, op: 'move' })
  await nextTurn()
  dialogs[1].resolve({ response: 2 })
  await move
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

test('动作许可只提交任务和记录号，页面不能指定命令、摘要或跨项目处理', async () => {
  const { api, calls } = harness()
  for (const extra of [
    { command: 'git push' },
    { digest: '伪造' },
    { attempt: 'a' },
    { outcome: 'allow' },
  ])
    await assert.rejects(api.actionRule('p', { op: 'allow', id: 't', seq: 1, ...extra }), /参数无效/)
  await assert.rejects(api.actionRule('other', { op: 'repair' }), /选择项目/)
  assert.equal(calls.length, 0)
  for (const body of [{ op: 'allow', id: 't', seq: 1 }, { op: 'remove', rule: 2 }, { op: 'repair' }]) {
    assert.equal((await api.actionRule('p', body, 'request')).receipt, 'ok')
    assert.deepEqual(structuredClone(calls.splice(0)), [
      ['actionRule', 'p', body, 'request', { preview: 'owner' }],
      ['actionRule', 'p', body, 'request', { ticket: 'private' }],
    ])
  }
  await api.actions('p', { id: 't' }, 'request')
  assert.deepEqual(structuredClone(calls), [['actions', 'p', { id: 't' }, 'request', {}]])
})

test('W7 仅隔离原卡原生许可可采集一次，窗口接管撤销授权，不向页面暴露回执入口', async () => {
  const body = { ...target, delivery: null }
  await assert.rejects(harness().api.vision('p', body))
  let opened = 0,
    closed = 0,
    taken = false
  const { api, calls, dialogs } = harness({
    openExercise: async () => {
      opened++
      return {
        win: { id: 7, isDestroyed: () => false, destroy: () => closed++ },
        revoke() {},
        grant: async (first) => {
          assert.equal(first, true)
          return 4
        },
        capture: async (token) => {
          assert.equal(token, 4)
          if (taken) throw Error('接管')
          return { window: 7, time: Date.now(), stamp: '区域', upperCovered: true, lowerCovered: false }
        },
      }
    },
  })
  assert.equal(api.visionFrame, undefined)
  assert.equal(api.visionStop, undefined)
  await assert.rejects(api.vision('p', { ...body, window: 5 }))
  for (const response of [0, 2, 2]) {
    const result = api.vision('p', body)
    await nextTurn()
    dialogs.at(-1).resolve({ response })
    if (!response) {
      await assert.rejects(result)
      assert.equal(opened, 0)
      continue
    }
    if (taken) await assert.rejects(result, /接管/)
    else assert.equal((await result).grant, undefined)
    assert.equal(calls.at(-1)[0], taken ? 'visionStop' : 'visionFrame')
    assert.equal(calls.at(-1)[2].grant, '内部授权')
    assert.equal(opened, closed)
    taken = true
  }
})
