const assert = require('node:assert/strict')
const fs = require('node:fs')
const { join, resolve } = require('node:path')
const { createHash } = require('node:crypto')
const { stage } = require('../desktop/stage.cjs')
const manifest = require('../package.json')

function digest(file) {
  return createHash('sha256').update(fs.readFileSync(file)).digest('hex')
}

// 只在临时安装中选择完整 .app。保留框架相对链接，不沿链接遍历。
function fingerprint(root) {
  const hash = createHash('sha256')
  function walk(dir) {
    for (const name of fs.readdirSync(dir).sort()) {
      const path = join(dir, name)
      const stat = fs.lstatSync(path)
      const value = stat.isSymbolicLink() ? fs.readlinkSync(path) : stat.isFile() ? digest(path) : null
      hash.update(JSON.stringify([path.slice(root.length), stat.mode, value]))
      if (stat.isDirectory()) walk(path)
    }
  }
  walk(root)
  return hash.digest('hex')
}

function publish(marker, value) {
  fs.writeFileSync(marker + '.new', value, { flush: true })
  fs.renameSync(marker + '.new', marker)
}

function installation(t) {
  const dir = fs.mkdtempSync(join(require('node:os').tmpdir(), 'j-'))
  t.after(() => {
    try {
      assert.equal(fingerprint(legacy), before)
    } finally {
      fs.rmSync(dir, { recursive: true, force: true })
    }
  })
  const env = { HOME: dir, TMPDIR: require('node:os').tmpdir(), PATH: '/usr/bin:/bin' }
  const legacy = join(dir, 'Library/Application Support/Rota')
  fs.mkdirSync(legacy, { recursive: true })
  fs.writeFileSync(join(legacy, 'business.db'), '隔离旧实例哨兵')
  const before = fingerprint(legacy)
  const shell = resolve('node_modules/electron/dist/Electron.app')
  function build(name, version) {
    const root = join(dir, name + '.app')
    fs.cpSync(shell, root, { recursive: true, verbatimSymlinks: true })
    const resources = join(root, 'Contents/Resources')
    const app = join(resources, 'app')
    const file = stage(resources, resolve('target/debug/rotad'), resolve('dist'))
    const pkg = join(app, 'package.json')
    const css = join(app, 'dist/main.css')
    if (name === 'trial') {
      fs.writeFileSync(pkg, JSON.stringify({ ...JSON.parse(fs.readFileSync(pkg)), version }))
      fs.appendFileSync(css, '\n:root { --installation: trial; }\n')
    }
    const installed = JSON.parse(fs.readFileSync(pkg))
    assert.equal(installed.version, version)
    assert.equal(installed.main, manifest.main)
    assert.equal(digest(file), digest('target/debug/rotad'))
    assert.equal(digest(join(app, 'runtime/claude.mjs')), digest('dist/claude.mjs'))
    assert.equal(
      digest(join(root, 'Contents/MacOS/Electron')),
      digest(join(shell, 'Contents/MacOS/Electron')),
    )
    for (const asset of fs.readdirSync(join(app, 'dist'))) {
      if (name === 'trial' && asset === 'main.css') continue
      assert.equal(digest(join(app, 'dist', asset)), digest(join('dist', asset)))
    }
    const sha = fingerprint(root)
    t.diagnostic(
      JSON.stringify({
        version,
        sha,
        service: digest(file),
        bridge: digest(join(app, 'runtime/claude.mjs')),
        network: digest(join(app, 'dist/network.js')),
        css: digest(css),
      }),
    )
    return { root, sha, app, file, env, cwd: dir, version }
  }
  const stable = build('stable', manifest.version)
  const trial = build('trial', manifest.version + '-j2b')
  assert.notEqual(digest(join(stable.app, 'dist/main.css')), digest(join(trial.app, 'dist/main.css')))
  const marker = join(dir, 'active')
  fs.writeFileSync(marker, 'stable')
  const select = (value) => publish(marker, value)
  function valid(pkg) {
    return fs.existsSync(pkg.root) && fingerprint(pkg.root) === pkg.sha
  }
  async function activate(probe) {
    if (!valid(trial)) throw Error('试用包校验失败')
    select('pending')
    try {
      await probe(trial)
      if (!valid(trial)) throw Error('试用期间资源变化')
      select('trial')
    } catch (error) {
      select('stable')
      throw error
    }
  }
  function recover() {
    const state = fs.readFileSync(marker, 'utf8')
    if (state === 'trial' && valid(trial)) return trial
    if (!valid(stable)) throw Error('稳定包校验失败')
    select('stable')
    return stable
  }
  return { stable, trial, marker, recover, activate }
}

module.exports = { digest, installation, publish }
