const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const { start, temp } = require('./client.cjs')

test('临时服务交接丢响应，重启后用模拟受管回执结清原消息', async (t) => {
  const root = temp()
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  const c = await start(t, root)
  const project = await c.project()
  const { id } = await c.run('create', { title: '对账' })
  const { session } = await c.run('openSession', { id, rev: 1, provider: 'claude', model: 'fixture' })
  const parts = []
  for (const [kind, data] of [
    ['image', '00ff'],
    ['text', '示例'],
    ['audio', '1122'],
    ['video', '0033'],
  ]) {
    parts.push((await c.run('stagePart', { session, kind, data })).id)
  }
  const queued = await c.run('queueMessage', { session, parts }, '消息')
  const target = { session, id: queued.id, revision: 1 }
  await c.run('dispatchMessage', target)
  await c.close()
  const next = await start(t, root)
  next.choose(project)
  const lookup = () => next.run('messageReceipt', { session, request: '消息' })
  const pending = await lookup()
  assert.equal(pending.state, 'unknown')
  assert.deepEqual(pending.parts, parts)
  assert.deepEqual(await next.run('queueMessage', { session, parts }, '消息'), queued)
  await assert.rejects(next.run('dispatchMessage', target))
  const send = (event) =>
    next.run('sessionEvent', { ...target, intent: pending.intent, turn: 'r', ...event })
  await assert.rejects(send({ kind: 'accepted', model: '错误' }))
  await send({ kind: 'accepted', model: 'fixture' })
  const call = { kind: 'tool', call: 'c', tool: 'apply_layout' }
  await assert.rejects(send({ ...call, state: 'completed' }))
  await send({ ...call, state: 'started' })
  await assert.rejects(send({ kind: 'final', text: '越过工具结果' }))
  await send({ ...call, state: 'completed' })
  await send({ kind: 'final', text: '完成' })
  await assert.rejects(send({ kind: 'final', text: '覆盖' }))
  const done = await lookup()
  assert.equal(done.state, 'completed')
  assert.equal(done.tools, 1)
  assert.equal(done.answer, '完成')
})

test('E3 隔离服务拒绝模拟密钥、登录和页面额度声明，重启后仍可追溯', async (t) => {
  const os = require('node:os')
  const path = require('node:path')
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'rota-v2-e3-'))
  const tools = temp()
  t.after(() => {
    for (const dir of [root, tools]) fs.rmSync(dir, { recursive: true, force: true })
  })
  for (const name of ['codex', 'claude']) require('./provider.cjs').fixture(tools, name)
  const open = () =>
    start(t, root, tools, {
      mode: '--e3',
      env: { HOME: root, TMPDIR: os.tmpdir(), SUBSCRIPTION: 'true', LOGGED_IN: 'true' },
    })
  const c = await open()
  const project = await c.project()
  const { id } = await c.run('create', { title: '合成任务' })
  const messages = []
  for (const provider of ['codex', 'claude']) {
    const body = { id, rev: 1, provider, model: 'fixture', subscription: true, extraCost: 0 }
    await c.run('ask', { ...body, question: '合成输入' })
    await c.until((s) => s.feed.some((e) => e.text.includes('E3 ' + provider + ' 未发送')))
    const { session } = await c.run('openSession', body)
    const part = await c.run('stagePart', { session, kind: 'text', data: '合成输入' })
    const queued = await c.run('queueMessage', { session, parts: [part.id] }, provider)
    const blocked = await c.run('dispatchMessage', {
      session,
      id: queued.id,
      revision: 1,
      subscription: true,
    })
    assert.equal(blocked.blocked, true)
    assert.match(blocked.reason, /缺少可信订阅证明/)
    messages.push({ session, provider, blocked })
  }
  await c.close()
  const next = await open()
  next.choose(project)
  for (const { session, provider, blocked } of messages) {
    const receipt = await next.run('messageReceipt', { session, request: provider })
    assert.deepEqual(receipt.preflight, blocked)
    assert.equal(receipt.state, 'queued')
    assert.equal(receipt.intent, null)
    assert.equal(receipt.tools, 0)
  }
  const history = await next.run('history', { id })
  assert.equal(history.length, 2)
  assert.ok(history.every((entry) => entry.delivery === 'cancelled' && !entry.turn))
  await next.close()
})

test('E3 命令行只读检查与单次人工入口拒绝脚本、额外正文和伪造许可', (t) => {
  const { spawnSync } = require('node:child_process')
  const { join } = require('node:path')
  const root = temp()
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  for (const name of ['codex', 'claude']) {
    fs.writeFileSync(join(root, name), '#!/bin/sh\nexit 1\n', { mode: 0o700 })
  }
  const run = (...args) =>
    spawnSync('target/debug/rotad', args, {
      env: { PATH: root, HOME: root, TMPDIR: root, SUBSCRIPTION: 'true' },
      encoding: 'utf8',
      timeout: 10000,
    })
  for (const flag of ['--e3-check', '--e3-login']) {
    const check = run(flag)
    assert.equal(check.status, 0, check.stderr)
    const status = JSON.parse(check.stdout.split('\n')[0])
    assert.equal(status['允许发送'], false)
    assert.equal(status['Codex 原生程序'], false)
    assert.equal(status['Claude 原生程序'], false)
    assert.equal(check.stdout.includes('终端 Codex'), flag === '--e3-login')
  }
  for (const provider of ['codex', 'claude']) {
    for (const stage of ['direct', 'managed']) {
      const result = run('--e3-manual', provider, 'fixture', stage)
      assert.equal(result.status, 1, result.stderr)
      assert.match(result.stderr, /缺少可信订阅证明/)
    }
  }
  assert.match(run('--e3-manual', 'codex', 'fixture', 'direct', '正文').stderr, /仅支持/)
  assert.deepEqual(fs.readdirSync(root).sort(), ['claude', 'codex'])
})
