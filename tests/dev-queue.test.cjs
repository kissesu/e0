const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { execFile } = require('node:child_process')
const invoke = require('node:util').promisify(execFile)

function fixture(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'rota-dev-queue-'))
  t.after(() => fs.rmSync(root, { force: true, recursive: true }))
  fs.mkdirSync(path.join(root, '.git'))
  fs.mkdirSync(path.join(root, 'tools'))
  const tool = path.join(root, 'tools', 'dev_queue.py')
  fs.copyFileSync('tools/dev_queue.py', tool)
  const file = path.join(root, 'STATUS.md')
  const lease = path.join(root, '.git', 'rota-dev-lease.json')
  const run = async (...args) => JSON.parse((await invoke('python3', [tool, ...args])).stdout)
  fs.writeFileSync(
    file,
    `<!-- queue:start -->
| 编号 | 前置 | 场景 | 目标 | 状态 | 证据 |
| --- | --- | --- | --- | --- | --- |
| A | - | V01 | 基础 | 待做 | - |
| B | A | V02 | 依赖 | 待做 | - |
| C | - | V03 | 独立 | 待做 | - |
| D | C | V04 | 需授权 | 待授权 | 等待本人 |
<!-- queue:end -->`,
  )
  return { run, file, lease }
}

test('实际队列覆盖所有验收场景，状态与依赖有效', async (t) => {
  const { file, run } = fixture(t)
  const text = fs.readFileSync('STATUS.md', 'utf8')
  const table = text.split('<!-- queue:start -->')[1].split('<!-- queue:end -->')[0]
  const keys = table
    .trim()
    .split('\n')
    .slice(2)
    .map((s) => s.split('|')[1].trim())
  assert.equal(keys.length, new Set(keys).size)
  for (let i = 1; i <= 25; i++) assert.ok(table.includes('V' + String(i).padStart(2, '0')))
  fs.writeFileSync(file, text)
  await run('next')
})
test('进度变化、授权阻塞、续做优先、队列完结和错误依赖', async (t) => {
  const { file, run } = fixture(t)
  const original = fs.readFileSync(file, 'utf8')
  const replace = (from, to) => fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace(from, to))
  assert.equal((await run('next')).id, 'A')
  replace('基础 | 待做 | -', '基础 | 阻塞 | 环境')
  assert.equal((await run('next')).id, 'C')
  replace('基础 | 阻塞 | 环境', '基础 | 完成 | 单测')
  assert.equal((await run('next')).id, 'B')
  replace('独立 | 待做 | -', '独立 | 续做 | 断点')
  assert.equal((await run('next')).id, 'C')
  replace('续做 | 断点', '完成 | 已验证')
  replace('依赖 | 待做 | -', '依赖 | 完成 | 已验证')
  assert.equal((await run('next')).state, '等待条件')
  replace('待授权 | 等待本人', '完成 | 已验证')
  assert.equal((await run('next')).state, '已完成')
  fs.writeFileSync(file, original.replace('| A | - |', '| A | B |'))
  await assert.rejects(run('claim'), /前置/)
})
test('并发只领取一次，过期接续后旧令牌不可续期或释放新任务', async (t) => {
  const { lease, run } = fixture(t)
  const results = await Promise.all(Array.from({ length: 6 }, () => run('claim')))
  const acquired = results.filter((x) => x.token)
  assert.equal(acquired.length, 1)
  const old = acquired[0]
  assert.equal((await run('renew', old.token)).id, old.id)
  assert.equal((await run('next')).state, '已领取')
  fs.writeFileSync(lease, JSON.stringify({ ...old, expires: 0 }))
  const current = await run('claim')
  assert.equal(current.上次超时, old.id)
  assert.notEqual(current.token, old.token)
  await assert.rejects(run('release', old.token), /立即停写/)
  await assert.rejects(run('renew', old.token), /立即停写/)
  assert.equal((await run('release', current.token)).state, '已释放')
  assert.equal(fs.existsSync(lease), false)
})
