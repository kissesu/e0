const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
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
