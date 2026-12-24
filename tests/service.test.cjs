const { test } = require('node:test')
const assert = require('node:assert/strict')
const { start, temp } = require('./client.cjs')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { performance } = require('node:perf_hooks')

test('非预览根、链接、重复写者均拒绝，模拟旧库字节及时间不变', async (t) => {
  const folder = temp(),
    root = temp()
  t.after(() => {
    for (const dir of [folder, root]) fs.rmSync(dir, { recursive: true, force: true })
  })
  const data = path.join(folder, 'legacy.db')
  fs.writeFileSync(data, '隔离哨兵')
  const stat = fs.statSync(data)
  const refuse = (dir, reason) => {
    const run = spawnSync('target/debug/e0d', [dir], { input: '\n', timeout: 3500, encoding: 'utf8' })
    assert.ok(!run.error && run.status !== 0)
    assert.match(run.stderr, reason)
  }
  refuse(folder, /隔离/)
  refuse(path.join(folder, 'other'), /拒绝非隔离/)
  const link = path.join(os.tmpdir(), 'e0-test-' + require('node:crypto').randomUUID())
  fs.symlinkSync(folder, link)
  try {
    refuse(link, /独占目录/)
  } finally {
    fs.unlinkSync(link)
  }
  const c = await start(t, root)
  refuse(root, /在使用/)
  await c.project()
  await c.close()
  assert.equal(fs.statSync(data).mtimeMs, stat.mtimeMs)
  assert.equal(fs.readFileSync(data, 'utf8'), '隔离哨兵')
  assert.deepEqual(fs.readdirSync(folder), ['legacy.db'])
})

test('隔离负载下测量读写和暂停确认，暂停后不新增执行', async (t) => {
  const dir = temp()
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const c = await start(t, dir)
  await c.project()
  const readings = { 快照: [], 提交: [], 暂停: [] }
  async function bench(k, cmd, params) {
    const before = performance.now()
    const res = await c.run(cmd, params)
    readings[k].push(performance.now() - before)
    return res
  }
  for (let i = 0; i < 100; i++) await c.run('create', { title: '验收任务 ' + i })
  let rev = 1
  for (let i = 0; i < 25; i++) {
    await Promise.all([
      bench('快照', 'read', {}),
      bench('暂停', 'pause', { enabled: true, rev: rev++ }),
      ...Array.from({ length: 4 }, (_, n) => bench('提交', 'note', { text: '讨论 ' + i + '-' + n })),
    ])
    if (i < 24) await c.run('pause', { enabled: false, rev: rev++ })
  }
  const { id } = await c.run('create', { title: '不可派发' })
  await c.run('ready', { id, rev: 1 })
  await assert.rejects(c.run('prepareTask', { id, rev: 1 }))
  await new Promise((resolve) => setTimeout(resolve, 540))
  const state = await c.run('read')
  assert.equal(state.paused, true)
  assert.equal(state.tasks.find((x) => x.id === id).attempt, null)
  assert.equal(state.tasks.find((x) => x.id === id).stage, 'ready')
  for (const [key, values] of Object.entries(readings)) {
    values.sort((a, b) => a - b)
    const quantile = (q) => values[Math.ceil(values.length * q) - 1].toFixed(2)
    t.diagnostic(
      key + ' ' + values.length + ' 次，P50 ' + quantile(0.5) + ' ms，P95 ' + quantile(0.95) + ' ms',
    )
  }
  await c.close()
})

test('项目讨论经服务收发：长正文、变更提示、停止、强制退出后续聊', { timeout: 60000 }, async (t) => {
  const { tools, calls } = require('./discussion.cjs')
  const dir = temp(),
    state = temp()
  t.after(() => {
    for (const f of [dir, state]) fs.rmSync(f, { recursive: true, force: true })
  })
  const hold = path.join(state, 'hold')
  const programs = tools(path.join(state, 'tools'), ['codex'])
  const first = await start(t, dir, programs)
  let hints = ''
  first.child.stdout.on('data', (chunk) => (hints += chunk))
  const p = await first.project()
  const { codex } = await first.run('discussionModels', {}, undefined, 'global')
  assert.deepEqual(
    codex.map((m) => m.id),
    ['gpt-fixture', 'fixture'],
  )
  await first.run('discussionModel', { provider: 'codex', model: 'fixture' })
  const reply = async (c, pred) => {
    for (;;) {
      const view = await c.run('discussionReply')
      if (pred(view)) return view.message
      await new Promise((resolve) => setTimeout(resolve, 50))
    }
  }
  const ended = (c) => reply(c, (view) => !view.running)
  const half = (c) => reply(c, (view) => view.message?.text === '最终')

  // 正文和项目状态都取上限，仍在一次请求之内。
  const long = '汉'.repeat(50000)
  await first.run('discuss', { text: long, context: '状'.repeat(8000) })
  assert.equal((await ended(first)).text, '最终回复')
  assert.equal(calls(state).at(-1).text, long)
  assert.ok(hints.split('\n').includes(JSON.stringify({ discussion: [p] })))
  assert.ok(!hints.includes('最终'))

  fs.writeFileSync(hold, '')
  await first.run('discuss', { text: '第二轮' })
  await half(first)
  await assert.rejects(first.run('discuss', { text: '重复' }), /还没结束/)
  await assert.rejects(first.run('unbindRepository'), /正在回复/)
  await first.run('stopDiscussion')
  assert.equal((await ended(first)).stopped, true)

  await first.run('discuss', { text: '第三轮' })
  await half(first)
  const exited = require('node:events').once(first.child, 'exit')
  first.child.kill('SIGKILL')
  await exited
  fs.unlinkSync(hold)
  const next = await start(t, dir, programs)
  next.choose(p)
  assert.match((await ended(next)).error, /服务中断/)
  await next.run('discuss', { text: '第四轮' })
  assert.equal((await ended(next)).text, '最终回复')
  const { resume, open } = calls(state).at(-1)
  assert.ok(resume)
  assert.equal(open.sandbox, 'read-only')
  const { messages } = await next.run('discussion')
  assert.deepEqual(
    messages.map((m) => m.text),
    [long, '最终回复', '第二轮', '最终', '第三轮', '最终', '第四轮', '最终回复'],
  )
  assert.equal((await next.run('discussionUsage', { from: 0 })).project.turns, 2)
  await next.close()
})

test('两个项目共用写者，异常退出后仅新代次可写，项目和草稿仍隔离', async (t) => {
  const dir = temp()
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const first = await start(t, dir)
  const p = await first.project('甲')
  await first.run('saveDraft', { mode: 'task', text: '甲的草稿', rev: 0 })
  const q = await first.project('乙')
  await first.run('create', { title: '乙的任务' })
  function refuseSecond() {
    const result = spawnSync('target/debug/e0d', [dir], {
      input: '\n',
      timeout: 3500,
      encoding: 'utf8',
    })
    assert.match(result.stderr, /在使用/)
  }
  refuseSecond()
  const exited = require('node:events').once(first.child, 'exit')
  first.child.kill('SIGKILL')
  await exited
  const next = await start(t, dir)
  refuseSecond()
  assert.ok(next.hello.epoch > first.hello.epoch)
  await assert.rejects(next.raw('create', { title: '过期' }, 'stale', q, { epoch: first.hello.epoch }))
  next.choose(q)
  const state = await next.run('read')
  assert.equal(state.paused, false)
  assert.equal(state.tasks.length, 1)
  next.choose(p)
  assert.equal((await next.run('read')).tasks.length, 0)
  assert.equal((await next.run('draft', { mode: 'task' })).text, '甲的草稿')
  await next.close()
})
