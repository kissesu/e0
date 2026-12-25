// 只组装未归档的应用层，目标为新建的 Resources/app。
const fs = require('node:fs')
const path = require('node:path')
const { name, productName, version, main } = require('../package.json')

function stage(resources, service, dist) {
  const app = path.join(resources, 'app')
  fs.mkdirSync(app)
  fs.mkdirSync(path.join(app, 'runtime/bin'), { recursive: true })
  fs.mkdirSync(path.join(app, 'dist'))
  const file = path.join(app, 'runtime/bin/e0d')
  fs.copyFileSync(path.join(dist, 'claude.mjs'), path.join(app, 'runtime/claude.mjs'))
  fs.copyFileSync(service, file)
  fs.chmodSync(file, 0o755)
  for (const asset of [
    'e0.png',
    'mark.png',
    'pulse.js',
    'pulse.png',
    'main.js',
    'backup.js',
    'chat.js',
    'discussion.js',
    'preload.js',
    'network.js',
    'workspace.js',
    'network.css',
    'app.css',
    'renderer.js',
    'vault.js',
    'index.html',
    'main.css',
  ]) {
    fs.copyFileSync(path.join(dist, asset), path.join(app, 'dist', asset))
  }
  fs.writeFileSync(path.join(app, 'package.json'), JSON.stringify({ name, productName, version, main }))
  return file
}
module.exports = { stage }
if (require.main === module)
  stage(
    process.argv[2],
    path.resolve(__dirname, '../target/release/e0d'),
    path.resolve(__dirname, '../dist'),
  )
