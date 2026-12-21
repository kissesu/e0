// 连线只消费页面已获授权的投影。两层画布共用视口坐标，主循环不读布局。
type MeshState = 'active' | 'review' | 'waiting' | 'blocked' | 'idle' | 'done'
type MeshPoint = { x: number; y: number }
type MeshNode = {
  el: HTMLElement
  id: string
  tasks: string[]
  color?: string
  state?: MeshState
  inset?: number
  port?: number
  source?: string
}
type MeshView = {
  project: string
  cards: MeshNode[]
  sessions: MeshNode[]
  events: MeshNode[]
  knownIds?: Iterable<string>
  selected?: string
  paused?: boolean
}
type MeshWire = {
  from: MeshNode
  to: MeshNode
  color: string
  state: MeshState
  task: string
  curve: ReturnType<typeof meshCurve>
  burst: number
}
// 只借用沿途已有的卡片间隙。没有近路时从卡片背后穿过，保留连续的弧线。
function meshGap(a: MeshPoint, b: MeshPoint, tiles: DOMRect[], area: DOMRect, bend: number) {
  const across = tiles.filter((r) => r.width > 0 && r.left > a.x + 1 && r.right < b.x - 1)
  if (!across.length) return
  const center = (a.y + b.y) / 2 + bend * 0.42
  const candidates = across.flatMap((r) => [r.top - 9, r.bottom + 9])
  let best: number | undefined,
    distance = 134
  for (const y of candidates) {
    const delta = Math.abs(center - y)
    if (delta >= distance || y < area.top + 5 || y > area.bottom - 5) continue
    if (across.some((r) => r.top - 4 < y && r.bottom + 4 > y)) continue
    best = y
    distance = delta
  }
  return best
}
// 分段采样弧长，长短曲线上的光点保持相同速度。
function meshCurve(a: MeshPoint, b: MeshPoint, bend: number, via?: number) {
  const dx = b.x - a.x
  const path = new Path2D()
  path.moveTo(a.x, a.y)
  let length = 0
  const points = [{ ...a, length }]
  function segment(x1: number, y1: number, x2: number, y2: number, end: MeshPoint) {
    const start = points[points.length - 1]
    path.bezierCurveTo(x1, y1, x2, y2, end.x, end.y)
    for (let i = 1; i <= 32; i++) {
      const t = i / 32,
        u = 1 - t
      const x = u * u * u * start.x + 3 * u * u * t * x1 + 3 * u * t * t * x2 + t * t * t * end.x
      const y = u * u * u * start.y + 3 * u * u * t * y1 + 3 * u * t * t * y2 + t * t * t * end.y
      const p = points[points.length - 1]
      length += Math.hypot(p.x - x, p.y - y)
      points.push({ x, y, length })
    }
  }
  if (via === undefined) segment(a.x + dx * 0.42, a.y + bend, b.x - dx * 0.42, b.y + bend, b)
  else {
    segment(a.x + dx * 0.175, a.y, a.x + dx * 0.04, via, { x: a.x + dx * 0.5, y: via })
    segment(b.x - dx * 0.04, via, b.x - dx * 0.175, b.y, b)
  }
  function at(distance: number) {
    let lo = 0,
      hi = points.length - 1
    while (hi - lo > 1) {
      const mid = (hi + lo) >> 1
      if (points[mid].length < distance) lo = mid
      else hi = mid
    }
    const p = points[lo],
      q = points[hi],
      t = Math.min(1, Math.max(0, (distance - p.length) / (q.length - p.length || 1)))
    return { x: p.x + (q.x - p.x) * t, y: p.y + (q.y - p.y) * t }
  }
  return { path, length, at, a, b }
}

function meshMatches(w: MeshWire, node: MeshNode) {
  if (!node.tasks.includes(w.task)) return false
  if (node === w.to || node === w.from) return true
  const source = w.from.source ?? w.to.source
  return !node.source ? node.id === w.task : node.source === source
}

function installExecutionMesh(
  root: HTMLElement,
  board: HTMLElement,
  tower: HTMLElement,
  stream: HTMLElement,
  read: () => MeshView,
) {
  const calm = matchMedia('(prefers-reduced-motion: reduce)')
  const mouse = matchMedia('(hover: hover) and (pointer: fine)')
  const layer = (kind: string) => {
    const canvas = document.createElement('canvas')
    canvas.className = 'mesh-layer ' + kind
    canvas.setAttribute('aria-hidden', 'true')
    root.append(canvas)
    return canvas.getContext('2d')!
  }
  const base = layer('mesh-base'),
    lights = layer('mesh-lights')
  let edges: MeshWire[] = [],
    nodes: MeshNode[] = [],
    scope = '',
    initialized = false,
    seen = new Set<string>()
  let selected = '',
    focus: HTMLElement | null = null,
    paused = false,
    enabled = true,
    dirty = true,
    frame = 0
  let tracked = new Set<Element>(),
    moving = new Set<Element>()
  const tint: Partial<Record<MeshState, string>> = {
    review: '#bf9afc',
    waiting: '#f4bb65',
    blocked: '#ff707b',
    done: '#73e1b1',
  }
  const observed = new ResizeObserver(invalidate)
  function request() {
    if (!frame && !document.hidden) frame = requestAnimationFrame(tick)
  }
  function invalidate() {
    dirty = true
    request()
  }
  function size(g: CanvasRenderingContext2D) {
    const d = Math.min(devicePixelRatio, 2, Math.sqrt(8000000 / Math.max(1, innerWidth * innerHeight))),
      w = Math.round(innerWidth * d),
      h = Math.round(innerHeight * d)
    if (g.canvas.width !== w || g.canvas.height !== h) {
      g.canvas.width = w
      g.canvas.height = h
    }
    g.setTransform(d, 0, 0, d, 0, 0)
  }
  function dot(
    g: CanvasRenderingContext2D,
    p: MeshPoint,
    r: number,
    color: string,
    alpha: number,
    ring = false,
  ) {
    g.globalAlpha = alpha
    g.beginPath()
    g.arc(p.x, p.y, r, 0, Math.PI * 2)
    if (ring) {
      g.lineWidth = 1
      g.strokeStyle = color
      g.stroke()
    } else {
      g.fillStyle = color
      g.fill()
    }
  }
  function pin(g: CanvasRenderingContext2D, p: MeshPoint, color: string, alpha: number) {
    dot(g, p, 6, color, alpha * 0.15)
    dot(g, p, 3.1, '#11151a', alpha)
    dot(g, p, 3.1, color, alpha, true)
    dot(g, p, 1.4, color, alpha)
  }
  function paint() {
    const current = nodes.find((n) => n.el === focus)
    const related = current?.tasks ?? (selected ? [selected] : [])
    const lit = new Set<HTMLElement>()
    const traced = (w: MeshWire) => (current ? meshMatches(w, current) : related.includes(w.task))
    base.clearRect(0, 0, innerWidth, innerHeight)
    base.lineCap = 'round'
    for (const w of edges) {
      const on = traced(w),
        fade = related.length && !on,
        alpha = fade ? 0.09 : on ? 0.96 : w.state === 'idle' || w.state === 'done' ? 0.31 : 0.62
      if (on) {
        lit.add(w.from.el)
        lit.add(w.to.el)
      }
      base.strokeStyle = w.color
      base.globalAlpha = alpha * 0.16
      base.lineWidth = on ? 6 : 4
      base.stroke(w.curve.path)
      base.globalAlpha = alpha
      base.lineWidth = on ? 1.75 : 1.18
      base.stroke(w.curve.path)
      pin(base, w.curve.a, w.color, alpha)
      pin(base, w.curve.b, w.color, alpha)
    }
    for (const node of nodes) node.el.classList.toggle('mesh-lit', lit.has(node.el))
    root.classList.toggle('mesh-focus', lit.size > 0)
    lights.canvas.dataset.edges = String(edges.length)
  }
  function measure(now: number) {
    dirty = false
    const view = read()
    if (scope !== view.project) {
      initialized = false
      seen.clear()
      focus = null
      scope = view.project
      edges = []
    }
    const on = enabled && !!scope && root.clientWidth > 0
    const fresh = new Set(view.knownIds ?? view.events.map((n) => n.id))
    const next = on ? [...view.sessions, ...view.cards, ...view.events] : []
    const watch = new Set<Element>([root, board, stream, tower, ...next.map((n) => n.el)])
    for (const el of tracked)
      if (!watch.has(el)) {
        observed.unobserve(el)
        moving.delete(el)
        el.classList.remove('mesh-lit')
      }
    for (const el of watch) if (!tracked.has(el)) observed.observe(el)
    tracked = watch
    const previous = new Map(edges.map((w) => [w.task + ':' + w.from.id + ':' + w.to.id, w.burst]))
    if (!next.some((n) => n.el === focus)) focus = null
    nodes = next
    edges = []
    paused = !!view.paused
    selected = view.selected || ''
    if (!on) {
      for (const g of [lights, base]) if (g.canvas.width) g.canvas.width = 0
      root.classList.remove('mesh-focus')
      lights.canvas.dataset.edges = '0'
      seen = fresh
      return
    }
    size(base)
    size(lights)
    const boardBox = board.getBoundingClientRect(),
      left = tower.getBoundingClientRect(),
      right = stream.getBoundingClientRect()
    const boxes = new Map(nodes.map((n) => [n.el, n.el.getBoundingClientRect()]))
    const tiles = Array.from(
      board.querySelectorAll<HTMLElement>('.card'),
      (el) => boxes.get(el) ?? el.getBoundingClientRect(),
    )
    function anchor(r: DOMRect, box: DOMRect, part: number) {
      const low = Math.max(box.top, r.top, 0) + 5,
        high = Math.min(box.bottom, r.bottom, innerHeight) - 5
      if (!r.width || r.right <= box.left || r.left >= box.right || low > high) return
      return Math.min(high, Math.max(low, r.top + r.height * part))
    }
    const sessions = new Map<string, MeshNode[]>(),
      events = new Map<string, MeshNode[]>()
    for (const n of view.sessions)
      for (const id of n.tasks) sessions.set(id, [...(sessions.get(id) || []), n])
    for (const n of view.events) for (const id of n.tasks) events.set(id, [...(events.get(id) || []), n])
    for (const card of view.cards) {
      const box = boxes.get(card.el)!,
        task = card.id
      const cy = anchor(box, boardBox, 0.43)
      if (cy === undefined) continue
      for (const incoming of [true, false]) {
        const list = (incoming ? sessions : events).get(task) ?? []
        const visible = list.flatMap((n) => {
          const r = boxes.get(n.el)!,
            y = anchor(
              r,
              incoming ? left : right,
              incoming ? 0.5 : Math.min(0.5, (n.port ?? 29) / Math.max(1, r.height)),
            )
          return y === undefined ? [] : [{ n, r, y }]
        })
        visible.forEach(({ n, r, y }, i) => {
          const offset = (k: number, count: number) => (k - (count - 1) / 2) * Math.min(8, 22 / count)
          const spread = offset(i, visible.length)
          const port = anchor(box, boardBox, (incoming ? 0.38 : 0.62) + spread / box.height)!
          const end = anchor(
            r,
            incoming ? left : right,
            (y - r.top + offset(n.tasks.indexOf(task), n.tasks.length)) / r.height,
          )!
          const a = incoming ? { x: r.right, y: end } : { x: box.right, y: port }
          const b = incoming ? { x: box.left, y: port } : { x: r.left - (n.inset ?? 0), y: end }
          if (b.x <= a.x + 3) return
          const from = incoming ? n : card,
            to = incoming ? card : n
          const state = n.state ?? card.state ?? 'idle'
          const color = tint[state] ?? n.color ?? card.color ?? '#62e5c5'
          const isNew = !incoming && initialized && !seen.has(n.id) && !paused && !calm.matches
          const burst = isNew ? now : (previous.get(task + ':' + from.id + ':' + to.id) ?? -Infinity)
          // 让长跨距曲线稍微拱起，邻线分流。遮挡由实体卡片层处理。
          const lift = Math.min(52, (b.x - a.x) * 0.12)
          const bend = spread + (incoming ? -1 : 1) * lift
          const gap = meshGap(a, b, tiles, boardBox, bend)
          const curve = meshCurve(a, b, bend, gap === undefined ? undefined : gap + spread * 0.35)
          edges.push({ from, to, task, color, state, curve, burst })
        })
      }
    }
    seen = fresh
    initialized = true
    paint()
  }
  let last = -Infinity
  function tick(now: number) {
    frame = 0
    if (document.hidden) return
    if (!dirty && !moving.size && now - last < 1000 / 60 - 1) {
      request()
      return
    }
    last = now
    if (dirty || moving.size) measure(now)
    if (!lights.canvas.width) return
    if (moving.size) request()
    lights.clearRect(0, 0, innerWidth, innerHeight)
    if (calm.matches || paused) return
    let animate = false
    for (const w of edges) {
      const { curve, color, state } = w
      if (
        root.classList.contains('mesh-focus') &&
        !(w.from.el.classList.contains('mesh-lit') && w.to.el.classList.contains('mesh-lit'))
      )
        continue
      if (state === 'active' || state === 'review') {
        animate = true
        const count = Math.max(1, Math.round(curve.length / 96))
        for (let j = 0; j < count; j++) {
          const d = (now * 0.07 + (curve.length * j) / count) % curve.length,
            p = curve.at(d)
          dot(lights, p, 4.4, color, 0.16)
          dot(lights, p, 1.75, color, 0.96)
        }
      } else if (state === 'waiting') {
        animate = true
        const strength = (1 + Math.sin(now * 0.003)) / 2
        dot(lights, curve.b, 5 + strength * 3, color, 0.12 + strength * 0.22)
      }
      const age = now - w.burst
      if (age < 0 || age > 1470) continue
      animate = true
      if (age < 820) {
        const t = age / 820,
          d = curve.length * t * t * (3 - 2 * t)
        for (let j = 10; j >= 0; j--)
          if (d >= j * 3) dot(lights, curve.at(d - j * 3), 3 - j * 0.22, color, (11 - j) / 11)
        dot(lights, curve.at(d), 7, color, 0.19)
        dot(lights, curve.at(d), 1.7, 'white', 0.98)
      } else {
        const t = (age - 820) / 650
        dot(lights, curve.b, 3 + 13 * t, color, 0.86 * (1 - t), true)
      }
    }
    if (animate) request()
  }
  function pick(target: EventTarget | null, burst: boolean) {
    const node = target instanceof Element ? nodes.find((n) => n.el.contains(target)) : undefined
    if (focus === (node?.el ?? null)) return
    focus = node?.el ?? null
    if (node && burst && !paused && !calm.matches) {
      const start = performance.now()
      for (const w of edges) if (meshMatches(w, node)) w.burst = start + (w.from.id === w.task ? 820 : 0)
    }
    if (enabled) paint()
    request()
  }
  root.addEventListener('pointerover', (e) => {
    if (mouse.matches) pick(e.target, true)
  })
  root.addEventListener('pointerleave', () => pick(null, false))
  root.addEventListener('focusin', (e) => {
    if (e.target instanceof HTMLElement && e.target.matches(':focus-visible')) pick(e.target, false)
  })
  root.addEventListener('focusout', () => pick(null, false))
  root.addEventListener('scroll', invalidate, true)
  for (const name of ['transitionrun', 'transitioncancel', 'transitionend']) {
    root.addEventListener(name, (e) => {
      const el = e.target
      if (
        !(el instanceof Element) ||
        (e as TransitionEvent).propertyName !== 'transform' ||
        !tracked.has(el)
      )
        return
      if (name === 'transitionrun') moving.add(el)
      else moving.delete(el)
      invalidate()
    })
  }
  window.addEventListener('resize', invalidate)
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
      cancelAnimationFrame(frame)
      frame = 0
      moving.clear()
    } else invalidate()
  })
  calm.addEventListener('change', invalidate)
  invalidate()
  return {
    invalidate,
    setEnabled(value: boolean) {
      enabled = value
      focus = null
      invalidate()
    },
  }
}
