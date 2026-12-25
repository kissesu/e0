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
  const file = stage(cwd, resolve('target/debug/e0d'), resolve('dist'))
  const home = join(cwd, '账户')
  const support = join(home, 'Library/Application Support')
  fs.mkdirSync(support, { recursive: true })
  return { file, cwd, support, env: { HOME: home, TMPDIR: cwd, PATH: '/usr/bin:/bin' } }
}

test('A1 应用层只含运行入口、页面、桌面清单、Rust 服务与 Claude SDK 桥', (t) => {
  const { cwd, file } = fixture(t)
  const app = join(cwd, 'app')
  const manifest = JSON.parse(fs.readFileSync(join(app, 'package.json'), 'utf8'))
  assert.equal(manifest.name, 'e0')
  assert.equal(manifest.productName, 'e0')
  assert.equal(manifest.main, 'dist/main.js')
  assert.equal(manifest.dependencies, undefined)
  assert.ok(!manifest.scripts && !manifest.devDependencies)
  assert.equal(digest(file), digest('target/debug/e0d'))
  const files = fs
    .readdirSync(app, { recursive: true })
    .filter((name) => fs.statSync(join(app, name)).isFile())
  assert.deepEqual(files.sort(), [
    'dist/app.css',
    'dist/backup.js',
    'dist/chat.js',
    'dist/discussion.js',
    'dist/e0.png',
    'dist/index.html',
    'dist/main.css',
    'dist/main.js',
    'dist/mark.png',
    'dist/network.css',
    'dist/network.js',
    'dist/preload.js',
    'dist/pulse.js',
    'dist/pulse.png',
    'dist/renderer.js',
    'dist/vault.js',
    'dist/workspace.js',
    'package.json',
    'runtime/bin/e0d',
    'runtime/claude.mjs',
  ])
  assert.equal(digest(join(app, 'runtime/claude.mjs')), digest('dist/claude.mjs'))
  for (const name of files) {
    const bytes = fs.readFileSync(join(app, name))
    assert.ok(!/ROT-\d+/.test(bytes.toString('latin1')), name)
    if (name.endsWith('.js'))
      assert.doesNotMatch(bytes.toString(), /require\(['"](?:node:)?(?:https?|http2)['"]\)|\.listen\(/)
  }
  assert.match(fs.readFileSync(join(app, manifest.main), 'utf8'), /app\/runtime\/bin\/e0d/)
})

test('A1 隔离进程拒绝模拟预览根及指向预览根的临时路径，建库前失败', (t) => {
  const { file, cwd, env, support } = fixture(t)
  const preview = join(support, 'e0-Preview')
  fs.mkdirSync(preview)
  const alias = join(cwd, 'tmp')
  fs.symlinkSync(preview, alias)
  for (const args of [[preview, '--isolated'], [preview], [join(alias, 'e0-test-x'), '--isolated']]) {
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
  const clean = fs.mkdtempSync(join(cwd, 'e0-test-'))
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
    const folder = fs.mkdtempSync(join(cwd, 'e0-test-'))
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
      assert.equal(base.paused, false)
      assert.deepEqual(base.tasks, [])
      await assert.rejects(client.raw('hook', hook), /缺少参数/)
      await assert.rejects(client.run('hook', hook), /不支持此命令/)
      assert.deepEqual(checkIsolation(folder), grants)
      await wait(32000)
      assert.equal(terminal.exitCode, null)
      const after = await client.run('read')
      for (const key of ['cursor', 'feed', 'tasks', 'paused']) assert.deepEqual(after[key], base[key])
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

test('安装目录通过 Electron 内置运行时与 TypeScript SDK 完成隔离分析，缺失时不回退', async (t) => {
  const cwd = temp(),
    dir = temp(),
    folder = temp()
  t.after(() => {
    for (const f of [cwd, dir, folder]) fs.rmSync(f, { recursive: true, force: true })
  })
  require('./provider.cjs').fixture(dir, 'claude')
  const resources = join(cwd, 'Resources')
  fs.mkdirSync(resources)
  fs.symlinkSync(require('node:path').dirname(require('electron')), join(cwd, 'MacOS'), 'dir')
  const file = stage(resources, resolve('target/debug/e0d'), resolve('dist'))
  const sdk = join(resources, 'app/runtime/claude.mjs')
  const c = await start(t, folder, dir, {
    file,
    cwd,
    env: { HOME: cwd, TMPDIR: require('node:os').tmpdir() },
  })
  const info = await c.run('installation')
  assert.equal(info.build, digest(file))
  assert.equal(info.sdk, digest(sdk))
  assert.equal(
    info.sdkVersion,
    require('../node_modules/@anthropic-ai/claude-agent-sdk/package.json').version,
  )
  await c.project()
  const { id } = await c.run('create', { title: '应用内运行时' })
  const ask = () =>
    c.run('ask', { id, provider: 'claude', model: 'fixture', question: '合成输入', rev: 1 })
  await ask()
  await c.until((s) => s.feed.some((e) => e.text.includes('最终回复')))
  fs.renameSync(sdk, sdk + '-missing')
  assert.equal((await c.run('installation', {}, undefined, 'global')).sdk, null)
  const req = await ask()
  await c.until((s) => s.feed.some((e) => e.text.includes('缺少 Claude Agent SDK')))
  const blocked = (await c.run('history', { id })).find((e) => e.id === req.id)
  assert.notEqual(blocked.status, 'completed')
  assert.equal(blocked.delivery, 'cancelled')
  assert.equal(blocked.turn, null)
  assert.match(blocked.blockedReason, /缺少 Claude Agent SDK.*runtime\/claude\.mjs/)
  await c.close()
})
