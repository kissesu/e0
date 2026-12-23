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
  const partial = managedCases.slice(0, -1).map(line).join('')
  checkManagedResults(line(managedCases.at(-1)) + partial)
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
  test(provider + ' Rust 受管回合与临时库闭环', { timeout: 420000 }, () => {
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
              E0_TEST_PROVIDER: provider,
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

// 复核与文本测试需要先真实执行，正向流程由 tests/native 验收，进程内的同一流程见上方受管用例。
test('W4 服务在系统保护不可用时不派发，任务和工作树保持原样', async (t) => {
  const { nested } = require('./native/suite.cjs')
  assert.ok(nested(), '本用例需要保护不可用的环境，请用 pnpm test 运行')
  await require('./ordinary.cjs').refused(t)
})
