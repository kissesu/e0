// 项目讨论的窗口通道。对话、用量和模型进程都由 e0d 负责，这里只保存附件文件并转发请求。
import { BrowserWindow, ipcMain, IpcMainInvokeEvent } from 'electron'
import { createHash, randomUUID } from 'node:crypto'
import { mkdir, readFile, unlink, writeFile } from 'node:fs/promises'
import { extname, join } from 'node:path'

type Message = { id: string; role: string; text: string }
type View = { messages: Message[]; running: string | null; more: number | null }
type Latest = { message: Message | null; running: string | null }
type Incoming = { name: string; type: string; data: string }
type Saved = { id: string; name: string; type: string; file: string; size: number; digest: string }
type Model = { id: string; name: string }

const CLAUDE_MODELS = [
  { id: 'claude-opus-5-5', name: 'Opus 5.5' },
  { id: 'claude-sonnet-5-5', name: 'Sonnet 5.5' },
  { id: 'claude-haiku-5-5', name: 'Haiku 5.5' },
  { id: 'claude-fable-5-2', name: 'Fable 5.2' },
]
const MAX_FILE = 20 * 1024 * 1024
const sha = (data: Buffer) => createHash('sha256').update(data).digest('hex')

export function installChat(
  getWin: () => BrowserWindow | null,
  dataDir: string,
  pageUrl: string,
  call: (cmd: string, project: string, body: object) => Promise<unknown>,
) {
  const root = join(dataDir, 'chat')
  const starting = new Set<string>()
  const running = new Set<string>()
  // 每个项目同时只读取一次，期间又有变化时再读一次。
  const reading = new Map<string, boolean>()
  let codexModels: Promise<Model[]> | undefined

  const valid = (p: unknown): p is string => typeof p === 'string' && /^[\w-]{1,64}$/.test(p)
  const busy = (p: string) => running.has(p) || starting.has(p)
  function track(p: string, reply: string | null) {
    if (reply) running.add(p)
    else running.delete(p)
  }
  function emit(event: object) {
    const win = getWin()
    if (win && !win.isDestroyed()) win.webContents.send('chat-event', event)
  }

  // e0d 只提示哪些项目有变化，正文在这里读取后交给页面。
  async function refresh(p: string) {
    if (reading.has(p)) {
      reading.set(p, true)
      return
    }
    try {
      do {
        reading.set(p, false)
        const { message, running: reply } = (await call('discussionReply', p, {})) as Latest
        track(p, reply)
        emit({ project: p, kind: 'update', message, running: reply })
        if (!reply) emit({ project: p, kind: 'usage' })
      } while (reading.get(p))
    } catch {
      // 漏掉的内容由页面重新读取整段对话补齐。
      emit({ project: p, kind: 'reload' })
    } finally {
      reading.delete(p)
    }
  }
  function changed(projects: unknown) {
    if (Array.isArray(projects)) for (const p of projects) if (valid(p)) void refresh(p)
  }
  // 服务重启后，未完成的回复已经按收到的内容结束。
  function restarted() {
    running.clear()
    emit({ kind: 'reload' })
  }

  async function load(p: string) {
    const view = (await call('discussion', p, {})) as View
    while (view.more != null) {
      const older = (await call('discussion', p, { before: view.more })) as View
      view.messages.unshift(...older.messages)
      view.more = older.more
    }
    track(p, view.running)
    return view
  }
  async function models() {
    codexModels ??= call('discussionModels', 'global', {}).then(
      (r) => (r as { codex: Model[] }).codex,
      () => [],
    )
    const codex = await codexModels
    if (!codex.length) codexModels = undefined
    return { claude: CLAUDE_MODELS, codex }
  }
  function usage(p: string) {
    const start = new Date()
    start.setHours(0, 0, 0, 0)
    return call('discussionUsage', p, { from: start.getTime() })
  }

  function decode(a: Incoming): { info: Saved; bytes: Buffer } {
    if (typeof a?.data !== 'string' || typeof a.type !== 'string') throw Error('附件无效')
    if (a.type.startsWith('audio/') || a.type.startsWith('video/'))
      throw Error('模型暂不支持音频和视频，请换成图片、PDF 或文本')
    const bytes = Buffer.from(a.data, 'base64')
    if (!bytes.length || bytes.length > MAX_FILE) throw Error('单个附件需小于 20 MB')
    const id = randomUUID()
    const suffix = (s: string) => s.replace(/\W/g, '').slice(0, 9)
    const ext = suffix(extname(String(a.name ?? ''))) || suffix(a.type.split('/')[1] ?? '') || 'bin'
    const name =
      String(a.name ?? '').trim() || '粘贴的' + (a.type.startsWith('image/') ? '图片' : '文件')
    return {
      info: {
        id,
        name: name.slice(0, 120),
        type: a.type,
        file: id + '.' + ext,
        size: bytes.length,
        digest: sha(bytes),
      },
      bytes,
    }
  }
  async function send(p: string, body: Record<string, unknown>) {
    if (busy(p)) throw Error('上一条回复还没结束')
    starting.add(p)
    try {
      // 截断处不留半个表情符号，否则服务无法解析。
      const cut = (v: unknown, max: number) =>
        typeof v === 'string' ? v.slice(0, max).replace(/[\ud800-\udbff]$/, '') : ''
      const text = cut(body.text, 50000)
      const context = cut(body.context, 8000)
      const incoming = (Array.isArray(body.attachments) ? body.attachments : []) as Incoming[]
      if (!text.trim() && !incoming.length) throw Error('消息为空')
      if (incoming.length > 10) throw Error('一次最多附带 10 个文件')
      const saved = incoming.map(decode)
      const place = (file: string) => join(root, p, file)
      if (saved.length) {
        // 服务首次启动要求数据目录为空，确认服务可用后才写附件。
        await call('discussionReply', p, {})
        await mkdir(join(root, p), { recursive: true })
      }
      try {
        for (const { info, bytes } of saved) await writeFile(place(info.file), bytes, { flag: 'wx' })
        const files = saved.map(({ info }) => info)
        const sent = await call('discuss', p, { text, context, files })
        running.add(p)
        // 很快结束的回复可能在此之前已经提示过，再读一次以免一直显示正在回复。
        void refresh(p)
        return sent
      } catch (e) {
        // 超时的请求可能已经登记，只清理服务确认没有登记的附件。
        for (const { info } of saved)
          await call('discussionFile', p, { file: info.file }).catch((why) => {
            if (String(why).includes('文件不存在')) return unlink(place(info.file)).catch(() => {})
          })
        throw e
      }
    } finally {
      starting.delete(p)
    }
  }
  async function media(p: string, file: unknown) {
    const name = String(file ?? '')
    if (!/^[\w-]+\.\w{1,10}$/.test(name)) throw Error('文件无效')
    const known = (await call('discussionFile', p, { file: name })) as {
      type: string
      digest: string | null
    }
    const data = await readFile(join(root, p, name))
    if (known.digest && sha(data) !== known.digest) throw Error('附件内容已变化')
    return `data:${known.type};base64,${data.toString('base64')}`
  }

  function guard(e: IpcMainInvokeEvent) {
    const win = getWin()
    if (!win || e.sender !== win.webContents || e.senderFrame?.url !== pageUrl)
      throw Error('窗口无权操作')
  }

  ipcMain.handle('chat', async (e, op: unknown, p: unknown, arg: unknown) => {
    guard(e)
    if (op === 'models') return models()
    if (!valid(p)) throw Error('项目无效')
    const body = (arg && typeof arg === 'object' ? arg : {}) as Record<string, unknown>
    switch (op) {
      case 'usage':
        return usage(p)
      case 'load':
        return load(p)
      case 'send':
        return send(p, body)
      case 'stop':
        return call('stopDiscussion', p, {})
      case 'model':
        await call('discussionModel', p, { provider: body.provider, model: body.model })
        return load(p)
      case 'reset':
        await call('resetDiscussion', p, {})
        return load(p)
      case 'task':
        return call('discussionTask', p, { id: body.id, start: body.start === true })
      case 'media':
        return media(p, body.file)
    }
    throw Error('未知操作')
  })
  return { busy, changed, restarted }
}
