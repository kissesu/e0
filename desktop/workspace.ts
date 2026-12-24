declare function dependencyTrace(
  items: Map<string, Task> | Map<string, NeuralRow>,
  id: string,
): {
  upstream: Set<string>
  downstream: Set<string>
  roots: Set<string>
  waiting: Set<string>
}
// 画布只接收当前窗口可读的数据。所有会改变任务的动作继续走原详情与 IPC。
type Meter = {
  id: string
  tokens: number | null
  known: number
  priced: number
  calls: number
  cost: number | null
}
type NeuralRow = {
  id: string
  number: number
  code: string
  title: string
  status: string
  unstarted: boolean
  attempt: boolean
  done: boolean
  delivery: string | null
  rev: number
  busy: boolean
  alert: boolean
  failed: boolean
  more: string
  deps: string[]
  session?: { id: string; label: string }
  bots: { id: string; name: string }[]
  records: { id: string; text: string; source: string; time: string }[]
  meter?: boolean
  amount?: number | null
  amountLabel?: string
}
declare function installNeuralCanvas(
  root: HTMLElement,
  selectNode: (id: string, stamp?: string, kind?: string) => void,
): {
  render(name: string, rows: NeuralRow[], id: string, reduced: boolean, reviewing: boolean): void
  enable(on: boolean): void
  pause(on: boolean): void
  focus(id: string): void
  onRight(id: string): boolean
  locate(detailLeft: number): void
  reset(): void
}
function neuralProjection(view: View, list: Task[]): NeuralRow[] {
  const bots = new Map(view.bots.map((b) => [b.id, b.name]))
  const records = new Map<string, Feed[]>()
  for (const event of view.feed) {
    const list = records.get(event.target) ?? []
    if (list.length < 16) list.push(event)
    records.set(event.target, list)
  }
  return list.map((t) => {
    const recent = records.get(t.id) ?? []
    const source =
      t.executor ??
      (!t.attempt
        ? recent.find((x) => x.source && !x.source.attempt && x.source.role === 'analysis')?.source
        : undefined)
    const state = phase(t)
    const busy = state === 'active' || state === 'review'
    const alert = stopped(t) || !!trouble(t),
      failed = state === 'blocked' || (t.status === 'delivered' && !t.delivery)
    const first = t.deps.map((id) => tasks.get(id)).find((x) => x && !x.delivery)
    const assigned = Object.keys(t.roles)
      .filter((id) => bots.has(id))
      .map((id) => ({ id, name: bots.get(id)! }))
    return {
      id: t.id,
      number: t.n,
      code: numberOf(t.n),
      title: t.title,
      status: labels[t.stage] ?? t.stage,
      unstarted: t.status === 'pending' || t.status === 'ready',
      attempt: !!t.attempt,
      done: !!t.delivery,
      delivery: t.delivery,
      rev: t.rev,
      busy,
      alert,
      failed,
      deps: t.deps.slice(),
      more: first ? '等待 ' + numberOf(first.n) : t.detail,
      session: source
        ? {
            id: source.session,
            label:
              (source.provider === 'claude'
                ? 'Claude'
                : source.provider === 'codex'
                  ? 'Codex'
                  : source.provider) +
              ' · ' +
              source.session.slice(-5),
          }
        : undefined,
      bots: assigned,
      records: recent
        .filter((e) => e.type !== 'pending' && e.type !== 'ready')
        .map((e) => ({
          id: e.id,
          text: e.text.slice(0, 240),
          source: e.source
            ? e.source.provider + ' · ' + e.source.session.slice(-6)
            : (labels[e.type] ?? '任务记录'),
          time: new Date(e.time).toLocaleTimeString('zh-CN', { hour12: false }),
        })),
    }
  })
}
type UsageRange = { period: string; start: string; end: string; metric: string }
function usageFilter(range: UsageRange) {
  const { period } = range
  if (period === 'all') return {}
  if (period === 'range') {
    const from = new Date(range.start + 'T00:00:00')
    const end = new Date(range.end + 'T00:00:00')
    if (!(from <= end)) throw Error('请选择有效的开始、结束日期')
    return { from: from.getTime(), until: end.setDate(end.getDate() + 1) }
  }
  const start = new Date()
  start.setHours(0, 0, 0, 0)
  const until = new Date(start)
  until.setDate(until.getDate() + 1)
  if (period === 'week') start.setDate(start.getDate() - ((start.getDay() + 6) % 7))
  if (period === 'month') start.setDate(1)
  return { from: start.getTime(), until: until.getTime() }
}
function usageAmount(u: Omit<Meter, 'id'> | undefined, cost: boolean) {
  if (!u?.calls) return '暂无记录'
  const value = cost ? u.cost : u.tokens
  return (
    (value == null
      ? '未上报'
      : cost
        ? '$' + (value / 1e6).toFixed(4)
        : value.toLocaleString() + ' Token')
  )
}
function defaultRange() {
  return { period: 'today', start: '', end: '', metric: 'tokens' }
}
function installWorkspace() {
  const desk = el('desk'),
    host = el('neuralHost'),
    search = inp('search'),
    top = desk.querySelector('.top')!
  type Point = {
    key: string
    time: number
    rev: number
    id: string | null
    number: number | null
    kind: string
    stage: string
    state: string | null
  }
  type Past = Meter &
    Pick<NeuralRow, 'number' | 'rev' | 'delivery' | 'deps' | 'status'> & {
      stage: string
      bots: string[]
      session: string | null
      turn: string | null
    }
  let points: Point[] = []
  let live: NeuralRow[] = []
  let frame = { time: '', rows: [] as NeuralRow[] }
  let revision = 0,
    entered = ''
  const events = select('trailEvents'),
    date = inp('trailDate')
  function caption(e: Point) {
    const actions: Record<string, string> = {
      project: '项目建立',
      edit: '修订',
      reopen: '重开返工',
      role: '责任变更',
      pending: '建卡',
      verified: '交付核验',
    }
    const states: Record<string, string> = {
      queued: '排队',
      sending: '发送中',
      accepted: '已接收',
      completed: '完成',
      interrupted: '中断',
      cancelled: '取消',
      reconciling: '核对中',
      failed: '失败',
    }
    const event = e.state
      ? '会话 · ' + (states[e.state] ?? '进展')
      : (actions[e.kind] ?? labels[e.stage] ?? e.stage)
    return (
      new Date(e.time).toLocaleString('zh-CN', { hour12: false }) +
      ' · ' +
      (e.number == null ? '' : numberOf(e.number) + ' · 修订 ' + e.rev + ' · ') +
      event
    )
  }
  function pastRow(r: Past): NeuralRow {
    const status = labels[r.stage] ?? r.stage
    const failed = ['blocked', 'failed', 'held', 'isolated'].includes(r.stage)
    const amountLabel = r.calls ? usageAmount(r, false) + ' · ' + usageAmount(r, true) : '暂无用量记录'
    return {
      id: r.id,
      rev: r.rev,
      number: r.number,
      code: numberOf(r.number),
      title: '历史任务',
      status,
      done: !!r.delivery,
      delivery: r.delivery,
      unstarted: ['pending', 'ready'].includes(r.status),
      attempt: false,
      failed,
      busy: ['running', 'merging'].includes(r.status),
      alert: failed,
      more: amountLabel,
      amountLabel,
      meter: true,
      amount: r.tokens,
      deps: r.deps,
      records: [],
      bots: r.bots.map((id) => ({ id, name: 'Bot · ' + id.slice(-6) })),
      session: r.session
        ? {
            id: r.session,
            label: '会话 · ' + r.session.slice(-6) + (r.turn ? ' · 回合 ' + r.turn.slice(-6) : ''),
          }
        : undefined,
    }
  }
  async function jump(i: number) {
    const point = points[i]
    if (!point || index < 0) return
    const key = ++revision
    frame = { time: '读取中', rows: [] }
    review(i)
    try {
      const rows: NeuralRow[] = []
      for (;;) {
        const result = (await bridge.rewind(project, { at: point.key, after: rows.at(-1)?.number })) as {
          rows: Past[]
          more: boolean
        }
        if (key !== revision) return
        rows.push(...result.rows.map(pastRow))
        if (!result.more) break
      }
      frame = { time: caption(point), rows }
      draw()
      if (point.id) showHistory(point.id)
    } catch {
      if (key === revision) unavailable()
    }
  }
  function unavailable() {
    points = []
    events.replaceChildren()
    frame = { time: '历史不可用或授权已变更', rows: [] }
    review(0)
  }
  async function timeline(before?: string) {
    const key = ++revision
    points = []
    events.replaceChildren()
    el<HTMLButtonElement>('trailOlder').disabled = true
    frame = { time: '读取中', rows: [] }
    review(0)
    const day = new Date(date.value + 'T00:00:00')
    try {
      const page = (await bridge.rewind(project, {
        before,
        until: date.value ? day.setDate(day.getDate() + 1) : undefined,
      })) as { events: Point[]; more: boolean }
      if (key !== revision) return
      points = page.events.reverse()
      events.replaceChildren(...points.map((e) => make('option', caption(e))))
      el<HTMLButtonElement>('trailOlder').disabled = !page.more
      if (points.length) return jump(points.length - 1)
      frame = { time: '此范围没有可回看的记录', rows: [] }
      draw()
    } catch {
      if (key === revision) unavailable()
    }
  }
  const seek = inp('seek')
  let showing = false,
    meter = false,
    index = -1,
    paused = false,
    stamp = '',
    ticket = 0,
    usageKey = '',
    timer = 0
  let rendered: NeuralRow[] | undefined,
    lastMotion = false
  let byTask = new Map<string, Meter>()
  let bySession = new Map<string, Meter>()
  let byBot = new Map<string, Meter>()
  function clearUsage() {
    byTask.clear()
    bySession.clear()
    byBot.clear()
  }
  let range = defaultRange()
  let reading = '读取中'
  let botId = ''
  function showBot(id: string) {
    if (!data?.bots.some((b) => b.id === id)) return
    if (index >= 0) review(-1)
    botId = id
    panel('bots')
    botLinks()
    el('botLinks').scrollIntoView?.({ block: 'nearest' })
  }
  function botLinks() {
    const list = el('botLinks')
    list.replaceChildren()
    if (!data || !data.bots.some((b) => b.id === botId)) return
    if (meter) list.append(button('查看 Bot 用量', () => openUsage('bot', botId)))
    for (const t of tasks.values()) {
      const role = t.roles[botId]
      if (!role && !t.discoveries?.some((source) => source.botId === botId)) continue
      const origin = role ? (role === 'lead' ? '主责' : '协作') : '提案来源'
      list.append(
        button(origin + ' · ' + numberOf(t.n) + ' · ' + t.title, () => openCard(t, undefined, true)),
      )
    }
    for (const proposal of data.proposals) {
      if (![proposal, ...proposal.sources].some((x) => x.botId === botId)) continue
      list.append(
        button('查看提案 · ' + proposal.title, async () => {
          if (!data?.proposals.includes(proposal)) return
          await activity('proposal-' + proposal.id)
        }),
      )
    }
  }
  let historicalId = ''
  function showHistory(id: string) {
    if (index < 0) return
    const entry = frame
    const items = new Map(entry.rows.map((r) => [r.id, r]))
    const row = items.get(id)
    if (!row) return
    historicalId = id
    engine.focus(id)
    engine.locate(Infinity)
    const trace = dependencyTrace(items, id)
    el('trailTime').textContent =
      row.code +
      ' · ' +
      row.status +
      ' · 阻塞源 ' +
      [...trace.roots].filter((k) => items.has(k)).length +
      ' · 影响 ' +
      trace.downstream.size +
      ' · ' +
      row.amountLabel +
      (row.session ? ' · ' + row.session.label : '') +
      ([...trace.upstream].some((k) => !items.has(k)) ? ' · 前置记录缺失' : '')
    el('trailTime').title = el('trailTime').textContent
    const links = el('trailLinks')
    links.replaceChildren()
    for (const key of [...trace.upstream, ...trace.downstream]) {
      const target = items.get(key)
      if (!target) continue
      const label = trace.roots.has(key) ? '阻塞源' : trace.upstream.has(key) ? '前置' : '下游'
      links.append(
        button(
          label +
            ' ' +
            target.code +
            ' · 修订 ' +
            target.rev +
            ' · ' +
            target.status +
            (target.delivery && !trace.waiting.has(key) ? ' · 已满足' : ''),
          () => {
            if (index >= 0 && frame === entry) showHistory(key)
          },
        ),
      )
    }
  }
  const engine = installNeuralCanvas(el('neuralViewport'), (id, event, kind) => {
    if (index >= 0) {
      showHistory(id)
      return
    }
    if (meter && (kind === 'bot' || kind === 'session' || kind === 'project' || kind === 'task')) {
      openUsage(kind, kind === 'session' ? (event ?? '') : kind === 'project' ? project : id)
      return
    }
    if (kind === 'bot') {
      showBot(id)
      return
    }
    if (kind === 'project') {
      void activity()
      return
    }
    const t = tasks.get(id)
    if (!t) {
      closePane()
      return
    }
    const record =
      kind === 'session'
        ? data?.feed.find((x) => x.target === id && x.source?.session === event)?.id
        : event
    void openCard(t, record).catch(fail)
  })
  function panel(name: string) {
    if (name !== desk.dataset.pane) {
      el('waitingNet').replaceChildren()
      waitingKey = ''
    }
    if (name !== 'search') el('searchResults').replaceChildren()
    desk.dataset.pane = name
    if (paneTitles[name]) el('sideTitle').textContent = paneTitles[name]
    desk.classList.toggle('leftPane', name === 'card' && engine.onRight(selected))
    if (name !== 'bots') {
      botId = ''
      el('botLinks').replaceChildren()
    }
    for (const [id, value] of [
      ['homeNet', ''],
      ['showChat', 'chat'],
      ['showFeed', 'log'],
      ['showMemory', 'memory'],
      ['showBots', 'bots'],
      ['showInbox', 'inbox'],
      ['showFailures', 'failures'],
    ])
      el(id).classList.toggle('active', name === value)
  }
  function closePane() {
    if (index >= 0) {
      review(-1)
      return
    }
    if (selected) {
      void closeTask()
      return
    }
    panel('')
  }
  async function activity(event?: string) {
    const generation = serial
    if (index >= 0) review(-1)
    if (selected && targeted(mode()) && !(await changeMode('task'))) return
    if (generation !== serial || !showing) return
    selected = ''
    panel('log')
    paintBoard()
    paintFeed(true)
    returnToFeed()
    if (event) focusRecord(event)
  }
  function review(i: number) {
    historicalId = ''
    rendered = undefined
    el('trailLinks').replaceChildren()
    index = i
    el('trail').hidden = index < 0
    el('rewind').setAttribute('aria-pressed', String(index >= 0))
    if (index >= 0) panel('')
    desk.classList.toggle('replaying', index >= 0)
    for (const node of [
      desk.querySelector('footer')!,
      top,
      el('netNav'),
      el('netTotals'),
      el('settings'),
      el('openPrefs'),
    ])
      node.toggleAttribute('inert', index >= 0)
    if (index < 0) {
      revision++
      points = []
      frame = { time: '', rows: [] }
      events.replaceChildren()
      date.value = ''
      el('trailNew').textContent = ''
      if (selected) panel('card')
    }
    draw()
  }
  function draw() {
    if (!showing || !data) return
    const entry = index < 0 ? { rows: live, time: '' } : frame
    seek.max = String(Math.max(0, points.length - 1))
    seek.value = String(Math.max(0, index))
    events.selectedIndex = index
    seek.disabled = points.length < 2
    el('trailTime').textContent = entry.time
    el('trailTime').title = entry.time
    const describe = (u?: Meter) =>
      reading || (!u ? '暂无记录' : [usageAmount(u, false), usageAmount(u, true)].join(' · '))
    const rows =
      meter && index < 0
        ? entry.rows.map((r) => {
            const u = byTask.get(r.id)
            return {
              ...r,
              meter: true,
              amount: range.metric === 'cost' ? u?.cost : u?.tokens,
              amountLabel: reading || usageAmount(u, range.metric === 'cost'),
              more: describe(u),
              session: r.session && {
                ...r.session,
                label: r.session.label + ' · ' + describe(bySession.get(r.session.id)),
              },
              bots: r.bots.map((b) => ({ ...b, name: b.name + ' · ' + describe(byBot.get(b.id)) })),
            }
          })
        : entry.rows
    const empty = el('neuralEmpty')
    empty.hidden = !!rows.length
    if (!rows.length) {
      if (empty.firstChild) empty.firstChild.textContent = index < 0 ? '从第一项任务开始' : entry.time
      empty.querySelector('small')!.hidden = index >= 0
    }
    el('netCount').textContent = rows.length + ' 项任务'
    const motion = !!data.reduceMotion || index >= 0 || data.paused
    if (rendered === rows && motion === lastMotion) {
      engine.focus(index < 0 ? selected : historicalId)
      return
    }
    engine.render(
      index >= 0 ? '历史' : (select('projects').selectedOptions[0]?.text ?? ''),
      rows,
      index < 0 ? selected : historicalId,
      motion,
      index >= 0,
    )
    rendered = rows
    lastMotion = motion
  }
  function openUsage(trace = 'project', target = project) {
    select('usagePeriod').value = range.period
    select('usageMetric').value = range.metric
    inp('usageStart').value = range.start
    inp('usageEnd').value = range.end
    el('usageDates').hidden = range.period !== 'range'
    usageFocus = { trace, target }
    void showPreferences()
  }
  function displayUsage(view: Preferences) {
    const u = view.projectUsage
    reading = ''
    byTask = new Map(view.byTask.map((r) => [r.id, r]))
    bySession = new Map(view.bySession.map((r) => [r.id, r]))
    byBot = new Map(view.byBot.map((r) => [r.id, r]))
    el('usageLabel').textContent =
      ({ today: '今日', week: '本周', month: '本月', all: '累计' } as Record<string, string>)[
        range.period
      ] + '用量'
    if (range.period === 'range') el('usageLabel').textContent = range.start + ' 至 ' + range.end
    el('tokenTotal').textContent = usageAmount(u, false)
    el('estimated').textContent = u.calls ? usageAmount(u, true) : ''
    if (meter && index < 0) draw()
  }
  function requestUsage() {
    const p = project,
      key = ++ticket
    clearTimeout(timer)
    timer = window.setTimeout(async () => {
      try {
        const result = (await bridge.settings(p, { ...usageFilter(range), meter: true })) as Preferences
        if (key === ticket && showing && p === project) displayUsage(result)
      } catch {
        if (key !== ticket || p !== project) return
        reading = '暂时无法读取'
        el('tokenTotal').textContent = reading
        el('estimated').textContent = ''
        clearUsage()
        if (index < 0) draw()
      }
    }, 150)
  }
  function update() {
    if (!showing || !data) return
    const list = [...tasks.values()].sort((a, b) => a.n - b.n)
    const rows = neuralProjection(data, list)
    const done = rows.filter((t) => t.done).length
    el('ratio').textContent = done + ' / ' + rows.length
    const progress = el<HTMLProgressElement>('netDelivery')
    progress.max = Math.max(1, rows.length)
    progress.value = done
    const signature = JSON.stringify(rows)
    if (stamp !== signature) {
      stamp = signature
      live = rows
    }
    if (index >= 0 && data.cursor !== entered) el('trailNew').textContent = '有新进展'
    const key =
      new Date().toDateString() +
      ':' +
      (data.feed.find((e) => e.source && e.type !== 'delta' && e.type !== 'tool')?.id ?? '') +
      ':' +
      data.feed.find((e) => e.source)?.source?.state
    if (key !== usageKey) {
      usageKey = key
      requestUsage()
    }
    const pending = list.filter(needs).length + data.proposals.length + Number(!!data.shortage)
    el('showInbox').dataset.count = String(pending)
    el('showFailures').dataset.count = String(list.filter(faulty).length)
    el('showFeed').dataset.count = String(data.proposals.length)
    if (desk.dataset.pane === 'bots' && botId) botLinks()
    if (desk.dataset.pane === 'inbox') inbox()
    if (desk.dataset.pane === 'failures') failures()
    if (index < 0) draw()
  }
  function reset() {
    if (index >= 0) review(-1)
    live = []
    rendered = undefined
    stamp = usageKey = ''
    showing = meter = false
    range = defaultRange()
    reading = '读取中'
    el('usageLabel').textContent = '今日用量'
    host.hidden = true
    ticket++
    clearTimeout(timer)
    clearUsage()
    engine.enable(false)
    panel('')
    el('waitingNet').replaceChildren()
    waitingKey = ''
    el('tokenTotal').textContent =
      el('estimated').textContent =
      el('ratio').textContent =
      el('netCount').textContent =
      el('trailTime').textContent =
        ''
    el('meter').setAttribute('aria-pressed', 'false')
  }
  el('homeNet').onclick = () => {
    closePane()
    engine.reset()
  }
  el('showInbox').onclick = inbox
  el('showFailures').onclick = failures
  // 内容没有变化时保留原按钮，焦点和按下的位置不受刷新影响。
  let waitingKey = ''
  function waitingList(name: string, state: unknown, build: () => HTMLElement[], empty: string) {
    panel(name)
    const key = JSON.stringify([name, state])
    if (key === waitingKey) return
    waitingKey = key
    const items = build()
    el('waitingNet').replaceChildren(...(items.length ? items : [make('p', empty, 'hint')]))
  }
  const summary = (t: Task) => [t.id, t.n, t.rev, t.stage, t.title, trouble(t), retryable(t)]
  function inbox() {
    const items = orderedTasks().filter(needs),
      proposals = data?.proposals ?? []
    waitingList(
      'inbox',
      [items.map(summary), proposals.map((x) => [x.id, x.bot, x.title]), !!data?.shortage],
      () => [
        ...(data?.shortage
          ? [make('p', '资源不足 · 磁盘可用空间不足，新任务暂不派发，请清理空间', 'waitingNote')]
          : []),
        ...items.map((t) => {
          const { cause, text } = trouble(t)!
          return button(numberOf(t.n) + ' · ' + causes[cause] + ' · ' + t.title + '\n' + text, () =>
            openWaiting(t),
          )
        }),
        ...proposals.map((x) =>
          button(x.bot + ' · ' + x.title, () => {
            if (data?.proposals.some((y) => y.id === x.id)) return activity('proposal-' + x.id)
          }),
        ),
      ],
      '没有需要你处理的事项。需求取舍、账号登录、macOS 授权和资源不足会列在这里。',
    )
  }
  function failures() {
    const items = orderedTasks().filter(faulty)
    waitingList(
      'failures',
      items.map(summary),
      () =>
        items.map((t) => {
          const row = make('div', '', 'failure')
          row.append(
            button(
              numberOf(t.n) + ' · ' + labels[t.stage] + ' · ' + t.title + '\n' + trouble(t)!.text,
              () => openWaiting(t),
            ),
          )
          if (retryable(t)) row.append(button('重试', () => retryTask(t), 'primary'))
          return row
        }),
      '没有技术失败。测试失败、复核不通过、断线和沙箱故障会列在这里，可直接重试。',
    )
  }
  // 列表保留期间任务可能已有新快照，按编号取当前的一份。
  function openWaiting(t: Task) {
    const current = tasks.get(t.id)
    if (current) return openCard(current)
  }
  el('showMemory').onclick = () => panel(desk.dataset.pane === 'memory' ? '' : 'memory')
  el('showBots').onclick = () => panel(desk.dataset.pane === 'bots' ? '' : 'bots')
  el('showFeed').onclick = () => void activity()
  el('showChat').onclick = () => void discuss()
  async function discuss() {
    if (index >= 0) review(-1)
    if (selected) await closeTask()
    selected = ''
    panel('chat')
    paintBoard()
    await openDiscussion()
  }
  el('closePane').onclick = closePane
  el('symbolKey').onclick = () => el<HTMLDialogElement>('keyHelp').showModal()
  el('resetNet').onclick = () => engine.reset()
  el('hold').onclick = () => {
    paused = !paused
    engine.pause(paused)
    el('hold').setAttribute('aria-pressed', String(paused))
    el('hold').title = paused ? '继续画面动效' : '暂停画面动效，不影响执行'
    el('hold')
      .querySelector('path')!
      .setAttribute('d', paused ? 'M6 4v16l14-8Z' : 'M7 5v14m10-14v14')
  }
  el('netUsage').onclick = () => openUsage()
  el('meter').onclick = () => {
    meter = !meter
    el('meter').setAttribute('aria-pressed', String(meter))
    if (meter) {
      requestUsage()
      toast(
        '外环按已报' + (range.metric === 'cost' ? '估价' : 'Token') + '绘制，未上报不计零。左栏可选时段',
      )
    }
    draw()
  }
  el('rewind').onclick = () => {
    if (!data || index >= 0) return
    entered = data.cursor
    return timeline()
  }
  el('liveNet').onclick = () => review(-1)
  seek.oninput = () => jump(Number(seek.value))
  events.onchange = () => jump(events.selectedIndex)
  date.onchange = () => {
    if (index >= 0) void timeline()
  }
  el('trailOlder').onclick = () => {
    if (index >= 0 && points.length) return timeline(points[0].key)
  }
  const links = make('div')
  links.id = 'botLinks'
  el('bot').before(links)
  const waiting = make('div')
  waiting.id = 'waitingNet'
  el('bot').before(waiting)
  search.addEventListener('focus', () => {
    if (showing && index < 0) {
      panel('search')
      paintSearch()
    }
  })
  search.addEventListener('keydown', (e) => {
    if (showing && e.key === 'Enter' && !e.isComposing) {
      e.preventDefault()
      el('searchResults').querySelector<HTMLButtonElement>('.taskResult')?.click()
    }
  })
  return {
    showBot,
    discuss,
    start() {
      reset()
      showing = true
      host.hidden = false
      engine.enable(true)
      if (selected) panel('card')
      if (data) paint()
    },
    reset,
    update,
    card(locateDependency = false) {
      if (!showing) return
      if (index >= 0) review(-1)
      const locate = locateDependency || desk.dataset.pane === 'search'
      panel('card')
      if (locate) {
        if (!locateDependency) {
          search.blur()
          search.value = ''
        }
        desk.classList.remove('leftPane')
        // 详情面板从右侧滑入，动画期间的屏幕坐标偏右。按布局位置居中，目标才会停在可见区域正中。
        engine.locate(desk.getBoundingClientRect().left + desk.querySelector<HTMLElement>('.side')!.offsetLeft)
      }
    },
    close() {
      if (showing) panel('')
    },
    escape() {
      if (!showing) return
      if (index >= 0) {
        review(-1)
        return
      }
      if (desk.dataset.pane === 'search') {
        search.value = ''
        search.blur()
        panel('')
        return
      }
      closePane()
    },
    applyUsage(chosen: UsageRange, view: Preferences) {
      ticket++
      clearTimeout(timer)
      range = chosen
      meter = true
      el('meter').setAttribute('aria-pressed', 'true')
      displayUsage(view)
    },
    activity,
  }
}
