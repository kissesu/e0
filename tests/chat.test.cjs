const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { EventEmitter } = require('node:events')
const { PassThrough } = require('node:stream')
const ts = require('typescript')
const js = ts.transpileModule(fs.readFileSync('desktop/chat.ts', 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText

// 使用实际讨论模块和临时目录，只替换窗口通道、绑定查询与模型进程。
function harness(t) {
  const root = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-chat-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  const spawned = [],
    state = { folder: undefined }
  let handle
  const sender = { send() {} }
  const win = { webContents: sender, isDestroyed: () => false }
  const exports = {}
  vm.runInNewContext(js, {
    exports,
    process: { env: { PATH: root } },
    Buffer,
    require: (k) => {
      if (k === 'electron') return { ipcMain: { handle: (_, fn) => (handle = fn) } }
      if (k === 'node:child_process')
        return {
          spawn(file, args, options) {
            const child = Object.assign(new EventEmitter(), {
              args,
              cwd: options.cwd,
              stdin: new PassThrough(),
              stdout: new PassThrough(),
              stderr: new PassThrough(),
              kill() {},
            })
            spawned.push(child)
            return child
          },
        }
      return require(k)
    },
  })
  fs.writeFileSync(path.join(root, 'claude'), '')
  const chat = exports.installChat(
    () => win,
    root,
    'page',
    async () => {
      if (state.error) throw Error(state.error)
      return state.folder
    },
  )
  const call = (op, body = {}) => handle({ sender, senderFrame: { url: 'page' } }, op, 'p', body)
  const saved = path.join(root, 'chat/p.json')
  const ledger = path.join(root, 'chat/usage.jsonl')
  async function reply(session) {
    const child = spawned.at(-1)
    child.stdout.write(JSON.stringify({ type: 'system', subtype: 'init', session_id: session }) + '\n')
    child.stdout.write(JSON.stringify({ type: 'result', result: '好' }) + '\n')
    // 回复落盘和用量记账都在后台完成，等两者写完再继续。
    const settled = () =>
      !chat.busy('p') &&
      JSON.parse(fs.readFileSync(saved, 'utf8')).messages.at(-1).usage &&
      fs.readFileSync(ledger, 'utf8').trim().split('\n').length === spawned.length
    while (!settled()) await new Promise((resolve) => setImmediate(resolve))
  }
  return { root, state, spawned, chat, call, reply, saved }
}
const flag = (child, name) => child.args[child.args.indexOf(name) + 1]

test('讨论只读取服务保存的仓库，换绑和解绑后重开会话', async (t) => {
  const { root, state, spawned, chat, call, reply, saved } = harness(t)
  await call('send', { text: '一' })
  assert.equal(spawned[0].cwd, path.join(root, 'chat/p'))
  assert.equal(flag(spawned[0], '--tools'), '')
  assert.equal(chat.busy('p'), true)
  await assert.rejects(call('send', { text: '重复' }), /还没结束/)
  await reply('无仓库')

  state.folder = '/仓库甲'
  await call('send', { text: '二' })
  assert.equal(spawned[1].cwd, '/仓库甲')
  assert.match(flag(spawned[1], '--append-system-prompt'), /仓库甲/)
  assert.equal(spawned[1].args.includes('--resume'), false)
  await reply('甲')
  await call('send', { text: '三' })
  assert.equal(flag(spawned[2], '--resume'), '甲')
  await reply('甲')

  state.folder = '/仓库乙'
  await call('send', { text: '四' })
  assert.equal(spawned[3].cwd, '/仓库乙')
  assert.equal(spawned[3].args.includes('--resume'), false)
  await reply('乙')
  assert.equal(fs.readFileSync(saved, 'utf8').includes('/仓库'), false)

  state.error = '绑定的仓库不可用'
  await assert.rejects(call('send', { text: '五' }), /不可用/)
  assert.equal(chat.busy('p'), false)
  assert.equal(spawned.length, 4)
  await assert.rejects(call('folder'), /未知操作/)
})

test('首次启动读取用量不在空数据目录里抢先建文件', async (t) => {
  const { root, call, reply } = harness(t)
  // 服务首次启动要求数据目录为空，这里只有夹具自带的客户端文件。
  assert.equal((await call('usage')).all.turns, 0)
  assert.deepEqual(fs.readdirSync(root), ['claude'])
  await call('send', { text: '一' })
  await reply('首个会话')
  assert.equal((await call('usage')).all.turns, 1)
})

test('旧版另存的文件夹不再使用，绑定同一目录时延续原会话', async (t) => {
  for (const folder of [undefined, '/旧目录']) {
    const { state, spawned, call, reply, saved } = harness(t)
    fs.mkdirSync(path.dirname(saved), { recursive: true })
    fs.writeFileSync(
      saved,
      JSON.stringify({
        provider: 'claude',
        model: 'claude-sonnet-5-5',
        folder: '/旧目录',
        sessions: { claude: '原会话' },
        messages: [],
      }),
    )
    assert.equal((await call('load')).folder, undefined)
    state.folder = folder
    await call('send', { text: '继续' })
    assert.equal(spawned[0].cwd === '/旧目录', !!folder)
    assert.equal(spawned[0].args.includes('原会话'), !!folder)
    await reply('新会话')
    assert.equal(fs.readFileSync(saved, 'utf8').includes('旧目录'), false)
  }
})
