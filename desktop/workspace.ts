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
type Meter = { id: string; tokens: number | null; known: number; calls: number; cost: number | null }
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
  tokens?: number | null
  partial?: boolean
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
        ? recent.find(
            (x) => x.source && !x.source.attempt && ['analysis', 'simulation'].includes(x.source.role),
          )?.source
        : undefined)
    const state = phase(t)
    const busy = state === 'active' || state === 'review'
    const alert = needs(t),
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
              ('role' in source && source.role === 'simulation'
                ? '消息演练'
                : source.provider === 'claude'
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
function installWorkspace() {
  const desk = el('desk'),
    host = el('neuralHost'),
    search = inp('search'),
    top = desk.querySelector('.top')!
  const history: { time: string; rows: NeuralRow[] }[] = []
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
  let botId = ''
  function botLinks() {
    const list = el('botLinks')
    list.replaceChildren()
    if (!data || !data.bots.some((b) => b.id === botId)) return
    for (const t of tasks.values()) {
      if (t.roles[botId]) list.append(button(numberOf(t.n) + ' · ' + t.title, () => openCard(t)))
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
    const entry = history[index]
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
      trace.roots.size +
      ' · 影响 ' +
      trace.downstream.size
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
            if (history[index] === entry) showHistory(key)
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
    if (kind === 'bot') {
      botId = id
      panel('bots')
      botLinks()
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
    if (name !== 'inbox') el('waitingNet').replaceChildren()
    if (name !== 'search') el('searchResults').replaceChildren()
    desk.dataset.pane = name
    desk.classList.toggle('leftPane', name === 'card' && engine.onRight(selected))
    if (name !== 'bots') {
      botId = ''
      el('botLinks').replaceChildren()
    }
    for (const [id, value] of [
      ['homeNet', ''],
      ['showFeed', 'log'],
      ['showMemory', 'memory'],
      ['showBots', 'bots'],
      ['showInbox', 'inbox'],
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
    for (const node of [desk.querySelector('footer')!, top, el('netNav'), el('netTotals')])
      node.toggleAttribute('inert', index >= 0)
    if (index < 0 && selected) panel('card')
    draw()
  }
  function draw() {
    if (!showing || !data || !history.length) return
    const entry = history[index < 0 ? history.length - 1 : index]
    seek.max = String(history.length - 1)
    seek.value = String(index < 0 ? history.length - 1 : index)
    seek.disabled = history.length < 2
    el('trailTime').textContent =
      index < 0 ? '' : entry.time + ' · 本窗口状态 ' + (index + 1) + ' / ' + history.length
    const rows =
      meter && index < 0
        ? entry.rows.map((r) => {
            const u = byTask.get(r.id)
            return {
              ...r,
              meter: true,
              tokens: u?.tokens ?? null,
              partial: u && u.calls !== u.known,
              more: u?.cost == null ? '费用未上报' : '已报估价 $' + (u.cost / 1e6).toFixed(5),
            }
          })
        : entry.rows
    const empty = el('neuralEmpty')
    empty.hidden = !!rows.length
    if (!rows.length) {
      empty.firstChild!.textContent = index < 0 ? '从第一项任务开始' : '此时还没有任务'
      empty.querySelector('small')!.hidden = index >= 0
    }
    el('netCount').textContent = rows.length + ' 项任务'
    const motion = !!data.reduceMotion || index >= 0 || data.paused
    if (rendered === rows && motion === lastMotion) {
      engine.focus(index < 0 ? selected : historicalId)
      return
    }
    engine.render(
      select('projects').selectedOptions[0]?.text ?? '',
      rows,
      index < 0 ? selected : historicalId,
      motion,
      index >= 0,
    )
    rendered = rows
    lastMotion = motion
  }
  function requestUsage() {
    const p = project,
      key = ++ticket
    clearTimeout(timer)
    timer = window.setTimeout(async () => {
      const day = new Date()
      day.setHours(0, 0, 0, 0)
      try {
        const today = (await bridge.settings(p, { from: day.getTime() })) as Preferences
        if (key !== ticket || !showing || p !== project) return
        const count = today.usage.reduce((a, b) => a + b.known, 0),
          calls = today.usage.reduce((a, b) => a + b.calls, 0)
        const tokens = today.usage.reduce((a, b) => a + (b.tokens ?? 0), 0)
        const cost = today.usage.reduce((a, b) => a + (b.cost ?? 0), 0)
        el('tokenTotal').textContent = count
          ? tokens.toLocaleString() + ' Token' + (count < calls ? '（部分）' : '')
          : calls
            ? '未上报'
            : '暂无记录'
        el('estimated').textContent = calls
          ? today.usage.every((r) => r.priced === r.calls)
            ? '预估费用 $' + (cost / 1e6).toFixed(4)
            : '费用上报不完整'
          : ''
        if (meter) {
          const all = (await bridge.settings(p, {})) as { byTask: Meter[] }
          if (key !== ticket || !showing || p !== project || !meter) return
          byTask = new Map(all.byTask.map((r) => [r.id, r]))
          draw()
        }
      } catch {
        if (key !== ticket) return
        el('tokenTotal').textContent = '暂时无法读取'
        el('estimated').textContent = ''
        byTask.clear()
        draw()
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
      const reviewingLatest = index >= 0 && index === history.length - 1
      stamp = signature
      // 只保留本窗口观察到的投影，丢弃原文和旧标题，切换授权范围时清空。
      const prior = history.at(-1)
      if (prior)
        prior.rows = prior.rows.map((r) => ({
          ...r,
          records: [],
          more: '',
          title: r.status,
          bots: [],
          session: undefined,
        }))
      const limit = Math.max(3, Math.min(64, Math.floor(12000 / (rows.length || 1))))
      while (history.length >= limit) {
        if (index === 0) history.splice(1, 1)
        else {
          history.shift()
          if (index > 0) index--
        }
      }
      history.push({ rows, time: new Date().toLocaleTimeString('zh-CN', { hour12: false }) })
      if (reviewingLatest) {
        draw()
        if (historicalId) showHistory(historicalId)
      }
    }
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
    const pending = rows.filter((r) => r.alert)
    el('showInbox').dataset.count = String(pending.length + data.proposals.length)
    el('showFeed').dataset.count = String(data.proposals.length)
    if (desk.dataset.pane === 'bots' && botId) botLinks()
    if (desk.dataset.pane === 'inbox') {
      if (!pending.length && !data.proposals.length) panel('')
      else inbox()
    }
    if (index < 0) draw()
    else {
      seek.max = String(history.length - 1)
      seek.value = String(index)
    }
  }
  function reset() {
    if (index >= 0) review(-1)
    history.length = 0
    rendered = undefined
    stamp = usageKey = ''
    showing = meter = false
    host.hidden = true
    ticket++
    clearTimeout(timer)
    byTask.clear()
    engine.enable(false)
    panel('')
    el('waitingNet').replaceChildren()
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
  function inbox() {
    const items = [...tasks.values()].filter(needs)
    if (!items.length && !data?.proposals.length) {
      toast('暂时没有需要处理的事项')
      return
    }
    el('waitingNet').replaceChildren(
      ...items.map((t) =>
        button(numberOf(t.n) + ' · ' + labels[t.stage] + ' · ' + t.title, () => openCard(t)),
      ),
    )
    for (const x of data?.proposals ?? []) {
      el('waitingNet').append(
        button(x.bot + ' · ' + x.title, () => {
          if (data?.proposals.includes(x)) return activity('proposal-' + x.id)
        }),
      )
    }
    panel('inbox')
  }
  el('showMemory').onclick = () => panel(desk.dataset.pane === 'memory' ? '' : 'memory')
  el('showBots').onclick = () => panel(desk.dataset.pane === 'bots' ? '' : 'bots')
  el('showFeed').onclick = () => void activity()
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
  el('netUsage').onclick = () => {
    select('usagePeriod').value = 'today'
    void showPreferences()
  }
  el('meter').onclick = () => {
    meter = !meter
    el('meter').setAttribute('aria-pressed', String(meter))
    if (meter) {
      requestUsage()
      toast('外环为任务累计 Token，独立 Bot 用量仅计入项目')
    }
    draw()
  }
  el('rewind').onclick = () => {
    if (history.length) review(history.length - 1)
  }
  el('liveNet').onclick = () => review(-1)
  seek.oninput = () => review(Number(seek.value))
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
        engine.locate(desk.querySelector<HTMLElement>('.side')!.getBoundingClientRect().left)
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
    activity,
  }
}
