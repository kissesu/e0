import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync,
  readFileSync, readdirSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { prepareIcons } from './icon.mjs'
import { buildPresence } from './presence.mjs'

if (process.platform !== 'darwin') throw new Error('此打包命令需要 macOS')
const project = fileURLToPath(new URL('..', import.meta.url))
const backend = resolve(project, '../e0d')
const electron = join(project, 'node_modules/electron/dist')
const pkg = JSON.parse(readFileSync(join(project, 'package.json'), 'utf8'))
const version = readFileSync(join(electron, 'version'), 'utf8').trim()
if (version !== pkg.devDependencies.electron) throw new Error('Electron 版本与锁定版本不一致')
const appId = 'local.e0'
const name = pkg.productName
const release = join(project, 'release')
mkdirSync(release, {recursive:true})
const stage = mkdtempSync(join(release, '.package-'))
const output = join(release, name + '.app')
const bundle = join(stage, name + '.app')
const contents = join(bundle, 'Contents')
const resources = join(contents, 'Resources')
const frameworks = join(contents, 'Frameworks')

const sha = bytes => createHash('sha256').update(bytes).digest('hex')
function treeHash(base, paths = ['']) {
  const files = []
  function visit(path) {
    const full=join(base,path)
    const stat=lstatSync(full)
    if (stat.isDirectory()) {
      for(const item of readdirSync(full)) visit(join(path,item))
    } else if (stat.isFile()) {
      files.push([path,sha(readFileSync(full))])
    } else throw new Error('构建输入含非普通文件 ' + path)
  }
  paths.forEach(visit)
  files.sort(([a],[b])=>Buffer.compare(Buffer.from(a),Buffer.from(b)))
  return sha(JSON.stringify(files))
}

function source() {
  const root=resolve(project,'..')
  function gitId(field,ref) {
    const id=existsSync(join(root,'.git'))
      ? tool('git',['rev-parse','--verify',ref],{cwd:root}).trim()
      : process.env[field] || ''
    if (id && !/^([0-9a-f]{40}|[0-9a-f]{64})$/.test(id)) throw new Error('源码标识无效')
    return id
  }
  const locks=['desktop/package-lock.json','e0d/Cargo.lock']
  return {
    version:pkg.version, protocol:1, data_format:1,
    commit:gitId('E0_SOURCE_COMMIT','HEAD'), tree:gitId('E0_SOURCE_TREE','HEAD^{tree}'),
    lock_hash:treeHash(root,[...locks,'desktop/runtime/relay/go.mod','desktop/runtime/relay/go.sum']),
    source_hash:treeHash(root,[...locks,'e0d/Cargo.toml','e0d/src','desktop/package.json',
      'desktop/src','desktop/runtime','desktop/index.html','desktop/tsconfig.json',
      ...['build','package','icon','bridge','presence'].map(name=>'desktop/scripts/'+name+'.mjs')])
  }
}

function tool(binary, args, options = {}) {
  return execFileSync(binary, args, {encoding:'utf8', maxBuffer:32 * 1024 * 1024, ...options})
}

function readPlist(path) {
  return JSON.parse(tool('/usr/bin/plutil', ['-convert', 'json', '-o', '-', path]))
}

function rebrand(dir, oldName, newName, identifier) {
  const plist = join(dir, 'Info.plist')
  const info = readPlist(plist)
  Object.assign(info, {
    CFBundleDisplayName:newName, CFBundleName:newName,
    CFBundleExecutable:newName, CFBundleIdentifier:identifier,
    CFBundleShortVersionString:pkg.version, CFBundleVersion:pkg.version,
  })
  if (dir === contents) {
    info.CFBundleDisplayName = info.CFBundleName = pkg.productName
    info.CFBundleIconFile = 'e0.icns'
    info.CFBundleDevelopmentRegion = 'zh_CN'
    delete info.ElectronAsarIntegrity
    // 未启用媒体采集，这些默认的英文用途声明不属于当前应用。
    for (const key of Object.keys(info)) if (key.endsWith('UsageDescription')) delete info[key]
  }
  tool('/usr/bin/plutil', ['-convert', 'xml1', '-o', plist, '-'], {input:JSON.stringify(info)})
  tool('/usr/bin/plutil', ['-lint', plist])
  renameSync(join(dir, 'MacOS', oldName), join(dir, 'MacOS', newName))
}

function sign(target) {
  tool('/usr/bin/codesign', ['--force', '--sign', '-', '--timestamp=none', target])
}

function buildRelay() {
  const runtime=join(resources,'runtime')
  const file=join(runtime,'e0-relay')
  const options={cwd:join(project,'runtime/relay'),env:{...process.env,GOENV:'off',GOWORK:'off'}}
  const flags=['build','-mod=readonly','-buildvcs=false','-trimpath','-ldflags=-s -w -buildid=','-o']
  tool('go',[...flags,file,'.'],{...options,stdio:'inherit'})
  sign(file)
  tool('/usr/bin/codesign',['--verify','--strict',file])
  for(const arch of ['amd64','arm64']){
    tool('go',[...flags,join(runtime,'relay-linux-'+arch),'./server'],
      {...options,env:{...options.env,GOOS:'linux',GOARCH:arch,CGO_ENABLED:'0'},stdio:'inherit'})
  }
  const licenses=join(runtime,'relay-licenses')
  mkdirSync(licenses)
  const deps=tool('go',['list','-deps','-f','{{with .Module}}{{if not .Main}}{{.Path}} {{.Dir}}{{end}}{{end}}','.'],options)
  for(const line of new Set(deps.trim().split('\n'))){
    const split=line.indexOf(' ')
    copyFileSync(join(line.slice(split+1),'LICENSE'),join(licenses,line.slice(0,split).replaceAll('/','-')))
  }
  copyFileSync(join(tool('go',['env','GOROOT'],options).trim(),'LICENSE'),join(licenses,'go'))
  return sha(readFileSync(file))
}

// 登录项由后台助手单独签名。桌面、e0d 和应用图标都留在助手之外，避免换版改变其签名。
function buildLogin() {
  const login=join(resources,'runtime/e0-login.app')
  const dir=join(login,'Contents')
  for (const folder of ['MacOS','Library/LaunchAgents']) mkdirSync(join(dir,folder),{recursive:true})
  const info={CFBundleName:name,CFBundleDisplayName:name,CFBundleIdentifier:appId+'.login',
    CFBundleExecutable:'e0-login',CFBundlePackageType:'APPL',CFBundleVersion:'1',
    LSBackgroundOnly:true,LSMinimumSystemVersion:'13.0'}
  tool('/usr/bin/plutil',['-convert','xml1','-o',join(dir,'Info.plist'),'-'],{input:JSON.stringify(info)})
  tool('/usr/bin/xcrun',['clang','-mmacosx-version-min=13.0','-Os','-fobjc-arc','-framework','Foundation',
    '-framework','ServiceManagement',join(project,'runtime/Login.m'),'-o',join(dir,'MacOS/e0-login')])
  writeFileSync(join(dir,'Library/LaunchAgents/local.e0.guard.plist'),`<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>local.e0.guard</string>
  <key>BundleProgram</key><string>Contents/MacOS/e0-login</string>
  <key>ProgramArguments</key><array><string>e0-login</string><string>guard</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
</dict></plist>
`)
  sign(login)
  tool('/usr/bin/codesign',['--verify','--strict',login])
}

// 先签框架中的嵌套可执行文件和动态库，再签框架、辅助应用、宿主及最外层应用。
function signFrameworks() {
  for (const entry of readdirSync(frameworks)) {
    const dir = join(frameworks, entry)
    if (entry.endsWith('.framework')) {
      const active = join(dir, 'Versions/Current')
      for (const sub of ['Libraries', 'Helpers', 'Resources']) {
        const folder = join(active, sub)
        if (!existsSync(folder)) continue
        for (const file of readdirSync(folder)) {
          const path = join(folder, file)
          const stat = lstatSync(path)
          if (stat.isFile() && (file.endsWith('.dylib') || stat.mode & 0o111)) sign(path)
        }
      }
      sign(dir)
    }
  }
  for (const entry of readdirSync(frameworks)) {
    if (!entry.startsWith('Electron Helper') || !entry.endsWith('.app')) continue
    const oldName = entry.slice(0, -4)
    const newName = oldName.replace('Electron', name)
    const kind = oldName.match(/\((\w+)\)/)?.[1]
    const original = join(frameworks, entry)
    rebrand(join(original, 'Contents'), oldName, newName, appId + '.helper' + (kind ? '.' + kind : ''))
    const helper = join(frameworks, newName + '.app')
    renameSync(original, helper)
    sign(helper)
  }
}

// Dugite 的归档按版本和架构锁定。只提取本地提交和工作树使用的主程序。
function prepareGit() {
  const expected = {
    arm64: '0e9426b4023bb970969d731e8d2b14c39bdab366ef257834c86406ab13b1960a',
    x64: 'de65ca07cc599b8ab2e3a51e088a191fc7f9151e2ffad254e13e5d257f0cdf86',
  }[process.arch]
  const dir = join(stage, 'git')
  const binary = join(dir, 'bin/git')
  mkdirSync(join(dir, 'bin'), {recursive:true})
  copyFileSync(join(project, 'node_modules/dugite/git/bin/git'), binary)
  if (!expected || sha(readFileSync(binary)) !== expected) throw new Error('本地 Git 与锁定的发行文件不同')
  copyFileSync(join(project, 'runtime/git/COPYING'), join(dir, 'COPYING'))
  sign(binary)
  tool('/usr/bin/codesign', ['--verify','--strict',binary])
  const git_version = '2.56.1'
  if (tool(binary, ['--version']).trim() !== 'git version ' + git_version) throw new Error('Git 版本不符')
  return {git_hash:sha(readFileSync(binary)), git_version}
}

function compile(git) {
  // 从空目录构建，避免把开发时残留文件或正在验收的 dist 带入应用。
  symlinkSync(join(project, 'src'), join(stage, 'src'))
  symlinkSync(join(project, 'index.html'), join(stage, 'index.html'))
  tool(process.execPath, [join(project, 'scripts/build.mjs')], {cwd:stage, stdio:'inherit'})
  for (const file of ['index.html','main.cjs','preload.cjs','monitor-preload.cjs','research-preload.cjs','renderer.js','renderer.css','ice-lake.jpg','phone-assets.json']) {
    if (!lstatSync(join(stage, 'dist', file)).isFile()) throw new Error('缺少桌面资源 ' + file)
  }
  // Rust 的错误位置会内嵌源文件名，打包时移除本机用户目录前缀。
  const flags = ['--remap-path-prefix=' + homedir() + '=.', '--remap-path-prefix=' + backend + '=e0d']
  const lines = tool('cargo', ['build','--locked','--release','--bin','e0d',
    '--config','build.rustflags=' + JSON.stringify(flags),'--message-format=json-render-diagnostics'],
    {cwd:backend, env:{...process.env,E0_GIT_SHA256:git.git_hash}, stdio:['ignore','pipe','inherit']})
  const artifacts = lines.trim().split('\n').map(line => JSON.parse(line))
  const build = artifacts.find(row=>row.reason==='build-script-executed'&&row.package_id.includes('e0d#'))
  if(!build)throw new Error('没有得到命令沙箱启动器')
  const target = artifacts.find(row => row.reason === 'compiler-artifact' && row.target.name === 'e0d' && row.executable)
  if (!target) throw new Error('没有得到 e0d 正式构建')
  return {executable:target.executable,launcher:join(build.out_dir,"e0-sandbox")}
}

function assemble({executable,launcher}, revision, git) {
  tool('/usr/bin/ditto', ['--norsrc','--noextattr','--noqtn',join(electron, 'Electron.app'), bundle])
  rebrand(contents, 'Electron', name, appId)
  for (const file of ['electron.icns','default_app.asar']) rmSync(join(resources, file))
  const icon = prepareIcons(project, stage, join(stage, 'dist'))
  copyFileSync(icon, join(resources, 'e0.icns'))
  for (const file of ['LICENSE','LICENSES.chromium.html']) copyFileSync(join(electron, file), join(resources,file))
  const app = join(resources, 'app')
  mkdirSync(app)
  writeFileSync(join(app,'package.json'), JSON.stringify({
    name:pkg.name, productName:pkg.productName, version:pkg.version, main:pkg.main,
  }))
  cpSync(join(stage,'dist'), join(app,'dist'), {recursive:true})
  tool('/usr/bin/codesign',['--verify','--strict',join(app,'dist/permissions.node')])
  copyFileSync(executable, join(resources,'e0d'))
  tool(process.execPath,[join(project,'scripts/bridge.mjs'),join(resources,'runtime')],{cwd:project,stdio:'inherit'})
  if(!lstatSync(join(resources,'runtime','claude.mjs')).isFile())throw new Error('缺少 Claude 桥接程序')
  cpSync(join(project,'runtime/research'),join(resources,'runtime/research'),{recursive:true})
  const sandbox=join(resources,'runtime/e0-sandbox')
  copyFileSync(launcher,sandbox)
  sign(sandbox)
  tool('/usr/bin/codesign',['--verify','--strict',sandbox])
  renameSync(join(stage,'git'),join(resources,'runtime/git'))
  const presence = buildPresence(project, join(resources,'runtime'), join(resources,'e0.icns'))
  sign(presence)
  tool('/usr/bin/codesign',['--verify','--strict',presence])
  signFrameworks()
  buildLogin()
  const relay_hash=buildRelay()
  sign(join(resources,'e0d'))
  if (JSON.stringify(source())!==JSON.stringify(revision)) throw new Error('构建期间源码或依赖已改变')
  const manifest={ ...revision, ...git, relay_hash,
    build:sha(readFileSync(join(resources,'e0d'))),
    main_hash:sha(readFileSync(join(app,pkg.main))),
    desktop_hash:treeHash(app),
    bridge_hash:treeHash(join(resources,'runtime'))
  }
  writeFileSync(join(resources,'release.json'),JSON.stringify(manifest)+'\n')
  sign(bundle)
}

function verify() {
  tool('/usr/bin/codesign', ['--verify','--strict','--deep',bundle])
  tool('/usr/bin/codesign', ['--verify','--strict',join(resources,'e0d')])
  const info = readPlist(join(contents,'Info.plist'))
  if (info.CFBundleIdentifier !== appId || info.CFBundleExecutable !== name || !existsSync(join(resources,'app',pkg.main))) {
    throw new Error('应用入口或身份不一致')
  }
  // 仅读取 Electron 的首个 V1 开关。Claude 桥需要 RunAsNode，不在构建时启动应用。
  const framework = readFileSync(join(frameworks, 'Electron Framework.framework/Electron Framework'))
  const tag = Buffer.from('dL7pKGdnNz796PbbjQWNKmHXBZaB9tsX')
  const pos = framework.indexOf(tag)
  if (pos < 0 || framework[pos + tag.length] !== 1 || framework[pos + tag.length + 2] !== 49) {
    throw new Error('Electron 未提供预期的 RunAsNode 支持')
  }
}

try {
  const revision = source()
  const git = prepareGit()
  const executable = compile(git)
  assemble(executable,revision,git)
  verify()
  if (existsSync(output)) {
    if (!lstatSync(output).isDirectory() || readPlist(join(output,'Contents/Info.plist')).CFBundleIdentifier !== appId) {
      throw new Error('目标位置有其他应用，保留原文件')
    }
    rmSync(output, {recursive:true})
  }
  renameSync(bundle, output)
  const sha = createHash('sha256').update(readFileSync(join(output,'Contents/Resources/e0d'))).digest('hex')
  console.log('已构建并核对临时签名', output)
  console.log('Electron', version, 'e0d SHA-256', sha)
} finally {
  rmSync(stage, {recursive:true,force:true})
}
