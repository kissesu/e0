const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')
const { temp, start } = require('./client.cjs')
const { fixture } = require('./provider.cjs')
for (const provider of ['claude', 'codex']) {
  test(provider + ' 服务在无独立 Node 路径下完成分析，错模型、缺证、切换和错会话不交付', async (t) => {
    const dir = temp(),
      folder = temp()
    t.after(() => {
      for (const f of [dir, folder]) fs.rmSync(f, { recursive: true })
    })
    fixture(dir, provider)
    const c = await start(t, folder, dir)
    await c.project()
    const { id } = await c.run('create', { title: '分析权限' })
    for (const model of [
      'fixture',
      'wrong',
      'missing',
      'switch',
      'foreign',
      ...(provider === 'claude' ? ['tool'] : []),
    ]) {
      const req = await c.run('ask', { id, provider, model, question: '合成输入', rev: 1 })
      let row
      for (let i = 0; i < 125; i++) {
        row = (await c.run('history', { id })).find((x) => x.id === req.id)
        if (['completed', 'interrupted'].includes(row.status)) break
        await new Promise((resolve) => setTimeout(resolve, 80))
      }
      assert.equal(row.status, model === 'fixture' ? 'completed' : 'interrupted', model)
      if (model === 'fixture') {
        assert.equal(row.answer, '最终回复')
        assert.equal(row.actual, model)
        const { feed } = await c.run('read')
        assert.ok(feed.some((x) => x.type === 'delta' && x.text.includes('片段')))
        assert.ok(!feed.some((x) => x.type === 'delta' && x.text.includes('错')))
      } else assert.notEqual(row.answer, '最终回复')
    }
    await c.close()
  })
}
test('规则损坏后重启仍停止派发，只有本人确认恢复后才能继续', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const c = await start(t, folder)
  const project = await c.project()
  const { id } = await c.run('create', { title: '规则', exercise: true })
  await c.run('ready', { id, rev: 1 })
  assert.equal((await c.run('read')).guarded, true)
  assert.deepEqual((await c.run('actions', { id })).log, [])
  await c.close()
  execFileSync('python3', [
    '-c',
    "import sqlite3,sys;d=sqlite3.connect(sys.argv[1]);d.execute(\"update policy set integrity='x' where policy_id='action'\");d.commit()",
    path.join(folder, 'business.db'),
  ])
  const d = await start(t, folder)
  d.choose(project)
  const { cursor, guarded } = await d.run('read')
  assert.equal(guarded, false)
  assert.equal((await d.run('read', { after: cursor })).guarded, false)
  await assert.rejects(d.run('run', { id }), /恢复内置规则/)
  await assert.rejects(d.raw('actionRule', { op: 'repair' }, 'request'), /确认/)
  await d.run('actionRule', { op: 'repair' })
  assert.equal((await d.run('read', { after: cursor })).guarded, true)
  await d.run('run', { id })
  await d.close()
})
