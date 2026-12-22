const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { start, temp } = require('./client.cjs')
const { fixture } = require('./provider.cjs')

async function ordinary(t, runtime, verify) {
  const { execFileSync } = require('node:child_process')
  const { randomUUID } = require('node:crypto')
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
        'user.name=Rota',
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
  try {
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
module.exports = { ordinary }
