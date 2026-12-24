const { spawn } = require('node:child_process')
const net = require('node:net'),
  fs = require('node:fs'),
  os = require('node:os'),
  path = require('node:path')
const { once } = require('node:events')
const { createInterface } = require('node:readline')
const { randomUUID } = require('node:crypto')
const { setTimeout: wait } = require('node:timers/promises')
// 数据库拒绝经过符号链接的路径。系统临时目录可能是链接，测试与子进程统一使用物理路径。
process.env.TMPDIR = fs.realpathSync(os.tmpdir())
function temp() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'e0-test-'))
}
async function start(t, folder = temp(), fakeDir, runtime) {
  const env = { ...(runtime?.env ?? process.env) }
  delete env.OPENAI_API_KEY
  delete env.ANTHROPIC_API_KEY
  if (fakeDir) {
    env.PATH = fakeDir
    for (const [provider, key] of [
      ['claude', 'ANTHROPIC_API_KEY'],
      ['codex', 'OPENAI_API_KEY'],
    ]) {
      if (fs.existsSync(path.join(fakeDir, provider))) env[key] = 'fixture-not-a-credential'
    }
  }
  const child = spawn(runtime?.file ?? 'target/debug/e0d', [folder, runtime?.mode ?? '--isolated'], {
    env,
    cwd: runtime?.cwd,
    stdio: ['pipe', 'pipe', 'inherit'],
  })
  const lines = createInterface({ input: child.stdout })
  async function close() {
    if (child.exitCode !== null || child.signalCode) return
    const done = once(child, 'exit')
    child.stdin.end()
    await done
  }
  t.after(close)
  const first = await lines[Symbol.asyncIterator]().next()
  if (first.done) throw Error('服务在发送握手信息前退出')
  const { owner, ...hello } = JSON.parse(first.value)
  t.after(() => {
    if (child.signalCode && fs.existsSync(hello.path) && fs.lstatSync(hello.path).isSocket())
      fs.unlinkSync(hello.path)
  })
  let project = 'global'
  // 测试客户端代替主进程模拟同意，raw 用于无授权反例。
  async function run(cmd, body = {}, request = randomUUID(), p = project) {
    if (
      [
        'bindRepository',
        'prepareTask',
        'executeTask',
        'reviewTask',
        'retryCleanup',
        'reopen',
        'forget',
        'ask',
        'reviseQuestion',
      ].includes(cmd) ||
      (cmd === 'pause' && body.enabled === false)
    ) {
      const result = await preview(cmd, body, request, p)
      if ('cached' in result) return result.cached
      return raw(cmd, body, request, p, { ticket: result.ticket })
    }
    return raw(cmd, body, request, p)
  }
  function preview(cmd, body, request, p = project) {
    return raw(cmd, body, request, p, { preview: owner })
  }
  async function raw(cmd, body, request, p = project, proof = {}) {
    const s = net.createConnection(hello.path)
    s.setTimeout(4000, () => s.destroy(new Error('请求超时')))
    s.write(JSON.stringify({ ...hello, project: p, cmd, body, request, ...proof }) + '\n')
    // 长响应分多次到达，一个汉字可能跨两段，与主进程一样按 UTF-8 解码后再拼接。
    s.setEncoding('utf8')
    let data = ''
    for await (const chunk of s) data += chunk
    const r = JSON.parse(data)
    if (!r.ok) throw Error(r.error)
    return r.data
  }
  async function until(pred) {
    let state
    for (let i = 0; i < 180; i++) {
      state = await run('read')
      if (pred(state)) return state
      await wait(90)
    }
    throw Error('等待超时 ' + JSON.stringify(state.tasks))
  }
  return {
    run,
    raw,
    loginCodex: (ticket) => raw('loginCodex', { ticket }, randomUUID(), project, { loginOwner: owner }),
    preview,
    hello,
    child,
    folder,
    close,
    until,
    choose(p) {
      project = p
    },
    async project(name = '测试') {
      project = (await run('project', { name }, randomUUID(), 'global')).id
      return project
    },
  }
}
module.exports = { start, temp }
