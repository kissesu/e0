const { DatabaseSync } = require('node:sqlite')
const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const { join, resolve } = require('node:path')
const { createHash } = require('node:crypto')
const { spawn, spawnSync } = require('node:child_process')
const { once } = require('node:events')
const { setTimeout: wait } = require('node:timers/promises')
const { stage } = require('../desktop/stage.cjs')
const { start, temp } = require('./client.cjs')

function digest(file) {
  return createHash('sha256').update(fs.readFileSync(file)).digest('hex')
}
function fixture(t) {
  const cwd = temp()
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }))
  const file = stage(cwd, resolve('target/debug/rotad'), resolve('dist'))
  const home = join(cwd, '账户')
  const support = join(home, 'Library/Application Support')
  fs.mkdirSync(support, { recursive: true })
  return { file, cwd, support, env: { HOME: home, TMPDIR: cwd, PATH: '/usr/bin:/bin' } }
}

test('A1 应用层只含运行入口、页面、适配器、依赖声明和服务', (t) => {
  const { cwd, file } = fixture(t)
  const app = join(cwd, 'app')
  const manifest = JSON.parse(fs.readFileSync(join(app, 'package.json'), 'utf8'))
  assert.equal(manifest.main, 'dist/main.js')
  assert.deepEqual(Object.keys(manifest.dependencies), ['@anthropic-ai/claude-agent-sdk'])
  assert.ok(!manifest.scripts && !manifest.devDependencies)
  assert.equal(digest(file), digest('target/debug/rotad'))
  const files = fs
    .readdirSync(app, { recursive: true })
    .filter((name) => fs.statSync(join(app, name)).isFile())
  assert.deepEqual(files.sort(), [
    'dist/adapter.js',
    'dist/index.html',
    'dist/main.css',
    'dist/main.js',
    'dist/preload.js',
    'dist/renderer.js',
    'package.json',
    'runtime/bin/rotad',
  ])
  for (const name of files) {
    const bytes = fs.readFileSync(join(app, name))
    assert.ok(!/ROT-\d+/.test(bytes.toString('latin1')), name)
    if (name.endsWith('.js'))
      assert.doesNotMatch(bytes.toString(), /require\(['"](?:node:)?(?:https?|http2)['"]\)|\.listen\(/)
  }
  assert.match(fs.readFileSync(join(app, manifest.main), 'utf8'), /app\/runtime\/bin\/rotad/)
})

test('A1 隔离进程拒绝模拟预览根及指向预览根的临时路径，建库前失败', (t) => {
  const { file, cwd, env, support } = fixture(t)
  const preview = join(support, 'Rota-v2-Preview')
  fs.mkdirSync(preview)
  const alias = join(cwd, 'tmp')
  fs.symlinkSync(preview, alias)
  for (const args of [
    [preview, '--isolated'],
    [preview],
    [join(alias, 'rota-v2-test-x'), '--isolated'],
  ]) {
    const result = spawnSync(file, args, {
      cwd,
      env: { ...env, TMPDIR: alias },
      input: '\n',
      encoding: 'utf8',
      timeout: 5000,
    })
    assert.ifError(result.error)
    assert.match(result.stderr, /拒绝非隔离数据根/)
    assert.deepEqual(fs.readdirSync(preview), [])
  }
})

function checkIsolation(folder) {
  const db = new DatabaseSync(join(folder, 'business.db'), { readOnly: true })
  try {
    for (const table of [
      'task',
      'attempt',
      'grant',
      'session',
      'wake',
      'usage',
      'analysis_run',
      'process',
    ]) {
      assert.equal(db.prepare('select count(*) as n from [' + table + ']').get().n, 0, table)
    }
    return db.prepare('select * from board_grant order by rev').all()
  } finally {
    db.close()
  }
}

test('A1 空账户重启与模拟旧环境跨扫描周期，外部输入及动态不变', { timeout: 60000 }, async (t) => {
  const runtime = fixture(t)
  const { cwd, env, file, support } = runtime
  async function blank(folder) {
    const client = await start(t, folder, null, runtime)
    try {
      const state = await client.run('projects')
      assert.deepEqual(state.projects, [])
      assert.equal(client.hello.build, digest(file))
      assert.deepEqual(checkIsolation(folder), [])
      return state
    } finally {
      await client.close()
    }
  }
  const clean = fs.mkdtempSync(join(cwd, 'rota-v2-test-'))
  const initial = await blank(clean)
  assert.equal((await blank(clean)).instance, initial.instance)
  const legacy = join(support, 'Rota')
  const codex = join(env.HOME, '.codex')
  const claude = join(env.HOME, '.claude')
  for (const dir of [legacy, join(codex, 'sessions'), claude]) fs.mkdirSync(dir, { recursive: true })
  const hook = { hook_event_name: 'SessionStart', session_id: 'external', cwd }
  const paths = [
    join(legacy, 'rota.db'),
    join(legacy, 'config.json'),
    join(claude, 'settings.json'),
    join(codex, 'sessions/external.jsonl'),
  ]
  const old = new DatabaseSync(paths[0])
  try {
    old.exec("create table legacy(title text); insert into legacy values('旧卡哨兵')")
  } finally {
    old.close()
  }
  for (const path of paths.slice(1)) fs.writeFileSync(path, JSON.stringify(hook) + '\n')
  const snapshot = () => paths.map((path) => [digest(path), fs.statSync(path, { bigint: true }).mtimeNs])
  const before = snapshot()
  Object.assign(env, {
    ROTA_HOME: legacy,
    ROTA_DB: paths[0],
    CODEX_HOME: codex,
    CLAUDE_CONFIG_DIR: claude,
  })
  const terminal = spawn('/bin/sh', ['-c', 'printf ready; IFS= read -r line && printf "%s" "$line"'], {
    cwd,
    env,
  })
  try {
    assert.equal(String((await once(terminal.stdout, 'data'))[0]), 'ready')
    const folder = fs.mkdtempSync(join(cwd, 'rota-v2-test-'))
    const first = await blank(folder)
    assert.notEqual(first.instance, initial.instance)
    const client = await start(t, folder, null, runtime)
    let grants
    try {
      assert.equal(client.hello.epoch, first.epoch + 1)
      assert.deepEqual((await client.run('projects')).projects, [])
      assert.deepEqual(checkIsolation(folder), [])
      const project = await client.project()
      grants = checkIsolation(folder)
      assert.equal(grants.length, 1)
      assert.equal(grants[0].project, project)
      assert.equal(grants[0].allowed, 1)
      assert.equal(grants[0].rev, 1)
      assert.match(grants[0].nonce, /^[a-f0-9]{32}$/)
      const base = await client.run('read')
      assert.equal(base.pilot, false)
      assert.deepEqual(base.tasks, [])
      await assert.rejects(client.raw('hook', hook), /缺少参数/)
      await assert.rejects(client.run('hook', hook), /不支持此命令/)
      assert.deepEqual(checkIsolation(folder), grants)
      await wait(32000)
      assert.equal(terminal.exitCode, null)
      const after = await client.run('read')
      for (const key of ['cursor', 'feed', 'tasks', 'pilot']) assert.deepEqual(after[key], base[key])
      const output = once(terminal.stdout, 'data')
      terminal.stdin.end('手动输入\n')
      assert.equal(String((await output)[0]), '手动输入')
    } finally {
      await client.close()
    }
    assert.deepEqual(snapshot(), before)
    assert.deepEqual(fs.readdirSync(support), ['Rota'])
    assert.deepEqual(checkIsolation(folder), grants)
  } finally {
    terminal.kill()
  }
})
