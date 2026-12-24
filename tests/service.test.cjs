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
