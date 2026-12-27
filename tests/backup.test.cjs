const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { once } = require('node:events')
const { setTimeout: wait } = require('node:timers/promises')
const ts = require('typescript')
const { start, temp } = require('./client.cjs')

// 加载实际的备份通道，替换窗口、系统目录框和服务请求。
function channel() {
  let handle
  const calls = [],
    picks = [],
    state = { left: 0, arrived: true }
  const frame = { url: 'file:///e0/index.html' }
  const sender = {}
  state.win = { webContents: sender }
  const electron = {
    ipcMain: { handle: (_, fn) => (handle = fn) },
    dialog: {
      showOpenDialog: (_, options) => new Promise((resolve) => picks.push({ options, resolve })),
    },
  }
  const js = ts.transpileModule(fs.readFileSync('desktop/backup.ts', 'utf8'), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText
  const exports = {}
  vm.runInNewContext(js, { require: () => electron, exports, Error })
  exports.installBackup(
    () => state.win,
    frame.url,
    async (...args) => {
      calls.push(structuredClone(args))
      if (state.refuse) throw Error(state.refuse)
      return { running: args[0] }
    },
    () => state.left++,
    () => state.arrived,
  )
  const send = (op, name, from = { sender, senderFrame: frame }) => handle(from, op, name)
  return { send, calls, picks, state, sender }
}

test('备份目录只由系统目录框选定，页面不能传路径或冒用窗口，服务答应后才离开', async () => {
  const { send, calls, picks, state, sender } = channel()
  await assert.rejects(send('status', undefined, { sender: {}, senderFrame: {} }), /窗口无权操作/)
  await assert.rejects(
    send('status', undefined, { sender, senderFrame: { url: 'file:///其他.html' } }),
    /窗口无权操作/,
  )
  for (const name of ['../越界', '/绝对/路径', '', 'a'.repeat(65), { path: '/' }])
    await assert.rejects(send('prepare', name), /名称无效/)
  await assert.rejects(send('未知'), /未知操作/)
  assert.deepEqual(calls, [])

  for (const [op, cmd, title] of [
    ['export', 'exportBackup', /导出/],
    ['prepare', 'prepareRestore', /恢复/],
  ]) {
    calls.length = 0
    const cancelled = send(op)
    assert.match(picks.at(-1).options.title, title)
    // 目录框打开期间不重复打开。
    await assert.rejects(send(op), /已在选择目录/)
    picks.at(-1).resolve({ canceled: true, filePaths: [] })
    assert.ok(!(await cancelled))
    assert.deepEqual(calls, [])
    const chosen = send(op)
    picks.at(-1).resolve({ canceled: false, filePaths: ['/选定的目录'] })
    await chosen
    assert.deepEqual(calls, [[cmd, { path: '/选定的目录' }]])
  }
  // 选择期间窗口已换，不提交。
  calls.length = 0
  const stale = send('export')
  const { win } = state
  state.win = { webContents: sender }
  picks.at(-1).resolve({ canceled: false, filePaths: ['/选定的目录'] })
  await assert.rejects(stale, /窗口已变化/)
  state.win = win

  await send('prepare', 'backup-20260101-000000-abcdef12')
  state.refuse = '还有任务正在运行'
  await assert.rejects(send('switch', 'data-1'), /正在运行/)
  assert.equal(state.left, 0)
  state.refuse = undefined
  await send('switch', 'data-1')
  assert.equal(state.left, 1)
  assert.deepEqual(calls, [
    ['prepareRestore', { name: 'backup-20260101-000000-abcdef12' }],
    ['switchRestore', { name: 'data-1' }],
    ['switchRestore', { name: 'data-1' }],
  ])
})

// 以下用例启动正式服务。
async function finish(e, cmd, body = {}) {
  await e.run(cmd, body, undefined, 'global')
  for (let i = 0; i < 300; i++) {
    const { running, last } = await e.run('backupProgress', {}, undefined, 'global')
    if (!running) {
      if (last.error) throw Error(last.error)
      return last.data
    }
    await wait(50)
  }
  throw Error('操作没有结束')
}
async function leave(e, name) {
  const gone = once(e.child, 'exit')
  await e.run('switchRestore', { name }, undefined, 'global')
  const [code] = await gone
  assert.equal(code, 0)
  assert.ok(!fs.existsSync(e.hello.path))
}
function place(t) {
  const folder = temp()
  t.after(() => {
    for (const dir of [folder, folder + '-Backups']) fs.rmSync(dir, { recursive: true, force: true })
  })
  return folder
}

test('服务备份、导出、恢复并切换，退出后重新启动得到备份时的内容，已遗忘的记忆不复现', async (t) => {
  const folder = place(t)
  const target = place(t)
  let e = await start(t, folder)
  const p = await e.project('正式服务')
  const { id } = await e.run('create', {
    title: '备份前的任务',
    scope: '范围原文',
    acceptance: '验收原文',
  })
  const options = { priority: 3, parent: id, deps: [id] }
  await e.run('saveDraft', { mode: 'task', text: '没写完的草稿', rev: 0, options })
  await e.run('remember', { text: '之后会遗忘的偏好' })
  await e.run('remember', { text: '保留的偏好' })
  await assert.rejects(e.raw('createBackup', {}, 'x', 'global'), /来源窗口无效/)
  const saved = await finish(e, 'createBackup')
  assert.deepEqual(saved.counts, { projects: 1, tasks: 1, dependencies: 0, drafts: 1, messages: 0 })
  const exported = await finish(e, 'exportBackup', { path: target })
  assert.equal(path.dirname(exported.path), target)
  assert.equal(fs.statSync(exported.path).mode & 0o777, 0o700)

  const memories = async () =>
    (await e.run('memorySearch', { kind: 'manual' })).map((m) => m.text).sort()
  const [old] = (await e.run('memorySearch', { kind: 'manual', query: '之后会遗忘' })) ?? []
  await e.run('forget', { id: old.id, kind: 'manual' })
  await e.run('create', { title: '备份后的任务' })
  const next = await finish(e, 'prepareRestore', { path: exported.path })
  assert.equal(next.isolated, false)
  assert.equal((await e.run('read')).tasks.length, 2)
  await leave(e, next.name)

  e = await start(t, folder)
  e.choose(p)
  const view = await e.run('read')
  assert.deepEqual(
    view.tasks.map((v) => [v.title, v.scope, v.acceptance]),
    [['备份前的任务', '范围原文', '验收原文']],
  )
  assert.deepEqual(await e.run('draft', { mode: 'task' }), { text: '没写完的草稿', rev: 1, options })
  assert.deepEqual(await memories(), ['保留的偏好'])
  const status = await e.run('backupStatus', {}, undefined, 'global')
  assert.equal(status.backups[0].reason, 'switch')
  assert.equal(status.backups[0].counts.tasks, 2)
  assert.equal(status.kept.length, 1)
  assert.equal(status.failed, null)
})

test('数据打不开时正常启动仍然失败，恢复模式只提供备份与恢复，切换后回到正常服务', async (t) => {
  const folder = place(t)
  let e = await start(t, folder)
  const p = await e.project('损坏恢复')
  await e.run('create', { title: '保留的任务' })
  const saved = await finish(e, 'createBackup')
  await e.close()
  const file = path.join(folder, 'business.db')
  fs.writeFileSync(file, '损坏的业务库')

  await assert.rejects(start(t, folder), /握手信息前退出/)
  e = await start(t, folder, undefined, { recover: true })
  await assert.rejects(e.run('projects', {}, undefined, 'global'), /只能从备份恢复/)
  await assert.rejects(e.run('createBackup', {}, undefined, 'global'), /只能从备份恢复/)
  const status = await e.run('backupStatus', {}, undefined, 'global')
  assert.ok(status.broken)
  const next = await finish(e, 'prepareRestore', { name: saved.name })
  assert.equal(next.isolated, false)
  assert.equal(next.unverified, true)
  assert.equal(fs.readFileSync(file, 'utf8'), '损坏的业务库')
  await leave(e, next.name)

  // 数据正常时，带着恢复参数也按正常方式启动。
  e = await start(t, folder, undefined, { recover: true })
  e.choose(p)
  assert.equal((await e.run('read')).tasks[0].title, '保留的任务')
  const { kept, broken } = await e.run('backupStatus', {}, undefined, 'global')
  assert.equal(broken, null)
  assert.equal(fs.readFileSync(path.join(kept[0], 'business.db'), 'utf8'), '损坏的业务库')
})
