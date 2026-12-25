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

// 普通窗口用的用户目录：数据根、登录和仓库都在一次性临时目录里，与本机账号和真实数据无关。
// 普通窗口只接受原生程序，因此把夹具脚本包成一个小的可执行文件，放在 PATH 最前面。
function household(t, close) {
  const home = fs.realpathSync(temp())
  t.after(async () => {
    try {
      await close?.()
    } finally {
      fs.rmSync(home, { recursive: true, force: true })
    }
  })
  const [bin, scripts, repo] = ['bin', 'scripts', 'repo'].map((name) => path.join(home, name))
  const root = path.join(home, 'Library/Application Support/e0-Preview')
  for (const dir of [bin, scripts, repo, path.dirname(root)]) fs.mkdirSync(dir, { recursive: true })
  for (const name of ['claude', 'codex']) {
    fixture(scripts, name)
    const source = path.join(scripts, name + '.c')
    const script = JSON.stringify(path.join(scripts, name))
    fs.writeFileSync(
      source,
      `#include <unistd.h>\nint main(int n, char **v) { v[0] = ${script}; execv(v[0], v); return 127; }\n`,
    )
    execFileSync('/usr/bin/cc', ['-o', path.join(bin, name), source])
  }
  const git = (...args) =>
    execFileSync('/usr/bin/git', ['-c', 'user.name=e0', '-c', 'user.email=test@localhost', ...args], {
      cwd: repo,
      env: { PATH: '/usr/bin:/bin', HOME: '/var/empty', GIT_CONFIG_NOSYSTEM: '1' },
      encoding: 'utf8',
    }).trim()
  // 会失败的测试，修好需要改两个文件。
  const files = {
    'lib/add.sh': 'add() { echo $(($1 - $2)); }\n',
    'lib/double.sh': 'double() { echo $(($1 * 3)); }\n',
    'test.sh':
      '. ./lib/add.sh\n. ./lib/double.sh\n[ "$(add 2 3)" = 5 ] && [ "$(double 4)" = 8 ] && echo 测试通过 || { echo 测试失败; exit 1; }\n',
  }
  fs.mkdirSync(path.join(repo, 'lib'))
  for (const [name, text] of Object.entries(files)) fs.writeFileSync(path.join(repo, name), text)
  git('init', '-b', 'main')
  git('add', '--all')
  git('commit', '-m', '会失败的测试')
  // 来源仓库带有本人尚未提交的内容，执行不能碰它。
  fs.writeFileSync(path.join(repo, '草稿.txt'), '未提交')
  const env = { ...process.env, HOME: home, PATH: bin + ':/usr/bin:/bin', TMPDIR: process.env.TMPDIR }
  for (const name of Object.keys(env)) if (/API_KEY|AUTH_TOKEN|^E0_/.test(name)) delete env[name]
  const baseline = git('rev-parse', 'HEAD')
  return { home, root, repo, git, env, baseline }
}

// 候选与工具回执一致，本人的仓库保持原样。
function checkRepair({ repo, git, baseline }, head) {
  assert.equal(git('rev-parse', 'main'), baseline)
  assert.equal(git('rev-parse', 'HEAD'), baseline)
  assert.equal(git('status', '--porcelain', '-z'), '?? 草稿.txt\0')
  assert.match(fs.readFileSync(path.join(repo, 'lib/add.sh'), 'utf8'), /\$1 - \$2/)
  assert.equal(git('rev-parse', head + '^'), baseline)
  assert.deepEqual(git('diff', '--name-only', baseline, head).split('\n'), [
    'lib/add.sh',
    'lib/double.sh',
  ])
  assert.match(git('show', head + ':lib/add.sh'), /\$1 \+ \$2/)
  assert.match(git('show', head + ':lib/double.sh'), /\$1 \* 2/)
}

// 普通窗口使用的正式服务，在本人的仓库上用本机登录的客户端修好测试。执行须启用系统保护，只能在普通终端验收。
async function repaired(t, provider) {
  const place = household(t)
  const { root, repo, env } = place
  const c = await start(t, root, undefined, { env, mode: '--preview' })
  try {
    await c.project()
    const { id } = await c.run('create', { title: '修复失败的测试', scope: 'lib' })
    const task = { id, rev: 1 }
    await c.run('ready', task)
    await c.run('bindRepository', { path: repo })
    await c.run('prepareTask', { ...task, execute: true, provider, model: 'repair' })
    const view = await c.until((s) => s.tasks[0]?.stage === 'candidate' || s.tasks[0]?.cause)
    const [card] = view.tasks
    assert.equal(card.stage, 'candidate', card.detail)
    const [record] = await c.run('evidence', { id })
    checkRepair(place, record.head)
    const { requested, actual, session, usage } = record.execution
    assert.deepEqual([requested, actual], ['repair', 'repair'])
    assert.match(session, provider === 'codex' ? /^t\d+$/ : /^s\d+$/)
    assert.deepEqual(
      [usage.input, usage.output, usage.cached, usage.total],
      provider === 'codex' ? [40, 6, 10, 46] : [5, 7, null, null],
    )
    // 工具回执按真实顺序登记：测试失败，改两个文件，测试通过。
    const facts = await c.run('turnEvents', { session: card.managed.session, id: card.managed.id })
    const tools = facts.map((x) => x.event).filter((e) => e.kind === 'tool')
    assert.deepEqual(
      tools.filter((e) => e.state !== 'started').map((e) => [e.call, e.state]),
      [
        ['before', 'failed'],
        ['first', 'completed'],
        ['second', 'completed'],
        ['after', 'completed'],
      ],
    )
    assert.match(tools.find((e) => e.call === 'before' && e.state === 'failed').output, /测试失败/)
    assert.match(tools.find((e) => e.call === 'after' && e.state === 'completed').output, /测试通过/)
    // 自动复核与合入尚未开放给普通窗口，候选保留。
    const review = { ...task, attempt: card.attempt, candidate: card.candidate }
    await assert.rejects(
      c.run('reviewTask', { ...review, provider: 'claude', model: 'review-pass' }),
      /普通窗口暂不支持自动复核与合入，候选保留在独占工作树/,
    )
    checkRepair(place, record.head)
  } finally {
    await c.close()
  }
}
module.exports = { prepare, ordinary, prepared, refused, household, checkRepair, repaired }
