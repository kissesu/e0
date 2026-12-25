const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { execFileSync, spawnSync } = require('node:child_process')
const { tools } = require('./discussion.cjs')

// 用真实 e0d 代码、真实 SDK 桥和客户端替身走完新会话、续接、重启、停止和无法核实只读的情况。
for (const provider of ['codex', 'claude'])
  test(provider + ' 项目讨论全程只读，重启后续聊，无法核实时新开只读会话', { timeout: 300000 }, () => {
    const output = execFileSync(
      'cargo',
      ['test', '--offline', '--locked', '--bin', 'e0d', '--no-run', '--message-format=json'],
      { encoding: 'utf8', maxBuffer: 1 << 26 },
    )
    const binary = output
      .trim()
      .split('\n')
      .map((line) => JSON.parse(line))
      .find((e) => e.target?.name === 'e0d' && e.executable).executable
    const tmp = fs.realpathSync(os.tmpdir())
    const state = fs.mkdtempSync(path.join(tmp, 'e0-talk-'))
    try {
      const name = 'discussion::tests::rounds_' + provider
      const result = execFileSync(binary, ['--exact', name, '--nocapture'], {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'inherit'],
        env: {
          PATH: tools(path.join(state, 'tools'), [provider]),
          HOME: state,
          TMPDIR: tmp,
          E0_TEST_PROVIDER: provider,
          E0_TEST_STATE: state,
          // 以下变量都不应传给讨论进程。
          ANTHROPIC_API_KEY: 'fixture-not-a-credential',
          OPENAI_API_KEY: 'fixture-not-a-credential',
          SSH_AUTH_SOCK: path.join(state, 'agent'),
          E0_SECRET: 'fixture-not-a-credential',
        },
      })
      assert.ok(result.split('\n').includes(`test ${name} ... ok`), result)
    } finally {
      fs.rmSync(state, { recursive: true, force: true })
    }
  })

// 替身本身须能表现规则越过只读沙箱，否则上面的结果不说明问题。
test('Codex 替身在放行规则下越过只读沙箱写入，关闭命令工具后不能写', () => {
  const state = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'e0-talk-'))
  try {
    const program = path.join(tools(path.join(state, 'tools'), ['codex']), 'codex')
    const file = path.join(state, 'task.txt')
    const round = (rules, features) => {
      fs.writeFileSync(file, '普通文件')
      if (rules) fs.writeFileSync(path.join(state, 'rules'), '')
      else fs.rmSync(path.join(state, 'rules'), { force: true })
      const params = { model: 'fixture', sandbox: 'read-only', config: { features } }
      const input = [{ type: 'text', text: '写文件' }]
      const frames = [
        { id: 1, method: 'thread/start', params },
        { id: 2, method: 'turn/start', params: { input, sandboxPolicy: { type: 'readOnly' } } },
      ]
      const result = spawnSync(program, ['app-server'], {
        cwd: state,
        env: { HOME: state },
        input: frames.map((f) => JSON.stringify(f) + '\n').join(''),
        encoding: 'utf8',
      })
      assert.match(result.stdout, /"turn\/completed"/, result.stderr)
      assert.match(result.stdout, /"readOnly"/)
      return fs.readFileSync(file, 'utf8') !== '普通文件'
    }
    assert.equal(round(false, {}), false)
    assert.equal(round(true, {}), true)
    // 当前版本没有的开关不起作用。
    assert.equal(round(true, { exec_policy: false }), true)
    assert.equal(round(true, { shell_tool: false }), false)
  } finally {
    fs.rmSync(state, { recursive: true, force: true })
  }
})

// 主进程只启动 e0d。供应商程序、命令行参数和旧的会话读写都不应留在桌面代码里。
test('桌面主进程不直接启动供应商程序', () => {
  const read = (name) => fs.readFileSync(path.join('desktop', name), 'utf8')
  const files = fs.readdirSync('desktop').filter((name) => /\.(ts|cjs)$/.test(name))
  // claude.ts 只在 e0d 启动的独立进程中运行，打包脚本不进入应用。
  const main = files.filter((name) => name.endsWith('.ts') && name !== 'claude.ts')
  assert.ok(main.includes('chat.ts') && main.includes('main.ts'))
  const launching = /child_process|\bspawn\w*\(|\bexec\w*\(|\bfork\(/
  const spawning = main.filter((name) => launching.test(read(name).replace(/\.exec\(/g, '')))
  assert.deepEqual(spawning, ['main.ts'])
  const calls = read('main.ts').match(/\b(spawn|spawnSync|exec|execFile|execFileSync|fork)\(.*/g)
  assert.deepEqual(calls, [
    "spawn(service, [root, isolated ? '--isolated' : '--preview', ...extra], { stdio: 'pipe' })",
  ])
  // 除数据目录和模式外，只会多带一个从备份恢复的参数。
  assert.deepEqual(read('main.ts').match(/\bextra\b.*/g), [
    "extra = recovering ? ['--recover'] : []",
    "extra], { stdio: 'pipe' })",
  ])
  for (const name of main)
    assert.doesNotMatch(
      read(name),
      /stream-json|--resume|exec resume|\.local\/bin|claude-agent-sdk/,
      name,
    )
})
