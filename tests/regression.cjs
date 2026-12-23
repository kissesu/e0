// 常规回归入口，由 pnpm test 调用，不含会打开窗口的用例。
// 保护不可用时的处理须在沙箱内实测。已在沙箱内就直接运行，在普通终端才套一层全放行的沙箱。
// 真实启用系统保护的验收在 tests/native，不在这里。
const { spawnSync } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')
const { nested } = require('./native/suite.cjs')

process.chdir(path.join(__dirname, '..'))
const files = fs
  .readdirSync('tests')
  .filter((name) => name.endsWith('.test.cjs'))
  .map((name) => 'tests/' + name)
  .filter((file) => !fs.readFileSync(file, 'utf8').includes('_electron'))
const outer = nested() ? [] : ['/usr/bin/sandbox-exec', '-p', '(version 1)(allow default)']
for (const command of [
  ['cargo', 'test', '--locked'],
  [process.execPath, '--test', '--test-concurrency=2', ...files],
]) {
  const [file, ...args] = [...outer, ...command]
  const { status, error } = spawnSync(file, args, { stdio: 'inherit' })
  if (error) throw error
  if (status !== 0) process.exit(1)
}
