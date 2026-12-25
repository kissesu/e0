// 原生验收套件的常规核对：能编译、清单完整、误启动和坏结果都会失败。这里通过不代表系统保护已验收。
const { test } = require('node:test')
const assert = require('node:assert/strict')
const { spawnSync } = require('node:child_process')
const fs = require('node:fs')
const os = require('node:os')
const suite = require('./native/suite.cjs')

const refusal = /原生验收不能在已有沙箱内运行/

test('原生验收拒绝空跑、漏测、失败、跳过、重复、同名用例和异常退出', () => {
  const names = suite.protection
  const line = (name, result = 'ok') => `test ${name} ... ${result}\n`
  const total = (n, ignored = 0) =>
    `test result: ok. ${n} passed; 0 failed; ${ignored} ignored; 0 measured; 9 filtered out\n`
  const all = names.map((n) => line(n)).join('')
  const some = names.slice(1).map((n) => line(n))
  const rest = some.join('')
  const good = { status: 0, stdout: all + total(names.length) }
  suite.checkRust(good, names)
  for (const bad of [
    { status: 0, stdout: '' },
    { status: 0, stdout: total(0) },
    { status: 0, stdout: rest + total(names.length - 1) },
    { status: 0, stdout: rest + line(names[0], 'ignored, 原因') + total(names.length - 1, 1) },
    { status: 101, stdout: rest + line(names[0], 'FAILED') },
    { status: 0, stdout: rest + some[0] + total(names.length) },
    { status: 0, stdout: rest + line('other::' + names[0]) + total(names.length) },
    { status: 0, stdout: all },
    { status: 101, stdout: good.stdout },
    { status: null, stdout: good.stdout },
  ])
    assert.throws(() => suite.checkRust(bad, names), assert.AssertionError)

  const n = suite.services.length
  const tap = (results, counts) => ({
    status: 0,
    stdout:
      results.map((r, i) => r.replace('#', i + 1) + '\n').join('') +
      Object.entries({ tests: n, pass: n, fail: 0, cancelled: 0, skipped: 0, todo: 0, ...counts })
        .map(([k, v]) => `# ${k} ${v}\n`)
        .join(''),
  })
  const [first, ...others] = suite.services.map((name) => `ok # - ${name}`)
  const every = [first, ...others]
  suite.checkTap(tap(every), suite.services)
  for (const bad of [
    tap([], { tests: 0, pass: 0 }),
    tap(others, { tests: n - 1, pass: n - 1 }),
    tap([first + ' # SKIP', ...others], { pass: n - 1, skipped: 1 }),
    tap(['not ' + first, ...others], { pass: n - 1, fail: 1 }),
    tap(every, { cancelled: 1 }),
    { ...tap(every), status: 1 },
  ])
    assert.throws(() => suite.checkTap(bad, suite.services), assert.AssertionError)
})

test('原生套件可编译且清单完整，在已有沙箱内误启动时逐项失败', { timeout: 600000 }, () => {
  assert.ok(suite.nested(), '本用例核对误启动，请用 pnpm test 运行。实际验收用 pnpm test:native')
  const file = suite.build()
  suite.checkManifest(file)
  const env = { HOME: os.homedir(), PATH: '/usr/bin:/bin', TMPDIR: fs.realpathSync(os.tmpdir()) }

  // 对照组不需要保护，这里真实运行，确认每个样本动作都有效。
  const control = suite.run(file, [suite.control], env, 120000)
  suite.checkRust(control, [suite.control])
  suite.checkRust(suite.run(file, [suite.parsing], env, 120000), [suite.parsing])

  // 逐项单独启动。每项都要给出原因并以失败退出，不能空跑或算作通过。
  for (const name of [...suite.protection, suite.checks[0], suite.rounds]) {
    const result = spawnSync(file, ['--exact', name], { env, encoding: 'utf8', timeout: 120000 })
    const direct = suite.run(file, [name], env, 120000)
    assert.equal(result.status, 101, name)
    assert.match(result.stdout + result.stderr, refusal, name)
    assert.match(result.stdout, /0 passed; 1 failed; 0 ignored/, name)
    assert.throws(() => suite.checkRust(result, [name]), assert.AssertionError)
    // 验收入口的报错要带上断言内容，只有用例名查不出原因。
    assert.throws(() => suite.checkRust(direct, [name]), refusal)
  }

  // 后面还有其他步骤时，断言内容仍出现在输出末尾。
  const later = `require('./tests/native/suite.cjs').run(...JSON.parse(process.argv[1]));console.log('后续步骤')`
  const args = JSON.stringify([file, [suite.protection[1]], env, 120000])
  const log = spawnSync(process.execPath, ['-e', later, args], { encoding: 'utf8', timeout: 120000 })
  assert.match(log.stdout.split('后续步骤')[1], refusal)

  const entry = spawnSync(process.execPath, ['tests/native/run.cjs'], {
    encoding: 'utf8',
    timeout: 60000,
  })
  assert.equal(entry.status, 1)
  assert.match(entry.stderr, /原生验收未通过：当前进程已在沙箱内[\s\S]*pnpm test:native/)
  assert.doesNotMatch(entry.stdout, /通过/)
})

test('协议回归的启动方式只存在于常规测试程序，正式服务不含', () => {
  const mark = Buffer.from('协议回归不含系统保护')
  const service = fs.readFileSync('target/debug/e0d')
  assert.ok(fs.readFileSync('src/guard.rs').includes(mark))
  assert.ok(service.includes(Buffer.from('系统保护未生效，已停止执行')))
  assert.ok(!service.includes(mark))
})
