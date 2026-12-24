// 项目讨论：与 Claude / Codex 的多轮对话。直接调用本机 CLI，按项目保存会话。
import { BrowserWindow, ipcMain, IpcMainInvokeEvent } from 'electron'
import { spawn, execFile, ChildProcess } from 'node:child_process'
import { createInterface } from 'node:readline'
import { createHash, randomUUID } from 'node:crypto'
import { statSync } from 'node:fs'
import { appendFile, mkdir, readFile, readdir, rename, writeFile } from 'node:fs/promises'
import { delimiter, extname, join } from 'node:path'
import { homedir } from 'node:os'

export type Provider = 'claude' | 'codex'
type Attachment = { id: string; name: string; type: string; file: string; size: number }
type Usage = { input?: number; output?: number; cost?: number }
export type Message = {
  id: string
  role: 'user' | 'assistant'
  text: string
  time: number
  attachments?: Attachment[]
  provider?: Provider
  model?: string
  usage?: Usage
  error?: string
  activity?: string[]
  stopped?: boolean
}
type Chat = {
  provider: Provider
  model: string
  // 当前会话所在目录的摘要，只用来判断绑定是否变化。目录本身由 e0d 保存。
  place?: string
  sessions: Partial<Record<Provider, string>>
  messages: Message[]
}
type Incoming = { name: string; type: string; data: string }

const CLAUDE_MODELS = [
  { id: 'claude-opus-5-5', name: 'Opus 5.5' },
  { id: 'claude-sonnet-5-5', name: 'Sonnet 5.5' },
  { id: 'claude-haiku-5-5', name: 'Haiku 5.5' },
  { id: 'claude-fable-5-2', name: 'Fable 5.2' },
]
const IMAGE = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp'])
const MAX_FILE = 20 * 1024 * 1024
const READ_TOOLS = 'Read,Glob,Grep'

const extraBins = ['/opt/homebrew/bin', '/usr/local/bin', join(homedir(), '.local/bin')]
const searchPath = [...(process.env.PATH ?? '').split(delimiter), ...extraBins]
  .filter((p, i, all) => p && all.indexOf(p) === i)
  .join(delimiter)
function findBin(name: string) {
  for (const dir of searchPath.split(delimiter)) {
    const full = join(dir, name)
    try {
      if (statSync(full).isFile()) return full
    } catch {}
  }
  throw Error(`没有找到 ${name} 命令行工具，请先安装并登录`)
}
function childEnv() {
  const env: NodeJS.ProcessEnv = { ...process.env, PATH: searchPath }
  delete env.ELECTRON_RUN_AS_NODE
  delete env.ELECTRON_NO_ATTACH_CONSOLE
  return env
}

const placeOf = (folder?: string) => folder && createHash('sha256').update(folder).digest('hex')

export function installChat(
  getWin: () => BrowserWindow | null,
  dataDir: string,
  pageUrl: string,
  repository: (project: string) => Promise<string | undefined>,
) {
  const root = join(dataDir, 'chat')
  const starting = new Set<string>()
  const running = new Map<string, { child: ChildProcess; message: string; stopped: boolean }>()
  const cache = new Map<string, Chat>()
  let codexModels: Promise<{ id: string; name: string }[]> | undefined

  const valid = (p: unknown): p is string => typeof p === 'string' && /^[\w-]{1,64}$/.test(p)
  const file = (p: string) => join(root, p + '.json')
  const mediaDir = (p: string) => join(root, p)

  async function load(p: string): Promise<Chat> {
    const hit = cache.get(p)
    if (hit) return hit
    let chat: Chat
    try {
      chat = JSON.parse(await readFile(file(p), 'utf8'))
    } catch {
      chat = { provider: 'claude', model: 'claude-sonnet-5-5', sessions: {}, messages: [] }
    }
    chat.sessions ??= {}
    chat.messages ??= []
    // 旧版在这里另存过文件夹路径。只留下会话目录摘要，不再作为读取依据。
    const old = chat as Chat & { folder?: string }
    if (old.folder) chat.place = placeOf(old.folder)
    delete old.folder
    cache.set(p, chat)
    return chat
  }
  async function save(p: string) {
    const chat = cache.get(p)
    if (!chat) return
    await mkdir(root, { recursive: true })
    const tmp = file(p) + '.' + randomUUID() + '.tmp'
    await writeFile(tmp, JSON.stringify(chat))
    await rename(tmp, file(p))
  }
  // 用量账本：每次回复结束追加一行，侧栏按今天、本项目、全部项目汇总。
  type Entry = { project: string; time: number; input: number; output: number; cost: number }
  const ledger = join(root, 'usage.jsonl')
  let entries: Promise<Entry[]> | undefined
  function entryOf(p: string, m: Message): Entry | undefined {
    if (!m.usage) return
    return {
      project: p,
      time: m.time,
      input: m.usage.input ?? 0,
      output: m.usage.output ?? 0,
      cost: m.usage.cost ?? 0,
    }
  }
  async function loadLedger(): Promise<Entry[]> {
    try {
      return (await readFile(ledger, 'utf8'))
        .split('\n')
        .filter(Boolean)
        .flatMap((l) => {
          try {
            return [JSON.parse(l) as Entry]
          } catch {
            return []
          }
        })
    } catch {
      // 首次使用：从已有对话（含已归档的旧对话）补建账本。
      const list: Entry[] = []
      for (const name of await readdir(root).catch(() => [] as string[])) {
        const hit = name.match(/^([\w-]{1,64}?)(?:\.\d+)?\.json$/)
        if (!hit) continue
        try {
          const old = JSON.parse(await readFile(join(root, name), 'utf8')) as Chat
          for (const m of old.messages ?? []) {
            const e = entryOf(hit[1], m)
            if (e) list.push(e)
          }
        } catch {}
      }
      // 没有旧记录时不建目录：服务首次启动要求数据目录为空，抢先写入会被当成损坏的旧库。
      if (list.length) await writeFile(ledger, list.map((e) => JSON.stringify(e) + '\n').join(''))
      return list
    }
  }
  async function record(p: string, m: Message) {
    const e = entryOf(p, m)
    if (!e) return
    const list = await (entries ??= loadLedger())
    list.push(e)
    await mkdir(root, { recursive: true })
    await appendFile(ledger, JSON.stringify(e) + '\n')
    emit(p, { kind: 'usage' })
  }
  async function usage(p: string) {
    const list = await (entries ??= loadLedger())
    const start = new Date()
    start.setHours(0, 0, 0, 0)
    const sum = (keep: (e: Entry) => boolean) =>
      list.filter(keep).reduce(
        (t, e) => ({ tokens: t.tokens + e.input + e.output, cost: t.cost + e.cost, turns: t.turns + 1 }),
        { tokens: 0, cost: 0, turns: 0 },
      )
    return {
      today: sum((e) => e.project === p && e.time >= start.getTime()),
      project: sum((e) => e.project === p),
      todayAll: sum((e) => e.time >= start.getTime()),
      all: sum(() => true),
    }
  }
  entries = loadLedger()
  function emit(p: string, event: object) {
    const win = getWin()
    if (win && !win.isDestroyed()) win.webContents.send('chat-event', { project: p, ...event })
  }
  function view(p: string, chat: Chat) {
    return { ...chat, running: running.get(p)?.message ?? null }
  }

  async function models() {
    codexModels ??= new Promise((resolve) => {
      let bin: string
      try {
        bin = findBin('codex')
      } catch {
        return resolve([])
      }
      execFile(bin, ['debug', 'models'], { env: childEnv(), timeout: 15000, maxBuffer: 8e6 }, (err, out) => {
        if (err) return resolve([])
        try {
          const d = JSON.parse(out)
          const list = (Array.isArray(d) ? d : d.models) as Array<Record<string, unknown>>
          resolve(
            list
              .filter((m) => m.visibility !== 'hide' && typeof m.slug === 'string')
              .map((m) => ({ id: m.slug as string, name: String(m.display_name ?? m.slug) })),
          )
        } catch {
          resolve([])
        }
      })
    })
    const codex = await codexModels
    if (!codex.length) codexModels = undefined
    return { claude: CLAUDE_MODELS, codex }
  }

  // 换了模型时，新模型没有之前的会话，把近期记录一并带过去。
  function transcript(chat: Chat, upto: number) {
    const lines = chat.messages
      .slice(Math.max(0, upto - 30), upto)
      .filter((m) => m.text.trim())
      .map((m) => `${m.role === 'user' ? '用户' : '助手'}：${m.text.slice(0, 3000)}`)
    return lines.length ? `以下是本项目讨论中此前的对话记录：\n${lines.join('\n\n')}\n\n---\n\n` : ''
  }
  function systemNote(folder: string | undefined, context: string) {
    return [
      '你在 e0 桌面应用的「项目讨论」里和用户对话。请用用户使用的语言直接、具体地回答。',
      folder
        ? `项目仓库是 ${folder}，你可以读取其中的文件来回答，但不能修改。`
        : '用户还没有为这个项目绑定仓库，你看不到项目文件。',
      context ? `项目当前状态：\n${context}` : '',
    ]
      .filter(Boolean)
      .join('\n')
  }

  type Outgoing = { text?: unknown; attachments?: unknown; context?: unknown }
  async function send(p: string, body: Outgoing) {
    if (busy(p)) throw Error('上一条回复还没结束')
    starting.add(p)
    try {
      return await begin(p, body)
    } finally {
      starting.delete(p)
    }
  }
  const busy = (p: string) => running.has(p) || starting.has(p)
  async function begin(p: string, body: Outgoing) {
    const text = typeof body.text === 'string' ? body.text.slice(0, 50000) : ''
    const incoming = (Array.isArray(body.attachments) ? body.attachments : []) as Incoming[]
    if (!text.trim() && !incoming.length) throw Error('消息为空')
    if (incoming.length > 10) throw Error('一次最多附带 10 个文件')
    const context = typeof body.context === 'string' ? body.context.slice(0, 8000) : ''
    const folder = await repository(p)
    const chat = await load(p)
    // 会话绑定在工作目录上。仓库换绑或解绑后重新开始各自的会话。
    if (chat.place !== placeOf(folder)) {
      chat.sessions = {}
      chat.place = placeOf(folder)
    }
    await mkdir(mediaDir(p), { recursive: true })
    const attachments: Attachment[] = []
    for (const a of incoming) {
      if (typeof a?.data !== 'string' || typeof a.type !== 'string') throw Error('附件无效')
      const bytes = Buffer.from(a.data, 'base64')
      if (!bytes.length || bytes.length > MAX_FILE) throw Error('单个附件需小于 20 MB')
      if (a.type.startsWith('audio/') || a.type.startsWith('video/'))
        throw Error('模型暂不支持音频和视频，请换成图片、PDF 或文本')
      const id = randomUUID()
      const ext = extname(String(a.name ?? '')).slice(0, 10) || '.' + (a.type.split('/')[1] ?? 'bin')
      const name = id + ext.replace(/[^.\w]/g, '')
      await writeFile(join(mediaDir(p), name), bytes)
      attachments.push({
        id,
        name: String(a.name || '粘贴的' + (a.type.startsWith('image/') ? '图片' : '文件')).slice(0, 120),
        type: a.type,
        file: name,
        size: bytes.length,
      })
    }
    const user: Message = {
      id: randomUUID(),
      role: 'user',
      text,
      time: Date.now(),
      ...(attachments.length ? { attachments } : {}),
    }
    const reply: Message = {
      id: randomUUID(),
      role: 'assistant',
      text: '',
      time: Date.now(),
      provider: chat.provider,
      model: chat.model,
      activity: [],
    }
    const history = transcript(chat, chat.messages.length)
    chat.messages.push(user, reply)
    await save(p)
    const fresh = !chat.sessions[chat.provider]
    const prompt = (fresh ? history : '') + (text || '请看附件。')
    try {
      const child =
        chat.provider === 'claude'
          ? runClaude(p, chat, folder, reply, prompt, attachments, systemNote(folder, context))
          : runCodex(
              p,
              chat,
              folder,
              reply,
              (fresh ? systemNote(folder, context) + '\n\n' : '') + prompt,
              attachments,
            )
      running.set(p, { child, message: reply.id, stopped: false })
    } catch (e) {
      reply.error = e instanceof Error ? e.message : String(e)
      await save(p)
    }
    return { user, reply }
  }

  function finish(p: string, reply: Message, error?: string) {
    const run = running.get(p)
    if (run?.message !== reply.id) return
    running.delete(p)
    if (run.stopped) reply.stopped = true
    else if (error) reply.error = error
    if (!reply.activity?.length) delete reply.activity
    void save(p)
    void record(p, reply).catch(() => {})
    emit(p, { kind: 'done', message: reply })
  }
  function delta(p: string, reply: Message, chunk: string) {
    reply.text += chunk
    emit(p, { kind: 'delta', id: reply.id, text: chunk })
  }
  function activity(p: string, reply: Message, line: string) {
    reply.activity = [...(reply.activity ?? []), line].slice(-30)
    emit(p, { kind: 'activity', id: reply.id, text: line })
  }
  function spawnTool(bin: string, args: string[], cwd: string) {
    return spawn(findBin(bin), args, { cwd, env: childEnv(), stdio: ['pipe', 'pipe', 'pipe'] })
  }
  function tail(buf: string) {
    return buf.trim().split('\n').slice(-3).join(' ').slice(0, 400)
  }

  function runClaude(
    p: string,
    chat: Chat,
    folder: string | undefined,
    reply: Message,
    prompt: string,
    attachments: Attachment[],
    system: string,
  ) {
    const tools = folder ? READ_TOOLS : ''
    const args = [
      '-p',
      '--output-format',
      'stream-json',
      '--input-format',
      'stream-json',
      '--verbose',
      '--include-partial-messages',
      '--model',
      chat.model,
      '--tools',
      tools,
      '--allowedTools',
      tools,
      '--setting-sources',
      folder ? 'project' : '',
      '--append-system-prompt',
      system,
    ]
    if (chat.sessions.claude) args.push('--resume', chat.sessions.claude)
    const child = spawnTool('claude', args, folder ?? mediaDir(p))
    let stderr = '',
      result = false,
      gap = false
    child.stderr!.setEncoding('utf8').on('data', (d) => (stderr = (stderr + d).slice(-4000)))
    createInterface({ input: child.stdout! }).on('line', (line) => {
      let m
      try {
        m = JSON.parse(line)
      } catch {
        return
      }
      if (m.type === 'system' && m.subtype === 'init' && m.session_id) {
        chat.sessions.claude = m.session_id
        if (m.model) reply.model = m.model
      } else if (m.type === 'stream_event') {
        const e = m.event
        if (e?.type === 'message_start' && reply.text.trim()) gap = true
        if (e?.type === 'content_block_delta' && e.delta?.type === 'text_delta') {
          if (gap) {
            delta(p, reply, '\n\n')
            gap = false
          }
          delta(p, reply, e.delta.text)
        }
      } else if (m.type === 'assistant') {
        for (const b of m.message?.content ?? []) {
          if (b.type !== 'tool_use') continue
          const i = b.input ?? {}
          activity(p, reply, `${b.name} ${i.file_path ?? i.pattern ?? i.path ?? ''}`.trim())
        }
      } else if (m.type === 'result') {
        result = true
        const u = m.usage ?? {}
        reply.usage = {
          input:
            (u.input_tokens ?? 0) + (u.cache_read_input_tokens ?? 0) + (u.cache_creation_input_tokens ?? 0),
          output: u.output_tokens,
          cost: m.total_cost_usd,
        }
        if (!reply.text.trim() && typeof m.result === 'string') delta(p, reply, m.result)
        finish(p, reply, m.is_error ? String(m.result || '模型返回错误') : undefined)
      }
    })
    child.on('error', (e) => finish(p, reply, e.message))
    child.on('close', (code) => {
      if (!result) {
        // 会话失效（例如被清理）时丢掉旧 id，下次自动带上记录重开。
        if (/session|resume/i.test(stderr)) delete chat.sessions.claude
        finish(p, reply, tail(stderr) || `Claude 已退出（${code}）`)
      }
    })
    void Promise.all(
      attachments.map(async (a) => {
        const buf = await readFile(join(mediaDir(p), a.file))
        if (IMAGE.has(a.type))
          return { type: 'image', source: { type: 'base64', media_type: a.type, data: buf.toString('base64') } }
        if (a.type === 'application/pdf')
          return {
            type: 'document',
            source: { type: 'base64', media_type: 'application/pdf', data: buf.toString('base64') },
            title: a.name,
          }
        return { type: 'text', text: `附件 ${a.name}：\n${buf.toString('utf8').slice(0, 200000)}` }
      }),
    )
      .then((blocks) => {
        const content = [...blocks, { type: 'text', text: prompt }]
        child.stdin!.end(JSON.stringify({ type: 'user', message: { role: 'user', content } }) + '\n')
      })
      .catch((e) => {
        child.kill()
        finish(p, reply, '读取附件失败：' + (e instanceof Error ? e.message : String(e)))
      })
    return child
  }

  function runCodex(
    p: string,
    chat: Chat,
    folder: string | undefined,
    reply: Message,
    prompt: string,
    attachments: Attachment[],
  ) {
    const cwd = folder ?? mediaDir(p)
    const images = attachments.filter((a) => IMAGE.has(a.type))
    const others = attachments.filter((a) => !IMAGE.has(a.type))
    if (others.length)
      prompt += '\n\n附件（可直接读取）：\n' + others.map((a) => `${a.name}: ${join(mediaDir(p), a.file)}`).join('\n')
    const common = [
      '--json',
      '--skip-git-repo-check',
      '-c',
      'approval_policy="never"',
      '--disable',
      'plugins',
      '--disable',
      'hooks',
      ...(chat.model ? ['-m', chat.model] : []),
      ...images.flatMap((a) => ['-i', join(mediaDir(p), a.file)]),
    ]
    const session = chat.sessions.codex
    const args = session
      ? ['exec', 'resume', ...common, '--', session, prompt]
      : ['exec', ...common, '-s', 'read-only', '-C', cwd, '--', prompt]
    const child = spawnTool('codex', args, cwd)
    child.stdin!.end()
    let stderr = '',
      ended = false,
      failure = ''
    child.stderr!.setEncoding('utf8').on('data', (d) => (stderr = (stderr + d).slice(-4000)))
    createInterface({ input: child.stdout! }).on('line', (line) => {
      let m
      try {
        m = JSON.parse(line)
      } catch {
        return
      }
      if (m.type === 'thread.started' && m.thread_id) chat.sessions.codex = m.thread_id
      else if (m.type === 'item.started' && m.item?.type === 'command_execution')
        activity(p, reply, String(m.item.command ?? '').slice(0, 200))
      else if (m.type === 'item.completed' && m.item?.type === 'agent_message') {
        delta(p, reply, (reply.text.trim() ? '\n\n' : '') + String(m.item.text ?? ''))
      } else if (m.type === 'item.completed' && m.item?.type === 'error' && m.item.severity !== 'warning')
        failure = String(m.item.message ?? '')
      else if (m.type === 'turn.completed') {
        ended = true
        const u = m.usage ?? {}
        reply.usage = { input: u.input_tokens, output: (u.output_tokens ?? 0) + (u.reasoning_output_tokens ?? 0) }
        finish(p, reply, failure || undefined)
      } else if (m.type === 'turn.failed' || m.type === 'error') {
        failure = String(m.error?.message ?? m.message ?? 'Codex 返回错误')
      }
    })
    child.on('error', (e) => finish(p, reply, e.message))
    child.on('close', (code) => {
      if (!ended) {
        if (session && /not found|no session|resume/i.test(stderr + failure)) delete chat.sessions.codex
        finish(p, reply, failure || tail(stderr) || `Codex 已退出（${code}）`)
      }
    })
    return child
  }

  function guard(e: IpcMainInvokeEvent) {
    const win = getWin()
    if (!win || e.sender !== win.webContents || e.senderFrame?.url !== pageUrl) throw Error('窗口无权操作')
  }

  ipcMain.handle('chat', async (e, op: unknown, p: unknown, arg: unknown) => {
    guard(e)
    if (op === 'models') return models()
    if (!valid(p)) throw Error('项目无效')
    if (op === 'usage') return usage(p)
    const body = (arg && typeof arg === 'object' ? arg : {}) as Record<string, unknown>
    switch (op) {
      case 'load':
        return view(p, await load(p))
      case 'send':
        return send(p, body)
      case 'stop': {
        const run = running.get(p)
        if (run) {
          run.stopped = true
          run.child.kill('SIGTERM')
        }
        return null
      }
      case 'model': {
        const chat = await load(p)
        if (body.provider !== 'claude' && body.provider !== 'codex') throw Error('供应商无效')
        if (typeof body.model !== 'string' || body.model.length > 110) throw Error('模型无效')
        chat.provider = body.provider
        chat.model = body.model
        await save(p)
        return view(p, chat)
      }
      case 'reset': {
        if (busy(p)) throw Error('请先停止当前回复')
        const chat = await load(p)
        if (chat.messages.length) {
          await mkdir(root, { recursive: true })
          await writeFile(join(root, `${p}.${Date.now()}.json`), JSON.stringify(chat))
        }
        chat.messages = []
        chat.sessions = {}
        await save(p)
        return view(p, chat)
      }
      case 'media': {
        const name = String(body.file ?? '')
        if (!/^[\w-]+\.[\w]{1,10}$/.test(name)) throw Error('文件无效')
        const chat = await load(p)
        const a = chat.messages.flatMap((m) => m.attachments ?? []).find((x) => x.file === name)
        if (!a) throw Error('文件不存在')
        const buf = await readFile(join(mediaDir(p), name))
        return `data:${a.type};base64,${buf.toString('base64')}`
      }
    }
    throw Error('未知操作')
  })
  return { busy }
}
