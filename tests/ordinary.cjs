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
  const confirmed = async (cmd, body, request = randomUUID()) => {
    const { ticket } = await c.preview(cmd, body, request, project)
    return c.raw(cmd, body, request, project, { ticket })
  }
  const { id } = await c.run('create', { title: '修改文档', scope: 'task.txt' })
  const task = { id, rev: 1 }
  await c.run('ready', task)
  await confirmed('bindRepository', { path: repo })
  await confirmed('prepareTask', task)
  const stage = async (name) => (await c.until((s) => s.tasks[0]?.stage === name)).tasks[0]
  const { attempt } = await stage('workspace')
  return { c, project, root, mock, repo, git, confirmed, stage, task, attempt }
}

// 真实执行、复核、测试和交付。执行须启用系统保护，只能在普通终端验收。
async function ordinary(t, runtime, verify) {
  const { c, project, root, mock, repo, git, confirmed, stage, task, attempt } = await prepare(
    t,
    runtime,
  )
  const { id } = task
  try {
    await confirmed('executeTask', { ...task, attempt, provider: 'codex', model: 'fixture' })
    const { candidate } = await stage('candidate')
    await confirmed('reviewTask', {
      ...task,
      attempt,
      candidate,
      provider: 'codex',
      model: 'review-pass',
    })
    await stage('tested')
    const [evidence] = await c.run('evidence', { id })
    assert.equal(evidence.review, 'pass')
    assert.equal(evidence.tested, 'pass')
    assert.equal(evidence.textEvidence.binding, evidence.reviewProof.binding)
    assert.equal((await c.run('history', { id }))[0].review, 1)
    assert.equal(fs.readFileSync(path.join(repo, 'task.txt'), 'utf8'), '普通文件')
    const request = randomUUID()
    const body = { ...task, attempt, candidate }
    const approval = await confirmed('approve', body, request)
    await stage('done')
    const [delivered] = await c.run('evidence', { id })
    assert.equal(delivered.merged, git('rev-parse', 'HEAD').toString().trim())
    assert.equal(delivered.merged, evidence.head)
    assert.equal(delivered.released, 1)
    assert.ok(delivered.delivery)
    assert.equal((await c.run('history', { id }))[0].review, 1)
    await verify?.({ c, project, delivered, approval, request, body, git, root, mock })
  } finally {
    await c.close()
  }
}

// 内置布局样例的真实交付，不启动执行器。交给 verify 的内容与 ordinary 相同。
async function sample(t, runtime, verify) {
  const root = temp(),
    mock = temp()
  t.after(() => {
    for (const dir of [root, mock]) fs.rmSync(dir, { recursive: true, force: true })
  })
  fixture(mock, 'codex')
  const c = await start(t, root, mock, runtime)
  try {
    const project = await c.project()
    const { id } = await c.run('create', { title: '修改文档', exercise: true, protected: true })
    await c.run('ready', { id, rev: 1 })
    await c.run('run', { id })
    const stage = async (name) => (await c.until((s) => s.tasks[0]?.stage === name)).tasks[0]
    const { attempt, candidate } = await stage('permit')
    const body = { id, rev: 1, attempt, candidate }
    await c.run('permit', body)
    await stage('approve')
    const request = randomUUID()
    const approval = await c.run('approve', body, request)
    await stage('done')
    const git = (...args) =>
      execFileSync('/usr/bin/git', args, {
        cwd: path.join(root, attempt, 'sample'),
        env: { PATH: '/usr/bin:/bin', HOME: '/var/empty', GIT_CONFIG_NOSYSTEM: '1' },
      })
    const [delivered] = await c.run('evidence', { id })
    assert.equal(delivered.merged, git('rev-parse', 'HEAD').toString().trim())
    assert.equal(delivered.merged, delivered.head)
    assert.equal(delivered.released, 1)
    assert.ok(delivered.delivery)
    await verify({ c, project, delivered, approval, request, body, git, root, mock })
  } finally {
    await c.close()
  }
}

// 保护不可用时，正式服务在派发前停下，任务、仓库和工作树都不变，也没有放行入口。
async function refused(t) {
  const { c, root, repo, git, confirmed, task, attempt } = await prepare(t)
  try {
    const head = git('rev-parse', 'HEAD').toString()
    const body = { ...task, attempt, provider: 'codex', model: 'fixture' }
    const before = await c.run('read')
    for (let n = 0; n < 2; n++) {
      await assert.rejects(
        confirmed('executeTask', body),
        /^Error: 系统保护未生效，已停止执行。[\s\S]*请从访达直接打开 e0 后重试$/,
      )
    }
    const after = await c.run('read')
    assert.equal(after.tasks[0].stage, 'workspace')
    assert.deepEqual(after.tasks, before.tasks)
    assert.deepEqual(after.feed, before.feed)
    assert.deepEqual(await c.run('history', { id: task.id }), [])
    const [evidence] = await c.run('evidence', { id: task.id })
    assert.equal(evidence.candidate, null)
    assert.equal(evidence.execution, null)
    assert.equal(git('rev-parse', 'HEAD').toString(), head)
    assert.equal(fs.readFileSync(path.join(repo, 'task.txt'), 'utf8'), '普通文件')
    assert.equal(fs.readFileSync(path.join(root, attempt, 'worker/task.txt'), 'utf8'), '普通文件')
    assert.equal(fs.existsSync(path.join(root, attempt, 'managed-writer')), false)
  } finally {
    await c.close()
  }
}
module.exports = { ordinary, sample, refused }
