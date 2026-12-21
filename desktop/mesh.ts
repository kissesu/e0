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
  phase: number
  bright: boolean
}
// 每条关系保持自己的节奏。卡片重排、事件增减时不重新抽样。
function meshSeed(id: string) {
  let seed = 0
  for (let i = 0; i < id.length; i++) seed = (Math.imul(seed, 31) + id.charCodeAt(i)) | 0
  const n = Math.sin(seed * 12.9898) * 43758.5453
  return n - Math.floor(n)
}
// 固定两端，控制点随跨度和关系标识自然偏转，细丝在同一对端点收束。
function meshCurve(a: MeshPoint, b: MeshPoint, seed: number, spread = 0) {
  const dx = b.x - a.x
  const reach = Math.min(dx * 0.22, 90)
  const bias = (seed - 0.5) * 0.18
  const arc = reach * Math.cos(seed * 4 * Math.PI)
  const x1 = a.x + dx * (0.43 + bias),
    x2 = b.x - dx * (0.4 - bias)
  // 相邻列大落差时顺势倾斜端点切线，避免光点刚离开卡片就急转。
  const dy = b.y - a.y
  const slope = Math.sign(dy) * Math.max(0, Math.abs(dy) - dx) * 0.22
  const y1 = a.y + slope + arc * 0.86 + spread,
    y2 = b.y - slope + arc * 0.42 + spread
  function strand(f: number) {
    const line = new Path2D()
    line.moveTo(a.x, a.y)
    line.bezierCurveTo(x1, y1 + f, x2, y2 - f * 0.35, b.x, b.y)
    return line
  }
  const path = strand(0)
  const fibers = dx > 90 ? [strand(reach * 0.38), strand(-reach * 0.57)] : []
  let length = 0
  const points = [{ ...a, length }]
  for (let i = 1; i <= 48; i++) {
    const t = i / 48,
      u = 1 - t
    const x = u * u * u * a.x + 3 * u * u * t * x1 + 3 * u * t * t * x2 + t * t * t * b.x
    const y = u * u * u * a.y + 3 * u * u * t * y1 + 3 * u * t * t * y2 + t * t * t * b.y
    const p = points[i - 1]
    length += Math.hypot(p.x - x, p.y - y)
    points.push({ x, y, length })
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
  return { path, fibers, length, at, a, b }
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
  const reduced = () => calm.matches || document.body.classList.contains('reduceMesh')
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
  function glow(g: CanvasRenderingContext2D, p: MeshPoint, color: string, alpha: number) {
    dot(g, p, 11, color, alpha * 0.05)
    dot(g, p, 6, color, alpha * 0.18)
    dot(g, p, 2.5, color, alpha * 0.87)
    dot(g, p, 1.3, 'white', alpha * 0.9)
  }
  // 每次脉冲留下逐渐消散的光尾，按真实距离取点，避免长短线速度不一。
  function pulse(w: MeshWire, distance: number, intensity: number) {
    const { curve, color } = w
    const extent = Math.min(60, curve.length * 0.34)
    const n = Math.ceil(extent / 3)
    let prev = curve.at(distance)
    lights.strokeStyle = color
    lights.lineCap = 'round'
    for (let i = 1; i <= n && distance > 0; i++) {
      const tail = curve.at(distance - 3 * i),
        k = 1 - i / (n + 1)
      lights.globalAlpha = intensity * k * k
      lights.lineWidth = 0.7 + 2 * k
      lights.beginPath()
      lights.moveTo(prev.x, prev.y)
      lights.lineTo(tail.x, tail.y)
      lights.stroke()
      prev = tail
      if (distance <= 3 * i) break
    }
    glow(lights, curve.at(distance), color, intensity)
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
        alpha = fade ? 0.09 : on ? 0.96 : w.state === 'idle' || w.state === 'done' ? 0.31 : 0.74
      w.bright = !fade
      if (on) {
        lit.add(w.from.el)
        lit.add(w.to.el)
      }
      base.strokeStyle = w.color
      if (on || w.state === 'active' || w.state === 'review') {
        base.globalAlpha = alpha * 0.08
        base.lineWidth = on ? 10 : 6
        base.stroke(w.curve.path)
        base.lineWidth = 0.8
        base.globalAlpha = alpha * 0.48
        for (const path of w.curve.fibers) base.stroke(path)
      }
      base.globalAlpha = alpha
      base.lineWidth = on ? 1.7 : 1.15
      base.stroke(w.curve.path)
      glow(base, w.curve.a, w.color, alpha)
      glow(base, w.curve.b, w.color, alpha)
    }
    for (const node of nodes) node.el.classList.toggle('mesh-lit', lit.has(node.el))
    root.classList.toggle('mesh-focus', lit.size > 0)
    root.classList.toggle('mesh-visible', edges.length > 0)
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
      root.classList.remove('mesh-focus', 'mesh-visible')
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
          const isNew = !incoming && initialized && !seen.has(n.id) && !paused && !reduced()
          const burst = isNew ? now : (previous.get(task + ':' + from.id + ':' + to.id) ?? -Infinity)
          const phase = meshSeed(task + ':' + from.id + ':' + to.id)
          const curve = meshCurve(a, b, phase, spread)
          edges.push({ from, to, task, color, state, curve, burst, phase, bright: true })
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
    if (reduced() || paused) return
    let animate = false
    for (const w of edges) {
      const { curve, color, state } = w
      if (!w.bright) continue
      const age = now - w.burst
      if ((state === 'active' || state === 'review') && (age < 0 || age > 1470)) {
        animate = true
        const period = 1900 + 1200 * w.phase
        const t = (now / period + w.phase) % 1
        const amount = Math.min(1, t * 8, (1 - t) * 6)
        pulse(w, curve.length * t, amount * 0.95)
      } else if (state === 'waiting') {
        animate = true
        const strength = (1 + Math.sin(now * 0.003)) / 2
        dot(lights, curve.b, 5 + strength * 3, color, 0.12 + strength * 0.22)
      }
      if (age < 0) {
        animate = true
        continue
      }
      if (age > 1470) continue
      animate = true
      if (age < 820) {
        const t = age / 820,
          d = curve.length * t * t * (3 - 2 * t)
        pulse(w, d, 1)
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
    if (node && burst && !paused && !reduced()) {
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
