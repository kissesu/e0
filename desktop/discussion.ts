// 项目讨论面板：多轮对话、附件、模型选择。对话由本机服务执行，页面只读取和显示。
type ChatProvider = 'claude' | 'codex'
type ChatAttachment = { id: string; name: string; type: string; file: string; size: number }
type ChatMessage = {
  id: string
  role: 'user' | 'assistant'
  text: string
  time: number
  attachments?: ChatAttachment[]
  provider?: ChatProvider
  model?: string
  usage?: { input?: number; output?: number; cost?: number }
  error?: string
  activity?: string[]
  stopped?: boolean
  // 本轮改用新会话等情况的说明。
  notice?: string
  task?: { id: string; n: number; stage: string; start: number }
}
type ChatView = {
  provider: ChatProvider
  model: string
  messages: ChatMessage[]
  running: string | null
  notices: string[]
}
type ChatModels = Record<ChatProvider, { id: string; name: string }[]>
type ChatEvent = {
  // 服务重启时不带项目，当前讨论需要重新读取。
  project?: string
  kind: 'update' | 'usage' | 'reload'
  message?: ChatMessage | null
  running?: string | null
}
type PendingFile = { name: string; type: string; data: string; url: string; size: number }

const chatBridge = (
  window as unknown as {
    e0chat: {
      call: (op: string, project: string, arg?: object) => Promise<unknown>
      onEvent: (fn: (e: ChatEvent) => void) => void
    }
  }
).e0chat
let talk: ChatView | undefined
let chatFor = ''
let chatModels: ChatModels | undefined
let pendingFiles: PendingFile[] = []
// 最近一次更新。发送或整段读取还没返回时，更新可能先到，返回后补上。
let sending = false
let newest: ChatEvent | undefined
const mediaCache = new Map<string, Promise<string>>()

async function openDiscussion() {
  el('sideTitle').textContent = '项目讨论'
  el('exit').hidden = true
  if (mode() !== 'note') await changeMode('note')
  await loadChat()
  textBox.focus()
}
async function loadChat(force = false) {
  const p = project
  if (!p) return
  // 模型列表可能较慢，不挡住对话。没有读到 Codex 时下次再试。
  if (!chatModels?.codex.length)
    void (chatBridge.call('models', 'global') as Promise<ChatModels>)
      .then((models) => {
        chatModels = models
        paintModelPicker()
      })
      .catch(() => {})
  if (force || chatFor !== p || !talk) {
    const seen = newest
    const view = (await chatBridge.call('load', p)) as ChatView
    if (p !== project) return
    talk = view
    chatFor = p
    if (newest !== seen) mergeReply(newest)
  }
  paintChat()
}
function mergeReply(e: ChatEvent | undefined) {
  const m = e?.message
  if (!talk || !m || e.project !== chatFor) return false
  const i = talk.messages.findIndex((x) => x.id === m.id)
  if (i < 0) return false
  talk.messages[i] = m
  talk.running = e.running ?? null
  return true
}
function modelLabel(provider: ChatProvider, id: string) {
  const found = chatModels?.[provider].find((m) => m.id === id)
  return found?.name ?? id
}
// 模型统一用下拉选择：Claude 列表固定，Codex 列表取自本机 Codex。
function paintModels(pick: HTMLSelectElement, provider: string, model: string) {
  pick.replaceChildren()
  if (!chatModels) return
  for (const p of ['claude', 'codex'] as const) {
    const group = document.createElement('optgroup')
    group.label = p === 'claude' ? 'Claude' : 'Codex（ChatGPT）'
    const list = [...chatModels[p]]
    if (provider === p && model && !list.some((m) => m.id === model)) list.unshift({ id: model, name: model })
    if (!list.length) group.append(new Option('未检测到 Codex', '', false, false))
    for (const m of list) group.append(new Option(m.name, p + ':' + m.id))
    pick.append(group)
  }
  pick.value = provider + ':' + model
  if (pick.selectedIndex < 0) pick.selectedIndex = 0
}
async function fillModelSelect(pick: HTMLSelectElement, provider: string, model: string) {
  chatModels ??= (await chatBridge.call('models', 'global')) as ChatModels
  paintModels(pick, provider, model)
}
function pickedModel(pick: HTMLSelectElement) {
  const [provider, ...rest] = pick.value.split(':')
  const model = rest.join(':')
  if (!model) throw Error('请选择模型')
  return { provider, model }
}
function paintModelPicker() {
  if (talk) paintModels(select('chatModel'), talk.provider, talk.model)
}
function paintChat() {
  if (!talk) return
  paintModelPicker()
  const log = el('chatLog')
  log.replaceChildren()
  for (const text of talk.notices) log.append(make('div', text, 'msgNotice'))
  if (!talk.messages.length) {
    const empty = make('div', '', 'chatEmpty')
    const hint = make('p', repositoryHint())
    hint.id = 'chatHint'
    empty.append(make('strong', '和模型讨论这个项目'), hint)
    log.append(empty)
  }
  for (const m of talk.messages) log.append(messageNode(m))
  paintStop()
  log.scrollTop = log.scrollHeight
}
function paintStop() {
  el('chatStop').hidden = mode() !== 'note' || !talk?.running
}
function replaceMessage(m: ChatMessage) {
  const node = el('chatLog').querySelector<HTMLElement>(`[data-id="${m.id}"]`)
  if (!node) return
  const next = messageNode(m)
  // 展开的读取记录在更新后保持展开。
  if (node.querySelector('details')?.open) next.querySelector('details')?.setAttribute('open', '')
  node.replaceWith(next)
}
// 最近一条回复可以转为任务。已经转换的回复始终能打开对应任务。
function taskActions(m: ChatMessage) {
  const row = make('div', '', 'msgActions')
  if (m.role !== 'assistant' || talk?.running === m.id) return row
  const stage = (m.task && tasks.get(m.task.id)?.stage) ?? m.task?.stage
  if (m.task) {
    const { id, n } = m.task
    const open = async () => {
      const t = tasks.get(id)
      if (t) await openCard(t)
      else toast('任务尚未显示，请稍后再试')
    }
    row.append(button('查看任务 ' + numberOf(n), open))
  } else if (m.id === talk?.messages.at(-1)?.id && m.text.trim() && !m.error)
    row.append(button('转为任务', () => convertReply(m, false)))
  else return row
  if (!m.task || (stage === 'ready' && !m.task.start))
    row.append(button('开始做', () => convertReply(m, true), 'primary'))
  row.dataset.stage = stage ?? ''
  return row
}
// 点击即生成任务。「开始做」随后由本机服务准备工作树并执行，不再确认。
async function convertReply(m: ChatMessage, start: boolean) {
  const p = chatFor
  const made = (await chatBridge.call('task', p, { id: m.id, start })) as {
    id: string
    n: number
    reason?: string | null
  }
  if (p !== project) return
  await refresh()
  if (p !== project || !talk || chatFor !== p) return
  // 等待期间可能已经收到新的内容，按编号更新当前这一条。
  const now = talk.messages.find((x) => x.id === m.id)
  if (now) {
    now.task = { id: made.id, n: made.n, stage: 'ready', start: Number(start && !made.reason) }
    replaceMessage(now)
  }
  const name = numberOf(made.n)
  if (!start) toast('已转为任务 ' + name)
  else if (made.reason) toast(name + ' 尚未开始 · ' + made.reason)
  else toast(name + ' 已开始，正在准备工作树')
}
// 任务阶段变化后，讨论里的按钮随之更新。
function paintTaskActions() {
  if (!talk || chatFor !== project) return
  for (const m of talk.messages) {
    if (!m.task) continue
    const row = el('chatLog').querySelector<HTMLElement>(`[data-id="${m.id}"] .msgActions`)
    const next = taskActions(m)
    if (row && row.dataset.stage !== next.dataset.stage) row.replaceWith(next)
  }
}
function messageNode(m: ChatMessage) {
  const node = make('div', '', 'msg ' + m.role)
  node.dataset.id = m.id
  if (m.attachments?.length) {
    const strip = make('div', '', 'msgFiles')
    for (const a of m.attachments) strip.append(attachmentNode(a))
    node.append(strip)
  }
  const body = make('div', '', 'msgBody')
  if (m.role === 'user') body.textContent = m.text
  else renderMarkdown(body, m.text)
  node.append(body)
  if (m.role === 'assistant') {
    const live = talk?.running === m.id
    if (m.activity?.length) {
      const steps = make('details', '', 'msgSteps')
      steps.append(make('summary', `读取了 ${m.activity.length} 处项目内容`))
      for (const a of m.activity) steps.append(make('code', a))
      node.insertBefore(steps, body)
    }
    if (live && !m.text) body.append(make('span', '正在思考…', 'thinking'))
    if (m.notice) node.prepend(make('div', m.notice, 'msgNotice'))
    const meta = make('div', '', 'msgMeta')
    const parts = [modelLabel(m.provider ?? 'claude', m.model ?? '')]
    if (m.stopped) parts.push('已停止')
    meta.textContent = parts.filter(Boolean).join(' · ')
    if (m.error) node.append(chatFailure(m))
    if (!live) node.append(meta)
    const actions = taskActions(m)
    if (actions.childElementCount) node.append(actions)
  }
  return node
}
// 断线和供应商报错都是技术失败，注明来源并可直接重试。附件不保留原数据，须重新添加后发送。
function chatFailure(m: ChatMessage) {
  const box = make('div', '', 'msgError')
  box.append(make('p', '技术失败 · ' + (m.provider === 'codex' ? 'Codex' : 'Claude') + ' · ' + m.error))
  const asked = talk?.messages.at(-1)?.id === m.id ? talk.messages.at(-2) : undefined
  if (asked?.role === 'user' && !asked.attachments?.length && asked.text)
    box.append(button('重试', () => sendChat(asked.text), 'primary'))
  return box
}
function attachmentNode(a: ChatAttachment) {
  if (a.type.startsWith('image/')) {
    const img = document.createElement('img')
    img.alt = a.name
    img.title = a.name
    let url = mediaCache.get(a.file)
    if (!url) {
      url = chatBridge.call('media', chatFor, { file: a.file }) as Promise<string>
      mediaCache.set(a.file, url)
    }
    url
      .then((src) => (img.src = src))
      .catch(() => {
        mediaCache.delete(a.file)
        img.alt = a.name + '（无法读取）'
      })
    return img
  }
  return make('span', '📄 ' + a.name, 'fileChip')
}

// 只渲染常用 Markdown，并全部通过文本节点写入，避免注入页面。
function renderMarkdown(host: HTMLElement, text: string) {
  host.replaceChildren()
  const lines = text.split('\n')
  let list: HTMLElement | null = null
  let para: string[] = []
  const flushPara = () => {
    if (!para.length) return
    const p = make('p')
    inline(p, para.join('\n'))
    host.append(p)
    para = []
  }
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]
    const fence = line.match(/^\s*```(\S*)/)
    if (fence) {
      flushPara()
      list = null
      const code: string[] = []
      while (++i < lines.length && !/^\s*```/.test(lines[i])) code.push(lines[i])
      const pre = make('pre')
      pre.append(make('code', code.join('\n')))
      host.append(pre)
      continue
    }
    const heading = line.match(/^(#{1,4})\s+(.*)/)
    const bullet = line.match(/^\s*(?:[-*•]|(\d+)[.)])\s+(.*)/)
    if (heading) {
      flushPara()
      list = null
      const h = make('h' + Math.min(6, heading[1].length + 2))
      inline(h, heading[2])
      host.append(h)
    } else if (bullet) {
      flushPara()
      const ordered = !!bullet[1]
      if (!list || (list.tagName === 'OL') !== ordered) {
        list = make(ordered ? 'ol' : 'ul')
        if (ordered && bullet[1] !== '1') list.setAttribute('start', bullet[1])
        host.append(list)
      }
      const li = make('li')
      inline(li, bullet[2])
      list.append(li)
    } else if (!line.trim()) {
      flushPara()
      list = null
    } else {
      if (list && /^\s{2,}/.test(line)) {
        inline(list.lastElementChild as HTMLElement, ' ' + line.trim())
        continue
      }
      list = null
      para.push(line)
    }
  }
  flushPara()
}
function inline(host: HTMLElement, text: string) {
  const re = /(`[^`]+`|\*\*[^*]+\*\*|\[[^\]]+\]\([^)]+\))/g
  let last = 0
  for (const m of text.matchAll(re)) {
    if (m.index! > last) host.append(document.createTextNode(text.slice(last, m.index)))
    const t = m[0]
    if (t.startsWith('`')) host.append(make('code', t.slice(1, -1)))
    else if (t.startsWith('**')) host.append(make('strong', t.slice(2, -2)))
    else host.append(make('span', t.replace(/^\[([^\]]+)\]\(([^)]+)\)$/, '$1 ($2)'), 'link'))
    last = m.index! + t.length
  }
  if (last < text.length) host.append(document.createTextNode(text.slice(last)))
}

function projectContext() {
  if (!data) return ''
  const name = select('projects').selectedOptions[0]?.textContent ?? ''
  const list = [...tasks.values()]
    .sort((a, b) => a.n - b.n)
    .slice(0, 60)
    .map((t) => `- ${numberOf(t.n)} ${t.title}（${labels[t.stage] ?? t.stage}）`)
  const prefs = data.memoryPolicy.recall
    ? data.memories.filter((m) => m.kind === 'manual').map((m) => '- ' + m.text)
    : []
  return [
    `项目名称：${name}`,
    list.length ? `任务：\n${list.join('\n')}` : '还没有任务',
    prefs.length ? `用户在本项目记下的偏好（请遵守）：\n${prefs.join('\n')}` : '',
  ]
    .filter(Boolean)
    .join('\n')
}
async function sendChat(text: string) {
  const p = project
  if (!talk || chatFor !== p) await loadChat()
  if (p !== project || !talk || chatFor !== p) return false
  if (talk.running) {
    toast('上一条回复还没结束')
    return false
  }
  if (!text.trim() && !pendingFiles.length) return false
  const files = pendingFiles
  sending = true
  let sent: { user: ChatMessage; reply: ChatMessage }
  try {
    sent = (await chatBridge.call('send', p, {
      text,
      attachments: files.map(({ name, type, data }) => ({ name, type, data })),
      context: projectContext(),
    })) as typeof sent
  } catch (e) {
    // 请求可能已经登记，以服务保存的对话为准。
    if (p === project) await loadChat(true).catch(() => {})
    throw e
  } finally {
    sending = false
  }
  if (p !== project || !talk) return true
  pendingFiles = []
  paintFiles()
  const { user, reply } = sent
  // 发送期间重新读取过对话时，这两条可能已经在列。
  talk.messages = talk.messages.filter((m) => m.id !== user.id && m.id !== reply.id)
  talk.messages.push(user, reply)
  talk.running = reply.id
  mergeReply(newest)
  if (el('desk').dataset.pane !== 'chat') await neural.discuss()
  else paintChat()
  return true
}
chatBridge.onEvent((e) => {
  if (e.kind !== 'update' && (!e.project || e.project === project)) void paintUsage().catch(() => {})
  if (e.kind === 'usage') return
  if (e.kind === 'update' && e.project === project) newest = e
  if (!talk || chatFor !== project || (e.project && e.project !== chatFor)) return
  if (e.kind === 'reload') return void loadChat(true).catch(() => {})
  if (!e.message) return
  const near = isNearBottom()
  if (mergeReply(e)) {
    replaceMessage(e.message)
    paintStop()
    scrollChat(near)
  } else if (!sending) void loadChat(true).catch(() => {})
})
function isNearBottom() {
  const log = el('chatLog')
  return log.scrollHeight - log.scrollTop - log.clientHeight < 80
}
function scrollChat(force: boolean) {
  const log = el('chatLog')
  if (force || isNearBottom()) log.scrollTop = log.scrollHeight
}

// 附件：粘贴、拖入，发送前可移除。
function readFile(f: File) {
  return new Promise<PendingFile>((resolve, reject) => {
    if (f.size > 20 * 1024 * 1024) return reject(Error(`${f.name || '文件'} 超过 20 MB`))
    const r = new FileReader()
    r.onerror = () => reject(Error('读取文件失败'))
    r.onload = () => {
      const url = String(r.result)
      resolve({
        name: f.name || '粘贴的图片',
        type: f.type || 'application/octet-stream',
        data: url.slice(url.indexOf(',') + 1),
        url,
        size: f.size,
      })
    }
    r.readAsDataURL(f)
  })
}
async function addFiles(list: File[]) {
  if (!list.length) return
  if (mode() !== 'note') await changeMode('note')
  if (pendingFiles.length + list.length > 10) throw Error('一次最多附带 10 个文件')
  pendingFiles.push(...(await Promise.all(list.map(readFile))))
  paintFiles()
  textBox.focus()
}
function paintFiles() {
  const tray = el('attachments')
  tray.replaceChildren()
  tray.hidden = !pendingFiles.length || mode() !== 'note'
  pendingFiles.forEach((f, i) => {
    const chip = make('div', '', 'pending')
    if (f.type.startsWith('image/')) {
      const img = document.createElement('img')
      img.src = f.url
      img.alt = f.name
      chip.append(img)
    } else chip.append(make('span', '📄 ' + f.name))
    const x = button(
      '×',
      () => {
        pendingFiles.splice(i, 1)
        paintFiles()
      },
      'remove',
    )
    x.setAttribute('aria-label', '移除 ' + f.name)
    chip.append(x)
    tray.append(chip)
  })
}
textBox.addEventListener(
  'paste',
  (e) => {
    const files = Array.from(e.clipboardData?.files ?? [])
    if (!files.length) return
    e.preventDefault()
    e.stopImmediatePropagation()
    addFiles(files).catch(fail)
  },
  true,
)
const composerBox = el('composer')
composerBox.addEventListener('dragover', (e) => {
  if (!e.dataTransfer?.types.includes('Files')) return
  e.preventDefault()
  composerBox.classList.add('dropping')
})
composerBox.addEventListener('dragleave', () => composerBox.classList.remove('dropping'))
composerBox.addEventListener('drop', (e) => {
  composerBox.classList.remove('dropping')
  const files = Array.from(e.dataTransfer?.files ?? [])
  if (!files.length) return
  e.preventDefault()
  addFiles(files).catch(fail)
})

select('chatModel').onchange = async () => {
  const [provider, ...rest] = select('chatModel').value.split(':')
  const model = rest.join(':')
  if (!model) return paintModelPicker()
  try {
    const keep = talk?.messages
    talk = (await chatBridge.call('model', chatFor, { provider, model })) as ChatView
    if (keep) talk.messages = keep
    paintChat()
  } catch (e) {
    fail(e)
  }
}
el('chatReset').onclick = async () => {
  if (!talk?.messages.length) return
  try {
    talk = (await chatBridge.call('reset', chatFor)) as ChatView
    paintChat()
    textBox.focus()
  } catch (e) {
    fail(e)
  }
}
el('chatStop').onclick = () => chatBridge.call('stop', chatFor).catch(fail)

// 输入框随内容长高，最多约十行。
function fitComposer() {
  textBox.style.height = 'auto'
  textBox.style.height = Math.min(220, Math.max(32, textBox.scrollHeight)) + 'px'
}
textBox.addEventListener('input', fitComposer)
new MutationObserver(fitComposer).observe(textBox, { attributes: true, attributeFilter: ['placeholder'] })
const setValue = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!
Object.defineProperty(textBox, 'value', {
  get: () => setValue.get!.call(textBox),
  set: (v: string) => {
    setValue.set!.call(textBox, v)
    fitComposer()
  },
})

// 侧栏用量：今天、本项目累计、全部项目累计。
type UsageSum = { tokens: number; cost: number; turns: number }
function compact(n: number) {
  if (n >= 1e6) return (n / 1e6).toFixed(n >= 1e7 ? 0 : 1) + 'M'
  if (n >= 1e3) return (n / 1e3).toFixed(n >= 1e4 ? 0 : 1) + 'K'
  return String(n)
}
async function paintUsage() {
  const p = project
  if (!p) return
  const u = (await chatBridge.call('usage', p)) as Record<'today' | 'project' | 'todayAll' | 'all', UsageSum>
  if (p !== project) return
  const box = el('usageBox')
  box.replaceChildren(make('div', '用量', 'usageHead'))
  const row = (label: string, s: UsageSum, strong = false) => {
    const line = make('div', '', 'usageRow' + (strong ? ' main' : ''))
    line.title = `${s.turns} 次回复 · ${s.tokens.toLocaleString()} Token` + (s.cost ? ` · 约 $${s.cost.toFixed(4)}` : '')
    line.append(
      make('span', label),
      make('strong', compact(s.tokens)),
      make('small', s.cost ? '$' + (s.cost < 10 ? s.cost.toFixed(2) : s.cost.toFixed(0)) : ''),
    )
    box.append(line)
  }
  row('今天', u.today, true)
  row('本项目', u.project)
  row('全部项目', u.all)
}
window.addEventListener('focus', () => void paintUsage().catch(() => {}))
