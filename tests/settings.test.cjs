const { test } = require('node:test'),
  a = require('node:assert/strict'),
  fs = require('node:fs')
const { temp, start } = require('./client.cjs')
const { fixture } = require('./provider.cjs')
test('应用与项目设置按范围继承、封顶、幂等，重启后保持，不产生执行或用量', async (t) => {
  const dir = temp()
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const c = await start(t, dir)
  const p = await c.project()
  const read = () => c.run('settings')
  const item = async (key) => (await read()).items.find((i) => i.key === key)
  a.deepEqual(
    (await read()).items.map((i) => i.key),
    ['reduceMotion', 'studyLimit', 'studyInterval'],
  )
  a.equal((await read()).preview, undefined)
  const set = (key, value, scope = 'project') =>
    read().then((v) => c.run('setPreference', { key, value, scope, revision: v.revision }))
  const body = { key: 'studyLimit', value: 10, scope: 'local', revision: 0 }
  const saved = await c.run('setPreference', body, 'once')
  a.deepEqual(await c.run('setPreference', body, 'once'), saved)
  await a.rejects(c.run('setPreference', { ...body, value: 0 }, 'once'), /内容已改变/)
  await a.rejects(c.run('setPreference', body), /变化/)
  for (const [key, value] of [
    ['pilot', 1],
    ['studyLimit', 17],
    ['studyLimit', true],
    ['studyInterval', -1],
    ['warmEnabled', 1],
  ])
    await a.rejects(set(key, value))
  await set('studyLimit', 13)
  a.equal((await item('studyLimit')).source, '本机上限')
  await set('studyLimit', 0)
  a.equal((await item('studyLimit')).value, 0)
  await set('studyLimit', null)
  a.equal((await item('studyLimit')).value, 10)
  await set('studyInterval', 120)
  a.equal((await item('studyInterval')).value, 120)
  await c.project('二')
  a.equal((await item('studyLimit')).value, 10)
  a.equal((await item('studyInterval')).value, 60)
  await c.close()
  const d = await start(t, dir)
  d.choose(p)
  a.equal((await d.run('settings')).items.find((i) => i.key === 'studyInterval').value, 120)
  a.deepEqual((await d.run('read')).tasks, [])
  a.deepEqual((await d.run('settings')).usage, [])
  await d.close()
})
for (const provider of ['codex', 'claude'])
  test(provider + ' 计量归属、覆盖率与回执去重', async (t) => {
    const tools = temp()
    t.after(() => fs.rmSync(tools, { recursive: true, force: true }))
    fixture(tools, provider)
    const folder = temp()
    t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
    const c = await start(t, folder, tools)
    await c.project()
    const { id } = await c.run('create', { title: '计量' })
    const body = { provider, model: 'fixture', question: '合成输入', id, rev: 1 }
    await c.run('ask', body, 'once')
    await c.until((s) => s.feed.some((x) => x.text.includes('最终回复')))
    await c.run('ask', body, 'once')
    const { usage, byTask } = await c.run('settings')
    a.deepEqual(byTask, [{ id, known: 1, calls: 1, tokens: usage[0].tokens, cost: usage[0].cost }])
    a.deepEqual((await c.run('settings', { until: 1 })).byTask, [])
    a.deepEqual((await c.run('settings', { until: 1 })).usage, [])
    await a.rejects(c.run('settings', { from: 2, until: 1 }), /截止/)
    a.equal(usage.length, 1)
    a.equal(usage[0].calls, 1)
    a.equal(usage[0].tokens, provider === 'codex' ? 46 : 36)
    a.equal(usage[0].cost, provider === 'codex' ? null : 42)
    await c.close()
  })
