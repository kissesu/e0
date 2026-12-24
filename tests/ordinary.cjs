const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { randomUUID } = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')
const { start, temp } = require('./client.cjs')
const { fixture } = require('./provider.cjs')

// 建立临时仓库、服务和普通任务，停在工作树就绪。
async function prepare(t, runtime) {
  const root = temp(),
    mock = temp(),
    repo = fs.realpathSync(temp())
  t.after(() => {
    for (const dir of [root, mock, repo]) fs.rmSync(dir, { recursive: true, force: true })
  })
  const git = (...args) =>
    execFileSync(
      '/usr/bin/git',
      [
        '-c',
        'user.name=e0',
        '-c',
        'user.email=test@localhost',
        '-c',
        'core.hooksPath=/dev/null',
        ...args,
      ],
      { cwd: repo, env: { PATH: '/usr/bin:/bin', HOME: '/var/empty', GIT_CONFIG_NOSYSTEM: '1' } },
    )
  git('init', '-b', 'main')
  fs.writeFileSync(path.join(repo, 'task.txt'), '普通文件')
  git('add', 'task.txt')
  git('commit', '-m', '隔离基线')
  fixture(mock, 'codex')
  const c = await start(t, root, mock, runtime)
  const project = await c.project()
  // 与窗口点击一致，一次提交，没有第二步确认。
  const submit = (cmd, body, request = randomUUID()) => c.run(cmd, body, request, project)
  const { id } = await c.run('create', { title: '修改文档', scope: 'task.txt' })
  const task = { id, rev: 1 }
  await c.run('ready', task)
  await submit('bindRepository', { path: repo })
  const request = randomUUID()
  const receipt = await submit('prepareTask', task, request)
  const stage = async (name) => (await c.until((s) => s.tasks[0]?.stage === name)).tasks[0]
  const { attempt } = await stage('workspace')
  return { c, project, root, mock, repo, git, submit, stage, task, attempt, request, receipt }
}

// 真实执行，复核和文本测试通过后自动合入、登记和回收。执行须启用系统保护，只能在普通终端验收。
async function ordinary(t, runtime, verify) {
  const { c, project, root, mock, repo, git, submit, stage, task, attempt } = await prepare(t, runtime)
  const { id } = task
  try {
    await submit('executeTask', { ...task, attempt, provider: 'codex', model: 'fixture' })
    const { candidate } = await stage('candidate')
    assert.equal(fs.readFileSync(path.join(repo, 'task.txt'), 'utf8'), '普通文件')
    const request = randomUUID()
    const body = { ...task, attempt, candidate, provider: 'codex', model: 'review-pass' }
    const approval = await submit('reviewTask', body, request)
    await stage('done')
    const [delivered] = await c.run('evidence', { id })
    assert.equal(delivered.review, 'pass')
    assert.equal(delivered.tested, 'pass')
    assert.equal(delivered.textEvidence.binding, delivered.reviewProof.binding)
    assert.equal(delivered.merged, git('rev-parse', 'HEAD').toString().trim())
    assert.equal(delivered.merged, delivered.head)
    assert.equal(delivered.released, 1)
    assert.ok(delivered.delivery)
    assert.equal((await c.run('history', { id }))[0].review, 1)
    await verify?.({
      c,
      project,
      record: delivered,
      cmd: 'reviewTask',
      receipt: approval,
      request,
      body,
      git,
      root,
      mock,
    })
  } finally {
    await c.close()
  }
}

// 停在工作树就绪的真实任务，不启动执行器。交给 verify 的内容与 ordinary 相同。
async function prepared(t, runtime, verify) {
  const { c, project, root, mock, git, stage, task, attempt, request, receipt } = await prepare(
    t,
    runtime,
  )
  try {
    const [record] = await c.run('evidence', { id: task.id })
    assert.equal(record.attempt, attempt)
    assert.equal(record.candidate, null)
    assert.equal(record.merged, null)
    assert.equal(record.delivery, null)
    assert.equal(record.released, 0)
    assert.equal((await stage('workspace')).attempt, attempt)
    await verify({
      c,
      project,
      record,
      cmd: 'prepareTask',
      receipt,
      request,
      body: task,
      git,
      root,
      mock,
    })
  } finally {
    await c.close()
  }
}

// 保护不可用时，正式服务在派发前停下，任务、仓库和工作树都不变，也没有放行入口。
async function refused(t) {
  const { c, root, repo, git, submit, task, attempt } = await prepare(t)
  try {
    const head = git('rev-parse', 'HEAD').toString()
    const body = { ...task, attempt, provider: 'codex', model: 'fixture' }
    const before = await c.run('read')
    for (let n = 0; n < 2; n++) {
      await assert.rejects(
        submit('executeTask', body),
        /^Error: 系统保护未生效，已停止执行。[\s\S]*请从访达直接打开 e0 后重试$/,
      )
    }
    const after = await c.run('read')
    // 只在原卡留下技术失败的原因，任务仍停在工作树就绪，可直接重试。
    const { changed, detail, cause, ...card } = after.tasks[0]
    assert.equal(card.stage, 'workspace')
    assert.equal(cause, 'technical')
    assert.match(detail, /^执行未开始 · 系统保护未生效，已停止执行。/)
    assert.ok(changed >= before.tasks[0].changed)
    assert.deepEqual(after.tasks, [{ ...before.tasks[0], ...card, changed, detail, cause }])
    assert.deepEqual({ ...before.tasks[0], ...card }, before.tasks[0])
    const known = new Set(before.feed.map((x) => x.id))
    const added = after.feed.filter((x) => !known.has(x.id))
    assert.ok(added.length > 0 && added.every((x) => x.target === task.id && x.text === detail))
    assert.deepEqual(
      after.feed.filter((x) => known.has(x.id)),
      before.feed,
    )
    assert.deepEqual(await c.run('history', { id: task.id }), [])
    const [evidence] = await c.run('evidence', { id: task.id })
    assert.equal(evidence.candidate, null)
    assert.equal(evidence.execution, null)
    assert.equal(git('rev-parse', 'HEAD').toString(), head)
    assert.equal(fs.readFileSync(path.join(repo, 'task.txt'), 'utf8'), '普通文件')
    assert.equal(fs.readFileSync(path.join(root, attempt, 'worker/task.txt'), 'utf8'), '普通文件')
    assert.equal(fs.existsSync(path.join(root, attempt, 'managed-writer')), false)

    // 从待办一次点击开始，连点只登记一次。工作树就绪后自动尝试执行，不等第二次确认。
    const next = await c.run('create', { title: '一次开始', scope: 'task.txt' })
    await c.run('ready', { id: next.id, rev: 1 })
    const start = { id: next.id, rev: 1, execute: true, provider: 'codex', model: 'fixture' }
    const key = randomUUID()
    const [first, again] = await Promise.all([
      submit('prepareTask', start, key),
      submit('prepareTask', start, key),
    ])
    assert.deepEqual(again, first)
    const find = (view) => view.tasks.find((x) => x.id === next.id)
    const stopped = find(await c.until((view) => find(view)?.cause))
    assert.equal(stopped.stage, 'workspace')
    assert.equal(stopped.cause, 'technical')
    assert.match(stopped.detail, /^执行未开始 · 系统保护未生效/)
    assert.equal((await c.run('evidence', { id: next.id })).length, 1)
  } finally {
    await c.close()
  }
}
module.exports = { prepare, ordinary, prepared, refused }
