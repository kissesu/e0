const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { start, temp } = require('./client.cjs')
const { fixture } = require('./provider.cjs')

test('无独立 Node 服务仍能执行受管样例，独占写者和测试授权在重启后有效', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const runtime = { env: { ...process.env, PATH: '/usr/bin:/bin' } }
  const c = await start(t, folder, undefined, runtime)
  const project = await c.project()
  const { id } = await c.run('create', { title: '仅限内置样例', exercise: true, protected: true })
  await c.run('ready', { id, rev: 1 })
  await c.run('run', { id })
  const state = await c.until((s) => s.tasks.some((x) => x.id === id && x.stage === 'permit'))
  const item = state.tasks.find((x) => x.id === id)
  const dir = path.join(folder, item.attempt)
  const writer = () => fs.readFileSync(path.join(dir, 'managed-writer'), 'utf8')
  const layout = (name) => JSON.parse(fs.readFileSync(path.join(dir, name, 'layout.json'), 'utf8')).lineY
  const original = writer()
  assert.ok(original.length > 0)
  assert.equal(layout('worker'), 90)
  assert.equal(layout('sample'), 40)
  await c.close()
  const d = await start(t, folder, undefined, runtime)
  d.choose(project)
  await assert.rejects(d.run('run', { id }))
  await assert.rejects(d.run('approve', item))
  await d.run('permit', item)
  await d.until((s) => s.tasks.some((x) => x.id === id && x.stage === 'approve'))
  assert.equal(writer(), original)
  assert.equal(layout('sample'), 40)
  await d.close()
})
for (const provider of ['codex', 'claude']) {
  test(provider + ' 已交接后取消，迟到终稿无法交付，下一轮可重试', async (t) => {
    const folder = temp(),
      dir = temp()
    t.after(() => {
      for (const f of [dir, folder]) fs.rmSync(f, { recursive: true })
    })
    fixture(dir, provider)
    const c = await start(t, folder, dir)
    await c.project()
    const { id } = await c.run('create', { title: '取消后重试' })
    const body = { provider, question: '合成输入', id, rev: 1 }
    const round = await c.run('ask', { ...body, model: 'idle' })
    await c.until((s) => s.feed.some((x) => x.type === 'delta'))
    await c.run('interrupt', { id: round.id })
    await c.run('ask', { ...body, model: 'fixture' })
    await c.until((s) => s.feed.some((x) => x.text.includes('最终回复')))
    const [retry, stopped] = await c.run('history', { id })
    assert.equal(stopped.id, round.id)
    assert.equal(stopped.status, 'cancelled')
    assert.notEqual(stopped.answer, '最终回复')
    assert.equal(retry.status, 'completed')
    await c.close()
  })
}

test('官方 Claude Agent SDK 在隔离环境通过受管工具向宿主申请写入', { timeout: 20000 }, async (t) => {
  const { spawn } = require('node:child_process')
  const { createInterface } = require('node:readline')
  const { once } = require('node:events')
  const dir = temp(),
    home = temp()
  fixture(dir, 'claude')
  const bridge = path.join(home, 'claude.mjs')
  fs.copyFileSync('dist/claude.mjs', bridge)
  const child = spawn(require('electron'), [bridge, path.join(dir, 'claude'), 'fixture', 'managed'], {
    cwd: home,
    env: {
      ELECTRON_RUN_AS_NODE: '1',
      HOME: home,
      PATH: dir,
      CLAUDE_CONFIG_DIR: home,
      ANTHROPIC_API_KEY: 'fixture-not-a-credential',
    },
    stdio: ['pipe', 'pipe', 'inherit'],
  })
  t.after(() => {
    child.kill()
    for (const d of [dir, home]) fs.rmSync(d, { recursive: true, force: true })
  })
  const exit = once(child, 'exit')
  const events = []
  for await (const line of createInterface({ input: child.stdout })) {
    const e = JSON.parse(line)
    events.push(e.kind)
    if (e.kind === 'ready') child.stdin.write(JSON.stringify({ prompt: '合成输入' }) + '\n')
    if (e.kind === 'invoke') {
      assert.deepEqual(e, {
        kind: 'invoke',
        turn: 's',
        call: 'call',
        tool: 'layout',
        args: { lineY: 90 },
      })
      child.stdin.write(JSON.stringify({ call: e.call, ok: true }) + '\n')
    }
  }
  assert.deepEqual(await exit, [0, null])
  assert.deepEqual(events, ['ready', 'accepted', 'delta', 'invoke', 'proof', 'final'])
})

const managedCases = [
  'session_tests::managed_roundtrip',
  'flow::confirmation_tests::w1_tests::w2_managed_roundtrip',
  'flow::confirmation_tests::w1_tests::w4_managed_roundtrip',
  'flow::confirmation_tests::w1_tests::w9_managed_roundtrip',
]

function checkManagedResults(output) {
  const passed = Array.from(output.matchAll(/^test (\S+) \.\.\. ok$/gm), (m) => m[1])
  assert.deepEqual(passed.sort(), [...managedCases].sort())
}

test('W9 受管结果拒绝空跑、漏测、重复计数和其他模块同名用例', () => {
  const line = (name) => `test ${name} ... ok\n`
  const partial = managedCases.slice(0, 3).map(line).join('')
  checkManagedResults(line(managedCases[3]) + partial)
  for (const output of [
    '',
    partial,
    partial + line(managedCases[2]),
    partial + line('sample::w9_managed_roundtrip'),
  ]) {
    assert.throws(() => checkManagedResults(output), assert.AssertionError)
  }
})

for (const provider of ['codex', 'claude'])
  test(provider + ' Rust 受管回合与临时库闭环', { timeout: 240000 }, () => {
    const { execFileSync } = require('node:child_process')
    const output = execFileSync(
      'cargo',
      ['test', '--offline', '--locked', '--bin', 'rotad', '--no-run', '--message-format=json'],
      { encoding: 'utf8' },
    )
    const binary = output
      .trim()
      .split('\n')
      .map((line) => JSON.parse(line))
      .find((e) => e.target?.name === 'rotad' && e.executable).executable
    {
      const dir = temp()
      try {
        fixture(dir, provider)
        const results = execFileSync(
          binary,
          ['--ignored', '--exact', ...managedCases, '--nocapture', '--test-threads=1'],
          {
            encoding: 'utf8',
            stdio: ['ignore', 'pipe', 'inherit'],
            env: {
              PATH: dir,
              TMPDIR: require('node:os').tmpdir(),
              ROTA_TEST_PROVIDER: provider,
              [provider === 'codex' ? 'OPENAI_API_KEY' : 'ANTHROPIC_API_KEY']:
                'fixture-not-a-credential',
            },
          },
        )
        process.stdout.write(results)
        checkManagedResults(results)
      } finally {
        fs.rmSync(dir, { recursive: true, force: true })
      }
    }
  })

test('W4 服务从原卡唤醒只读复核并结算文本测试', async (t) => {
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
  const c = await start(t, root, mock)
  try {
    const project = await c.project()
    const confirmed = async (cmd, body) => {
      const request = randomUUID()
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
    await confirmed('approve', { ...task, attempt, candidate })
    await stage('done')
    const [delivered] = await c.run('evidence', { id })
    assert.equal(delivered.merged, git('rev-parse', 'HEAD').toString().trim())
    assert.equal(delivered.merged, evidence.head)
    assert.equal(delivered.released, 1)
    assert.ok(delivered.delivery)
    assert.equal((await c.run('history', { id }))[0].review, 1)
  } finally {
    await c.close()
  }
})
