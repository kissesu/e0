const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { start, temp } = require('./client.cjs')
const { fixture } = require('./provider.cjs')

test('无独立 Node 的服务可准备真实工作树，重启后保留现场，已移除的命令一律拒绝', async (t) => {
  const { prepared } = require('./ordinary.cjs')
  const runtime = { env: { ...process.env, PATH: '/usr/bin:/bin' } }
  await prepared(t, runtime, async ({ c, project, record, body, root, git }) => {
    const file = path.join(root, record.attempt, 'worker/task.txt')
    const head = git('rev-parse', 'HEAD').toString()
    assert.equal(fs.readFileSync(file, 'utf8'), '普通文件')
    await c.close()
    const d = await start(t, root, undefined, runtime)
    d.choose(project)
    const before = await d.run('read')
    const [card] = before.tasks
    assert.equal(card.stage, 'workspace')
    assert.equal(card.attempt, record.attempt)
    assert.deepEqual(await d.run('evidence', { id: body.id }), [record])
    // 旧流水线、手工会话和画面演示的命令不再存在，重复准备也不会另建工作树。
    const target = { id: body.id, rev: 1, attempt: record.attempt, candidate: null }
    for (const cmd of [
      ...['run', 'permit', 'approve', 'mergeOnly', 'accept', 'reject', 'pilot'],
      ...['vision', 'visionFrame', 'recurrence', 'sessions', 'openSession', 'stagePart'],
      ...['queueMessage', 'dispatchMessage', 'sessionEvent', 'messageReceipt'],
    ])
      await assert.rejects(d.run(cmd, target), cmd)
    await assert.rejects(d.run('prepareTask', body))
    const after = await d.run('read')
    assert.deepEqual(after.tasks, before.tasks)
    assert.deepEqual(after.feed, before.feed)
    assert.equal(fs.readFileSync(file, 'utf8'), '普通文件')
    assert.equal(git('rev-parse', 'HEAD').toString(), head)
    await d.close()
  })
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

test('Claude Agent SDK 桥不再接受受管工具模式，不启动供应商程序', { timeout: 20000 }, (t) => {
  const { spawnSync } = require('node:child_process')
  const dir = temp()
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const mark = path.join(dir, 'started')
  const cli = path.join(dir, 'claude')
  fs.writeFileSync(cli, `#!/bin/sh\n: > '${mark}'\n`, { mode: 0o700 })
  const result = spawnSync(
    require('electron'),
    [path.resolve('dist/claude.mjs'), cli, 'fixture', 'managed'],
    { cwd: dir, env: { ELECTRON_RUN_AS_NODE: '1', HOME: dir, PATH: dir }, encoding: 'utf8' },
  )
  assert.equal(result.status, 1)
  assert.deepEqual(result.stdout.trim().split('\n').map(JSON.parse), [{ kind: 'invalid' }])
  assert.equal(fs.existsSync(mark), false)
})

const managedCases = [
  'flow::confirmation_tests::w1_tests::w2_managed_roundtrip',
  'flow::confirmation_tests::w1_tests::w4_managed_roundtrip',
  'flow::confirmation_tests::w1_tests::w9_managed_roundtrip',
]

const { logins } = require('./native/suite.cjs')

function checkManagedResults(output, names = managedCases) {
  const passed = Array.from(output.matchAll(/^test (\S+) \.\.\. ok$/gm), (m) => m[1])
  assert.deepEqual(passed.sort(), [...names].sort())
}

test('W9 受管结果拒绝空跑、漏测、重复计数和其他模块同名用例', () => {
  const line = (name) => `test ${name} ... ok\n`
  const partial = managedCases.slice(0, -1).map(line).join('')
  checkManagedResults(line(managedCases.at(-1)) + partial)
  for (const output of [
    '',
    partial,
    partial + line(managedCases[1]),
    partial + line('other::w9_managed_roundtrip'),
  ]) {
    assert.throws(() => checkManagedResults(output), assert.AssertionError)
  }
})

const key = 'fixture-not-a-credential'
for (const [title, provider, names, login] of [
  ['codex Rust 受管回合与临时库闭环', 'codex', managedCases, { OPENAI_API_KEY: key }],
  ['claude Rust 受管回合与临时库闭环', 'claude', managedCases, { ANTHROPIC_API_KEY: key }],
  [
    'claude 用本机登录执行，没有 API 密钥，能修好失败的测试，账号、额度和模型变化按实际原因停止并可续接',
    'claude',
    logins.claude,
    { E0_TEST_CLAUDE_NATIVE: '1' },
  ],
  [
    'codex 用本机登录执行，没有 API 密钥，能修好失败的测试，登录、额度和断流按实际原因停止，对账后续接',
    'codex',
    logins.codex,
    { E0_TEST_CODEX_NATIVE: '1' },
  ],
])
  test(title, { timeout: 420000 }, () => {
    const { execFileSync } = require('node:child_process')
    const output = execFileSync(
      'cargo',
      ['test', '--offline', '--locked', '--bin', 'e0d', '--no-run', '--message-format=json'],
      { encoding: 'utf8' },
    )
    const binary = output
      .trim()
      .split('\n')
      .map((line) => JSON.parse(line))
      .find((e) => e.target?.name === 'e0d' && e.executable).executable
    {
      // 正式服务总有用户目录，两家夹具都须在同样的环境下应答。
      const dir = temp(),
        home = temp()
      try {
        fixture(dir, provider)
        const results = execFileSync(
          binary,
          ['--include-ignored', '--exact', ...names, '--nocapture', '--test-threads=1'],
          {
            encoding: 'utf8',
            stdio: ['ignore', 'pipe', 'inherit'],
            env: {
              PATH: dir,
              HOME: home,
              TMPDIR: require('node:os').tmpdir(),
              E0_TEST_PROVIDER: provider,
              ...login,
            },
          },
        )
        process.stdout.write(results)
        checkManagedResults(results, names)
      } finally {
        for (const f of [dir, home]) fs.rmSync(f, { recursive: true, force: true })
      }
    }
  })

// 复核与文本测试需要先真实执行，正向流程由 tests/native 验收，进程内的同一流程见上方受管用例。
test('W4 服务在系统保护不可用时不派发，任务和工作树保持原样', async (t) => {
  const { nested } = require('./native/suite.cjs')
  assert.ok(nested(), '本用例需要保护不可用的环境，请用 pnpm test 运行')
  await require('./ordinary.cjs').refused(t)
})
