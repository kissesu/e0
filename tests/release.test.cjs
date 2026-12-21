const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const os = require('node:os')
const { spawnSync } = require('node:child_process')
const ts = require('typescript')
const js = ts.transpileModule(fs.readFileSync('desktop/release.ts', 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText
const api = {}
require('node:vm').compileFunction(js, ['require', 'exports'])(require, api)
const { Installation, digest } = api
function fixture(t, extra = []) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'rota-p6-'))
  const handles = []
  function open() {
    const lab = new Installation(
      root,
      [receipt(low), receipt(major), ...extra].map((item) => digest(JSON.stringify(item))),
    )
    handles.push(lab)
    return lab
  }
  t.after(() => {
    for (const handle of handles) handle.close()
    fs.rmSync(root, { recursive: true, force: true })
  })
  return { root, open, lab: open() }
}
const low = { version: '2', schema: 3, spacing: 3, actions: ['查看', '签收'] }
const major = { ...low, version: '3', actions: ['签收', '查看'] }
function receipt(layout) {
  return {
    candidate: '候选' + layout.version,
    card: '卡' + layout.version,
    finding: '发现' + layout.version,
    project: '样例',
    impact: layout === low ? '按钮间距' : '按钮换位',
    author: '模拟执行者',
    reviewer: '模拟独立复核者',
    test: '布局检查' + layout.version,
    passed: true,
    hash: digest(JSON.stringify(layout)),
  }
}
function scope(lab, layout = low) {
  return {
    epoch: lab.view().epoch,
    hash: receipt(layout).hash,
    change: layout === low ? 'spacing' : 'major',
    project: '样例',
    expires: Date.now() + 60000,
  }
}
const normal = { errors: 0, latency: 100 }
function prepare(lab) {
  lab.receive(low, receipt(low))
  lab.decide(scope(lab), 'auto')
  lab.prepare(normal)
}
test('P6 两个候选连续试用，限定晋级，重大改版拒绝后保留原卡与日志', (t) => {
  const { lab, open } = fixture(t)
  lab.receive(low, receipt(low))
  lab.decide(scope(lab), 'auto')
  assert.match(
    lab.promote(normal, (scene) => (scene.version === '2' ? normal : { errors: 1, latency: 0 })),
    /晋级通过/,
  )
  lab.receive(major, receipt(major))
  lab.switchTo('trial')
  const { stable, trial, active } = lab.view()
  t.diagnostic(
    '稳定版 ' +
      stable.version +
      '「' +
      stable.scene +
      '」 进化版 ' +
      trial.version +
      '「' +
      trial.scene +
      '」',
  )
  assert.equal(active, 'trial')
  assert.equal(stable.scene, '查看   签收')
  assert.equal(trial.scene, '签收   查看')
  assert.throws(() => lab.decide(scope(lab, major), 'auto'), /本人批准/)
  lab.decide(scope(lab, major), 'reject')
  lab.close()
  const state = open().view()
  assert.equal(state.active, 'stable')
  assert.deepEqual(state.stable, stable)
  assert.equal(state.trial, undefined)
  for (const [event, layout] of [
    ['晋级通过', low],
    ['拒绝改动', major],
  ]) {
    const entry = state.history.find((e) => e.event.startsWith(event))
    t.diagnostic(
      [
        entry.event,
        entry.evidence.finding,
        entry.evidence.card,
        entry.evidence.candidate,
        entry.evidence.test,
        '运行版本 ' + entry.running,
        entry.stable,
      ].join(' · '),
    )
    assert.deepEqual(entry.evidence, receipt(layout))
    assert.equal(entry.stable, stable.hash)
  }
})
test('P6 来源、同人复核、兼容、过期、越权、撤权、重启与重放', (t) => {
  const { lab, open } = fixture(t)
  for (const patch of [{ hash: '假' }, { reviewer: '模拟执行者' }, { passed: false }, { test: '' }]) {
    assert.throws(() => lab.receive(low, { ...receipt(low), ...patch }), /验收/)
  }
  const incompatible = { ...low, schema: 4 }
  assert.throws(() => lab.receive(incompatible, receipt(incompatible)), /兼容/)
  lab.pause(true)
  assert.throws(() => lab.receive(low, receipt(low)), /暂停/)
  lab.pause(false)
  lab.receive(low, receipt(low))
  const grant = scope(lab)
  for (const patch of [
    { expires: Date.now() },
    { hash: '另一个' },
    { epoch: 0 },
    { change: 'major' },
    { project: '其他' },
  ]) {
    assert.throws(() => lab.decide({ ...grant, ...patch }, 'auto'), /范围/)
  }
  lab.decide(grant, 'auto')
  lab.decide(grant, 'revoke')
  assert.throws(() => lab.prepare(normal), /失效/)
  assert.throws(() => lab.decide(grant, 'auto'), /范围/)
  lab.decide(scope(lab), 'auto')
  lab.close()
  const next = open()
  assert.throws(() => next.prepare(normal), /失效/)
  assert.throws(() => next.decide(grant, 'approve'), /范围/)
  next.decide(scope(next), 'reject')
  assert.throws(() => next.receive(low, receipt(low)), /去重/)
})
test('P6 其他项目占用立即中止，模拟本人批准后退化自动恢复并停派', (t) => {
  const { lab } = fixture(t)
  lab.receive(major, receipt(major))
  lab.decide(scope(lab, major), 'approve')
  lab.occupancy(['项目乙待发消息'])
  assert.throws(() => lab.switchTo('trial'), /项目乙/)
  assert.throws(() => lab.prepare(normal), /项目乙/)
  lab.occupancy([])
  lab.prepare(normal)
  lab.activate()
  assert.match(lab.observe({ ...normal, latency: 151 }), /已恢复/)
  assert.equal(lab.view().stable.version, '1')
  assert.equal(lab.view().paused, true)
  assert.throws(() => lab.receive(low, receipt(low)), /暂停/)
})
test('P6 成功后主动撤回，保留原卡证据', (t) => {
  const { lab } = fixture(t)
  prepare(lab)
  lab.activate()
  lab.observe(normal)
  lab.rollback('本人撤回')
  assert.equal(lab.view().stable.version, '1')
  assert.equal(lab.view().history.at(-1).evidence.card, '卡2')
  assert.throws(() => lab.rollback('重复'), /恢复点/)
})
for (const stage of ['prepared', 'observing']) {
  test('P6 子进程中断后独占恢复 ' + stage, (t) => {
    const { lab, open, root } = fixture(t)
    assert.throws(open, /locked/)
    lab.close()
    const result = spawnSync(
      process.execPath,
      [
        '-e',
        js +
          '\n;(' +
          function (root, stage, layout, evidence) {
            const install = new exports.Installation(root, [exports.digest(JSON.stringify(evidence))])
            install.receive(layout, evidence)
            install.decide(
              {
                epoch: install.view().epoch,
                project: evidence.project,
                hash: evidence.hash,
                change: 'spacing',
                expires: Date.now() + 60000,
              },
              'auto',
            )
            install.prepare({ errors: 0, latency: 100 })
            if (stage === 'observing') install.activate()
            process.exit(17)
          }.toString() +
          ')(...JSON.parse(process.argv[1]))',
        JSON.stringify([root, stage, low, receipt(low)]),
      ],
      { encoding: 'utf8', env: { TMPDIR: os.tmpdir() }, timeout: 5000 },
    )
    assert.equal(result.status, 17, result.stderr)
    const recovered = open()
    assert.equal(recovered.view().stable.version, '1')
    assert.match(recovered.view().history.at(-1).event, /切换中断/)
    assert.equal(recovered.view().paused, true)
    assert.throws(open, /locked/)
  })
}
for (const risk of ['生产写入', '未知意图', '未决审批']) {
  test('P6 禁止不安全回退 ' + risk, (t) => {
    const { lab, open } = fixture(t)
    prepare(lab)
    lab.activate()
    if (risk === '未决审批') lab.occupancy([risk])
    else lab.intent(risk)
    assert.match(lab.observe({ ...normal, errors: 1 }), /禁止回退/)
    lab.close()
    const next = open()
    assert.equal(next.view().phase, 'blocked')
    assert.equal(next.view().stable.version, '2')
    assert.equal(next.view().checkpoint, '1')
    assert.throws(() => next.pause(false), /恢复/)
  })
}
test('P6 准备后授权到期或撤销不能切换', (t) => {
  const { lab } = fixture(t)
  t.mock.timers.enable({ apis: ['Date'], now: 1000 })
  prepare(lab)
  t.mock.timers.tick(60000)
  assert.throws(() => lab.activate(), /失效/)
  assert.equal(lab.view().stable.version, '1')
  lab.rollback('到期')
  const second = fixture(t).lab
  prepare(second)
  second.decide(scope(second), 'revoke')
  assert.throws(() => second.activate(), /未准备/)
  assert.equal(second.view().stable.version, '1')
})
test('P6 进化版资源被替换，稳定版文件不变', (t) => {
  const { root, lab } = fixture(t)
  prepare(lab)
  fs.writeFileSync(path.join(root, 'trial.json'), '{}')
  assert.throws(() => lab.activate(), /失效/)
  assert.equal(lab.view().stable.version, '1')
  assert.equal(lab.view().trial, undefined)
  lab.rollback('候选损坏')
})
test('P6 恢复点文件不完整时保留现场', (t) => {
  const { root, lab, open } = fixture(t)
  prepare(lab)
  lab.activate()
  lab.close()
  fs.writeFileSync(path.join(root, 'stable-0.json'), '{}')
  const state = open().view()
  assert.equal(state.phase, 'blocked')
  assert.equal(state.stable.version, '2')
  assert.match(state.history.at(-1).event, /禁止回退/)
})
test('P6 模拟来源可信仍检查独立复核和格式', (t) => {
  const self = { ...receipt(low), reviewer: receipt(low).author }
  const incompatible = { ...low, schema: 4 }
  const { lab } = fixture(t, [self, receipt(incompatible)])
  assert.throws(() => lab.receive(low, self), /独立验收/)
  assert.throws(() => lab.receive(incompatible, receipt(incompatible)), /兼容/)
})
test('P6 升级探针退出自动恢复上一稳定版和运行摘要', (t) => {
  const { lab, open } = fixture(t)
  const baseline = lab.view().stable
  lab.receive(low, receipt(low))
  lab.decide(scope(lab), 'auto')
  let observed
  const result = lab.promote(normal, (scene) => {
    observed = scene.hash
    throw Error('模拟探针退出')
  })
  assert.equal(observed, receipt(low).hash)
  assert.match(result, /已恢复/)
  lab.close()
  const state = open().view()
  assert.deepEqual(state.stable, baseline)
  assert.equal(state.paused, true)
  const event = state.history.find((row) => row.event === result)
  assert.equal(event.evidence.finding, '发现2')
  assert.equal(event.stable, baseline.hash)
  assert.equal(event.running, '1')
})
