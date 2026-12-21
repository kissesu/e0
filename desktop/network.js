// 仅索引当前视图里的硬依赖。交付凭证来自 Rust 的 current_delivery。
function dependencyTrace(items, id) {
  const upstream = new Set(),
    downstream = new Set(),
    roots = new Set(),
    waiting = new Set()
  const links = []
  if (id && items.has(id)) {
    const next = new Map()
    for (const item of items.values()) {
      for (const dep of item.deps ?? []) {
        if (!next.has(dep)) next.set(dep, [])
        next.get(dep).push(item.id)
      }
    }
    function walk(result, children, reverse) {
      const queue = [id]
      for (const parent of queue) {
        for (const child of children(parent) ?? []) {
          links.push(reverse ? [child, parent] : [parent, child])
          if (result.has(child)) continue
          result.add(child)
          queue.push(child)
        }
      }
    }
    walk(upstream, (key) => items.get(key)?.deps, true)
    walk(downstream, (key) => next.get(key), false)
    // 即使中间节点有交付，上游失效也必须沿路径显示。
    for (const key of [id, ...upstream, ...downstream]) {
      const item = items.get(key)
      if (!item?.delivery) waiting.add(key)
    }
    for (const key of waiting)
      for (const child of next.get(key) ?? [])
        if (upstream.has(child) || downstream.has(child) || child === id) waiting.add(child)
    for (const key of upstream)
      if (waiting.has(key) && !items.get(key)?.deps?.some((dep) => waiting.has(dep))) roots.add(key)
  }
  return { upstream, downstream, roots, waiting, links }
}

// 桌面只负责把授权视图交给原稿，并把选中项映射回业务 ID。
// build-network.cjs 按受校验的原始源文件生成静态脚本，无运行期代码拼接。
function installNeuralCanvas(root, choose) {
  const layers = root.querySelector('#neuralLabels'),
    badges = root.querySelector('#neuralBadges'),
    leaders = root.querySelector('#neuralLines'),
    outerHint = root.querySelector('#outerHint'),
    tip = document.getElementById('neuralTip')
  const $ = (q) =>
    ({ '#view': root, '#pointers': leaders, '#labels': layers, '#tip': tip })[q] || root.querySelector(q)
  const clamp = (x, a, b) => Math.min(b, Math.max(a, x))
  const sceneIds = [],
    sessionKeys = [],
    signals = [],
    labelRoots = [],
    tags = [],
    medals = [],
    pointers = []
  const drawer = { hidden: true },
    rail = null,
    model = {},
    clock = new Map()
  const compactBoard = () => false,
    taskName = (j) => lanes[j].code
  const snapshot = (j, t) =>
    signals[j]?.findLast((e) => e.at <= t) ?? { node: { birth: Infinity, j, id: -1 } }
  const describe = (e) => e.source,
    sceneClock = (at) => clock.get(at),
    owner = (e) => e.source
  let lanes = [],
    rows = [],
    others = [],
    byNumber = new Map(),
    selected = '',
    dx = 0,
    dy = 0
  let enabled = false,
    live = false,
    stopped = false,
    reduced = false,
    frame = 0,
    last = 0,
    shape = ''
  const parent = {
    taskOrbit: () => others,
    openTask(number) {
      const row = byNumber.get(number)
      if (row) chooseNode({ task: row.id, kind: 'task' }, null)
    },
  }
  // 原稿桥接层稍后统一平移绘制和拾取表。定位需要保留裁剪前的目标。
  let locating = null
  function visibleOuter(t, x, y, depth) {
    x += dx
    y += dy
    if (locating?.id === t.id) locating.point = { x, y, depth }
    return depth > 0 && x >= 2 && x <= W - 2 && y >= 2 && y <= H - 2
  }
  /* @original scene */
  /* @original draw */
  /* @original labels */
  /* @original captions */
  let items = new Map(),
    trace = dependencyTrace(items, ''),
    historyView = false
  const pulses = new Set()
  function dependencies() {
    if (!trace.links.length && !wires.size) return
    const positions = new Map()
    for (const p of outskirts) positions.set(byNumber.get(p.id)?.id, p)
    for (const node of tasks) positions.set(node.task, node.p)
    const active = new Set()
    for (const [from, to] of trace.links) {
      const a = positions.get(from),
        b = positions.get(to)
      if (!a || !b) continue
      const key = JSON.stringify([from, to])
      active.add(key)
      let line = wires.get(key)
      if (!line) {
        line = document.createElementNS('http://www.w3.org/2000/svg', 'path')
        leaders.prepend(line)
        wires.set(key, line)
      }
      const x = b.x - a.x,
        y = b.y - a.y,
        len = Math.max(1, Math.hypot(x, y))
      const mx = a.x + x / 2 - y * 0.09,
        my = a.y + y / 2 + x * 0.09,
        u = (x / len) * 5,
        v = (y / len) * 5
      const curve = 'M' + a.x + ' ' + a.y + ' Q' + [mx - y * 0.09, my + x * 0.09, b.x, b.y].join(' ')
      line.setAttribute(
        'd',
        curve +
          ' M' +
          [mx - u - v, my - v + u].join(' ') +
          ' L' +
          [mx, my, mx - u + v, my - v - u].join(' '),
      )
      const done = !trace.waiting.has(from)
      line.dataset.done = String(done)
      line.setAttribute(
        'class',
        lanes.includes(items.get(from)) && lanes.includes(items.get(to)) ? 'prereq' : 'outerDependency',
      )
      line.setAttribute('stroke', done ? '#6ddcc190' : items.get(from).failed ? '#ff7979' : '#ffbd5e')
      if (line.pulse) {
        if (!done || historyView || model.still || calm.matches) line.pulse.remove()
        else line.pulse.setAttribute('d', curve)
      }
      if (done && pulses.has(key) && !model.still && !calm.matches) {
        const pulse = line.cloneNode(false)
        pulse.setAttribute('d', curve)
        pulse.setAttribute('pathLength', '100')
        pulse.setAttribute('stroke-dasharray', '14 100')
        pulse.setAttribute('stroke', '#aaffea')
        line.pulse = pulse
        leaders.append(pulse)
        const animation = pulse.animate([{ strokeDashoffset: 14 }, { strokeDashoffset: -100 }], {
          duration: 640,
        })
        animation.onfinish = () => {
          pulse.remove()
          if (line.pulse === pulse) delete line.pulse
        }
      }
    }
    pulses.clear()
    for (const [key, path] of wires)
      if (!active.has(key)) {
        path.pulse?.remove()
        path.remove()
        wires.delete(key)
      }
  }
  const originalAngle = angle
  let heldAngle = null
  /* @original interactions */
  const originalLabels = labelNodes
  const roles = { task: '任务', session: '会话', project: '项目', bot: '领域 Bot', event: '进展' }
  const badgeName = (n) => (n.kind === 'task' ? taskName(n.j) : n.title)
  function text(el, tag, value) {
    const child = document.createElement(tag)
    child.textContent = value
    el.append(child)
  }
  function fillTag(el, n, action) {
    el.replaceChildren()
    el.dataset.task = n.task || ''
    el.className = 'neuralTag ' + n.kind + (action ? ' actionTag' : ' tagNode')
    if (action) {
      text(el, 'em', '进展')
      text(el, 'span', n.title)
    } else if (n.kind === 'task') {
      text(el, 'code', taskName(n.j))
      text(el, 'b', lanes[n.j].title)
    } else if (n.kind === 'bot') {
      text(el, 'code', n.title + ' · 协作')
      text(el, 'b', n.event.related.map(taskName).join(' / '))
    } else text(el, 'code', n.title)
  }
  function makeSlots() {
    for (const n of labelRoots) {
      const el = document.createElement('span')
      el.className = 'medal ' + n.kind
      el.style.setProperty('--a', colors[n.j])
      el.dataset.task = n.task || ''
      el.append(document.getElementById('glyph-' + n.kind).content.cloneNode(true))
      badges.append(el)
      medals.push(el)
    }
    for (let i = 0; i < labelRoots.length + tasks.length; i++) {
      const el = document.createElement('button')
      el.hidden = true
      layers.append(el)
      tags.push(el)
      const line = document.createElementNS('http://www.w3.org/2000/svg', 'path')
      line.setAttribute('opacity', '.65')
      leaders.append(line)
      pointers.push(line)
    }
  }
  function relates(n, focus) {
    if (!focus || focus === hub || n === hub || n === focus) return true
    if (n.j === 3) return focus.j === 3 ? n === focus : n.event.related.includes(focus.j)
    if (focus.j === 3) return focus.event.related.includes(n.j)
    return n.j === focus.j || trace.upstream.has(n.task) || trace.downstream.has(n.task)
  }
  let meterMax = 1
  labelNodes = () => {
    const overlay = marks.getContext('2d')
    overlay.clearRect(0, 0, W, H)
    if (rows[0]?.meter) {
      overlay.strokeStyle = '#6ddcc1'
      overlay.lineWidth = 1.5
      for (const point of outskirts) {
        const row = byNumber.get(point.id)
        if (!(row?.amount > 0)) continue
        overlay.beginPath()
        overlay.arc(point.x, point.y, Math.sqrt(16 + (900 * row.amount) / meterMax), 0, Math.PI * 2)
        overlay.stroke()
      }
    }
    /* @original density */
    root.dataset.detail = layers.dataset.detail = String(level)
    originalLabels()
    for (const [i, tag] of tags.entries()) {
      if (tag.hidden) continue
      const n = nodes[Number(tag.dataset.node)]
      const quiet =
        (level >= 4 && i >= labelRoots.length) ||
        (((level === 0 && i >= tasks.length) || (level === 1 && i >= labelRoots.length)) &&
          ui.selected?.j !== n.j)
      tag.classList.toggle('quiet', quiet)
      pointers[i].style.visibility = quiet ? 'hidden' : ''
      if (i >= lanes.length) continue
      const r = lanes[i],
        code = tag.querySelector('code')
      const line = r.meter ? r.amountLabel : r.code + (level >= 3 || r.alert ? ' · ' + r.status : '')
      if (code.textContent !== line) code.textContent = line
    }
    dependencies()
    expandedLabels()
  }
  function clearScene() {
    hideTip()
    for (const layer of [layers, badges, leaders]) layer.replaceChildren()
    for (const list of [
      nodes,
      edges,
      states,
      tasks,
      agents,
      sceneIds,
      sessionKeys,
      signals,
      labelRoots,
      medals,
      tags,
      pointers,
    ])
      list.length = 0
    captions.clear()
    wires.clear()
    clock.clear()
    nodes.push(hub)
    placed = []
    outskirts = []
    ui.selected = ui.edge = null
  }
  function populate() {
    clearScene()
    sessionKeys.push(...lanes.map((r) => r.session?.id ?? r.id))
    sceneIds.push(...lanes.map((r) => r.number))
    /* @original anchors */
    // 原稿三条链都配有示例助手。无会话的任务不能生成虚假助手、连线或执行记录。
    for (let j = lanes.length - 1; j >= 0; j--) {
      if (lanes[j].session) continue
      const a = agents[j]
      nodes.splice(nodes.indexOf(a), 1)
      agents.splice(j, 1)
      edges.splice(2 * j, 2)
      if (lanes[j].attempt || lanes[j].busy) join(hub, tasks[j], 98, 0.033, j)
    }
    nodes.forEach((n, i) => (n.id = i))
    const bots = new Map()
    for (const [j, r] of lanes.entries()) {
      for (const b of r.bots) {
        if (!bots.has(b.id)) bots.set(b.id, { j: 3, key: b.id, at: -68, related: [], title: b.name })
        bots.get(b.id).related.push(j)
      }
      // 物理时间独立于业务时间。沿用原稿的预计算区间，文字仅使用回执时间。
      signals.push(r.records.map((e, i) => ({ ...e, j, key: e.id, at: -2 - i * 4 - j })).reverse())
    }
    const all = [...signals.flat(), ...bots.values()].sort((a, b) => a.at - b.at)
    /* @original growth */
    labelRoots.push(...tasks, ...agents, hub, ...[...bots.values()].map((e) => e.node))
    compile()
    makeSlots()
  }
  let camera, pendingLocation
  function render(name, input, id, motion, reviewing = false) {
    const previous = items
    items = new Map(input.map((r) => [r.id, r]))
    pulses.clear()
    if (!reviewing && !historyView && selected === id && !motion && !stopped) {
      for (const [from, to] of trace.links) {
        if (previous.has(from) && !previous.get(from).delivery && items.get(from)?.delivery)
          pulses.add(JSON.stringify([from, to]))
      }
    }
    if (reviewing && !historyView)
      camera = { dx, dy, yaw: ui.yaw, pitch: ui.pitch, scale: ui.scale, rotate: ui.rotate, heldAngle }
    pendingLocation = undefined
    historyView = reviewing
    if (!outerHint.hidden) hideTip()
    rows = input
    reduced = motion
    byNumber = new Map(rows.map((r) => [r.number, r]))
    // 原稿的 sceneIds 只放当前主链。留空的槽位不能截走 taskOrbit 的待办和交付点。
    const importance = (r) => (r.busy ? 0 : r.alert ? 1 : r.session ? 2 : 3)
    lanes = rows
      .filter((r) => !r.unstarted && !r.done)
      .sort((a, b) => importance(a) - importance(b) || a.number - b.number)
      .slice(0, 3)
    const next = JSON.stringify(
      lanes.map((r) => [
        r.id,
        r.session?.id,
        r.attempt || r.busy,
        r.bots.map((b) => b.id),
        r.records.map((e) => e.id),
      ]),
    )
    if (shape !== next) {
      shape = next
      populate()
    }
    others = rows
      .filter((r) => !sceneIds.includes(r.number))
      .map((r) => ({
        id: r.number,
        title: r.title,
        bot: r.bots[0] ? Math.floor(dustSeed(r.bots[0].id)() * 3) : r.number % 3,
        state: r.done ? 3 : r.unstarted ? 0 : r.alert || r.failed ? 2 : r.busy ? 1 : 0,
      }))
    meterMax = rows.reduce((max, r) => Math.max(max, r.amount || 0), 1)
    hub.title = '项目 · ' + name
    model.still = stopped || reduced
    for (const [j, r] of lanes.entries()) {
      tasks[j].task = r.id
      tasks[j].title = r.code + ' · ' + r.title + ' · ' + r.status + (r.more ? ' · ' + r.more : '')
      const mark = medals[j]
      mark.dataset.task = r.id
      mark.classList.toggle('meter', !!r.meter && r.amount > 0)
      mark.style.setProperty('--pad', 13 - Math.sqrt(169 + (900 * (r.amount || 0)) / meterMax) + 'px')
      for (const [i, e] of signals[j].entries()) {
        const record = r.records[r.records.length - 1 - i]
        Object.assign(e, record)
        clock.set(e.at, e.time)
        Object.assign(e.node, { title: e.text, task: r.id, record: e.id })
        e.title = e.text
      }
    }
    for (const n of agents) Object.assign(n, { title: lanes[n.j].session.label, task: lanes[n.j].id })
    for (const n of labelRoots)
      if (n.kind === 'bot') {
        n.title = lanes[n.event.related[0]].bots.find((b) => b.id === n.event.key).name
      }
    for (const tag of tags) delete tag.dataset.node
    for (const entry of captions.values()) entry.level = 0
    live = rows.some((r) => r.busy)
    root.dataset.tasks = String(rows.length)
    root.dataset.outer = String(others.length)
    const legend = document.getElementById('neuralLegend')
    legend.replaceChildren()
    for (const [j, r] of lanes.entries()) {
      const s = document.createElement('span')
      s.style.setProperty('--dot', colors[j])
      s.textContent = r.code + ' · ' + (r.meter ? r.amountLabel : r.status)
      legend.append(s)
    }
    if (lanes.some((r) => r.bots.length)) {
      const s = document.createElement('span')
      s.style.setProperty('--dot', colors[3])
      s.textContent = '领域 Bot'
      legend.append(s)
    }
    focus(id)
    if (!reviewing && camera) {
      ;({ dx, dy, heldAngle } = camera)
      Object.assign(ui, {
        yaw: camera.yaw,
        pitch: camera.pitch,
        scale: camera.scale,
        rotate: camera.rotate,
      })
      camera = undefined
    }
  }
  function focus(id) {
    if (id && id !== selected) heldAngle = freezeAngle || angle()
    if (!id) release()
    if (selected !== id) pulses.clear()
    trace = dependencyTrace(items, id)
    selected = id
    ui.selected = tasks.find((n) => n.task === id) || null
    invalidate()
  }
  function chooseNode(n, edge) {
    if (!n) {
      release()
      choose('')
      return
    }
    if (n.task) heldAngle = freezeAngle || angle()
    hideTip()
    ui.edge = edge
    choose(
      n.kind === 'bot' ? n.event.key : n.task || '',
      n.kind === 'session' ? lanes[n.j].session.id : n.record,
      n.kind,
    )
  }
  function hideTip() {
    ui.hover = ui.over = freezeAngle = null
    outerHint.hidden = tip.hidden = true
    outerHint.textContent = ''
    tip.textContent = ''
    canvas.style.cursor = 'grab'
  }
  function showTip(n, x, y, edge = null) {
    freezeAngle ??= angle()
    ui.hover = n
    ui.over = edge
    canvas.style.cursor = 'pointer'
    tip.textContent = n.title + (n.record ? ' · ' + n.event.time : '')
    tip.style.left = clamp(x + (x > W / 2 ? -294 : 22), 10, W - 288) + 'px'
    tip.style.top = clamp(y + 20, 82, H - 140) + 'px'
    tip.hidden = false
    invalidate()
  }
  function moveOver(e) {
    const x = e.offsetX,
      y = e.offsetY
    if (!outerHint.hidden) {
      freezeAngle ??= angle()
      ui.hover = ui.over = null
      tip.hidden = true
      canvas.style.cursor = 'pointer'
      invalidate()
      return
    }
    const { n, edge } = pointAt(x, y)
    if (n) showTip(n, x, y, edge)
    else if (freezeAngle) {
      hideTip()
      invalidate()
    }
  }
  layers.addEventListener('pointerover', (e) => {
    const el = e.target.closest('[data-node]')
    const n = el && nodes[+el.dataset.node]
    if (n && n.p) showTip(n, n.p.x, n.p.y)
  })
  layers.addEventListener('pointerleave', () => {
    hideTip()
    invalidate()
  })
  layers.addEventListener('click', (e) => {
    const el = e.target.closest('[data-node]')
    if (el) chooseNode(nodes[+el.dataset.node], null)
  })
  function refresh() {
    invalidate()
  }
  function invalidate() {
    if (enabled && !frame && !document.hidden) frame = requestAnimationFrame(tick)
  }
  function tick(now) {
    frame = 0
    if (!enabled || document.hidden || !W || !H || lost || !states.length) return
    const moving = live && !stopped && !reduced && !calm.matches
    if (moving && last && now - last < 1000 / 36 - 0.95) {
      invalidate()
      return
    }
    if (moving) {
      if (last) ui.t += Math.min(0.05, (now - last) / 1000)
      sampleQuality(now)
    }
    last = moving ? now : 0
    draw()
    if (moving) invalidate()
  }
  function reset() {
    pendingLocation = undefined
    heldAngle = null
    dx = dy = ui.yaw = ui.pitch = 0
    ui.rotate = !calm.matches
    ui.scale = 1
    hideTip()
    // 重置前后可能处于同一档，立即同步可见投影，避免滚轮沿用旧位置。
    if (enabled && !document.hidden && states.length) draw()
    invalidate()
  }
  const observer = new ResizeObserver(() => {
    if (enabled) resize()
  })
  observer.observe(root)
  document.addEventListener('visibilitychange', () => {
    last = 0
    if (!document.hidden && enabled && pendingLocation !== undefined) {
      api.locate(pendingLocation)
      pendingLocation = undefined
    }
    invalidate()
  })
  calm.addEventListener('change', () => {
    if (calm.matches) ui.rotate = false
    invalidate()
  })
  const api = {
    render,
    focus,
    reset,
    enable(on) {
      enabled = on
      if (on) resize()
      else {
        camera = pendingLocation = undefined
        historyView = false
        clearScene()
        shape = selected = ''
        lanes = rows = others = []
        byNumber.clear()
        items.clear()
        pulses.clear()
        trace = dependencyTrace(items, '')
        hub.title = ''
        live = false
        root.dataset.tasks = '0'
        root.dataset.outer = '0'
        document.getElementById('neuralLegend').replaceChildren()
        reset()
        ui.t = 0
        surface.width = sky.width = marks.width = 0
      }
    },
    onRight(id) {
      const r = rows.find((t) => t.id === id)
      const p = tasks.find((n) => n.task === id)?.p || outskirts.find((o) => o.id === r?.number)
      return (p?.x ?? 0) > W / 2
    },
    pause(on) {
      stopped = on
      model.still = stopped || reduced
      invalidate()
    },
    locate(detailLeft = Infinity) {
      if (!enabled || document.hidden) {
        pendingLocation = detailLeft
        return
      }
      const row = rows.find((t) => t.id === selected)
      if (!row || !states.length || !W || !H || lost) return
      hideTip()
      heldAngle ??= angle()
      locating = { id: row.number }
      try {
        draw()
        // 极端旋转、缩小时投影可能落到相机后方，仅此时恢复正视角。
        if (locating.point?.depth <= 0) {
          heldAngle = [0, 0]
          draw()
        }
        const p = ui.selected?.p || locating.point
        if (!p) return
        const width = clamp(detailLeft - root.getBoundingClientRect().left, 0, W)
        dx += width / 2 - p.x
        dy += H / 2 - p.y
        invalidate()
      } finally {
        locating = null
      }
    },
  }
  return api
}
