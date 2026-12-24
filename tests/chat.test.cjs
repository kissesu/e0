const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const ts = require('typescript')
const js = ts.transpileModule(fs.readFileSync('desktop/chat.ts', 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText

// 使用实际讨论通道和临时目录，只替换窗口与到 e0d 的请求。对话规则由 src/discussion/tests.rs 覆盖。
function harness(t) {
  const root = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-chat-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  const calls = [],
    events = [],
    answers = {}
  let handle
  const sender = { send: (name, event) => events.push({ name, ...event }) }
  const win = { webContents: sender, isDestroyed: () => false }
  const exports = {}
  vm.runInNewContext(js, {
    exports,
    Buffer,
    require: (k) => (k === 'electron' ? { ipcMain: { handle: (_, fn) => (handle = fn) } } : require(k)),
  })
  const chat = exports.installChat(
    () => win,
    root,
    'page',
    async (cmd, project, body) => {
      calls.push(structuredClone({ cmd, project, body }))
      const answer = answers[cmd]
      return typeof answer === 'function' ? answer(body) : (answer ?? null)
    },
  )
  const call = async (op, body = {}, frame = { url: 'page' }) =>
    structuredClone(await handle({ sender, senderFrame: frame }, op, 'p', body))
  return { root, calls, events, answers, chat, call, media: path.join(root, 'chat/p') }
}
const idle = { message: null, running: null }
const image = { name: '图.png', type: 'image/png', data: Buffer.from('图片').toString('base64') }
const until = async (done) => {
  while (!done()) await new Promise((resolve) => setImmediate(resolve))
}

test('附件在服务可用后写入并登记摘要，发送结束前拒绝重复发送', async (t) => {
  const { root, calls, answers, chat, call, media } = harness(t)
  // 服务首次启动要求数据目录为空，读取和服务未就绪时都不能抢先建目录。
  answers.discussionUsage = { all: { turns: 0 } }
  await call('usage')
  answers.discussionReply = () => {
    throw Error('服务正在连接，请稍后重试')
  }
  await assert.rejects(call('send', { text: '一', attachments: [image] }), /正在连接/)
  assert.deepEqual(fs.readdirSync(root), [])
  assert.equal(chat.busy('p'), false)

  answers.discussionReply = idle
  let release
  answers.discuss = () => new Promise((resolve) => (release = resolve))
  const sending = call('send', {
    text: '看图',
    context: '状'.repeat(7999) + '😀',
    attachments: [image, { ...image, name: '说明.中文' }],
  })
  await until(() => release)
  await assert.rejects(call('send', { text: '重复' }), /还没结束/)
  const { body } = calls.at(-1)
  assert.equal(body.text, '看图')
  // 截断不留半个字符。
  assert.equal(body.context, '状'.repeat(7999))
  const digest = require('node:crypto').createHash('sha256').update('图片').digest('hex')
  for (const file of body.files) {
    assert.match(file.file, /^[\w-]+\.png$/)
    assert.equal(file.digest, digest)
    assert.equal(file.size, 6)
    assert.equal(fs.readFileSync(path.join(media, file.file), 'utf8'), '图片')
  }
  answers.discussionReply = { message: null, running: 'r' }
  release({ user: { id: 'u' }, reply: { id: 'r' } })
  assert.equal((await sending).reply.id, 'r')
  // 请求返回后仍在回复，直到服务报告结束。
  assert.equal(chat.busy('p'), true)
  await assert.rejects(call('send', { text: '重复' }), /还没结束/)
  answers.discussionReply = idle
  chat.changed(['p'])
  await until(() => !chat.busy('p'))
})

test('发送失败时只清理没有登记的附件，不支持的附件不发出', async (t) => {
  const { calls, answers, call, media } = harness(t)
  answers.discussionReply = idle
  answers.discuss = () => {
    throw Error('请求超时')
  }
  let kept
  answers.discussionFile = ({ file }) => {
    kept ??= file
    if (file !== kept) throw Error('文件不存在')
    return { type: 'image/png', digest: null }
  }
  await assert.rejects(call('send', { text: '一', attachments: [image, image] }), /请求超时/)
  assert.deepEqual(fs.readdirSync(media), [kept])

  const before = calls.length
  for (const [body, reason] of [
    [{ text: ' ' }, /消息为空/],
    [{ text: '听', attachments: [{ ...image, type: 'audio/mpeg' }] }, /暂不支持音频和视频/],
    [{ text: '空', attachments: [{ ...image, data: '' }] }, /20 MB/],
    [{ text: '多', attachments: Array(11).fill(image) }, /最多附带 10 个/],
  ])
    await assert.rejects(call('send', body), reason)
  assert.equal(calls.length, before)
  assert.deepEqual(fs.readdirSync(media), [kept])
})

test('变更提示合并读取，结束后刷新用量，读取失败和服务重启时整段重读', async (t) => {
  const { calls, events, answers, chat } = harness(t)
  const state = { message: { id: 'r', text: '第一段' }, running: 'r' }
  let release
  answers.discussionReply = () => new Promise((resolve) => (release = () => resolve({ ...state })))
  for (let i = 0; i < 20; i++) chat.changed(['p'])
  chat.changed(['../越界', 1])
  chat.changed('p')
  await until(() => release)
  const first = release
  release = undefined
  first()
  await until(() => release)
  assert.equal(chat.busy('p'), true)
  state.message = { id: 'r', text: '第一段，完' }
  state.running = null
  release()
  await until(() => events.length === 3)
  // 二十次提示只读取两次：正在读的一次，以及之后补读的一次。
  assert.deepEqual(
    calls.map((c) => [c.cmd, c.project]),
    Array(2).fill(['discussionReply', 'p']),
  )
  assert.deepEqual(
    events.map((e) => [e.name, e.project, e.kind, e.message?.text, e.running]),
    [
      ['chat-event', 'p', 'update', '第一段', 'r'],
      ['chat-event', 'p', 'update', '第一段，完', null],
      ['chat-event', 'p', 'usage', undefined, undefined],
    ],
  )
  assert.equal(chat.busy('p'), false)

  answers.discussionReply = () => {
    throw Error('请求超时')
  }
  chat.changed(['p'])
  await until(() => events.length === 4)
  assert.deepEqual([events[3].project, events[3].kind], ['p', 'reload'])
  answers.discussionReply = { message: null, running: 'r' }
  chat.changed(['p'])
  await until(() => chat.busy('p'))
  chat.restarted()
  assert.equal(chat.busy('p'), false)
  assert.deepEqual([events.at(-1).project, events.at(-1).kind], [undefined, 'reload'])
})

test('长对话按页拼回原顺序，附件核对摘要，窗口外的请求被拒绝', async (t) => {
  const { answers, call, calls, media } = harness(t)
  const pages = { undefined: [['c', 'd'], 3], 3: [['b'], 2], 2: [['a'], null] }
  answers.discussion = ({ before }) => {
    const [ids, more] = pages[before]
    return { messages: ids.map((id) => ({ id })), running: null, more }
  }
  assert.deepEqual(
    (await call('load')).messages.map((m) => m.id),
    ['a', 'b', 'c', 'd'],
  )

  fs.mkdirSync(media, { recursive: true })
  fs.writeFileSync(path.join(media, 'f.png'), '图片')
  const digest = require('node:crypto').createHash('sha256').update('图片').digest('hex')
  answers.discussionFile = { type: 'image/png', digest }
  assert.equal(await call('media', { file: 'f.png' }), 'data:image/png;base64,' + image.data)
  fs.writeFileSync(path.join(media, 'f.png'), '换过的')
  await assert.rejects(call('media', { file: 'f.png' }), /附件内容已变化/)
  const before = calls.length
  await assert.rejects(call('media', { file: '../p.json' }), /文件无效/)
  await assert.rejects(call('load', {}, { url: '别处' }), /无权操作/)
  await assert.rejects(call('folder'), /未知操作/)
  assert.equal(calls.length, before)
})

test('转为任务直接转发，不带额外确认，模型列表读取失败时仍可用 Claude', async (t) => {
  const { answers, call, calls } = harness(t)
  answers.discussionTask = { id: 't', n: 1, start: true, reason: null }
  assert.equal((await call('task', { id: 'r', start: true, 夹带: 1 })).id, 't')
  await call('task', { id: 'r' })
  assert.deepEqual(calls, [
    { cmd: 'discussionTask', project: 'p', body: { id: 'r', start: true } },
    { cmd: 'discussionTask', project: 'p', body: { id: 'r', start: false } },
  ])

  answers.discussionModels = () => {
    throw Error('请求超时')
  }
  const { claude, codex } = await call('models')
  assert.ok(claude.length && !codex.length)
  // 没有读到时下次重试，读到后不再重复询问。
  answers.discussionModels = { codex: [{ id: 'gpt-fixture', name: 'GPT 夹具' }] }
  for (let i = 0; i < 2; i++) assert.equal((await call('models')).codex.length, 1)
  assert.equal(calls.filter((c) => c.cmd === 'discussionModels').length, 2)
})
