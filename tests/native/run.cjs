// 原生系统验收入口。真实启用系统保护，执行只用模拟供应商。另用本机安装的 Codex 核对讨论只读和执行放行，
// 不登录，模型由本机的替身接口代替。全程不联系真实模型，不打开窗口。
// 须在普通终端运行。任何一项没有实际通过都以非零状态退出。
const { spawnSync } = require('node:child_process')
const { createHash } = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const suite = require('./suite.cjs')
const { fixture } = require('../provider.cjs')

const digest = (file) => createHash('sha256').update(fs.readFileSync(file)).digest('hex')

function step(title, result, check, names) {
  console.log('\n' + title)
  process.stdout.write(result.stdout ?? '')
  check(result, names)
}

function main() {
  if (suite.nested())
    throw Error('当前进程已在沙箱内，macOS 不允许嵌套，没有执行任何验收。' + suite.hint)
  process.chdir(path.join(__dirname, '../..'))
  for (const file of ['target/debug/e0d', 'dist/claude.mjs'])
    if (!fs.existsSync(file)) throw Error('缺少 ' + file + '，请先运行 pnpm build')
  // 数据库拒绝经过符号链接的路径，统一使用物理临时目录。
  const tmp = fs.realpathSync(os.tmpdir())
  const file = suite.build()
  suite.checkManifest(file)

  const guards = [suite.control, ...suite.protection]
  const base = { HOME: os.homedir(), PATH: '/usr/bin:/bin', TMPDIR: tmp }
  step('系统保护', suite.run(file, guards, base, 180000), suite.checkRust, guards)

  step('项目验证命令', suite.run(file, suite.checks, base, 600000), suite.checkRust, suite.checks)

  // 原数据只读取。没有日常数据的电脑无从验收，照实说明，不计作通过。
  const place = 'Library/Application Support/e0-Preview/business.db'
  const daily = fs.existsSync(path.join(os.homedir(), place)) ? suite.daily : []
  if (daily.length)
    step('日常数据备份与恢复', suite.run(file, daily, base, 600000), suite.checkRust, daily)
  else console.log('\n日常数据备份与恢复没有执行：本机没有日常数据')

  const installed = ['/opt/homebrew/bin', '/usr/local/bin', path.join(os.homedir(), '.local/bin')]
  const real = { ...base, PATH: [...installed, base.PATH].join(':') }
  step('本机 Codex', suite.run(file, suite.clients, real, 240000), suite.checkRust, suite.clients)

  for (const provider of ['codex', 'claude']) {
    const dir = fs.mkdtempSync(path.join(tmp, 'e0-test-'))
    try {
      fixture(dir, provider)
      const key = provider === 'codex' ? 'OPENAI_API_KEY' : 'ANTHROPIC_API_KEY'
      const env = {
        PATH: dir,
        TMPDIR: tmp,
        E0_TEST_PROVIDER: provider,
        [key]: 'fixture-not-a-credential',
      }
      const result = suite.run(file, suite.turns, env, 720000)
      step(provider + ' 首次、续接、重启与交付', result, suite.checkRust, suite.turns)
    } finally {
      fs.rmSync(dir, { recursive: true, force: true })
    }
  }

  for (const [provider, names] of Object.entries(suite.logins)) {
    const [dir, home] = [0, 0].map(() => fs.mkdtempSync(path.join(tmp, 'e0-test-')))
    try {
      fixture(dir, provider)
      const env = {
        PATH: dir,
        HOME: home,
        TMPDIR: tmp,
        E0_TEST_PROVIDER: provider,
        [`E0_TEST_${provider.toUpperCase()}_NATIVE`]: '1',
      }
      const result = suite.run(file, names, env, 420000)
      step(provider + ' 本机登录、额度、断流与实际模型', result, suite.checkRust, names)
    } finally {
      for (const place of [dir, home]) fs.rmSync(place, { recursive: true, force: true })
    }
  }

  const args = ['--test', '--test-reporter=tap', 'tests/native/service.cjs']
  const service = spawnSync(process.execPath, args, {
    env: { ...process.env, TMPDIR: tmp },
    encoding: 'utf8',
    timeout: 300000,
    stdio: ['ignore', 'pipe', 'inherit'],
  })
  step('正式服务', service, suite.checkTap, suite.services)

  // 证据须能对应到具体版本。只列摘要，不含本机路径。
  const macos = spawnSync('/usr/bin/sw_vers', ['-productVersion'], { encoding: 'utf8' }).stdout.trim()
  const { protection, checks, turns, logins, services, clients } = suite
  const counts = [protection, checks, turns, logins.claude, services, clients, daily].map(
    (l) => l.length,
  )
  console.log(
    `\n原生验收通过 · macOS ${macos} · 系统保护 ${counts[0]} 项，项目验证 ${counts[1]} 项，两家各 ${counts[2]} 项，本机登录各 ${counts[3]} 项，服务 ${counts[4]} 项，本机 Codex ${counts[5]} 项，日常数据 ${counts[6]} 项`,
  )
  for (const source of [
    'src/backup.rs',
    'src/backup/native.rs',
    'src/backup/tests.rs',
    'src/guard.rs',
    'src/guard/native.rs',
    'src/flow/check.rs',
    'src/flow/check/process.rs',
    'src/provider.rs',
    'src/provider/discussion.rs',
    'src/provider/discussion/native.rs',
    'src/workspace/managed.rs',
    'desktop/claude.ts',
    'target/debug/e0d',
  ])
    console.log(digest(source) + '  ' + source)
}

try {
  main()
} catch (error) {
  console.error('原生验收未通过：' + error.message)
  process.exitCode = 1
}
