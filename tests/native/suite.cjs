// 原生系统验收的清单、编译与结果核对。常规回归只编译并核对清单和失败处理，不把编译当作保护通过。
const assert = require('node:assert/strict')
const { spawnSync } = require('node:child_process')
const { writeSync } = require('node:fs')

// 系统保护的实测，少一项都不算验收。
const protection = [
  'guard::native::ordinary_places_stay_writable',
  'guard::native::system_places_are_protected',
  'guard::native::elevation_and_services_cannot_leave',
  'guard::native::stop_reaches_detached_processes_only',
  'guard::native::stop_leaves_no_query_program_writing',
]
// 对照组：没有保护时，同一组动作确实能改到样本。
const control = 'guard::native::attempts_change_an_unprotected_sample'
// 两家各执行一次。首项覆盖首次、续接和重启，其余与常规协议回归是同一份用例，这里启用真实保护。
const rounds = 'flow::confirmation_tests::w1_tests::native_rules_survive_resume_and_restart'
const turns = [
  rounds,
  'flow::confirmation_tests::w1_tests::w2_managed_roundtrip',
  'flow::confirmation_tests::w1_tests::w4_managed_roundtrip',
  'flow::confirmation_tests::w1_tests::w9_managed_roundtrip',
]
// 本机已登录的两家：没有 API 密钥，登录失效、换号、额度用尽、断流和实际模型不符时停止，恢复后续接。
const logins = {
  claude: [
    'flow::confirmation_tests::w1_tests::claude_login_quota_and_model_facts',
    'flow::confirmation_tests::w1_tests::claude_repairs_failing_test',
  ],
  codex: [
    'flow::confirmation_tests::w1_tests::codex_login_quota_and_disconnect_facts',
    'flow::confirmation_tests::w1_tests::codex_repairs_failing_test',
  ],
}
// 项目验证命令与执行器同用一份保护。首项只在这里编译，其余与常规回归是同一份用例，这里启用真实保护。
const checks = [
  'flow::check::tests::registered_command_runs_under_system_protection',
  'flow::check::tests::command_uses_unregistered_user_directory',
  'flow::check::tests::four_outcomes_keep_real_evidence',
  'flow::check::tests::timeout_and_cancel_end_every_process',
  'flow::check::tests::crash_leaves_no_process_and_no_false_result',
]
// 本机安装的真实 Codex。不登录，模型由本机的替身接口代替。
const clients = [
  'provider::discussion::native::installed_codex_never_runs_commands_in_discussions',
  'provider::discussion::native::installed_codex_runs_ordinary_operations_under_protection',
]
// 上面的核对怎样从请求中取出本轮的命令结果。不启动客户端，由常规回归运行，不计入原生验收。
const parsing = 'provider::discussion::native::command_output_is_read_from_its_own_round'
// 日常数据的只读副本：备份、恢复、切换后逐项一致，只比较数量和摘要。需要能读取本机数据目录，常规回归只编译。
const daily = ['backup::native::daily_data_survives_backup_and_restore']
// 正式服务程序，见 service.cjs。
const services = [
  'W4 服务从原卡唤醒只读复核，通过后自动合入并交付',
  'J2b 普通任务真实执行并交付后，切换与回退仍能核对原卡和凭证',
  '普通窗口的服务用本机登录的 Claude 修好真实仓库的测试，回执与差异一致，来源仓库不变',
  '普通窗口的服务用本机登录的 Codex 修好真实仓库的测试，回执与差异一致，来源仓库不变',
]
const hint = '请在普通终端的仓库根目录运行 pnpm test:native'

// 试着再套一层沙箱。已在沙箱内时系统会拒绝，此时不能验收。
function nested() {
  const probe = spawnSync(
    '/usr/bin/sandbox-exec',
    ['-p', '(version 1)(allow default)', '/usr/bin/true'],
    { encoding: 'utf8', timeout: 10000 },
  )
  if (probe.status === 0) return false
  if (/sandbox_apply: Operation not permitted/.test(probe.stderr ?? '')) return true
  throw Error('sandbox-exec 不可用：' + (probe.error?.message ?? probe.stderr.trim()))
}

function build() {
  const args = ['test', '--offline', '--locked', '--bin', 'e0d', '--features', 'native-acceptance']
  const result = spawnSync('cargo', [...args, '--no-run', '--message-format=json'], {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
    maxBuffer: 1 << 26,
  })
  assert.equal(result.status, 0, '原生验收套件编译失败')
  const file = result.stdout
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line))
    .find((e) => e.target?.name === 'e0d' && e.executable)?.executable
  assert.ok(file, '没有找到原生验收程序')
  return file
}

// 清单以编译结果为准。改名、漏编和新增未登记的原生用例都会在这里失败。
function checkManifest(file) {
  const result = spawnSync(file, ['--list', '--format=terse'], { encoding: 'utf8' })
  assert.equal(result.status, 0, '无法读取原生验收清单')
  const names = Array.from(result.stdout.matchAll(/^(\S+): test$/gm), (m) => m[1])
  assert.deepEqual(
    names.filter((n) => n.startsWith('guard::native::')).sort(),
    [...protection, control].sort(),
    '系统保护用例与清单不一致',
  )
  for (const name of [
    ...checks,
    ...turns,
    ...Object.values(logins).flat(),
    ...clients,
    parsing,
    ...daily,
  ])
    assert.ok(names.includes(name), '清单缺少 ' + name)
}

function run(file, names, env, timeout) {
  const args = ['--exact', ...names, '--include-ignored', '--nocapture', '--test-threads=1']
  const result = spawnSync(file, args, {
    env,
    encoding: 'utf8',
    timeout,
    stdio: ['ignore', 'pipe', 'pipe'],
    maxBuffer: 1 << 26,
  })
  process.stderr.write(result.stderr ?? '')
  const text = reasons(result.stderr)
  if (result.status !== 0 && text) {
    // 后面的步骤还会输出很多内容，截取日志时常只剩末尾。退出前再写一次，失败原因不会丢。
    process.once('exit', () => writeSync(1, `\n未通过的断言 · ${names.length} 项用例中\n${text}\n`))
  }
  return result
}
// 只取断言内容，去掉其他输出，过长时保留开头。
function reasons(stderr) {
  const found = (stderr ?? '').match(
    /^thread '.*panicked at [\s\S]*?(?=^note: |^thread '|(?![\s\S]))|^Error: .*$/gm,
  )
  return (found ?? [])
    .map((v) => v.trim())
    .join('\n')
    .slice(0, 4000)
}

// 每个名称恰好通过一次才算数。空跑、漏测、失败、跳过、重复、同名用例和超时都不接受。
// 断言内容只在错误输出中，随失败一起报出，不能只留用例名。
function checkRust({ status, stdout, stderr }, names) {
  const seen = Array.from(stdout.matchAll(/^test (\S+) \.\.\. (.*)$/gm), (m) => m[1] + ' ' + m[2])
  const reason = ['原生用例没有全部通过', reasons(stderr)].filter(Boolean).join('\n')
  assert.deepEqual(seen.sort(), names.map((n) => n + ' ok').sort(), reason)
  const total = stdout.match(/^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;/m)
  assert.deepEqual(total?.slice(1), [String(names.length), '0', '0'], '原生用例汇总不符')
  assert.equal(status, 0, '原生验收程序异常退出')
}
function checkTap({ status, stdout }, names) {
  const seen = Array.from(stdout.matchAll(/^((?:not )?ok) \d+ - (.*)$/gm), (m) => m[2] + ' ' + m[1])
  assert.deepEqual(seen.sort(), names.map((n) => n + ' ok').sort(), '服务用例没有全部通过')
  const counts = { tests: names.length, pass: names.length, fail: 0, cancelled: 0, skipped: 0, todo: 0 }
  for (const [key, count] of Object.entries(counts))
    assert.match(stdout, new RegExp(`^# ${key} ${count}$`, 'm'), '服务用例汇总不符')
  assert.equal(status, 0, '服务用例异常退出')
}

module.exports = {
  protection,
  control,
  rounds,
  turns,
  logins,
  checks,
  clients,
  daily,
  parsing,
  services,
  hint,
  nested,
  build,
  checkManifest,
  run,
  checkRust,
  checkTap,
}
