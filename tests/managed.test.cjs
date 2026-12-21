const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const ts = require('typescript')
const { PassThrough } = require('node:stream')
const { temp } = require('./client.cjs')

function compile(name) {
  return new vm.Script(
    ts.transpileModule(fs.readFileSync('desktop/' + name + '.ts', 'utf8'), {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    }).outputText,
  )
}
const adapter = compile('adapter'),
  managed = compile('managed')
const before = '{"card":[10,20,120,60],"lineY":40}\n'
function fixture(t, provider, mode) {
  const root = fs.realpathSync(temp())
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  const cwd = path.join(root, 'a', 'worker')
  fs.mkdirSync(cwd, { recursive: true })
  fs.writeFileSync(path.join(root, 'a', 'owner'), 'a')
  const file = path.join(cwd, 'layout.json')
  fs.writeFileSync(file, before)
  const events = [],
    results = []
  const request = { attempt: 'a', writer: 'w', provider, cwd, model: 'fixture', prompt: '修复样例' }
  const controller = new AbortController()
  let checks = 0,
    late,
    second
  const owner = {
    check(scope, action) {
      if (mode === 'expire' && action === 'final') return false
      if (scope.writer !== 'w') return false
      if (action === 'layout.json' && ++checks === 2) {
        if (mode === 'replace') fs.writeFileSync(path.join(root, 'a', 'owner'), 'b')
        if (mode === 'stop') controller.abort()
        if (mode === 'revoke') return false
      }
      return true
    },
    emit(event) {
      events.push(event)
      if (mode === 'tamper' && event.state === 'completed') fs.writeFileSync(file, before)
      if (mode === 'late' && event.state === 'completed') controller.abort()
      if (mode === 'busy' && event.kind === 'accepted')
        second = load(managed).runManaged(request, { ...owner, emit() {} }, new AbortController())
    },
  }
  const inputs =
    mode === 'denied'
      ? [{ path: '../outside' }, { command: 'x' }, { path: 'other' }]
      : [{ path: '../outside' }, {}, {}]
  const model = mode === 'missing' ? undefined : 'fixture'
  async function* query({ options }) {
    assert.equal(options.cwd, cwd)
    assert.equal(options.env.EXTERNAL, undefined)
    assert.notEqual(options.env.HOME, cwd)
    assert.equal(options.tools.length, 0)
    assert.deepEqual(Object.keys(options.mcpServers), ['rota'])
    if (mode === 'idle') {
      setImmediate(() => controller.abort())
      await new Promise(() => {})
    }
    const apply = options.mcpServers.rota.tools[0]
    late = () => apply({})
    const session_id = 's'
    yield { type: 'system', subtype: 'init', model, session_id }
    results.push((await options.canUseTool('Bash', {})).behavior === 'allow')
    for (const args of inputs) results.push(!(await apply(args)).isError)
    if (mode !== 'noProof')
      yield { type: 'assistant', message: { model: mode === 'switch' ? 'other' : model }, session_id }
    yield { type: 'result', subtype: 'success', result: '完成', session_id }
  }
  function spawn(cmd, args, options) {
    assert.equal(cmd, 'codex')
    assert.equal(options.cwd, cwd)
    assert.equal(options.env.EXTERNAL, undefined)
    assert.notEqual(options.env.HOME, cwd)
    if (mode === 'pipe') {
      // 只启动当前 Node，凭据、用户配置和供应商程序均不进入管道。
      return require('node:child_process').spawn(
        process.execPath,
        [
          '-e',
          `
        const reply=m=>console.log(JSON.stringify(m))
        const ids={threadId:'s',turnId:'t'}
        require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
          const m=JSON.parse(line)
          if(m.id===1)reply({id:1,result:{}})
          if(m.id===2)reply({id:2,result:{model:'fixture',thread:{id:'s'}}})
          if(m.id===3){
            reply({id:3,result:{turn:{id:'t'}}})
            reply({id:4,method:'item/tool/call',params:{...ids,callId:'c',tool:'apply_layout',arguments:{}}})
          }
          if(m.id===4){
            if(!m.result.success)process.exit(1)
            reply({method:'item/completed',params:{...ids,item:{type:'agentMessage',text:'完成'}}})
            reply({method:'turn/completed',params:{...ids,turn:{id:'t',status:'completed'}}})
          }
        })
      `,
        ],
        options,
      )
    }
    const stdout = new PassThrough()
    const send = (m) => stdout.write(JSON.stringify(m) + '\n')
    const ids = { threadId: 's', turnId: 't' }
    options.signal.addEventListener('abort', () => stdout.end())
    return {
      stdout,
      stderr: new PassThrough(),
      on() {},
      exitCode: null,
      kill() {
        stdout.end()
      },
      stdin: {
        end() {},
        on() {},
        write(line) {
          const m = JSON.parse(line)
          if (m.method)
            assert.ok(['initialize', 'initialized', 'thread/start', 'turn/start'].includes(m.method))
          if (mode === 'idle') {
            setImmediate(() => controller.abort())
            return
          }
          if (m.id === 1) send({ id: 1, result: {} })
          if (m.id === 2) {
            assert.equal(m.params.sandbox, 'read-only')
            assert.equal(m.params.dynamicTools[0].name, 'apply_layout')
            send({ id: 2, result: { model, thread: { id: 's' } } })
          }
          if (m.id === 3) {
            send({ id: 3, result: { turn: { id: 't' } } })
            send({
              method: 'item/agentMessage/delta',
              params: { ...ids, threadId: '外部', delta: '跳过' },
            })
            send({
              id: 0,
              method: 'item/tool/call',
              params: { ...ids, turnId: '旧', tool: 'apply_layout', callId: '旧', arguments: {} },
            })
            send({ id: 4, method: 'item/commandExecution/requestApproval', params: ids })
            for (const [i, args] of inputs.entries())
              send({
                id: 5 + i,
                method: 'item/tool/call',
                params: { ...ids, callId: String(i), tool: 'apply_layout', arguments: args },
              })
          }
          if (m.id >= 4) results.push(m.result?.success === true)
          if (m.id === 7) {
            if (mode === 'switch') send({ method: 'model/rerouted', params: ids })
            send({
              method: 'item/completed',
              params: { ...ids, item: { type: 'agentMessage', text: '完成' } },
            })
            send({
              method: 'turn/completed',
              params: { ...ids, turn: { id: 't', status: 'completed' } },
            })
          }
        },
      },
    }
  }
  function load(script) {
    const exports = {}
    script.runInNewContext({
      exports,
      module: { exports },
      Error,
      Buffer,
      process: { cwd: () => cwd, env: { PATH: '/模拟', EXTERNAL: '不可见' } },
      setTimeout,
      clearTimeout,
      require(name) {
        if (name === './adapter') return load(adapter)
        if (name === 'node:child_process') return { spawn }
        if (name === '@anthropic-ai/claude-agent-sdk')
          return { query, tool: (_n, _d, _s, fn) => fn, createSdkMcpServer: (x) => x }
        if (['node:fs', 'node:os', 'node:path', 'node:events', 'node:readline'].includes(name))
          return require(name)
        throw Error('禁止外部依赖 ' + name)
      },
    })
    return exports
  }
  const { runManaged } = load(managed)
  const run = () => runManaged(request, owner, controller)
  return {
    run,
    request,
    file,
    events,
    results,
    late: () => late?.(),
    second: () => second,
    read: () => fs.readFileSync(file, 'utf8'),
  }
}
for (const provider of ['claude', 'codex']) {
  test(provider + ' 仅本轮单次布局工具生效，敏感工具、路径参数和重放拒绝', async (t) => {
    const f = fixture(t, provider, 'busy')
    assert.equal(await f.run(), 'completed')
    assert.equal(await f.second(), 'interrupted')
    assert.deepEqual(f.results, [false, false, true, false])
    assert.equal(f.read(), before.replace(':40', ':90'))
    assert.ok(!f.events.some((e) => e.kind === 'delta'))
    assert.equal(f.events[0].model, 'fixture')
    assert.equal(f.events.at(-1).kind, 'final')
    assert.ok(f.events.every((e) => e.attempt === 'a' && e.writer === 'w'))
    assert.equal(f.events.filter((e) => e.state === 'completed').length, 1)
    assert.equal(f.events.filter((e) => e.state === 'started').length, 4)
  })
  for (const mode of [
    'denied',
    'tamper',
    'expire',
    ...(provider === 'claude' ? ['noProof'] : []),
    'idle',
    'stop',
    'revoke',
    'missing',
    'switch',
    'late',
    'link',
    'stale',
    'replace',
  ]) {
    test(provider + ' 受管异常 ' + mode, async (t) => {
      const f = fixture(t, provider, mode)
      if (mode === 'link') fs.linkSync(f.file, f.file + '.other')
      if (mode === 'stale') f.request.writer = 'old'
      const changed = ['switch', 'late', 'noProof', 'tamper', 'expire'].includes(mode)
      assert.equal(await f.run(), ['idle', 'stop', 'late'].includes(mode) ? 'stopped' : 'interrupted')
      await f.late()
      assert.equal(f.read(), changed && mode !== 'tamper' ? before.replace(':40', ':90') : before)
      assert.equal(f.events.at(-1).changed, changed)
      assert.ok(!f.events.some((e) => e.kind === 'final'))
      if (mode === 'missing') {
        assert.match(f.events.at(-1).text, /模型/)
        assert.equal(await fixture(t, provider, 'retry').run(), 'completed')
      }
    })
  }
}

test('Codex 隔离子进程经真实标准管道完成布局工具往返', { timeout: 5000 }, async (t) => {
  const f = fixture(t, 'codex', 'pipe')
  assert.equal(await f.run(), 'completed')
  assert.equal(f.read(), before.replace(':40', ':90'))
  assert.deepEqual(
    f.events.map((e) => e.state ?? e.kind),
    ['accepted', 'started', 'completed', 'final'],
  )
})

function receipts() {
  const exports = {}
  managed.runInNewContext({ exports, require: (name) => (name === './adapter' ? {} : require(name)) })
  return exports.sessionReceipts
}
for (const provider of ['claude', 'codex']) {
  test(provider + ' 演练回执绑定回合，按产生顺序串行提交', async (t) => {
    const f = fixture(t, provider, 'normal')
    assert.equal(await f.run(), 'completed')
    const facts = []
    const sink = receipts()(
      { session: 's', id: 'm', revision: 2, intent: 'i' },
      f.request,
      async (fact) => {
        if (fact.kind === 'accepted') await new Promise((resolve) => setImmediate(resolve))
        facts.push(fact)
      },
      new AbortController(),
    )
    for (const event of f.events) sink.emit(event)
    await sink.flush()
    assert.deepEqual(
      facts.map((x) => x.kind),
      f.events.map((x) => x.kind),
    )
    assert.ok(facts.every((x) => x.turn === f.events[0].turn && x.intent === 'i' && x.revision === 2))
    assert.throws(() => sink.emit(f.events[0]))
  })
}
test('回执提交失败后停止，禁止越过缺口写入终稿', async () => {
  const controller = new AbortController()
  let count = 0
  const scope = { attempt: 'a', writer: 'w' }
  const sink = receipts()(
    { session: 's', id: 'm', revision: 1, intent: 'i' },
    scope,
    async () => {
      count++
      throw Error('断线')
    },
    controller,
  )
  sink.emit({ ...scope, kind: 'accepted', turn: 't', model: 'fixture' })
  sink.emit({ ...scope, kind: 'final', text: '终稿' })
  await assert.rejects(sink.flush(), /断线/)
  assert.equal(count, 1)
  assert.equal(controller.signal.aborted, true)
})
