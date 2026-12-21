const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const { start, temp } = require('./client.cjs')
const { sessionReceipts } = require('../dist/managed.js')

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
  const owner = { attempt: 'a', writer: 'w' }
  const sink = sessionReceipts(
    { ...target, intent: pending.intent },
    owner,
    (event) => next.run('sessionEvent', event),
    new AbortController(),
  )
  sink.emit({ ...owner, kind: 'accepted', model: 'fixture', turn: 'r' })
  for (const state of ['started', 'completed'])
    sink.emit({ ...owner, kind: 'tool', call: 'c', tool: 'apply_layout', state })
  sink.emit({ ...owner, kind: 'final', text: '完成' })
  await sink.flush()
  const done = await lookup()
  assert.equal(done.state, 'completed')
  assert.equal(done.tools, 1)
  assert.equal(done.answer, '完成')
})
