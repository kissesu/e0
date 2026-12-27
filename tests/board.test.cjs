const { test } = require('node:test'),
  a = require('node:assert/strict'),
  { start, temp } = require('./client.cjs')
const fs = require('node:fs'),
  path = require('node:path')
test('空库、请求防重、任务修订、跨项目隔离、重启和草稿', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const c = await start(t, folder)
  a.deepEqual((await c.run('projects')).projects, [])
  const p = await c.project()
  const first = await c.run('read')
  a.equal(first.paused, false)
  a.equal('pilot' in first, false)
  a.deepEqual(first.tasks, [])
  const make = () => c.run('create', { title: '卡片文字换行' }, 'req')
  const [one, two] = await Promise.all([make(), make()])
  a.deepEqual(one, two)
  await a.rejects(c.run('create', { title: '另一张卡' }, 'req'), /同一请求/)
  a.equal((await c.run('read', { after: first.cursor })).tasks.length, 1)
  await c.run('ready', { id: one.id, rev: 1 })
  await c.run('saveDraft', { mode: 'task', text: '草稿', rev: 0 })
  await a.rejects(c.run('saveDraft', { mode: 'task', text: '冲突', rev: 0 }))
  await c.project('同名')
  a.deepEqual((await c.run('read')).tasks, [])
  await a.rejects(c.run('create', { title: '跨项目', deps: [one.id] }))
  await c.close()
  const second = await start(t, folder)
  second.choose(p)
  a.deepEqual(await second.run('create', { title: '卡片文字换行' }, 'req'), one)
  a.equal((await second.run('read')).tasks[0].status, 'ready')
  a.equal((await second.run('draft', { mode: 'task' })).text, '草稿')
  await second.close()
})
test('单独启用与暂停 Bot，发现目标缺口、一次采用和偏好撤回', async (t) => {
  const c = await start(t)
  await c.project()
  await a.rejects(c.run('goal', { text: '避免连线遮挡' }))
  await c.run('bot', { enabled: true })
  await c.run('goal', { text: '避免连线遮挡' })
  const state = await c.until((s) => s.proposals.length)
  a.equal(state.tasks.length, 0)
  const adopt = () => c.run('adopt', { id: state.proposals[0].id })
  await adopt()
  await a.rejects(adopt())
  await c.run('bot', { enabled: false })
  await c.run('remember', { text: '默认深色' })
  const view = await c.run('read')
  a.equal(view.tasks.length, 1)
  a.equal(view.bot, false)
  a.equal(view.memories.length, 1)
  await c.run('forget', { id: view.memories[0].id })
  a.deepEqual((await c.run('read')).memories, [])
  await c.close()
  fs.rmSync(c.folder, { recursive: true })
})
test('人工修订防覆盖、循环依赖回滚、同一 Bot 分项目暂停', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const c = await start(t, folder)
  const p = await c.project('项目')
  const first = await c.run('create', { title: '旧版' })
  const second = await c.run('create', { title: '依赖', deps: [first.id] })
  await a.rejects(c.run('edit', { id: first.id, title: '循环', rev: 1, deps: [second.id] }))
  await c.run('edit', { id: first.id, title: '修订', rev: 1, scope: '内容', acceptance: '验收' })
  await a.rejects(c.run('edit', { id: first.id, title: '覆盖', rev: 1 }))
  const { id } = await c.run('domain', { name: '产品', purpose: '核对需求' })
  await c.run('goal', { bot: id, text: '检查连线遮挡' })
  const view = await c.until((s) => s.proposals.length)
  a.equal(view.proposals[0].bot, '产品')
  a.equal(view.tasks[0].title, '修订')
  await c.project('项目')
  await c.run('bot', { id, enabled: true })
  await c.run('bot', { id, enabled: false })
  await a.rejects(c.run('goal', { bot: id, text: '无权项目' }))
  c.choose(p)
  a.ok((await c.run('read')).bots.find((x) => x.id === id).active)
  await c.close()
})
test('20 条讨论只增量读取动态，不触发调度查询或创建任务', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const c = await start(t, folder)
  await c.project()
  const { cursor } = await c.run('read')
  await Promise.all(Array.from({ length: 20 }, (_, i) => c.run('note', { text: '补充 ' + i })))
  const d = await c.run('read', { after: cursor })
  a.equal(d.partial, true)
  a.equal(d.feed.length, 20)
  a.equal(d.tasks, undefined)
  a.equal(new Set(d.feed.map((x) => x.id)).size, 20)
  a.equal((await c.run('read')).tasks.length, 0)
  await c.close()
})
test('恢复旧业务快照后遗忘条目仍隐藏，其他偏好保留', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const c = await start(t, folder),
    p = await c.project()
  await c.run('remember', { text: '需要遗忘' })
  await c.run('remember', { text: '需要保留' })
  const m = (await c.run('read')).memories.find((v) => v.text === '需要遗忘')
  await c.close()
  const file = path.join(folder, 'business.db'),
    before = fs.readFileSync(file)
  const second = await start(t, folder)
  second.choose(p)
  await second.run('forget', { id: m.id })
  await second.close()
  fs.writeFileSync(file, before)
  const after = await start(t, folder)
  after.choose(p)
  a.deepEqual(
    (await after.run('read')).memories.map((m) => m.text),
    ['需要保留'],
  )
  await after.close()
})
test('旧 Bot 提案在暂停或人工已建同名卡时禁止重复建卡', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const c = await start(t, folder)
  await c.project()
  await c.run('bot', { enabled: true })
  await c.run('goal', { text: '界面修订' })
  const { id } = (await c.until((s) => s.proposals.length)).proposals[0]
  await c.run('bot', { enabled: false })
  await a.rejects(c.run('adopt', { id }), /暂停/)
  await c.run('bot', { enabled: true })
  await c.run('create', { title: '界面修订' })
  await a.rejects(c.run('adopt', { id }), /同名/)
  await c.run('dismiss', { id })
  a.equal((await c.run('read')).tasks.length, 1)
  await c.close()
})
test('Bot 采用时只与当前修订判重，允许用已改掉的旧标题建卡', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  const c = await start(t, folder)
  await c.project()
  await c.run('bot', { enabled: true })
  const original = await c.run('create', { title: '验证退款' })
  await c.run('edit', { id: original.id, rev: 1, title: '验证结算' })
  await c.run('goal', { text: '验证退款' })
  const [proposal] = (await c.until((s) => s.proposals.length === 1)).proposals
  a.equal(proposal.title, '验证退款')
  const adopted = await c.run('adopt', { id: proposal.id })
  a.notEqual(adopted.id, original.id)
  await a.rejects(c.run('adopt', { id: proposal.id }), /已处理/)
  const { tasks, proposals } = await c.run('read')
  a.deepEqual(proposals, [])
  a.deepEqual(
    tasks.map((card) => [card.id, card.title, card.rev, card.discoveries.length]),
    [
      [original.id, '验证结算', 2, 0],
      [adopted.id, '验证退款', 1, 1],
    ],
  )
  await c.close()
})
test('拒绝错误凭证、过时代次、错版本与超长帧，旧连接不能写入新实例', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const c = await start(t, folder)
  const project = await c.project()
  const malformed = async (path, auth) => {
    const s = require('node:net').createConnection(path)
    s.setTimeout(2000, () => s.destroy(new Error('非法帧未被关闭')))
    s.write(
      JSON.stringify({ ...auth, project, cmd: 'create', request: 'bad', body: { title: '不应出现' } }) +
        '\n',
    )
    let data = ''
    try {
      for await (const b of s) data += b
    } catch (e) {
      if (e.code !== 'ECONNRESET') throw e
    }
    a.equal(data, '')
  }
  for (const change of [
    { version: 0 },
    { token: '错实例' },
    { epoch: c.hello.epoch + 1 },
    { padding: 'x'.repeat(135000) },
  ]) {
    await malformed(c.hello.path, { ...c.hello, ...change })
  }
  await c.close()
  const d = await start(t, folder)
  d.choose(project)
  await malformed(d.hello.path, c.hello)
  a.equal((await d.run('read')).tasks.length, 0)
  await d.close()
})

test('本地对照仅出提案，重启后撤销目标阻止旧提案采用', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  const c = await start(t, folder)
  const project = await c.project()
  await c.run('bot', { enabled: true })
  const { id } = await c.run('goal', { text: '复查布局' })
  const first = await c.until((s) => s.proposals.length === 1)
  a.match(first.proposals[0].reason, /还没有关联任务.*暂缓执行/)
  a.equal(first.tasks.length, 0)
  await c.close()
  const next = await start(t, folder)
  next.choose(project)
  const view = await next.run('read')
  a.equal(view.feed.filter((x) => x.type === 'research').length, 1)
  await next.run('reviewGoal', { id })
  await next.run('revokeGoal', { id })
  await a.rejects(next.run('adopt', { id: first.proposals[0].id }))
  await a.rejects(next.run('reviewGoal', { id }))
  const end = await next.run('read')
  a.deepEqual(end.proposals, [])
  a.deepEqual(end.tasks, [])
  await next.close()
})

test('P3 两个领域并发报告、拆开重合并和并发采用只产生一张待确认卡', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  const c = await start(t, folder)
  await c.project()
  const bots = await Promise.all(
    ['视觉', '交互'].map((name) => c.run('domain', { name, purpose: '核对布局' })),
  )
  await Promise.all(bots.map(({ id }, i) => c.run('goal', { bot: id, text: '遮挡检查' })))
  const state = await c.until((v) => v.proposals.some((x) => x.sources.length === 1))
  a.equal(state.proposals.length, 1)
  const [main] = state.proposals
  const [other] = main.sources
  a.notEqual(main.bot, other.bot)
  await c.run('finding', { op: 'split', id: other.id })
  a.equal((await c.run('read')).proposals.length, 2)
  await c.run('finding', { op: 'merge', id: other.id, into: main.id })
  const replies = await Promise.allSettled([1, 2].map(() => c.run('adopt', { id: main.id })))
  a.equal(replies.filter((r) => r.status === 'fulfilled').length, 1)
  const view = await c.run('read')
  a.equal(view.tasks.length, 1)
  a.equal(view.tasks[0].discoveries.length, 2)
  a.equal(view.tasks[0].attempt, null)
  a.deepEqual(view.proposals, [])
  await c.close()
})
