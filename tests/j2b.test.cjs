const { test } = require('node:test')
const assert = require('node:assert/strict')
const { join } = require('node:path')
const fs = require('node:fs')
const { spawnSync } = require('node:child_process')
const { prepared } = require('./ordinary.cjs')
const { checkCanvas, switched } = require('./j2b-switch.cjs')
const { installation, publish } = require('./j2b-install.cjs')

test('J2b 整包切换中断、提交、资源损坏和稳定包失效', async (t) => {
  const { stable, trial, marker, recover, activate } = installation(t)
  assert.notEqual(stable.sha, trial.sha)
  // 在公布试用指针后、健康确认前强杀选择进程。
  const stop = spawnSync(
    process.execPath,
    [
      '-e',
      `
    const fs=require('node:fs')
    ;(${publish.toString()})('active','pending')
    process.kill(process.pid,'SIGKILL')
  `,
    ],
    { cwd: stable.cwd, env: stable.env, timeout: 5000 },
  )
  assert.equal(stop.signal, 'SIGKILL')
  assert.equal(fs.readFileSync(marker, 'utf8'), 'pending')
  assert.equal(recover(), stable)
  const task = {
    id: 'card',
    n: 1,
    title: '修改文档',
    stage: 'done',
    status: 'delivered',
    delivery: 'receipt',
    roles: {},
    deps: [],
    rev: 1,
  }
  const probe = (pkg) => checkCanvas(pkg, { tasks: [task], bots: [], feed: [] }, task.id, task.delivery)
  probe(recover())
  await assert.rejects(
    activate(() => {
      throw Error('模拟启动失败')
    }),
    /模拟启动失败/,
  )
  assert.equal(recover(), stable)
  const network = join(trial.app, 'dist/network.js')
  const original = fs.readFileSync(network)
  await assert.rejects(
    activate(() => fs.appendFileSync(network, '!')),
    /试用期间资源变化/,
  )
  assert.equal(fs.readFileSync(marker, 'utf8'), 'stable')
  assert.equal(recover(), stable)
  await assert.rejects(activate(probe), /试用包校验失败/)
  fs.writeFileSync(network, original)
  await activate(probe)
  assert.equal(recover(), trial)
  probe(recover())
  fs.appendFileSync(network, '!')
  assert.equal(recover(), stable)
  fs.unlinkSync(join(stable.app, 'runtime/claude.mjs'))
  assert.throws(recover, /稳定包校验失败/)
})

// 常规回归停在工作树就绪。真实执行并交付后的同一流程需要系统保护，由 tests/native 验收。
test('J2b 临时 Git 准备工作树后强杀服务，切换与回退后核对原卡、现场和神经网络', (t) =>
  switched(t, prepared))
