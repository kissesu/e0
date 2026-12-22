type Bot = {
  id: string
  name: string
  purpose: string
  active: number
  bound: number
  context: string | null
  model: string | null
  provider: string | null
  skill: boolean
}
type Source = { botId: string; id: string; title: string; bot: string }
type Task = {
  discoveries: (Source & {
    vision?: string
    impact: string
    status: string
    history: string[]
    recurrences: string[]
  })[]
  delivery: string | null
  roles: Record<string, 'lead' | 'assist'>
  id: string
  n: number
  rev: number
  title: string
  scope: string
  acceptance: string
  priority: number
  status: string
  stage: string
  managed?: { session: string; id: string; phase: string }
  detail: string
  changed: number
  bot: string | null
  parent: string | null
  deps: string[]
  executor?: { session: string; provider: string }
  attempt: string | null
  candidate: string | null
  exercise: number | null
}
type Feed = {
  source?: RouteSource
  id: string
  type: string
  text: string
  time: number
  target: string
}
type View = {
  reduceMotion?: boolean
  profile: { provider: string | null; model: string | null; rev: number }
  progress?: Pick<Task, 'id' | 'changed' | 'detail'>[]
  partial?: boolean
  cursor: string
  previous: string | null
  receipt: string
  more?: boolean
  reset: boolean
  unchanged?: boolean
  project: string
  feed: Feed[]
  tasks: Task[]
  bots: Bot[]
  proposals: (Source & {
    reason: string
    sample: Layout | null
    sources: (Source & { reason: string })[]
    task: string | null
    rev: number | null
    state: string
  })[]
  goals: { id: string; name: string; status: string }[]
  bot: boolean
  memories: MemoryItem[]
  memoryPolicy: { rev: number; capture: number; recall: number }
  rev: number
  repository?: { path: string; base: string } | null
  capacity: string
  pilot: boolean
  paused: boolean
}
let isolatedWindow = false
type Summary = {
  isolated?: boolean
  projects: { id: string; name: string }[]
  epoch: number
}
type Command =
  | 'installation'
  | 'reserveSubmission'
  | 'ackSubmission'
  | 'edit'
  | 'domain'
  | 'role'
  | 'skill'
  | 'checkAcceptance'
  | 'botModel'
  | 'sessions'
  | 'openSession'
  | 'stagePart'
  | 'queueMessage'
  | 'turnEvents'
  | 'sessionHistory'
  | 'messageReceipt'
  | 'readPart'
  | 'editMessage'
  | 'cancelMessage'
  | 'history'
  | 'ask'
  | 'checkQuota'
  | 'interrupt'
  | 'project'
  | 'watch'
  | 'nextBatch'
  | 'ackBoard'
  | 'projects'
  | 'create'
  | 'read'
  | 'ready'
  | 'reopen'
  | 'note'
  | 'goal'
  | 'reviewGoal'
  | 'revokeGoal'
  | 'remember'
  | 'memoryPolicy'
  | 'memorySearch'
  | 'lesson'
  | 'maintenance'
  | 'correct'
  | 'forget'
  | 'finding'
  | 'vision'
  | 'recurrence'
  | 'adopt'
  | 'dismiss'
  | 'pilot'
  | 'pause'
  | 'bot'
  | 'bindRepository'
  | 'prepareTask'
  | 'reviewTask'
  | 'executeTask'
  | 'run'
  | 'permit'
  | 'approve'
  | 'mergeOnly'
  | 'accept'
  | 'retryCleanup'
  | 'evidence'
  | 'settings'
  | 'accounts'
  | 'cancelAccounts'
  | 'loginCodex'
  | 'rewind'
  | 'setPreference'
  | 'macStatus'
  | 'profile'
  | 'reviseQuestion'
  | 'reject'
  | 'cancel'
  | 'draft'
  | 'saveDraft'
type Desktop = Record<Command, (p: string, v?: object, r?: string) => Promise<unknown>> & {
  onChange(fn: (x: { project?: string; state?: string }) => void): void
}
const bridge = (window as unknown as { rota: Desktop }).rota
const el = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T
const inp = (id: string) => el<HTMLInputElement>(id)
const select = (id: string) => el<HTMLSelectElement>(id)
const textBox = el<HTMLTextAreaElement>('text')
const mode = () => select('mode').value
const make = (tag: string, text = '', cls = '') => {
  const n = document.createElement(tag)
  n.textContent = text
  n.className = cls
  return n
}
function button(s: string, fn: () => unknown, cls = '') {
  const b = document.createElement('button')
  b.textContent = s
  b.className = cls
  b.onclick = async () => {
    b.disabled = true
    try {
      await fn()
    } catch (e) {
      fail(e)
    } finally {
      b.disabled = false
    }
  }
  return b
}
let timeout = 0
function toast(s: string) {
  const n = el('toast')
  n.textContent = s
  n.hidden = false
  clearTimeout(timeout)
  timeout = window.setTimeout(() => (n.hidden = true), 3300)
}
function fail(e: unknown) {
  toast(String(e).split('Error: ').at(-1) ?? '操作未完成')
}
let project = '',
  selected = '',
  data: View | undefined,
  serial = 0
const tasks = new Map<string, Task>()
const labels: Record<string, string> = {
  pending: '待定',
  ready: '待办',
  prepare: '准备工作树',
  workspace: '工作树就绪',
  executing: '受管执行中',
  checking: '独立复核中',
  textTest: '文本测试中',
  tested: '文本测试通过',
  candidate: '候选待复核',
  review: '独立检查',
  test: '测试中',
  permit: '待允许测试',
  approve: '待批准',
  accept: '待签收',
  verify: '核对交付中',
  merge: '正在合入',
  cleanup: '回收中',
  done: '已交付',
  held: '回收待检查',
  isolated: '已隔离，待人工核对',
  failed: '已中止',
  blocked: '前置已重开',
}
const needs = (t: Task) =>
  ['permit', 'tested', 'approve', 'accept', 'failed', 'blocked', 'held', 'isolated'].includes(t.stage)
const running = (t: Task) => ['merging', 'running'].includes(t.status)
const chip = (s: string, tone = '') => make('span', s, 'tag ' + tone)
const numberOf = (n: number) => 'R2-' + String(n).padStart(3, '0')
const waitingDecision = (t: Task) => ['permit', 'tested', 'approve', 'accept'].includes(t.stage)
let readingLog: { generation: number; anchor: ReturnType<typeof feedAnchor> } | undefined
function returnToFeed() {
  const saved = readingLog
  readingLog = undefined
  if (!saved || saved.generation !== serial) return false
  saved.anchor.apply()
  return true
}
function focusRecord(id: string) {
  const item = [...el('feed').querySelectorAll<HTMLElement>('[data-event]')].find(
    (n) => n.dataset.event === id,
  )
  if (!item) return false
  item.tabIndex = -1
  item.focus({ preventScroll: true })
  item.scrollIntoView({ block: 'center' })
  return true
}
async function openCard(t: Task, event?: string, locateDependency = false) {
  if (targeted(mode()) && selected !== t.id && !(await changeMode('task'))) return
  if (tasks.get(t.id) !== t) return
  if (!selected)
    readingLog =
      el('desk').dataset.pane === 'log' ? { generation: serial, anchor: feedAnchor() } : undefined
  selected = t.id
  paintBoard()
  neural.card(locateDependency)
  paintFeed(true)
  if (event) focusRecord(event)
}
function searchBoard(list: Task[], q: string) {
  if (!q) return list.filter((t) => t.status !== 'delivered')
  const exact = /^(?:r2-)?(\d+)$/i.exec(q)
  const rank = (t: Task) => Number(!!exact && t.n === Number(exact[1]))
  return list
    .filter((t) => {
      if (rank(t)) return true
      const str = [
        t.title,
        t.scope,
        t.acceptance,
        t.detail,
        numberOf(t.n),
        labels[t.stage],
        running(t) ? '执行中' : '',
        needs(t) ? '需要处理' : '',
        t.bot ? 'Bot 提案' : '手动建卡',
        t.exercise === null ? '' : t.exercise ? '保护演练' : '布局演练',
        t.priority === 3 ? '紧急' : t.priority === 2 ? '优先' : '',
        ...(data?.bots.filter((b) => t.roles[b.id]).map((b) => b.name) ?? []),
      ]
        .join('')
        .toLowerCase()
      let i = -1
      return Array.from(q.toLowerCase()).every((ch) => (i = str.indexOf(ch, i + 1)) !== -1)
    })
    .sort((a, b) => rank(b) - rank(a))
}

type RouteSource = {
  session: string
  turn: string
  state: string
  role: string
  provider: string
  attempt?: string
}
function phase(t: Task) {
  if (['blocked', 'failed', 'held', 'isolated'].includes(t.stage)) return 'blocked'
  if (waitingDecision(t)) return 'waiting'
  if (['review', 'test', 'verify', 'checking', 'textTest'].includes(t.stage)) return 'review'
  if (t.stage === 'done') return 'done'
  return running(t) ? 'active' : 'idle'
}
const neural = installWorkspace()
function orderedTasks() {
  return Array.from(tasks.values()).sort((a, b) => b.priority - a.priority || a.n - b.n)
}
function paintSearch(list?: Task[]) {
  if (el('desk').dataset.pane !== 'search') return
  const q = inp('search').value.toLowerCase().replace(/\s+/g, '')
  const visible = searchBoard(list ?? orderedTasks(), q)
  const results = el('searchResults')
  results.replaceChildren()
  for (const t of visible) {
    const card = button('', () => openCard(t), 'taskResult' + (t.id === selected ? ' selected' : ''))
    card.dataset.taskIds = t.id
    const top = make('div', '', 'row')
    top.append(
      make('span', numberOf(t.n), 'code'),
      make('div', '', 'spacer'),
      chip(labels[t.stage] ?? t.stage, needs(t) ? 'amber' : t.stage === 'done' ? 'green' : 'blue'),
    )
    const bottom = make('div', '', 'row')
    if (t.bot) bottom.append(chip('Bot 提案', 'green'))
    if (t.exercise !== null) bottom.append(chip(t.exercise ? '保护演练' : '布局演练'))
    if (t.priority > 1) bottom.append(chip(t.priority === 3 ? '紧急' : '优先', 'amber'))
    const group = t.parent && tasks.get(t.parent)
    if (group) bottom.append(chip('父任务 ' + numberOf(group.n)))
    for (const dep of t.deps) {
      const parent = tasks.get(dep)
      if (parent) bottom.append(chip((parent.delivery ? '已满足 ' : '等待 ') + numberOf(parent.n)))
    }
    if (!bottom.children.length) bottom.append(make('span', '手动建卡', 'muted'))
    card.append(top, make('strong', t.title), bottom)
    results.append(card)
  }
  if (!visible.length) {
    const blank = make('div', '', 'blank')
    blank.append(
      make('h3', q ? '没有匹配的任务' : '没有未完成的任务'),
      make('p', '可以搜索任务编号、标题、内容或状态。'),
    )
    results.append(blank)
  }
}
function paintBoard() {
  neural.update()
  const list = orderedTasks()
  paintSearch(list)
  const parent = select('parent')
  const previous = parent.value
  parent.replaceChildren(
    new Option('无父任务', ''),
    ...list.map((t) => new Option(numberOf(t.n) + ' ' + t.title, t.id)),
  )
  if (tasks.has(previous)) parent.value = previous
  const deps = select('depends'),
    old = new Set(Array.from(deps.selectedOptions, (o) => o.value))
  deps.replaceChildren(...list.map((t) => new Option(numberOf(t.n) + ' ' + t.title, t.id)))
  for (const o of Array.from(deps.options)) o.selected = old.has(o.value)
}
async function action(cmd: Command, body: object = {}) {
  const p = project
  await bridge[cmd](p, body)
  if (p === project) await refresh()
}
type Analysis = {
  request: string
  review?: number
  blockedReason?: string | null
  resetAt?: number | null
  delivery: string
  receipt: string
  turn?: string
  messageRev: number
  id: string
  status: string
  question: string
  answer: string
  provider: string
  actual?: string
  requested: string
  rev: number
}
const phases: Record<string, string> = {
  waiting: '等待订阅额度',
  queued: '已入队',
  sending: '正在发送',
  accepted: '接收中',
  completed: '已完成',
  cancelled: '已取消',
  interrupted: '已中断',
}
async function renderHistory(t: Task, host: HTMLElement, before?: string) {
  const origin = project
  const entries = (await bridge.history(origin, { id: t.id, before })) as Analysis[]
  if (!host.isConnected || selected !== t.id || origin !== project) return
  const restore = feedAnchor()
  const fragment = document.createDocumentFragment()
  for (const a of entries) {
    const panel = make('article')
    panel.dataset.event = 'analysis-' + a.id
    const previous = host.querySelector<HTMLElement>('[data-event="analysis-' + a.id + '"]')
    const answer = make('p', a.answer, 'answer')
    answer.hidden = !!previous?.querySelector<HTMLElement>('.answer')?.hidden
    panel.append(
      make(
        'small',
        (a.review ? '独立复核 · ' : '') +
          a.provider +
          ' · ' +
          (a.actual || '请求 ' + a.requested + '（未核实）') +
          ' · ' +
          phases[a.status],
      ),
      make('h3', a.question),
      answer,
    )
    if (a.answer) {
      const toggle = button(answer.hidden ? '展开回复' : '收起回复', () => {
        const position = feedAnchor()
        answer.hidden = !answer.hidden
        toggle.textContent = answer.hidden ? '展开回复' : '收起回复'
        position.apply()
      })
      panel.insertBefore(toggle, answer)
    }
    if (a.status === 'waiting' && a.resetAt) {
      panel.append(
        make(
          'p',
          '预计恢复 ' +
            new Date(a.resetAt).toLocaleString() +
            '。到时自动核验，原授权到期后需重新确认。',
        ),
        button('立即核验，符合条件时继续发送', () => {
          if (origin === project && selected === t.id && panel.isConnected)
            return action('checkQuota', { id: a.id, request: a.request, resetAt: a.resetAt })
        }),
        button(
          '取消等待',
          () => {
            if (origin === project && selected === t.id && panel.isConnected)
              return action('interrupt', { id: a.id })
          },
          'danger',
        ),
      )
    }
    if ((a.delivery === 'cancelled' || a.status === 'waiting') && a.blockedReason) {
      panel.append(
        make('p', a.blockedReason),
        button('打开账号与额度设置', () => {
          if (origin === project && panel.isConnected) el('openPrefs').click()
        }),
      )
    }
    if (a.delivery === 'unknown' || (a.delivery === 'accepted' && a.status === 'interrupted'))
      panel.append(make('p', '送达结果未知，请先核对回执，系统不会重发。'))
    if (a.receipt)
      panel.append(make('small', '入队收据 ' + a.receipt + (a.turn ? ' · 已接收回合 ' + a.turn : '')))
    if (a.messageRev > 1 && a.request) {
      let revision = a.messageRev - 1
      const older = button('查看上一版问题', async () => {
        const [prior] = (await bridge.history(origin, {
          id: t.id,
          request: a.request,
          messageRev: revision,
        })) as Analysis[]
        if (!panel.isConnected || origin !== project || selected !== t.id) return
        panel.append(make('p', prior ? '修订 ' + revision + ' · ' + prior.question : '该版本未保留原文'))
        if (--revision === 0 || !prior) older.remove()
      })
      panel.append(older)
    }
    if (!a.review && a.status === 'queued')
      panel.append(button('编辑排队问题', () => editQuestion(t, a)))
    if (!a.review && ['queued', 'sending', 'accepted'].includes(a.status))
      panel.append(button('取消分析', () => action('interrupt', { id: a.id }), 'danger'))
    if (!a.review && (a.status === 'interrupted' || a.status === 'cancelled'))
      panel.append(
        make(
          'p',
          '请核对活动记录、授权、独立凭据及准确模型 ID。若可能已发送，先向供应商核对结果。取回后可修改并重新确认发送。',
        ),
        button('取回问题', async () => {
          if (!(await changeMode('ask'))) return
          if (origin !== project || selected !== t.id || draftKey !== 'ask-' + t.id || mode() !== 'ask')
            return
          textBox.value = a.question
          inp('model').value = a.requested
          select('provider').value = a.provider
          await save()
        }),
      )
    previous?.remove()
    fragment.append(panel)
  }
  if (before) host.append(fragment)
  else host.prepend(fragment)
  if (before && entries.length < 12) host.dataset.end = 'yes'
  if (
    entries.length === 12 &&
    !host.dataset.end &&
    (before || (!host.dataset.paging && !host.querySelector('[data-more]')))
  ) {
    const more = button('查看更早的分析', async () => {
      host.dataset.paging = 'yes'
      try {
        await renderHistory(t, host, more.dataset.before)
        more.remove()
      } finally {
        delete host.dataset.paging
      }
    })
    more.dataset.before = entries[entries.length - 1].id
    more.dataset.more = 'yes'
    host.append(more)
  }
  restore.apply()
}
// 滚动位置可能按设备像素取整，连续插入时补回上次未滚动的余量。
let feedRounding: { top: number; remainder: number } | undefined
function feedAnchor() {
  const feed = el('feed'),
    top = feed.scrollTop,
    edge = feed.getBoundingClientRect().top
  const anchor =
    top > 0
      ? Array.from(feed.querySelectorAll<HTMLElement>('[data-event]')).find(
          (x) => x.getBoundingClientRect().bottom > edge,
        )
      : undefined
  const id = anchor?.dataset.event
  const remainder = feedRounding?.top === top ? feedRounding.remainder : 0
  const offset = (anchor?.getBoundingClientRect().top ?? edge) - edge - remainder
  return {
    id,
    apply() {
      feedRounding = undefined
      feed.scrollTop = top
      if (!id) return
      const same = feed.querySelector('[data-event="' + id + '"]')
      if (!same) return
      const target =
        feed.scrollTop + same.getBoundingClientRect().top - feed.getBoundingClientRect().top - offset
      feed.scrollTop = target
      const actual = feed.scrollTop
      if (Math.abs(target - actual) <= 1) feedRounding = { top: actual, remainder: target - actual }
    },
  }
}
function mergeFeed(batch: Feed[], old: Feed[], anchor?: string) {
  const seen = new Set<string>()
  const merged = batch.concat(old).filter((x) => {
    if (seen.has(x.id)) return false
    seen.add(x.id)
    return true
  })
  const index = merged.findIndex((x) => x.id === anchor)
  // 限定实时窗口，同时保留阅读中的旧页及其下方内容。
  if (index >= 200) return merged.slice(0, 100).concat(merged.slice(index - 50, index + 100))
  return merged.slice(0, 300)
}
// 流式批次复用已读页。一次只拉取一份最新正文，期间到达的更新再合并读取。
async function refreshHistory(t: Task, host: HTMLElement) {
  if (host.dataset.loading) {
    host.dataset.pending = 'yes'
    return
  }
  host.querySelector?.('[data-history-retry]')?.remove()
  host.dataset.loading = 'yes'
  try {
    do {
      delete host.dataset.pending
      await renderHistory(t, host)
    } while (host.isConnected && host.dataset.pending)
  } catch (error) {
    if (host.isConnected) {
      const generation = serial
      const retry = button('重新读取会话', () => {
        if (generation !== serial || !host.isConnected || selected !== t.id || !tasks.has(t.id)) return
        retry.remove()
        return refreshHistory(t, host)
      })
      retry.dataset.historyRetry = 'yes'
      host.append(retry)
      fail(error)
    }
  } finally {
    delete host.dataset.loading
  }
}
type ManagedFact = {
  seq: number
  event: { kind: string; turn?: string; text?: string; tool?: string; call?: string; state?: string }
}
function managedReader(target: NonNullable<Task['managed']>) {
  const key = JSON.stringify([serial, project, target])
  if (activeReader?.key === key) {
    activeReader.refresh()
    return activeReader.host
  }
  const p = project,
    g = serial,
    host = make('section'),
    status = make('small', '正在补读受管回合'),
    body = make('p'),
    tools = make('div')
  let after = 0,
    running = false,
    again = false,
    turn: string | undefined
  const valid = () => g === serial && project === p && host.isConnected && activeReader?.host === host
  async function refresh() {
    if (running) {
      again = true
      return
    }
    running = true
    try {
      do {
        again = false
        const page = (await bridge.turnEvents(p, { ...target, after })) as ManagedFact[]
        if (!valid()) return
        for (const { seq, event: e } of page) {
          if (seq !== after + 1 || (turn && e.turn !== turn)) throw Error('回合不符或分片缺失')
          if (e.kind === 'accepted') turn = e.turn
          if (e.kind === 'tool') tools.append(make('p', e.tool + ' · ' + e.call + ' · ' + e.state))
          if (e.kind === 'delta') body.textContent += e.text ?? ''
          if (e.kind === 'final') body.textContent = e.text ?? ''
          status.textContent =
            e.kind === 'final'
              ? '终稿已提交'
              : ['unknown', 'interrupted', 'stopped'].includes(e.kind)
                ? '待核对，禁止重发'
                : '受管回合 · ' + (turn ?? '正在交接')
          after = seq
        }
        if (page.length === 40) again = true
      } while (again)
      if (['unknown', 'reconciling'].includes(target.phase)) status.textContent = '待核对，禁止重发'
      else if (!after) status.textContent = '等待交接回执'
    } catch (error) {
      if (valid()) status.textContent = String(error)
    } finally {
      running = false
    }
  }
  host.append(status, tools, body, button('补读回执', refresh))
  activeReader = { key, host, refresh }
  void refresh()
  return host
}
let activeReader: { key: string; host: HTMLElement; refresh: () => Promise<void> } | undefined
function paintFeed(reset = false) {
  if (!data) return
  const feed = el('feed'),
    anchor = feedAnchor()
  const t = tasks.get(selected)
  el('askOption').hidden = !t
  el('executeOption').hidden = !isolatedWindow || t?.stage !== 'workspace'
  el('exit').hidden = !t
  el('sideTitle').textContent = t ? numberOf(t.n) : '实时动态'
  const existing = !reset && t ? feed.querySelector<HTMLElement>('.thread') : null
  const expanded = !reset ? feed.querySelector?.<HTMLDetailsElement>('details[data-trace]') : null
  feed.replaceChildren()
  if (t) {
    const panel = make('article'),
      controls = make('div', '', 'row')
    const body = { id: t.id, rev: t.rev, attempt: t.attempt, candidate: t.candidate }
    const op = (label: string, cmd: Command, cls = 'primary') =>
      button(
        label,
        async () => {
          await action(cmd, body)
        },
        cls,
      )
    panel.append(chip(labels[t.stage] ?? t.status), make('h3', t.title), make('p', t.detail))
    // 只沿硬依赖追溯。交付是否有效由业务库确认，分组与任务状态均不能代替。
    const { upstream, downstream, roots, waiting } = dependencyTrace(tasks, t.id)
    if (upstream.size || downstream.size) {
      const box = document.createElement('details')
      box.dataset.trace = t.id
      box.open = expanded?.dataset.trace === t.id && expanded.open
      const count = [...downstream].filter((id) => tasks.get(id)?.deps.includes(t.id)).length
      box.append(make('summary', '交付依赖 · ' + t.deps.length + ' 个前置 · ' + count + ' 个直接下游'))
      panel.append(
        make('small', '阻塞源 ' + roots.size + ' · 影响 ' + downstream.size + ' 个下游（含间接）'),
      )
      for (const id of [...upstream, ...downstream]) {
        const target = tasks.get(id)
        if (!target) {
          box.append(make('p', '前置任务暂不可见，等待核验'))
          continue
        }
        const state = roots.has(id)
          ? '阻塞源'
          : upstream.has(id)
            ? waiting.has(id)
              ? '等待前置'
              : '已满足'
            : target.deps.includes(t.id)
              ? '直接下游'
              : '间接下游'
        const failed = phase(target) === 'blocked' || (target.status === 'delivered' && !target.delivery)
        const evidence = target.delivery ? ' · 交付 ' + target.delivery : ''
        const link = button(
          state +
            ' · ' +
            numberOf(target.n) +
            ' ' +
            target.title +
            ' · 修订 ' +
            target.rev +
            ' · ' +
            (labels[target.stage] ?? target.stage) +
            (failed ? ' · 失败或阻塞' : '') +
            evidence,
          () => openCard(target, undefined, true),
        )
        link.classList.toggle('traceFailed', failed && !target.delivery)
        box.append(link)
      }
      panel.append(box)
    }
    for (const x of data.bots) {
      const role = t.roles[x.id]
      if (!x.active && !role) continue
      const row = make('div', '', 'row')
      const target = { id: t.id, rev: t.rev, bot: x.id, context: x.context }
      row.append(
        make(
          'small',
          x.name +
            ' · ' +
            (role === 'lead' ? '主责' : role ? '协作' : '未指派') +
            (x.active ? '' : ' · 已暂停'),
        ),
      )
      if (x.active) {
        if (role !== 'lead')
          row.append(button('设为主责', () => action('role', { ...target, role: 'lead' })))
        if (role !== 'assist')
          row.append(button('设为协作', () => action('role', { ...target, role: 'assist' })))
        if (x.skill) row.append(button('检查验收条件', () => action('checkAcceptance', target)))
      }
      if (role) row.append(button('解除责任', () => action('role', { ...target, role: 'none' })))
      panel.append(row)
    }
    if (t.exercise !== null) panel.append(make('p', '演练只检查内置布局样例，不执行标题中的指令。'))
    if (['pending', 'ready'].includes(t.status)) controls.append(button('修改任务', () => edit(t)))
    if (isolatedWindow && !data.paused)
      controls.append(
        button('授权验证隔离样例画面', () => action('vision', { ...body, delivery: t.delivery })),
      )
    for (const source of t.discoveries ?? []) {
      panel.append(make('p', source.bot + ' · ' + source.title + ' · ' + source.impact))
      if (source.vision) panel.append(make('small', source.vision))
      for (const record of source.recurrences) panel.append(make('small', record))
      if (t.delivery && source.status === 'linked') {
        const version = document.createElement('input')
        version.placeholder = '模拟复发版本'
        panel.append(
          version,
          button('仅记录模拟复发', () =>
            action('recurrence', {
              id: t.id,
              proposal: source.id,
              delivery: t.delivery,
              version: version.value,
            }),
          ),
        )
      }
    }
    if (t.exercise === null && data.repository)
      panel.append(make('p', data.repository.path + ' · ' + data.repository.base))
    if (t.scope) panel.append(make('p', t.scope))
    if (t.acceptance) panel.append(make('p', '验收条件 · ' + t.acceptance))
    if (t.status === 'pending') controls.append(op('列为待办', 'ready'))
    if (t.status === 'ready') {
      if (t.exercise !== null) controls.append(op('开始演练', 'run'))
      else if (isolatedWindow && data.repository) {
        controls.append(button('准备独占工作树', () => action('prepareTask', { id: t.id, rev: t.rev })))
      } else if (isolatedWindow) {
        const path = document.createElement('input')
        path.placeholder = 'TMPDIR 内临时 Git 仓库的规范绝对路径'
        panel.append(
          path,
          button('绑定项目仓库与基线', () => action('bindRepository', { path: path.value })),
        )
      } else panel.append(make('p', '普通任务可规划和跟踪。'))
    }
    let execute: ((extra: object) => Promise<void>) | undefined
    if (isolatedWindow && t.stage === 'workspace') {
      const provider = document.createElement('select')
      for (const value of ['codex', 'claude']) provider.add(new Option(value, value))
      provider.value = data.profile.provider ?? 'codex'
      const model = document.createElement('input')
      model.placeholder = '单卡执行模型，留空采用项目设置'
      const target = { id: t.id, rev: t.rev, attempt: t.attempt }
      panel.append(
        make(
          'p',
          '项目默认 · ' +
            (data.profile.model ? data.profile.provider + ' / ' + data.profile.model : '未设置') +
            '。仅向范围指定的根目录 .txt 或 .md 文件追加文字。',
        ),
        provider,
        model,
      )
      execute = async (extra) => {
        const chosen =
          mode() === 'executeTask' && selected === t.id && draftKey === 'run-' + t.attempt
            ? citation
            : undefined
        await action('executeTask', {
          ...target,
          ...(chosen ? { citation: chosen } : {}),
          ...extra,
          ...(model.value.trim() ? { provider: provider.value, model: model.value.trim() } : {}),
        })
        if (chosen && chosen === citation) selectCitation()
      }
      controls.append(
        button('确认受管执行', () => execute!({})),
        button('在底部补充执行要求', () => changeMode('executeTask')),
      )
    }
    if (isolatedWindow && t.stage === 'candidate') {
      const provider = document.createElement('select')
      for (const value of ['codex', 'claude']) provider.add(new Option(value, value))
      const model = document.createElement('input')
      model.placeholder = '独立复核模型，不能与执行模型相同'
      panel.append(make('p', '独立复核设置 · 将发送任务和追加差异'), provider, model)
      controls.append(
        button('确认独立复核', () =>
          action('reviewTask', { ...body, provider: provider.value, model: model.value.trim() }),
        ),
      )
    }
    if (t.stage === 'permit') controls.append(op('仅允许测试', 'permit'))
    if (t.stage === 'tested')
      controls.append(op('批准合入与签收', 'approve'), op('仅合入', 'mergeOnly', ''))
    if (t.stage === 'approve')
      controls.append(op('批准样例合入与签收', 'approve'), op('仅合入', 'mergeOnly', ''))
    if (t.stage === 'accept') controls.append(op('核对并签收', 'accept'))
    if (t.stage === 'held') controls.append(op('重新检查回收', 'retryCleanup'))
    if (['permit', 'approve', 'tested'].includes(t.stage)) controls.append(op('退回', 'reject', ''))
    else if (t.status === 'running') {
      if (['workspace', 'candidate'].includes(t.stage))
        panel.append(
          make(
            'p',
            '准备后 30 分钟内有效，暂停项目或切换自主运行也会使其失效。取消会保留工作树和候选，重开后使用新工作树，并计入返工次数。',
          ),
        )
      const cancelLabels: Record<string, string> = {
        workspace: '取消本次准备',
        candidate: '取消此候选',
        checking: '取消复核',
        textTest: '取消测试',
        executing: '取消执行',
      }
      const label = cancelLabels[t.stage] ?? (t.exercise === null ? '取消准备' : '取消演练')
      controls.append(op(label, 'cancel', 'danger'))
    }
    if (t.stage === 'failed') controls.append(op('重开修订并重新验证', 'reopen', ''))
    if (['done', 'blocked'].includes(t.stage)) controls.append(op('重开修订', 'reopen', ''))
    controls.append(
      button('分析任务', async () => {
        if (!(await changeMode('ask'))) return
        if (!textBox.value) {
          textBox.value = '请分析这项任务的边界和验收条件。\n' + t.title
          await save()
        }
      }),
    )
    if (isolatedWindow) controls.append(button('混合消息演练', () => composeFixture(t, [], execute)))
    const thread = existing ?? make('div', '', 'thread')
    panel.append(controls)
    if (isolatedWindow && t.managed) panel.append(managedReader(t.managed))
    if (
      t.exercise === null &&
      [
        'executing',
        'candidate',
        'isolated',
        'checking',
        'permit',
        'textTest',
        'tested',
        'merge',
        'accept',
        'verify',
        'cleanup',
        'held',
        'done',
        'failed',
      ].includes(t.stage)
    )
      panel.append(evidence(t))
    if (t.exercise !== null && (t.rev > 1 || (t.stage !== 'pending' && t.stage !== 'ready')))
      panel.append(evidence(t))
    feed.append(panel, thread)
    void refreshHistory(t, thread)
  } else {
    for (const x of data.proposals) {
      const panel = make('article', '', 'suggest'),
        buttons = make('div', '', 'row')
      panel.dataset.event = 'proposal-' + x.id
      const change = (op: string, extra: object = {}) => action('finding', { id: x.id, op, ...extra })
      panel.append(
        make('small', x.bot + (x.task ? ' · 建议关联' : ' · 建议建卡')),
        make('h3', x.title),
        make('p', x.reason),
      )
      for (const source of x.sources) {
        panel.append(
          make('p', source.bot + ' · ' + source.title + ' · ' + source.reason),
          button('拆开此来源', () => action('finding', { op: 'split', id: source.id })),
        )
      }
      if (x.state === 'deferred') {
        buttons.append(button('恢复暂缓提案', () => change('resume')))
      } else {
        if (x.task) {
          const card = tasks.get(x.task)
          if (card && card.rev === x.rev) {
            panel.append(
              button(numberOf(card.n) + ' · ' + card.title + ' · 修订 ' + x.rev, () => openCard(card)),
            )
            buttons.append(button('确认关联', () => action('adopt', { id: x.id }), 'primary'))
          } else panel.append(make('p', '关联提案已过期，请重新选择原卡'))
        } else {
          buttons.append(button('采用', () => action('adopt', { id: x.id }), 'primary'))
          if (x.sample) {
            panel.append(diagram(x.sample, '发现遮挡'))
            buttons.prepend(
              button('采用为布局演练', () => action('adopt', { id: x.id, exercise: true })),
            )
          }
        }
        if (tasks.size) {
          const picker = document.createElement('select')
          picker.add(new Option('选择已有卡片', ''))
          for (const card of tasks.values())
            picker.add(new Option(numberOf(card.n) + ' · ' + card.title, card.id))
          panel.append(
            picker,
            button('核对关联', () => {
              const card = tasks.get(picker.value)
              if (card) return change('link', { task: card.id, rev: card.rev })
            }),
          )
        }
        if (!x.task && !x.sources.length) {
          const others = data.proposals.filter((y) => y.id !== x.id && y.state === 'open')
          if (others.length) {
            const picker = document.createElement('select')
            picker.add(new Option('选择同因提案', ''))
            for (const y of others) picker.add(new Option(y.bot + ' · ' + y.title, y.id))
            panel.append(
              picker,
              button('归并到所选提案', () => picker.value && change('merge', { into: picker.value })),
            )
          }
        }
        buttons.append(
          button('暂缓', () => change('defer')),
          button('忽略', () => action('dismiss', { id: x.id })),
        )
      }
      panel.append(buttons)
      feed.append(panel)
    }
  }
  for (const x of data.feed) {
    const targets = tasks.has(x.target)
      ? [x.target]
      : ['proposal', 'linked', 'verified', 'finding', 'vision', 'recurrence'].includes(x.type)
        ? [...tasks.values()]
            .filter((c) => c.discoveries?.some((d) => d.history.includes(x.target)))
            .map((c) => c.id)
        : []
    if (t && !targets.includes(t.id)) continue
    const a = make('article'),
      line = make('div', '', 'row'),
      card = t ?? (targets.length === 1 ? tasks.get(targets[0]) : undefined)
    if (targets.length) a.dataset.taskIds = targets.join(' ')
    line.append(
      make('small', card ? numberOf(card.n) : x.type === 'note' ? '项目讨论' : '项目动态'),
      make('div', '', 'spacer'),
      make('time', new Date(x.time).toLocaleTimeString('zh-CN', { hour12: false })),
    )
    a.dataset.event = String(x.id)
    if (x.source)
      line.append(
        make('small', x.source.provider + ' · 会话 ' + x.source.session + ' · 回合 ' + x.source.turn),
      )
    a.append(line, make('p', x.text))
    if (t) {
      const source = x.source
      if (source?.role === 'analysis') {
        a.append(
          button('定位本轮分析', () => {
            if (!focusRecord('analysis-' + source.turn)) toast('本轮尚未显示，请在原卡查看更早的分析')
          }),
        )
      }
      a.append(
        button('任务操作', () => {
          feed.scrollTop = 0
        }),
      )
    }
    if (card && !t && card.id !== x.target && x.type === 'proposal') {
      const source = card.discoveries.find((d) => d.history.includes(x.target))
      a.append(make('p', card.delivery ? '原卡已交付 · ' + card.delivery : '原卡进展 · ' + card.detail))
      for (const record of source?.recurrences ?? []) a.append(make('small', record))
    }
    if (!t && x.type === 'proposal') {
      const proposal = data.proposals.find(
        (p) => p.id === x.target || p.sources.some((s) => s.id === x.target),
      )
      if (proposal) a.append(button('查看提案', () => focusRecord('proposal-' + proposal.id)))
    }
    if (!t)
      for (const id of targets) {
        const owner = tasks.get(id)!
        a.append(
          button(
            id === x.target || targets.length > 1 ? '查看原卡 · ' + numberOf(owner.n) : '查看原卡',
            () => openCard(owner, x.id),
          ),
        )
      }
    if (x.type === 'note') {
      const evidence = make('small')
      a.append(
        button('查看本轮引用', async () => {
          const found = (await bridge.memorySearch(project, { note: x.target })) as MemoryItem[]
          if (a.isConnected)
            evidence.textContent = found.length
              ? '本人指定 · ' + found[0].id + ' · ' + found[0].text
              : '无可用引用'
        }),
        evidence,
      )
    }
    feed.append(a)
  }
  if (reset) {
    feedRounding = undefined
    feed.scrollTop = 0
  } else anchor.apply()
}
type MemoryItem = {
  id: string
  kind: 'manual' | 'note'
  text: string
  created: number
  policy: number
  access: string
  rev: number
}
let citation: Pick<MemoryItem, 'id' | 'kind' | 'rev' | 'policy' | 'access'> | undefined
function selectCitation(item?: MemoryItem) {
  const host = el('citation')
  host.hidden = !item
  host.replaceChildren()
  citation = undefined
  if (item) {
    const { id, kind, rev, policy, access } = item
    citation = { id, kind, rev, policy, access }
    host.append(
      make(
        'small',
        (mode() === 'executeTask' ? '仅本次执行发送 · ' : '本轮讨论引用 · ') + item.text.slice(0, 50),
      ),
      button('本次不用', () => selectCitation()),
    )
  }
}
function memoryPanel(host: HTMLElement, d: View) {
  const settings = d.memoryPolicy
  if (
    citation &&
    (citation.policy !== settings.rev ||
      (citation.kind === 'manual' && !d.memories.some((m) => m.id === citation?.id)) ||
      d.feed.some((x) => x.type === 'forget' && x.target === citation?.id))
  )
    selectCitation()
  host.append(make('h3', '项目偏好与原话'))
  for (const setting of ['capture', 'recall'] as const) {
    const enabled = !!settings[setting]
    host.append(
      button((enabled ? '关闭' : '开启') + (setting === 'capture' ? '收录' : '检索'), () =>
        action('memoryPolicy', { setting, enabled: !enabled, rev: settings.rev }),
      ),
    )
  }
  if (!settings.recall) {
    host.append(make('p', '检索已关闭，讨论不会引用记忆'))
    return
  }
  if (settings.capture) host.append(button('记住偏好', () => changeMode('remember')))
  const query = document.createElement('input'),
    results = make('div')
  query.placeholder = '关键词或来源编号'
  query.maxLength = 150
  function show(items: MemoryItem[]) {
    results.replaceChildren()
    if (!items.length) results.append(make('p', '无匹配'))
    for (const item of items) {
      const entry = make('details'),
        manual = item.kind === 'manual'
      entry.append(
        make('summary', item.text),
        make(
          'small',
          '本人 · 本项目 · ' +
            (manual ? '手动偏好' : '讨论原话') +
            ' · ' +
            new Date(item.created).toLocaleString() +
            ' · ' +
            item.id,
        ),
      )
      entry.append(
        button('本轮讨论引用', async () => {
          await changeMode('note')
          if (entry.isConnected && project === d.project && mode() === 'note') selectCitation(item)
        }),
      )
      if (isolatedWindow) {
        entry.append(
          button('仅本次执行引用', async () => {
            const attempt = tasks.get(selected)?.attempt
            if (!(await changeMode('executeTask'))) return
            if (
              entry.isConnected &&
              project === d.project &&
              mode() === 'executeTask' &&
              attempt &&
              tasks.get(selected)?.attempt === attempt
            )
              selectCitation(item)
          }),
        )
      }
      if (manual && settings.capture) {
        const replacement = document.createElement('textarea')
        replacement.value = item.text
        replacement.maxLength = 150
        replacement.setAttribute('aria-label', '纠正偏好')
        entry.append(
          replacement,
          button('纠正', () => action('correct', { id: item.id, text: replacement.value })),
        )
      }
      entry.append(
        button(manual ? '遗忘偏好' : '遗忘原话（保留动态）', () =>
          action('forget', { id: item.id, kind: item.kind }),
        ),
      )
      results.append(entry)
    }
  }
  async function lessons() {
    const g = ++generation
    const view = (await bridge.memorySearch(d.project, { kind: 'lesson' })) as {
      behind: boolean
      scheduled: boolean
      shared: string | null
      local: {
        id: string
        head: string
        source: string
        text: string
        verified: number | null
        domain: string | null
        exports: { id: string; target: string }[]
      }[]
    }
    if (g !== generation || !results.isConnected || project !== d.project) return
    results.replaceChildren()
    const maintain = async (op: string) => {
      if (project !== d.project) return
      await bridge.maintenance(d.project, { op })
      if (results.isConnected && g === generation) await lessons()
    }
    results.append(
      button('立即整理', () => maintain('organize')),
      button(view.scheduled ? '暂停每小时整理' : '开启每小时整理', () =>
        maintain(view.scheduled ? 'stop' : 'start'),
      ),
      button('重建索引', () => maintain('rebuild')),
    )
    results.append(make('small', view.behind ? '讨论索引落后，整理时会核对新增原话' : '讨论索引已同步'))
    if (view.shared) results.append(make('p', '共享方法 · ' + view.shared))
    if (!view.local.length) results.append(make('p', '暂无本项目经验'))
    for (const item of view.local) {
      const change = async (op: string, target?: string) => {
        if (project !== d.project || !results.isConnected || g !== generation) return
        await action('lesson', { op, id: item.id, head: item.head, ...(target ? { target } : {}) })
      }
      const entry = make('details')
      entry.append(
        make(
          'summary',
          (item.verified ? (d.bots.find((x) => x.id === item.domain)?.name ?? '映射已失效') : '待核实') +
            ' · ' +
            item.text,
        ),
        make(
          'small',
          '本人讨论 ' +
            item.source +
            (item.verified ? ' · 核实于 ' + new Date(item.verified).toLocaleString() : ''),
        ),
      )
      if (!item.verified) entry.append(button('核实经验', () => change('verify')))
      else {
        if (item.domain && d.bots.some((x) => x.active && x.id === item.domain)) {
          for (const bot of d.bots.filter(
            (x) => x.active && (x.id === 'general') !== (item.domain === 'general'),
          )) {
            entry.append(
              button((bot.id === 'general' ? '合回' : '拆至') + bot.name, () => change('move', bot.id)),
            )
          }
        }
        if (item.head !== item.id) entry.append(button('撤回本次拆合', () => change('undo')))
        for (const option of select('projects').options) {
          if (item.domain && option.value && option.value !== d.project)
            entry.append(button('预览分享方法至 ' + option.text, () => change('share', option.value)))
        }
        for (const share of item.exports)
          entry.append(button('撤回分享 · ' + share.target, () => change('unshare', share.id)))
      }
      entry.append(button('撤回经验', () => change('withdraw')))
      results.append(entry)
    }
  }
  let generation = 0
  async function search(kind: string) {
    const g = ++generation
    const found = (await bridge.memorySearch(d.project, { kind, query: query.value })) as MemoryItem[]
    if (g === generation && results.isConnected) show(found)
  }
  host.append(
    make('p', '实时检索本项目已收录内容，最多显示 100 条'),
    query,
    button('搜偏好', () => search('manual')),
    button('搜原话', () => search('note')),
    button('经验与整理', lessons),
    results,
  )
  show(d.memories)
}
function paint() {
  if (!data) return
  const d = data
  updateProgress()
  el('capacity').textContent = d.capacity
  el('pilot').textContent = d.pilot ? '停止自主运行' : '开启自主运行'
  el('pilot').className = d.pilot ? 'danger' : 'primary'
  el('pause').textContent = d.paused ? '恢复项目' : '暂停项目'
  const bot = make('div'),
    memory = make('div')
  bot.id = 'botControls'
  memory.id = 'memoryControls'
  el('bot').replaceChildren(bot, memory)
  bot.replaceChildren(make('h3', '领域 Bot'))
  const owner = select('owner'),
    previous = owner.value
  owner.replaceChildren()
  for (const x of d.bots) {
    const general = x.id === 'general'
    if (x.active) owner.append(new Option(x.name, x.id))
    const name = general ? 'Bot' : x.name
    bot.append(
      button('查看任务与提案 · ' + x.name, () => neural.showBot(x.id)),
      button((x.active ? '暂停 ' : x.bound ? '恢复 ' : '启用 ') + name, () =>
        action('bot', { id: x.id, enabled: !x.active }),
      ),
    )
    if (x.active) {
      bot.append(
        make('p', x.purpose),
        button('规划模型 · ' + (x.model ? x.provider + ' / ' + x.model : '未设置'), () =>
          modelSettings(x),
        ),
        button(x.skill ? '撤销验收检查 v1' : '授权验收检查 v1（24 小时）', () =>
          action('skill', { bot: x.id, context: x.context, enabled: !x.skill }),
        ),
      )
    }
  }
  if (previous || mode() === 'goal') owner.value = previous
  if (owner.options.length) bot.append(button('添加目标', () => changeMode('goal')))
  bot.append(button('新建领域 Bot', () => el<HTMLDialogElement>('domain').showModal()))
  for (const goal of d.goals ?? []) {
    const id = goal.id
    bot.append(make('p', goal.name))
    if (goal.status === 'pending') {
      bot.append(button('复查目标', () => action('reviewGoal', { id })))
    } else bot.append(make('p', '计划已停止，请查看动态'))
    bot.append(button('撤销目标', () => action('revokeGoal', { id })))
  }
  memoryPanel(memory, d)
  paintBoard()
  paintFeed()
}
let reading: number | undefined,
  dirty = false,
  confirmed: string | null = null
async function refresh() {
  dirty = true
  const g = serial,
    p = project
  if (reading === g) return
  reading = g
  try {
    while (dirty && p && g === serial) {
      dirty = false
      const res = (await bridge.nextBatch(p, { after: confirmed })) as View
      if (g !== serial) return
      if (res.project !== p || (!res.reset && res.previous !== confirmed)) throw Error('动态游标不连续')
      if (res.reset && confirmed) {
        clearProjection()
        throw Error('订阅范围已变化，重新加载项目')
      }
      if (res.unchanged) {
        if (data && data.capacity !== res.capacity) {
          data.capacity = res.capacity
          el('capacity').textContent = res.capacity
        }
      } else {
        const affectsFeed = !selected || res.feed.some((x) => x.target === selected)
        if (res.reset) readingLog = undefined
        else res.feed = mergeFeed(res.feed, data?.feed ?? [], readingLog?.anchor.id ?? feedAnchor().id)
        if (res.partial && data) {
          for (const row of res.progress ?? []) {
            const task = tasks.get(row.id)
            if (task?.stage === 'executing') Object.assign(task, row)
          }
          if (res.progress?.length) updateProgress()
          data.feed = res.feed
          data.cursor = res.cursor
          neural.update()
          if (affectsFeed) paintFeed()
        } else {
          if (res.reset) tasks.clear()
          for (const item of res.tasks) tasks.set(item.id, item)
          data = res
          paint()
        }
      }
      await bridge.ackBoard(p, { cursor: res.cursor, receipt: res.receipt })
      if (g !== serial) return
      confirmed = res.cursor
      if (res.more) dirty = true
    }
  } catch (error) {
    if (g === serial) retry()
    throw error
  } finally {
    if (reading === g) reading = undefined
  }
}
let draftRev = 0,
  draftKey = '',
  pendingSave: Promise<void> = Promise.resolve(),
  draftTimer = 0
// 仅在服务确认前保留未落库输入，按本机用户、项目和完整目标隔离。
function cacheKey(p: string, kind: string) {
  return JSON.stringify(['rota-draft', 'local', p, kind])
}
let writing: { key: string; text: string } | undefined
function sensitiveDraft(text: string) {
  return (
    /ghp_|github_pat_|akia|bearer|privatekey|password|token[=:]|api[_-]?key|secret|密码|密钥/i.test(
      text.replace(/\s/g, ''),
    ) || /(?:^|[^a-z0-9])sk-/i.test(text)
  )
}
function checkpoint() {
  if (!project || !draftKey) return
  const key = cacheKey(project, draftKey)
  const text = textBox.value
  try {
    if (sensitiveDraft(text)) {
      window.localStorage?.removeItem(key)
      return
    }
    window.localStorage?.setItem(
      key,
      JSON.stringify({ text, rev: draftRev, writing: writing?.key === key ? writing.text : undefined }),
    )
  } catch {
    el('hint').textContent = '窗口草稿暂存失败，请等待本机保存'
  }
}
function cached(p: string, kind: string) {
  try {
    const raw = window.localStorage?.getItem(cacheKey(p, kind))
    if (raw) {
      const item = JSON.parse(raw)
      if (typeof item?.text === 'string' && item.text.length <= 32000 && Number.isSafeInteger(item.rev))
        return item
    }
  } catch {
    el('hint').textContent = '无法读取窗口草稿'
  }
}
function save() {
  clearTimeout(draftTimer)
  const p = project,
    kind = draftKey,
    value = textBox.value
  if (!kind || !p) return pendingSave
  pendingSave = pendingSave
    .catch(() => {})
    .then(async () => {
      const key = cacheKey(p, kind)
      writing = sensitiveDraft(value) ? undefined : { key, text: value }
      try {
        // 排队期间可能已有更新的输入，重载时需要识别本次已落库但尚未回执的写入。
        if (project === p && draftKey === kind && textBox.value !== value) checkpoint()
        const r = (await bridge.saveDraft(p, { mode: kind, text: value, rev: draftRev })) as {
          rev: number
        }
        if (project !== p || draftKey !== kind) return
        draftRev = r.rev
        writing = undefined
        if (textBox.value !== value) checkpoint()
        else if (cached(p, kind)?.text === value) window.localStorage.removeItem(key)
      } finally {
        writing = undefined
      }
    })
  return pendingSave
}
let modeRequest = 0
function targeted(kind: string) {
  return kind === 'ask' || kind === 'executeTask'
}
function modeKey(kind: string) {
  if (kind === 'ask') return 'ask-' + selected
  if (kind === 'executeTask') return 'run-' + tasks.get(selected)?.attempt
  return kind
}
async function changeMode(kind: string) {
  const request = ++modeRequest
  // 旧输入框在目标草稿到达前不可编辑，避免新文字被迟到的读取覆盖。
  textBox.readOnly = true
  try {
    return await restoreMode(kind, request)
  } finally {
    if (request === modeRequest) textBox.readOnly = false
  }
}
async function restoreMode(kind: string, request: number) {
  const p = project,
    g = serial,
    target = selected
  await save()
  if (
    g !== serial ||
    p !== project ||
    request !== modeRequest ||
    (targeted(kind) && target !== selected)
  )
    return false
  if (kind === 'ask' && !selected) throw Error('请先选择任务')
  if (
    kind === 'executeTask' &&
    (!isolatedWindow || tasks.get(selected)?.stage !== 'workspace' || !tasks.get(selected)?.attempt)
  )
    throw Error('请先选择工作树已就绪的普通任务')
  const storage = modeKey(kind)
  select('mode').value = kind
  const saved = (await bridge.draft(project, { mode: storage })) as {
    rev: number
    text: string
    options?: {
      priority: number
      parent: string | null
      deps: string[]
      exercise: boolean
      protected: boolean
      model: string
      provider: string
    }
  }
  if (
    g !== serial ||
    p !== project ||
    request !== modeRequest ||
    kind !== mode() ||
    storage !== modeKey(kind)
  )
    return false
  selectCitation()
  draftKey = storage
  draftRev = saved.rev
  const pending = cached(p, storage)
  const restore =
    pending &&
    (pending.rev === saved.rev || (pending.rev + 1 === saved.rev && pending.writing === saved.text))
  textBox.value = restore ? pending.text : saved.text
  const options = textBox.value === saved.text ? saved.options : undefined
  if (kind === 'task' && options) {
    select('priority').value = String(options.priority ?? 1)
    select('parent').value = options.parent ?? ''
    for (const o of Array.from(select('depends').options)) o.selected = !!options.deps?.includes(o.value)
    inp('sample').checked = options.exercise
    inp('protected').checked = options.protected
    el('risk').hidden = !options.exercise
  }
  if (targeted(kind)) {
    select('provider').value = options?.provider ?? data?.profile.provider ?? 'codex'
    inp('model').value = options?.model ?? data?.profile.model ?? ''
  }
  const config: Record<string, [string, string]> = {
    executeTask: ['输入补充要求，确认后随任务正文发送', '确认受管执行'],
    ask: ['要发送给模型的内容', '提交分析'],
    task: ['输入任务标题', '创建任务'],
    note: ['写入项目动态，不会发送给执行会话', '发布讨论'],
    goal: ['输入希望 Bot 跟进的目标', '确认目标'],
    remember: ['输入仅本项目使用的偏好', '记住偏好'],
  }
  el('goalOwner').hidden = kind !== 'goal'
  el('analysis').hidden = !targeted(kind)
  el('modelHint').textContent =
    kind === 'executeTask' ? '受管执行 · 含任务正文，允许一次文本追加' : '独立单轮 · 只发送下方文字'
  el('analysisTarget').textContent = targeted(kind) ? numberOf(tasks.get(selected)!.n) : ''
  textBox.maxLength = ['note', 'ask', 'executeTask'].includes(kind) ? 1200 : 150
  textBox.placeholder = config[kind][0]
  el('send').textContent = config[kind][1]
  el('options').hidden = kind !== 'task'
  textBox.focus()
  return true
}
async function choose(p: string) {
  clearAccounts()
  await save()
  // 切换项目时订阅可能慢于界面显示，草稿到达前沿用切换模式的只读保护。
  ++modeRequest
  textBox.readOnly = true
  textBox.placeholder = '正在读取草稿'
  draftKey = ''
  textBox.value = ''
  if (p !== project) {
    select('owner').replaceChildren()
    inp('sample').checked = inp('protected').checked = inp('goalFixture').checked = false
    el('risk').hidden = true
    select('parent').value = select('depends').value = ''
    select('priority').selectedIndex = 0
    el('hint').textContent = '⌘ Enter 提交'
  }
  inp('model').value = ''
  select('provider').value = 'codex'
  const g = ++serial
  selected = ''
  selectCitation()
  readingLog = undefined
  neural.reset()
  project = p
  confirmed = null
  feedRounding = undefined
  data = undefined
  tasks.clear()
  resetExtras()
  select('projects').value = p
  inp('search').value = ''
  el('feed').replaceChildren()
  el('bot').replaceChildren()
  try {
    await bridge.watch(p)
  } catch (error) {
    if (g === serial) {
      clearProjection()
      retry()
    }
    throw error
  }
  if (g !== serial) return
  el('desk').hidden = false
  el('desk').style.visibility = ''
  el('welcome').hidden = true
  await refresh()
  if (g === serial) {
    neural.start()
    await changeMode('task')
  }
}
async function connect(prefer = '') {
  const attempt = serial
  if (!data) el('online').textContent = '正在读取项目列表'
  const s = (await bridge.projects('global')) as Summary
  if (attempt !== serial) return
  isolatedWindow = !!s.isolated
  if (project && !s.projects.some((x) => x.id === project)) clearProjection()
  document.body.classList.add('connected')
  el('online').textContent = '本机服务已连接'
  select('projects').replaceChildren(...s.projects.map((p) => new Option(p.name, p.id)))
  if (!prefer && data && s.projects.some((x) => x.id === project)) {
    const g = ++serial
    select('projects').value = project
    await bridge.watch(project)
    if (g !== serial) return
    el('desk').hidden = false
    el('welcome').hidden = true
    await refresh()
    if (g === serial) {
      el('desk').style.visibility = ''
      neural.start()
    }
    if (g === serial && !draftKey) await changeMode('task')
    return
  }
  if (s.projects.length) await choose(prefer || project || s.projects[0].id)
  else {
    await bridge.watch('global')
    el('welcome').hidden = false
  }
}
function clearProjection() {
  clearAccounts()
  readingLog = undefined
  neural.reset()
  el('desk').hidden = true
  selectCitation()
  project = selected = draftKey = textBox.value = ''
  confirmed = null
  feedRounding = undefined
  data = undefined
  tasks.clear()
  resetExtras()
  clearTimeout(draftTimer)
  for (const id of [
    'feed',
    'bot',
    'projects',
    'parent',
    'depends',
    'goalOwner',
    'sideTitle',
    'analysisTarget',
    'editParent',
    'editDeps',
    'queueTarget',
    'toast',
    'editError',
    'domainError',
    'modelError',
    'queueError',
  ])
    el(id).replaceChildren()
  document
    .querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('dialog input,dialog textarea')
    .forEach((x) => (x.value = ''))
  inp('model').value = inp('search').value = ''
  el('back').hidden = true
}
let reconnect = 0
function retry() {
  clearAccounts()
  readingLog = undefined
  neural.reset()
  serial++
  clearTimeout(progressTimer)
  el('progress').hidden = true
  progressStart = undefined
  clearTimeout(reconnect)
  el('desk').style.visibility = 'hidden'
  el('back').hidden = true
  document.querySelectorAll('dialog[open]').forEach((x) => (x as HTMLDialogElement).close())
  document.body.classList.remove('connected')
  el('online').textContent = '本机服务未连接 · 正在重试'
  reconnect = window.setTimeout(() => connect().catch(retry), 900)
}
bridge.onChange((msg) => {
  if (msg.state === 'revoked') clearProjection()
  if (msg.state === 'offline' || msg.state === 'revoked') retry()
  else if (msg.project === project) refresh().catch(fail)
})
el('newProject').onsubmit = async (e) => {
  e.preventDefault()
  const submit = el('newProject').querySelector('button')!
  if (submit.disabled) return
  submit.disabled = true
  try {
    const args = { name: inp('name').value }
    const target = 'project'
    const request = await reserve('global', target, args)
    const r = (await bridge.project('global', args, request)) as { id: string }
    if (inp('name').value === args.name) inp('name').value = ''
    await bridge.ackSubmission('global', { target, request })
    await connect(r.id)
  } catch (e) {
    fail(e)
  } finally {
    submit.disabled = false
  }
}
el('add').onclick = () => {
  el('desk').hidden = true
  el('welcome').hidden = false
  el('back').hidden = false
  inp('name').focus()
}
el('back').onclick = () => {
  el('desk').hidden = false
  el('welcome').hidden = true
}
select('projects').onchange = () => choose(select('projects').value).catch(fail)
select('mode').onchange = () => changeMode(mode()).catch(fail)
inp('sample').onchange = () => {
  el('risk').hidden = !inp('sample').checked
  el('hint').textContent = inp('sample').checked ? '仅运行内置连线布局样例' : '⌘ Enter 提交'
}
inp('search').oninput = () => paintSearch()
el('exit').onclick = () => neural.activity()
async function closeTask() {
  if (readingLog?.generation === serial) return neural.activity()
  if (targeted(mode()) && !(await changeMode('task'))) return
  neural.close()
  selected = ''
  paintBoard()
  paintFeed(true)
}
el('pause').onclick = () => data && action('pause', { enabled: !data.paused, rev: data.rev }).catch(fail)
el('pilot').onclick = async () => {
  if (!data) return
  const enabled = !data.pilot
  try {
    const scope = project
    if (!enabled) toast('正在确认停派')
    await bridge.pilot(scope, { enabled, rev: data.rev })
    if (scope !== project) return
    toast(enabled ? '已开启 · 等待可派发的演练任务' : '已停止派发')
    await refresh()
  } catch (e) {
    fail(e)
  }
}
textBox.oninput = () => {
  checkpoint()
  clearTimeout(draftTimer)
  draftTimer = window.setTimeout(() => save().catch(fail), 200)
}
async function reserve(scope: string, target: Command, args: object) {
  const request = await bridge.reserveSubmission(scope, { target, args })
  if (typeof request !== 'string' || !request) throw Error('未能保存请求号')
  return request
}
el('send').onclick = async () => {
  const btn = el<HTMLButtonElement>('send')
  const kind = mode(),
    value = textBox.value,
    scope = project
  if ((!value.trim() && !(kind === 'executeTask' && citation)) || btn.disabled || textBox.readOnly)
    return
  if (kind === 'goal' && !select('owner').value) {
    toast('请重新选择跟进目标的 Bot')
    return
  }
  const task = tasks.get(selected)
  if (
    targeted(kind) &&
    (!task ||
      (kind === 'executeTask' && (!isolatedWindow || task.stage !== 'workspace' || !task.attempt)) ||
      draftKey !== modeKey(kind) ||
      !inp('model').value.trim())
  ) {
    toast('请核对目标任务并填写模型 ID')
    return
  }
  const chosen = citation
  const body =
    kind === 'executeTask'
      ? {
          id: selected,
          rev: task?.rev,
          attempt: task?.attempt,
          ...(value.trim() ? { supplement: value } : {}),
          ...(chosen ? { citation: chosen } : {}),
          provider: select('provider').value,
          model: inp('model').value.trim(),
        }
      : kind === 'ask'
        ? {
            id: selected,
            rev: task?.rev,
            question: value,
            provider: select('provider').value,
            model: inp('model').value.trim(),
          }
        : kind === 'task'
          ? {
              title: value,
              priority: Number(select('priority').value),
              parent: select('parent').value || null,
              deps: Array.from(select('depends').selectedOptions, (o) => o.value),
              exercise: inp('sample').checked,
              protected: inp('protected').checked,
            }
          : {
              text: value,
              ...(kind === 'note' && citation ? { citation } : {}),
              bot: select('owner').value,
              layout: kind === 'goal' && inp('goalFixture').checked,
            }
  const target = kind === 'task' ? 'create' : (kind as Command)
  const generation = serial,
    key = draftKey
  if (!key || key !== modeKey(kind)) return
  const current = () =>
    serial === generation &&
    project === scope &&
    mode() === kind &&
    draftKey === key &&
    (!targeted(kind) || selected === body.id)
  btn.disabled = true
  try {
    await save()
    if (!current() || ((kind === 'note' || kind === 'executeTask') && chosen !== citation)) return
    const request = await reserve(scope, target, body)
    if (!current() || ((kind === 'note' || kind === 'executeTask') && chosen !== citation)) return
    await bridge[target](scope, body, request)
    if (!current()) return
    if (chosen && chosen === citation) selectCitation()
    if (textBox.value === value) {
      textBox.value = ''
      checkpoint()
      await save()
    }
    if (!current()) return
    await bridge.ackSubmission(scope, { target, request })
    if (!current() || textBox.value) return
    inp('goalFixture').checked = false
    inp('sample').checked = false
    inp('protected').checked = false
    el('risk').hidden = true
    select('depends').value = ''
    select('parent').value = ''
    el('hint').textContent = '⌘ Enter 提交'
    if (kind === 'executeTask') await changeMode('task')
    if (!targeted(kind)) {
      readingLog = undefined
      selected = ''
      inp('search').value = ''
    }
    await refresh()
    paint()
    if (!targeted(kind)) {
      if (kind === 'goal' || kind === 'note') await neural.activity()
      else neural.close()
    }
    textBox.focus()
  } catch (e) {
    fail(e)
  } finally {
    btn.disabled = false
  }
}
document.addEventListener('keydown', (e) => {
  if (e.isComposing || document.querySelector('dialog[open]')) return
  if (e.metaKey && e.key === 'Enter' && document.activeElement === textBox) el('send').click()
  if (e.metaKey && e.key === 'k') {
    e.preventDefault()
    inp('search').focus()
  }
  if (e.key === 'Escape') neural.escape()
})
window.addEventListener('unhandledrejection', (e) => fail(e.reason))
function edit(t: Task) {
  const dlg = el<HTMLDialogElement>('editor')
  inp('editTitle').value = t.title
  inp('editScope').value = t.scope
  inp('editAcceptance').value = t.acceptance
  select('editPriority').value = String(t.priority)
  const parent = select('editParent')
  parent.replaceChildren(
    new Option('无父任务', ''),
    ...Array.from(tasks.values())
      .filter((x) => x.id !== t.id)
      .map((x) => new Option(numberOf(x.n) + ' ' + x.title, x.id)),
  )
  parent.value = t.parent ?? ''
  const deps = select('editDeps')
  deps.replaceChildren(
    ...Array.from(tasks.values())
      .filter((x) => x.id !== t.id)
      .map((x) => new Option(numberOf(x.n) + ' ' + x.title, x.id, false, t.deps.includes(x.id))),
  )
  el('editError').textContent = ''
  el('editForm').onsubmit = async (e) => {
    e.preventDefault()
    try {
      await action('edit', {
        id: t.id,
        rev: t.rev,
        title: inp('editTitle').value,
        scope: inp('editScope').value,
        acceptance: inp('editAcceptance').value,
        priority: Number(select('editPriority').value),
        parent: parent.value || null,
        deps: Array.from(deps.selectedOptions).map((o) => o.value),
      })
      dlg.close()
    } catch (err) {
      el('editError').textContent = String(err).split('Error: ').at(-1) ?? '保存失败'
    }
  }
  dlg.showModal()
}
document
  .querySelectorAll<HTMLButtonElement>('[data-close]')
  .forEach((b) => (b.onclick = () => b.closest('dialog')?.close()))
el('domainForm').onsubmit = async (e) => {
  e.preventDefault()
  try {
    await action('domain', { name: inp('domainName').value, purpose: inp('purpose').value })
    el<HTMLDialogElement>('domain').close()
    el<HTMLFormElement>('domainForm').reset()
    el('domainError').textContent = ''
  } catch (err) {
    el('domainError').textContent = String(err).split('Error: ').at(-1) ?? '创建失败'
  }
}
connect().catch(retry)

type RecordOfRun = {
  textEvidence?: { check: string; binding: string }
  reviewProof?: { provider: string; model: string; binding: string }
  execution?: {
    provider: string
    requested: string
    actual: string | null
    state: string
    writer: string | null
  }
  revision: number
  stage: string
  scope?: string
  base?: string
  head?: string
  issue?: string
  rejected?: string
  rework?: string
  received?: string
  mergeState?: string
  mainline?: string
  proofMatched?: boolean
  attempt: string
  vision?: string
  candidate?: string
  review?: string
  tested?: string
  layout?: { before: boolean; after: boolean; original: Layout; fixed: Layout }
  actions: string[]
  merged?: string
  delivery?: string
  released: number
  verification?: string
  effect?: string
}
function evidence(t: Task) {
  const node = document.createElement('details')
  node.append(
    make(
      'summary',
      t.exercise === null
        ? '查看受管执行证据'
        : t.stage === 'isolated'
          ? '只读核对现场与演练证据'
          : '查看演练证据',
    ),
  )
  node.ontoggle = async () => {
    if (!node.open) return
    if (t.stage === 'isolated') node.replaceChildren(node.firstElementChild!)
    if (node.children.length > 1) return
    try {
      const records = (await bridge.evidence(project, { id: t.id })) as RecordOfRun[]
      if (!node.isConnected) return
      const actions: Record<string, string> = { test: '测试', merge: '合入', accept: '签收' }
      for (const v of records) {
        const part = make('section')
        part.append(make('h3', '修订 ' + v.revision + ' · ' + labels[v.stage]))
        if (t.exercise === null)
          part.append(
            make('p', '尝试号 · ' + v.attempt + (v.candidate ? ' · 候选号 · ' + v.candidate : '')),
          )
        if (v.vision) part.append(make('p', v.vision))
        if (v.head)
          part.append(make('p', v.scope + ' · ' + v.base?.slice(0, 9) + ' → ' + v.head.slice(0, 9)))
        if (v.execution) {
          const x = v.execution
          const states: Record<string, string> = {
            sending: '正在交接',
            accepted: '已接收',
            completed: '终稿已登记',
            unknown: '结果未知，禁止重发',
            reconciling: '已中断，等待核对',
          }
          part.append(
            make('p', x.provider + ' · 请求 ' + x.requested + ' · 实报 ' + (x.actual ?? '未核实')),
            make('p', '写者 ' + (x.writer ?? '未派发') + ' · ' + (states[x.state] ?? '等待核对')),
          )
        }
        const verdicts: Record<string, string> = {
          owner: '需本人判断',
          pass: '通过',
          reject: '拒绝',
          incomplete: '缺证',
          running: '未完成',
        }
        if (v.review)
          part.append(make('p', (v.execution ? '独立复核 · ' : '本地复核 · ') + verdicts[v.review]))
        if (v.reviewProof)
          part.append(
            make(
              'p',
              v.reviewProof.provider + ' / ' + v.reviewProof.model + ' · ' + v.reviewProof.binding,
            ),
          )
        if (v.textEvidence) part.append(make('p', v.textEvidence.check + ' · ' + v.textEvidence.binding))
        if (v.execution && v.tested === 'pass') part.append(make('p', '文本追加测试通过'))
        if (v.issue) part.append(make('p', v.issue))
        if (v.rejected) part.append(make('p', '本人退回回执 · ' + v.rejected))
        if (v.rework === 'pending') part.append(make('p', '返工待发送'))
        if (v.received) part.append(make('p', '返工接收回执 · ' + v.received))
        if (v.tested === 'fail')
          part.append(
            make('p', v.execution ? '文本测试失败 · 检查行尾空白或冲突标记' : '测试失败 · 候选仍有遮挡'),
          )
        if (v.tested === 'blocked')
          part.append(make('p', v.layout?.before === false ? '基线未复现遮挡' : '测试环境或回执异常'))
        if (v.mergeState === 'unknown')
          part.append(
            make(
              'p',
              '快进结果未知，请核对执行 ' +
                v.attempt +
                '、候选 ' +
                v.candidate +
                (v.execution ? '。临时主线' : '。样例主线') +
                v.mainline +
                '，本轮完成凭证' +
                (v.proofMatched ? '匹配' : '缺失或不符') +
                '。保留隔离，请人工核对写者，禁止重复快进。',
            ),
          )
        if (v.mergeState === 'failed') part.append(make('p', '未启动快进，原许可失效'))
        if (v.tested === 'pass' && v.layout?.before && !v.layout.after)
          part.append(make('p', '样例坐标检查通过 · 原连线穿过卡片，修正后已绕开。'))
        if (v.layout?.original && v.layout.fixed) {
          const change = make('div', '', 'compare')
          change.append(diagram(v.layout.original, '原始样例'), diagram(v.layout.fixed, '修正样例'))
          part.append(change)
        }
        if (v.actions.length)
          part.append(
            make(
              'p',
              (v.stage === 'failed' ? '原许可已失效 · ' : '本人已允许 · ') +
                v.actions.map((x) => actions[x]).join('、'),
            ),
          )
        if (v.merged) part.append(make('p', (v.execution ? '临时主线 · ' : '样例主线 · ') + v.merged))
        if (v.delivery)
          part.append(
            make('p', '交付回执 · ' + v.delivery),
            chip(v.released ? '已回收工作树' : '工作树已保留', v.released ? 'green' : 'amber'),
          )
        if (v.verification) part.append(make('p', v.verification))
        if (v.effect) part.append(make('p', v.effect))
        node.append(part)
      }
    } catch (e) {
      fail(e)
    }
  }
  return node
}

el('settings').onclick = () => modelSettings()
function modelSettings(bot?: Bot) {
  if (!data) return
  const { rev } = data.profile
  const { provider, model } = bot ?? data.profile
  el('modelTitle').textContent = bot ? bot.name + ' · 本项目规划模型' : '本项目的分析与普通任务默认模型'
  el('modelHelp').textContent = bot
    ? '只保存规划模型选择，当前建议仍由本地规则生成。'
    : '用于新分析问题和普通任务受管执行，确认前可单次覆盖。已派发任务不受影响。'
  const p = project
  const dlg = el<HTMLDialogElement>('modelDialog')
  select('modelProvider').value = provider ?? 'codex'
  inp('modelName').value = model ?? ''
  el('modelError').textContent = ''
  el('modelForm').onsubmit = async (e) => {
    e.preventDefault()
    try {
      if (project !== p) throw Error('项目已切换，请重新设置')
      await action(bot ? 'botModel' : 'profile', {
        ...(bot ? { bot: bot.id, context: bot.context } : { rev }),
        provider: select('modelProvider').value,
        model: inp('modelName').value,
      })
      dlg.close()
      toast(bot ? '已保存规划模型，未调用' : '项目默认模型已更新')
    } catch (err) {
      el('modelError').textContent = String(err).split('Error: ').at(-1) ?? '保存失败'
    }
  }
  dlg.showModal()
}
function editQuestion(t: Task, a: Analysis) {
  const p = project
  const dlg = el<HTMLDialogElement>('queueDialog')
  const text = el<HTMLTextAreaElement>('queueText')
  el('queueError').textContent = ''
  el('queueTarget').textContent = numberOf(t.n) + ' · ' + a.provider + ' · ' + a.requested
  text.value = a.question
  el('queueForm').onsubmit = async (e) => {
    e.preventDefault()
    try {
      if (project !== p || selected !== t.id) throw Error('任务已切换，未修改')
      await action('reviseQuestion', { id: a.id, messageRev: a.messageRev, question: text.value })
      dlg.close()
    } catch (err) {
      el('queueError').textContent = String(err).split('Error: ').at(-1) ?? '未修改'
    }
  }
  dlg.showModal()
}

type Layout = { card: [number, number, number, number]; lineY: number }
function diagram(layout: Layout, label: string) {
  const [x, y, w, h] = layout.card
  const figure = make('figure')
  const canvas = document.createElement('canvas')
  canvas.width = 280
  canvas.height = 212
  const ctx = canvas.getContext('2d')!
  ctx.scale(2, 2)
  ctx.fillStyle = '#111719'
  ctx.fillRect(0, 0, 140, 106)
  ctx.fillStyle = '#2e3a3e'
  ctx.beginPath()
  ctx.roundRect(x, y, w, h, 6)
  ctx.fill()
  ctx.fillStyle = '#c9d8ce'
  ctx.fillRect(x + 10, y + 16, w - 28, 7)
  ctx.fillStyle = '#62716a'
  ctx.fillRect(x + 10, y + 34, w - 50, 4)
  ctx.fillRect(x + 10, y + 44, w - 60, 4)
  const bad = layout.lineY >= y && layout.lineY <= y + h
  ctx.fillStyle = bad ? '#fca968' : '#bdee9c'
  ctx.fillRect(2, layout.lineY - 1, 136, 2)
  figure.append(canvas, make('figcaption', label + ' · ' + (bad ? '遮挡' : '已避开')))
  return figure
}
document.body.dataset.ready = 'yes'

let progressStart: number | undefined,
  progressTimer = 0
function resetExtras() {
  const settingsPanel = el<HTMLDialogElement>('preferences')
  if (settingsPanel?.open) settingsPanel.close()
  prefsLoad++
  usageFocus = { trace: 'project', target: '' }
  el('usageCanvas').onclick = null
  for (const key of ['usageSummary', 'prefsItems', 'macResult', 'warmPreview'])
    el(key)?.replaceChildren?.()

  progressStart = undefined
  clearTimeout(progressTimer)
  el('progress').hidden = true
  const dialog = el<HTMLDialogElement>('fixture')
  if (dialog.open) dialog.close()
  dialog.replaceChildren()
}
function progressStage(d: View, list: Task[]) {
  if (d.paused) return '项目已暂停'
  const current = list.find((t) => waitingDecision(t) || running(t))
  if (current)
    return numberOf(current.n) + ' · ' + (labels[current.stage] ?? current.stage) + ' ' + current.detail
  return list.some((t) => t.exercise !== null && t.stage === 'ready')
    ? '等待调度 · ' + d.capacity
    : '等待可派发的演练待办'
}
function updateProgress() {
  clearTimeout(progressTimer)
  const box = el('progress')
  if (!data?.pilot) {
    progressStart = undefined
    box.hidden = true
    return
  }
  if (progressStart === undefined) {
    progressStart = Date.now()
    box.hidden = false
  }
  if (box.hidden) return
  const elapsed = Math.floor((Date.now() - progressStart) / 1000)
  el('stage').textContent =
    '自主运行 · 本次观察 ' + elapsed + ' 秒 · ' + progressStage(data, [...tasks.values()])
  progressTimer = window.setTimeout(updateProgress, 1000)
}
el('dismissProgress').onclick = () => {
  el('progress').hidden = true
  clearTimeout(progressTimer)
}

type Piece = { kind: string; data: string; id?: string }
async function clipboardParts(clip: DataTransfer): Promise<Piece[]> {
  const items = Array.from(clip.items)
  const text = clip.getData('text/plain')
  const parts: Piece[] = []
  let added = false
  // 在粘贴事件返回前取出所有文件，异步阶段不再读取剪贴板。
  const entries = items.map((item) => ({ item, file: item.kind === 'file' ? item.getAsFile() : null }))
  for (const { item, file } of entries) {
    if (item.kind === 'file') {
      const kind = file?.type.split('/')[0]
      if (
        !file ||
        !kind ||
        !['image', 'audio', 'video'].includes(kind) ||
        !file.size ||
        file.size > 30000
      )
        throw Error('只支持 1 至 30000 字节的图片、音频或视频')
      const bytes = new Uint8Array(await file.arrayBuffer())
      parts.push({ kind, data: Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('') })
    } else if (item.type === 'text/plain' && text && !added) {
      parts.push({ kind: 'text', data: text })
      added = true
    }
  }
  if (text && !added) parts.push({ kind: 'text', data: text })
  if (parts.length > 32) throw Error('每条最多 32 个片段')
  return parts
}
type Turn = {
  resetAt?: number
  id: string
  request: string
  state: string
  revision: number
  ordinal: number
}
textBox.onpaste = (e) => {
  const clip = e.clipboardData
  if (!clip || !Array.from(clip.items).some((item) => item.kind === 'file')) return
  e.preventDefault()
  const t = tasks.get(selected)
  if (!isolatedWindow || !t) {
    toast('未粘贴。媒体仅支持隔离窗口，请先选中任务')
    return
  }
  const g = serial,
    key = draftKey,
    text = textBox.value,
    left = text.slice(0, textBox.selectionStart),
    right = text.slice(textBox.selectionEnd)
  const managed = mode() === 'executeTask',
    chosen = citation
  clipboardParts(clip)
    .then((parts) => {
      if (
        g !== serial ||
        selected !== t.id ||
        tasks.get(t.id)?.rev !== t.rev ||
        (managed &&
          (draftKey !== key ||
            textBox.value !== text ||
            key !== modeKey('executeTask') ||
            tasks.get(t.id)?.attempt !== t.attempt)) ||
        document.querySelector('dialog[open]')
      )
        throw Error('目标已变化，请重新粘贴')
      if (managed) {
        if (left) parts.unshift({ kind: 'text', data: left })
        if (right) parts.push({ kind: 'text', data: right })
        if (parts.length > 32) throw Error('每条最多 32 个片段')
        const model = inp('model').value.trim(),
          provider = select('provider').value
        return composeFixture(t, parts, async (extra) => {
          if (chosen !== citation || draftKey !== key) throw Error('引用已变化，请重新核对')
          await action('executeTask', {
            ...(chosen ? { citation: chosen } : {}),
            id: t.id,
            rev: t.rev,
            attempt: t.attempt,
            ...extra,
            ...(model ? { model, provider } : {}),
          })
          if (chosen && chosen === citation) selectCitation()
        })
      }
      return composeFixture(t, parts)
    })
    .catch(fail)
}
async function composeFixture(
  t: Task,
  initial: Piece[] = [],
  execute?: (extra: object) => Promise<void>,
) {
  const p = project,
    g = serial,
    dialog = el<HTMLDialogElement>('fixture')
  const heading = make('h3', numberOf(t.n) + ' · 混合消息演练')
  const valid = () =>
    g === serial && p === project && selected === t.id && heading.isConnected && dialog.open
  const status = make('p', '正在读取会话'),
    history = make('div'),
    preview = make('div')
  const input = document.createElement('textarea')
  input.placeholder = '输入文字或粘贴图文、音视频，每个文件最多 30000 字节'
  input.maxLength = 1200
  let pieces: Piece[] = initial,
    editing: Turn | undefined,
    busy = false,
    session = ''
  const close = button('关闭', () => dialog.close())
  dialog.onclose = () => {
    if (!dialog.open) dialog.replaceChildren()
  }
  const submit = button('模拟入队', () => run(send), 'primary')
  dialog.replaceChildren(
    heading,
    make(
      'small',
      t.stage === 'workspace'
        ? '入队后可单独确认受管执行。仅发送文字与媒体占位，关闭会丢弃未提交片段。'
        : '仅在临时实例排队，不发送给模型。关闭会丢弃未提交的片段。',
    ),
    history,
    preview,
    input,
    status,
    submit,
    close,
  )
  dialog.showModal()
  draw()
  async function run(fn: () => Promise<void>) {
    if (busy || !valid()) return
    busy = true
    input.disabled = submit.disabled = true
    try {
      await fn()
    } catch (e) {
      status.textContent = String(e)
    } finally {
      busy = false
      input.disabled = submit.disabled = !session
    }
  }
  function draw() {
    preview.replaceChildren()
    pieces.forEach((part, i) => {
      const row = make(
        'div',
        part.kind === 'text' ? part.data : part.kind + ' · ' + part.data.length / 2 + ' 字节',
      )
      row.append(
        button('移除', () => {
          if (!busy) {
            pieces.splice(i, 1)
            draw()
          }
        }),
      )
      preview.append(row)
    })
    submit.textContent = editing ? '保存修订' : '模拟入队'
  }
  input.onpaste = (e) => {
    const clip = e.clipboardData
    if (!clip || !Array.from(clip.items).some((x) => x.kind === 'file')) return
    e.preventDefault()
    void run(async () => {
      const left = input.value.slice(0, input.selectionStart),
        right = input.value.slice(input.selectionEnd)
      const incoming = await clipboardParts(clip)
      if (left) incoming.unshift({ kind: 'text', data: left })
      if (pieces.length + incoming.length + Number(!!right) > 32) throw Error('每条最多 32 个片段')
      pieces.push(...incoming)
      input.value = right
      input.setSelectionRange(0, 0)
      draw()
      status.textContent = '已按粘贴顺序加入，末尾可继续输入'
    })
  }
  async function load(before?: number) {
    const rows = (await bridge.sessionHistory(p, { session, before })) as Turn[]
    if (!valid()) return
    if (!before) history.replaceChildren()
    for (const row of rows) {
      const target = { session, id: row.id, revision: row.revision }
      const card = make(
        'article',
        '第 ' +
          row.ordinal +
          ' 条 · ' +
          (phases[row.state] ?? (row.state === 'unknown' ? '结果未知，请先核对' : row.state)) +
          ' · 修订 ' +
          row.revision,
      )
      if (row.resetAt && row.state === 'queued') {
        card.append(
          make(
            'p',
            '订阅用量已耗尽，预计恢复 ' + new Date(row.resetAt).toLocaleString() + '。直发须重新确认。',
          ),
          button('打开账号与额度设置', () => {
            if (valid()) el('openPrefs').click()
          }),
        )
      }
      const content = make('p')
      async function read(edit = false) {
        const receipt = (await bridge.messageReceipt(p, {
          session,
          request: row.request,
          revision: row.revision,
        })) as {
          parts: string[]
          answer: string
          tools: number
          results: number
          revision: number
          state: string
        }
        const loaded: Piece[] = []
        for (const id of receipt.parts) {
          if (!valid()) return
          loaded.push((await bridge.readPart(p, { session, id })) as Piece)
        }
        content.textContent =
          loaded.map((x) => (x.kind === 'text' ? x.data : '【' + x.kind + '】')).join('') +
          ' · 工具 ' +
          receipt.tools +
          ' / 结果 ' +
          receipt.results +
          ' ' +
          (receipt.answer ?? '')
        if (edit && valid()) {
          if (receipt.revision !== row.revision || receipt.state !== 'queued')
            throw Error('消息已变化，请重新打开')
          if (pieces.length || input.value || editing) throw Error('请先处理当前输入')
          editing = row
          pieces = loaded
          draw()
        }
      }
      card.append(
        button('查看消息', () => run(() => read())),
        content,
      )
      if (row.state === 'queued')
        card.append(
          button('编辑片段', () => run(() => read(true))),
          button('取消排队', () =>
            run(async () => {
              await bridge.cancelMessage(p, target)
              if (editing?.id === row.id) {
                editing = undefined
                pieces = []
                input.value = ''
                draw()
              }
              await load()
            }),
          ),
        )
      if (row.state === 'queued' && t.stage === 'workspace') {
        card.append(
          button('转入受管执行（媒体仅留本机）', () =>
            run(async () => {
              if (editing || pieces.length || input.value) throw Error('请先保存当前输入')
              if (!valid() || tasks.get(t.id)?.rev !== t.rev) return
              if (execute) await execute({ source: target })
              else
                await action('executeTask', { id: t.id, rev: t.rev, attempt: t.attempt, source: target })
              if (valid()) dialog.close()
            }),
          ),
        )
      }
      history.append(card)
    }
    if (rows.length === 50) {
      const more = button('更早消息', () =>
        run(async () => {
          await load(rows.at(-1)!.ordinal)
          more.remove()
        }),
      )
      history.append(more)
    }
  }
  let pending: { key: string; request: string } | undefined
  async function send() {
    if (input.value) {
      pieces.push({ kind: 'text', data: input.value })
      input.value = ''
      draw()
    }
    if (!pieces.length || pieces.length > 32) throw Error('请保留 1 至 32 个片段')
    const parts: string[] = []
    for (const part of pieces) {
      if (!valid()) return
      part.id ??= (
        (await bridge.stagePart(p, { session, kind: part.kind, data: part.data })) as { id: string }
      ).id
      parts.push(part.id)
    }
    if (!valid()) return
    const body = editing
      ? { session, parts, id: editing.id, revision: editing.revision }
      : { session, parts }
    const key = JSON.stringify(body)
    if (!pending || pending.key !== key) pending = { key, request: crypto.randomUUID() }
    await bridge[editing ? 'editMessage' : 'queueMessage'](p, body, pending.request)
    pending = undefined
    editing = undefined
    pieces = []
    draw()
    status.textContent = '已持久入队 · 未投递'
    if (valid()) await load()
  }
  await run(async () => {
    const list = (await bridge.sessions(p, { target: 'fixture:' + t.id + ':' + t.rev })) as {
      session: string
      target: string
      model: string
      provider: string
    }[]
    if (!valid()) return
    const found = list.find(
      (x) =>
        x.target === 'fixture:' + t.id + ':' + t.rev && x.model === 'fixture' && x.provider === 'codex',
    )
    session = (
      found ??
      ((await bridge.openSession(p, { id: t.id, rev: t.rev, provider: 'codex', model: 'fixture' })) as {
        session: string
      })
    ).session
    if (!valid()) return
    await load()
    status.textContent =
      t.stage === 'workspace' ? '选择已入队消息转入受管执行' : '仅演练 · 最多 32 个片段'
  })
}

type InstalledLayout = { version: number; spacing: number; actions: string[] }
type InstallationInfo = {
  desktop: string
  electron: string
  node: string
  service: string
  build: string
  schema: number
  sdk: string | null
  sdkVersion: string | null
  lab: null | {
    channels: { stable: InstalledLayout; trial: InstalledLayout | null }
    next: null | { action: string; label: string }
    digest: string
    history: { at: number; message: string; stable: number; digest: string }[]
  }
}
let installationRequest = 0
async function showInstallation(action?: string) {
  const request = ++installationRequest
  const panel = el('components')
  panel.replaceChildren(make('p', '正在核对运行组件'))
  try {
    const info = (await bridge.installation('global', action ? { action } : {})) as InstallationInfo
    if (request !== installationRequest) return
    const { lab } = info
    panel.replaceChildren(
      make('p', `桌面 ${info.desktop} · Electron ${info.electron} · Node ${info.node}`),
      make('p', `Rust 服务 ${info.service} · 业务库格式 ${info.schema}`),
      make('small', `服务 SHA-256　${info.build}`),
      make(
        'p',
        info.sdk
          ? `Claude Agent SDK ${info.sdkVersion ?? '版本未知'} · 桥 SHA-256`
          : 'Claude SDK 桥或运行环境缺失，禁止发送',
      ),
      make('small', info.sdk ?? ''),
    )
    if (!lab) {
      panel.append(make('p', '当前预览未启用布局更新。双通道演练仅限隔离测试安装。'))
      return
    }
    panel.append(
      make('h3', '布局更新 · 隔离演练'),
      make('p', '样例卡、授权、复核与健康信号均为模拟，仅切换下方布局。'),
    )
    for (const [name, layout] of [
      ['稳定版', lab.channels.stable],
      ['进化版', lab.channels.trial],
    ] as const) {
      if (layout)
        panel.append(
          make(
            'pre',
            `${name} ${layout.version}　　${layout.actions.join('　'.repeat(layout.spacing))}`,
          ),
        )
    }
    panel.append(make('small', `稳定布局 SHA-256　${lab.digest}`))
    const next = lab.next
    if (next)
      panel.append(
        make('p'),
        button(next.label, () => showInstallation(next.action), 'primary'),
      )
    const log = make('ol')
    for (const event of lab.history)
      log.append(
        make(
          'li',
          `${new Date(event.at).toLocaleTimeString()}　${event.message} · 稳定版 ${event.stable} / ${event.digest.slice(0, 12)}`,
        ),
      )
    panel.append(lab.history.length ? log : make('p', '初始安装 · 暂无更新'))
  } catch (error) {
    if (request === installationRequest) panel.replaceChildren(make('p', String(error)))
  }
}
el('versions').onclick = () => {
  el<HTMLDialogElement>('installation').showModal()
  void showInstallation()
}

type Preference = {
  key: string
  label: string
  min: number
  max: number
  value: number
  source: string
  local: number | null
  project: number | null
  default: number
}
type UsageTurn = {
  id: string
  task: string | null
  session: string
  ordinal: number
  observed: number
  attempt: string | null
  bots: string[]
  provider: string
  model: string | null
  role: string
  input: number | null
  output: number | null
  cached: number | null
  created: number | null
  tokens: number | null
  cost: number | null
}
let usageFocus = { trace: 'project', target: '' }
type Preferences = {
  projectUsage: Omit<Meter, 'id'>
  byTask: Meter[]
  bySession: Meter[]
  byBot: Meter[]
  turns: UsageTurn[]
  revision: number
  items: Preference[]
  usage: Array<{
    provider: string
    role: string
    model: string | null
    calls: number
    known: number
    priced: number
    cost: number | null
    tokens: number | null
  }>
  preview: { status: string; seconds: number[]; tokens: number; cost: number; provider: string }
}
const panel = el<HTMLDialogElement>('preferences')
type AccountWindow = { used: number | null; minutes: number | null; reset: number | null }
type AccountStatus = {
  binding?: string
  login: boolean
  plan?: string
  method?: string
  primary?: AccountWindow
  secondary?: AccountWindow
}
function describeWindow(w?: AccountWindow) {
  const duration = w?.minutes == null ? '时长未知' : w.minutes + ' 分钟'
  const used = w?.used == null ? '未知' : w.used + '%'
  const reset = w?.reset == null ? '未知' : new Date(w.reset * 1000).toLocaleString()
  return duration + '，已用 ' + used + '，恢复时间 ' + reset
}
function login(a?: AccountStatus) {
  return !a ? '未知' : a.login ? '已登录 · ' + (a.plan ?? '方案未知') : '未登录'
}
const accountButton = el<HTMLButtonElement>('queryAccounts')
const loginButton = el<HTMLButtonElement>('loginCodex')
const accountText = el('accountText')
let pendingAccount: { p: string; ticket: string; signingIn?: boolean } | undefined
function clearAccounts() {
  const current = pendingAccount
  pendingAccount = undefined
  accountText.textContent = ''
  loginButton.disabled = accountButton.disabled = false
  loginButton.textContent = '登录或更换 ChatGPT 账号'
  accountButton.textContent = '查询本机账号与额度'
  if (current) void bridge.cancelAccounts(current.p, { ticket: current.ticket }).catch(() => {})
}
panel.onclose = clearAccounts
function appLoginLines(a?: AccountStatus | null) {
  if (a === undefined) return ['Rota · 尚未登录 ChatGPT']
  if (!a?.login) return ['Rota · 登录失效、账号已变或暂时无法核实，请重新查询或登录']
  return [
    'Rota · ChatGPT ' + login(a),
    '主窗口 · ' + describeWindow(a.primary),
    '次窗口 · ' + describeWindow(a.secondary),
    '登录完成，发送仍需本人授权。发送前会复核账号和额度，可能消耗积分。不会切换到 API Key。',
  ]
}
loginButton.onclick = async () => {
  if (pendingAccount?.signingIn) {
    clearAccounts()
    accountText.textContent = '已停止等待。如已在浏览器授权，请重新查询登录状态。'
    return
  }
  if (pendingAccount || !project || project === 'global' || !panel.open) return
  const p = project,
    ticket = crypto.randomUUID()
  pendingAccount = { p, ticket, signingIn: true }
  accountButton.disabled = true
  loginButton.textContent = '取消登录'
  accountText.textContent = '确认后请在浏览器登录，最多等待两分钟'
  try {
    const a = (await bridge.loginCodex(p, { ticket })) as AccountStatus | null
    if (pendingAccount?.ticket !== ticket || p !== project || !panel.open) return
    accountText.textContent = a ? appLoginLines(a).join('\n') : '已取消登录'
  } catch {
    if (pendingAccount?.ticket === ticket)
      accountText.textContent = '登录未完成。请检查 Codex 安装、钥匙串和浏览器授权，重新查询后再试。'
  } finally {
    if (pendingAccount?.ticket === ticket) {
      pendingAccount = undefined
      accountButton.disabled = false
      loginButton.textContent = '登录或更换 ChatGPT 账号'
    }
  }
}
accountButton.onclick = async () => {
  if (pendingAccount) return clearAccounts()
  if (!project || project === 'global' || !panel.open) return
  const p = project,
    ticket = crypto.randomUUID()
  loginButton.disabled = true
  pendingAccount = { p, ticket }
  accountButton.textContent = '取消查询'
  accountText.textContent = '正在查询本机账号'
  try {
    const { codex, claude, rotaCodex, claudeCheck, claudeExpires } = (await bridge.accounts(p, {
      ticket,
    })) as {
      rotaCodex?: AccountStatus | null
      codex?: AccountStatus
      claude?: AccountStatus
      claudeCheck?: string
      claudeExpires?: number
    }
    if (pendingAccount?.ticket !== ticket || project !== p || !panel.open) return
    accountText.textContent = [
      ...appLoginLines(rotaCodex),
      '本机终端 Codex · ChatGPT ' + login(codex) + '（仅供查看，不用于 Rota 派发）',
      '主窗口 · ' + describeWindow(codex?.primary),
      '次窗口 · ' + describeWindow(codex?.secondary),
      'Claude 本机 ' + login(claude) + (claude?.method ? ' · ' + claude.method : ''),
      claudeCheck ??
        (claude?.binding
          ? '本人账号标识 ' + claude.binding + ' · 发送前由 SDK 复核账号与额度。请关闭额外用量。'
          : 'SDK 资格未确认。请在原版 Claude Code 登录本人 Pro 或 Max 账号，关闭额外用量后重新查询。'),
      ...(claudeExpires ? ['模拟证明有效至 ' + new Date(claudeExpires).toLocaleString()] : []),
    ].join('\n')
  } catch {
    if (pendingAccount?.ticket === ticket) accountText.textContent = '查询失败，账号和额度未知'
  } finally {
    if (pendingAccount?.ticket === ticket) {
      pendingAccount = undefined
      loginButton.disabled = false
      accountButton.textContent = '重新查询账号与额度'
    }
  }
}
const prefsScope = select('prefsScope')
let prefsLoad = 0
async function showPreferences() {
  const p = project,
    ticket = ++prefsLoad,
    scope = prefsScope.value === 'project' ? 'project' : 'local'
  const status = el('prefsStatus'),
    container = el('prefsItems'),
    usage = el('usageSummary')
  if (!panel.open) {
    el('macResult').textContent = ''
    panel.showModal()
  }
  const apply = el<HTMLButtonElement>('usageCanvas')
  apply.disabled = true
  apply.onclick = null
  status.textContent = '正在读取设置'
  container.replaceChildren()
  usage.replaceChildren()
  el('warmPreview').textContent = ''
  try {
    if (!p || p === 'global') throw Error('请先创建或选择项目')
    const range = {
      period: select('usagePeriod').value,
      start: inp('usageStart').value,
      end: inp('usageEnd').value,
      metric: select('usageMetric').value,
    }
    const filter = usageFilter(range)
    const focus = usageFocus.target ? usageFocus : { trace: 'project', target: p }
    const view = (await bridge.settings(p, {
      ...filter,
      ...focus,
      meter: true,
      scenario: select('warmScenario').value,
    })) as Preferences
    if (ticket !== prefsLoad || project !== p || !panel.open) return
    status.textContent =
      scope === 'local'
        ? '本机默认值适用于所有项目。项目额度和时长受本机上限约束。'
        : '恢复继承后使用本机值，未设置时使用内置值。每项单独保存。'
    for (const s of view.items) {
      const line = make('div', '', 'prefLine'),
        label = make('label', s.label),
        description = make('div')
      const id = 'pref-' + s.key
      label.setAttribute('for', id)
      const names: Record<string, string[]> = {
        reduceMotion: ['跟随系统', '减少'],
        warmEnabled: ['关闭', '开启'],
        warmBattery: ['否', '是'],
        warmProvider: ['跟随模型', 'Claude', 'Codex'],
        warmMinutes: ['15', '30', '60', '120'],
      }
      const opts = names[s.key]
      const fmt = (v: number) => (opts && s.key !== 'warmMinutes' ? opts[v] : String(v))
      description.append(
        label,
        make(
          'small',
          '项目生效 ' + fmt(s.value) + ' · ' + s.source + (s[scope] === null ? ' · 未覆盖' : ''),
        ),
      )
      const input = opts ? document.createElement('select') : document.createElement('input')
      if (input instanceof HTMLSelectElement)
        opts.forEach((n, i) => input.add(new Option(n, s.key === 'warmMinutes' ? n : String(i))))
      else {
        input.type = 'number'
        input.min = String(s.min)
        input.max = String(s.max)
        input.required = true
        input.step = '1'
      }
      input.id = id
      input.value = String(s[scope] ?? (scope === 'project' ? s.local : null) ?? s.default)
      const store = async (next: number | null) => {
        if (p !== project || ticket !== prefsLoad || !panel.open) return
        if (next !== null && !input.reportValidity()) return
        try {
          await bridge.setPreference(p, { revision: view.revision, key: s.key, scope, value: next })
          if (p === project && ticket === prefsLoad && panel.open) {
            await showPreferences()
            el(id)?.focus({ preventScroll: true })
          }
        } catch (e) {
          status.textContent = String(e)
          status.scrollIntoView({ block: 'nearest' })
        }
      }
      const reset = button(scope === 'local' ? '恢复默认' : '恢复继承', () => store(null))
      reset.disabled = s[scope] === null
      line.append(
        description,
        input,
        button('保存', () => store(Number(input.value))),
        reset,
      )
      container.append(line)
    }
    const sim = view.preview
    el('warmPreview').textContent =
      sim.provider +
      ' · ' +
      sim.status +
      ' · 模拟时刻 ' +
      (sim.seconds.map((t) => t + ' 秒').join('、') || '无') +
      ' · 共 ' +
      sim.tokens +
      ' Token，模拟估价 ' +
      sim.cost +
      ' 微美元'
    apply.disabled = false
    apply.onclick = () => {
      if (ticket !== prefsLoad || p !== project || !panel.open) return
      neural.applyUsage({ ...range, metric: select('usageMetric').value }, view)
      panel.close()
    }
    const describe = (u: Omit<Meter, 'id'>) =>
      u.calls + ' 回合 · ' + usageAmount(u, false) + ' · ' + usageAmount(u, true)
    const botName = (id: string) => data?.bots.find((b) => b.id === id)?.name ?? id
    const taskName = (id: string) => {
      const t = tasks.get(id)
      return t ? numberOf(t.n) + ' ' + t.title : id
    }
    const picker = document.createElement('select')
    picker.setAttribute('aria-label', '按归属查看回合')
    const add = (trace: string, target: string, label: string) => {
      const option = document.createElement('option')
      option.textContent = label
      option.value = JSON.stringify({ trace, target })
      option.selected = trace === focus.trace && target === focus.target
      picker.append(option)
    }
    add('project', p, '全项目')
    let current = focus.trace === 'project' ? view.projectUsage : undefined
    for (const [trace, group] of [
      ['task', view.byTask],
      ['session', view.bySession],
      ['bot', view.byBot],
    ] as const) {
      for (const row of group) {
        add(
          trace,
          row.id,
          trace === 'task'
            ? '任务 ' + taskName(row.id)
            : trace === 'bot'
              ? 'Bot ' + botName(row.id) + ' · ' + row.id
              : '会话 ' + row.id,
        )
        if (trace === focus.trace && row.id === focus.target) current = row
      }
    }
    if (!current)
      add(
        focus.trace,
        focus.target,
        (focus.trace === 'task' ? taskName(focus.target) : focus.target) + ' · 暂无记录',
      )
    picker.onchange = () => {
      usageFocus = JSON.parse(picker.value)
      void showPreferences()
    }
    usage.append(
      make('strong', '项目 · ' + describe(view.projectUsage)),
      make('p', '任务、会话与 Bot 可能对应同一回合，请勿相加。'),
      picker,
      make('p', current ? describe(current) : '暂无记录'),
    )
    const details = make('div', '', 'usageTurns')
    usage.append(details)
    const appendTurns = (turns: UsageTurn[], offset: number) => {
      for (const r of turns) {
        const line = make('article')
        const amount = usageAmount.bind(null, {
          calls: 1,
          known: Number(r.tokens != null),
          priced: Number(r.cost != null),
          cost: r.cost,
          tokens: r.tokens,
        })
        const label = r.task ? taskName(r.task) : '未绑定任务'
        line.append(
          make('strong', new Date(r.observed).toLocaleString('zh-CN') + ' · ' + label),
          make(
            'p',
            [r.provider, r.model ?? '模型未核实', r.role, amount(false), amount(true)].join(' · '),
          ),
          make(
            'small',
            '输入 ' +
              (r.input ?? '未知') +
              ' · 输出 ' +
              (r.output ?? '未知') +
              ' · 缓存读 ' +
              (r.cached ?? '未知') +
              (r.provider === 'codex' ? '（含在输入）' : ' · 缓存写 ' + (r.created ?? '未知')),
          ),
          make(
            'p',
            '会话 ' +
              r.session +
              ' · 第 ' +
              r.ordinal +
              ' 回合 ' +
              r.id +
              (r.attempt ? ' · 尝试 ' + r.attempt : '') +
              ' · Bot ' +
              (r.bots.map((b) => botName(b) + ' [' + b + ']').join('、') || '无归属证据'),
          ),
        )
        const t = r.task && tasks.get(r.task)
        const event = data?.feed.find(
          (e) => e.target === r.task && e.source?.turn === r.id && e.source.session === r.session,
        )
        if (t)
          line.append(
            button(event ? '定位回合动态' : '查看原任务', () => {
              if (project !== p || ticket !== prefsLoad) return
              panel.close()
              void openCard(t, event?.id).catch(fail)
            }),
          )
        details.append(line)
      }
      const next = offset + turns.length
      if (turns.length && next < (current?.calls ?? 0)) {
        const more = button('更多回合', async () => {
          more.disabled = true
          try {
            const page = (await bridge.settings(p, {
              ...filter,
              ...focus,
              before: turns.at(-1)!.observed,
              last: turns.at(-1)!.id,
            })) as Preferences
            if (project !== p || ticket !== prefsLoad || !panel.open) return
            more.remove()
            appendTurns(page.turns, next)
          } catch {
            more.disabled = false
            more.textContent = '读取失败，重试'
          }
        })
        details.append(more)
      }
    }
    appendTurns(view.turns, 0)
    usage.append(make('h4', '项目模型汇总'))
    for (const row of view.usage) {
      const cost = row.cost == null ? '估价未知' : '估价 $' + (row.cost / 1e6).toFixed(6)
      usage.append(
        make(
          'p',
          [
            row.provider,
            row.model ?? '模型未核实',
            ({ analysis: '分析', review: '复核', executor: '执行' } as Record<string, string>)[
              row.role
            ] ?? row.role,
            row.tokens == null ? '用量未知' : row.tokens + ' Token',
            '已上报 ' + row.known + '/' + row.calls,
            cost + '（' + row.priced + '/' + row.calls + '）',
          ].join(' · '),
        ),
      )
    }
  } catch (e) {
    if (ticket === prefsLoad && project === p && panel.open) status.textContent = String(e)
  }
}
select('warmScenario').onchange = showPreferences
el('openPrefs').onclick = () => {
  select('warmScenario').value = 'idle'
  prefsScope.value = 'project'
  usageFocus = { trace: 'project', target: project }
  select('usagePeriod').value = 'all'
  el('usageDates').hidden = true
  void showPreferences()
}
select('usagePeriod').onchange = () => {
  const range = select('usagePeriod').value === 'range'
  el('usageDates').hidden = !range
  if (range) {
    const date = new Date()
    const day = new Date(date.getTime() - date.getTimezoneOffset() * 60000).toISOString().slice(0, 10)
    inp('usageStart').value = inp('usageEnd').value = day
  }
  void showPreferences()
}
for (const key of ['usageStart', 'usageEnd'])
  inp(key).oninput = () => {
    prefsLoad++
    el<HTMLButtonElement>('usageCanvas').disabled = true
    el('usageSummary').replaceChildren()
  }
el('applyDates').onclick = showPreferences
prefsScope.onchange = showPreferences
el('reloadPrefs').onclick = showPreferences
el('closePrefs').onclick = () => panel.close()
el('checkMac').onclick = async () => {
  const p = project,
    result = el('macResult')
  try {
    const state = (await bridge.macStatus(p)) as { screen: string; trusted: boolean } | null
    if (p !== project || !panel.open) return
    const labels: Record<string, string> = {
      granted: '已允许',
      denied: '已拒绝',
      restricted: '受限',
      'not-determined': '未决定',
    }
    result.textContent = state
      ? '屏幕录制 · ' +
        (labels[state.screen] ?? '未知') +
        '　辅助功能 · ' +
        (state.trusted ? '已信任' : '未信任')
      : '当前系统不适用'
  } catch {
    result.textContent = '无法读取系统状态，仍可使用神经网络工作区。'
  }
}
