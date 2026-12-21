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
