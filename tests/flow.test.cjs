const { test } = require('node:test'),
  a = require('node:assert/strict'),
  fs = require('node:fs'),
  path = require('node:path'),
  { once } = require('node:events')
const { start } = require('./client.cjs')
const { prepare } = require('./ordinary.cjs')

// 这里经正式服务核对准备、依赖、暂停、取消和重启。执行须启用系统保护，
// 执行后的复核、合入、登记和回收由 Rust 测试与 tests/native 核对。
const find = (view, id) => view.tasks.find((t) => t.id === id)
async function stage(c, id, name) {
  return find(await c.until((s) => find(s, id)?.stage === name), id)
}
async function ready(c, title, deps = []) {
  const { id } = await c.run('create', { title, scope: 'task.txt', deps })
  await c.run('ready', { id, rev: 1 })
  return id
}
const worker = (root, attempt) => path.join(root, attempt, 'worker')

test('前置未交付和项目暂停都不能准备工作树，恢复后可继续，待办不会自行执行', async (t) => {
  const { c, root, task } = await prepare(t)
  const child = await ready(c, '后继', [task.id])
  const other = await ready(c, '并行')
  const body = (id) => ({ id, rev: 1 })
  const { rev } = await c.run('read')
  await a.rejects(c.run('prepareTask', body(child)), /前置交付/)
  await c.run('pause', { enabled: true, rev })
  await a.rejects(c.run('prepareTask', body(other)), /已暂停/)
  await a.rejects(c.run('pause', { enabled: false, rev }))
  await c.run('pause', { enabled: false, rev: rev + 1 })
  await new Promise((resolve) => setTimeout(resolve, 520))
  const view = await c.run('read')
  for (const id of [child, other]) {
    a.equal(find(view, id).stage, 'ready')
    a.equal(find(view, id).attempt, null)
  }
  await c.run('prepareTask', body(other))
  const { attempt } = await stage(c, other, 'workspace')
  a.equal(fs.readFileSync(path.join(worker(root, attempt), 'task.txt'), 'utf8'), '普通文件')
  await c.close()
})

test('强制终止后重启保留原工作树和未跟踪内容，准备只登记一次', async (t) => {
  const { c, project, root, repo, git, task, attempt } = await prepare(t)
  const head = git('rev-parse', 'HEAD').toString()
  const manual = path.join(worker(root, attempt), '手工内容')
  fs.writeFileSync(manual, '保留')
  const before = await c.run('evidence', { id: task.id })
  const done = once(c.child, 'exit')
  c.child.kill('SIGKILL')
  await done
  for (let n = 0; n < 2; n++) {
    const next = await start(t, root)
    next.choose(project)
    const view = await next.run('read')
    a.equal(find(view, task.id).stage, 'workspace')
    a.equal(find(view, task.id).attempt, attempt)
    a.equal(view.feed.filter((x) => x.type === 'workspace').length, 1)
    a.deepEqual(await next.run('evidence', { id: task.id }), before)
    a.equal(fs.readFileSync(manual, 'utf8'), '保留')
    a.equal(git('worktree', 'list', '--porcelain').toString().split('worktree ').length, 3)
    await next.close()
  }
  a.equal(git('rev-parse', 'HEAD').toString(), head)
  a.equal(fs.readFileSync(path.join(repo, 'task.txt'), 'utf8'), '普通文件')
})

test('取消保留现场，旧尝试失效，重开后使用新的工作树', async (t) => {
  const { c, root, repo, task, attempt } = await prepare(t)
  const manual = path.join(worker(root, attempt), '手工内容')
  fs.writeFileSync(manual, '保留')
  const target = { ...task, attempt, candidate: null }
  await a.rejects(c.run('cancel', { ...target, attempt: '其他' }), /已变化/)
  await c.run('cancel', target)
  await stage(c, task.id, 'failed')
  await a.rejects(c.run('cancel', target))
  await a.rejects(c.run('prepareTask', task))
  await c.run('reopen', target)
  const again = await stage(c, task.id, 'ready')
  a.equal(again.rev, 2)
  a.match(again.detail, /返工待发送/)
  await c.run('prepareTask', { id: task.id, rev: 2 })
  const next = await stage(c, task.id, 'workspace')
  a.notEqual(next.attempt, attempt)
  a.equal(fs.readFileSync(manual, 'utf8'), '保留')
  a.equal(fs.existsSync(path.join(worker(root, next.attempt), '手工内容')), false)
  const records = await c.run('evidence', { id: task.id })
  a.deepEqual(
    records.map((r) => [r.attempt, r.stage, r.merged, r.delivery]),
    [
      [next.attempt, 'workspace', null, null],
      [attempt, 'failed', null, null],
    ],
  )
  a.equal(fs.readFileSync(path.join(repo, 'task.txt'), 'utf8'), '普通文件')
  await c.close()
})
