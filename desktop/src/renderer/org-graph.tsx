import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { NetEdge, NetGroup, Network } from '../monitor-api'
import { Id, roles } from './common'
import { Chip, Icon } from './icons'
import { graphRenderer, home, type Camera } from './graph'
import { short, useObserver } from './observation'

export const ended = (g?: NetGroup) => g?.status === '已解散' || g?.status === '已并入'
export const pair = (edge: NetEdge) => JSON.stringify([edge.source, edge.target].sort())
export const label = (key: string) => key === 'human' ? '你' : short(key)
export function RoleMark({ role }: { role: string }) {
  const title = roles[role as keyof typeof roles] ?? role
  return <span className={'av sm' + (role === 'ch' ? ' ch' : '')} title={title}>{title[0]}</span>
}
export function GroupCard({ group: g, open }: { group: NetGroup; open: () => void }) {
  return <button data-group={g.id} aria-label={g.name + ' ' + g.id} onClick={open}
    className={'gn' + (g.id === 'core' ? ' core' : '') + (ended(g) ? ' end' : '')}>
    <span className="gn-h"><Id>{g.id}</Id><Chip state={g.status} small/></span>
    <b className="ellipsis" title={g.name}>{g.name}</b>
    <span className="gn-m"><span className="avs">
      {g.roles?.map(role => <RoleMark key={role} role={role}/>)}
    </span><small className="ellipsis" title={g.merged_into}>{g.member_count} 人{g.merged_into && ' · → ' + short(g.merged_into)}</small></span>
  </button>
}

interface Box { id: string; group?: NetGroup; x: number; y: number; w: number; h: number }
interface Point { x: number; y: number }
const center = (b: Box) => ({ x: b.x + b.w / 2, y: b.y + b.h / 2 })
function arrange(groups: NetGroup[], expanded: string, height: number) {
  const nodes: Box[] = []
  const core = groups.find(g => g.id === 'core')
  const expandedCore = expanded === 'core'
  if (core) nodes.push({ id:'human', x:24, y:22, w:70, h:40 })
  const rest = groups.filter(g => g !== core && g.id !== expanded)
  const cols = Math.max(3, Math.ceil(Math.sqrt(rest.length / 2)))
  const columns = [[40,176],[616,176],[300,176],[40,390],[642,412],[616,22]]
  if (expandedCore) columns.splice(2, 1)
  if (rest.length > 3) {
    const inactive = rest.findIndex(g => ended(g))
    if (inactive >= 0) rest.push(...rest.splice(inactive, 1))
  }
  let count = 0
  for (const group of [core, groups.find(g => g.id === expanded && g !== core), ...rest]) {
    if (!group) continue
    let x, y, w = 176, h = 78
    if (group.id === expanded) {
      x = 244
      y = expandedCore ? (groups.length === 1 ? 122 : 62) : rest.length > 2 ? 284 : 196
      w = 360
      h = height
    } else if (group === core) {
      x = 300
      y = 22
    } else {
      const slot = count++
      const i = slot - columns.length
      x = columns[slot]?.[0] ?? 40 + (i % cols) * 280
      y = columns[slot]?.[1] ?? 618 + Math.floor(i / cols) * 138
    }
    nodes.push({ id: group.id, group, x,y,w,h })
  }
  return nodes
}

// 按卡片边界裁剪实际通信连线。曲线、选中区和消息数字使用相同采样点。
function curve(a: Box, b: Box, boxes: Box[]) {
  const ac = center(a), bc = center(b)
  const horizontal = Math.abs(bc.x - ac.x) > (a.w + b.w) / 2 && Math.abs(bc.y - ac.y) < 160
  const offset = (box: Box, p: Point, q: Point) => horizontal
    ? { x:p.x + Math.sign(q.x - p.x) * box.w / 2, y:p.y }
    : { x:p.x + Math.max(-box.w / 3, Math.min(box.w / 3, (q.x - p.x) / 3)),
      y:p.y + Math.sign(q.y - p.y) * box.h / 2 }
  const start = offset(a, ac, bc), end = offset(b, bc, ac)
  const dx = end.x - start.x, dy = end.y - start.y
  const points: Point[] = []
  const steps = Math.max(8, Math.min(72, Math.ceil(Math.hypot(dx, dy) / 4)))
  for (let i=0; i<=steps; i++) {
    const t = i / steps
    const smooth = t * t * (3 - 2 * t)
    points.push({ x:start.x + dx * (horizontal ? t : smooth), y:start.y + dy * (horizontal ? smooth : t) })
  }
  // 两群之间另有群卡时绕开卡面，以免一条通信在视觉上变为两条。
  const free = (p: Point) => !boxes.some(n => n !== a && n !== b && p.x > n.x - 6 &&
    p.x < n.x + n.w + 6 && p.y > n.y - 6 && p.y < n.y + n.h + 6)
  if (!points.every(free)) {
    for (const amount of [48,-48,96,-96,140,-140,176,-176,215,-215]) {
      const option = points.map((p,i) => {
        const t = Math.min(1, Math.sin(Math.PI * i / steps) * 2.4)
        const shift = amount * t * t * (3 - 2 * t)
        return horizontal ? { x:p.x, y:p.y + shift } : { x:p.x + shift, y:p.y }
      })
      if (option.every(free)) return option
    }
  }
  return points
}
function geometry(nodes: Box[], edges: NetEdge[], visible: Box[], current?: NetEdge) {
  const byId = new Map(nodes.map(n => [n.id, n]))
  const nearby = new Set(visible.map(n => n.id))
  const data: number[] = []
  const labels: { point: Point; edge: NetEdge; kind: string; points: Point[] }[] = []
  const chosenId = current && pair(current)
  for (const edge of edges) {
    const a = byId.get(edge.source), b = byId.get(edge.target)
    if (!a || !b || !edge.count || !(nearby.has(a.id) || nearby.has(b.id))) continue
    const points = curve(a,b,visible)
    const chosen = chosenId === pair(edge)
    const faded = ended(a.group) || ended(b.group)
    const human = a.id === 'human' || b.id === 'human'
    const type = chosen ? 3 : faded ? 2 : human ? 1 : 0
    const width = Math.min(2.5, .4 + edge.count / 48)
    for (let i=1; i<points.length; i++) {
      if (type === 2 && i % 2 === 0) continue
      const p = points[i-1], q = points[i]
      if (chosen) data.push(p.x,p.y,q.x,q.y,4.5,0,4,0)
      data.push(p.x,p.y,q.x,q.y,width,0,type,0)
    }
    const point = [.5,.32,.66,.2,.8,.1,.9].map(t => points[Math.floor(points.length*t)]).find(p =>
      !visible.some(n => p.x > n.x - 12 && p.x < n.x + n.w + 12 && p.y > n.y - 9 && p.y < n.y + n.h + 9) &&
      !labels.some(l => Math.abs(l.point.x-p.x) < 28 && Math.abs(l.point.y-p.y) < 20)) ??
      points[Math.floor(points.length / 2)]
    labels.push({ point, edge, points, kind: chosen ? 'on' : faded ? 'f' : human ? 'h' : '' })
  }
  return { data: new Float32Array(data), labels }
}

function Legend() {
  return <div className="nlg">
    {([['eg','群间消息 · 数字为消息数'],['eh','你与核心团队'],['ef','与已结束的群']] as const).map(([type,text]) =>
      <span key={type}><svg width="28" height="10"><path className={type} d="M1 5H27" strokeWidth={2}/></svg>{text}</span>)}
    <em>连线只表示通信，不表示管理关系</em>
  </div>
}

export function GroupMap({ network, expanded, selected, expand, choose, children }: {
  network: Network; expanded: string; selected?: NetEdge; expand: (id: string) => void
  choose: (edge: NetEdge) => void; children: ReactNode
}) {
  const { report } = useObserver()
  const ref = useRef<HTMLCanvasElement>(null)
  const card = useRef<HTMLDivElement>(null)
  const renderer = useRef<ReturnType<typeof graphRenderer> | undefined>(undefined)
  const [size,setSize] = useState({ width: 0, height: 0 })
  const [height,setHeight] = useState(276)
  const [generation, redraw] = useState(0)
  const [lost, setLost] = useState(false)
  const [position, setPosition] = useState<Camera>()
  const start = useRef<{ x:number; y:number; camera:Camera } | undefined>(undefined)
  const nodes = useMemo(() => arrange(network.groups, expanded, height), [network.groups, expanded, height])
  const zoom = Math.min(1, size.width / 840, size.height / 620)
  const camera = position ?? { ...home, zoom, x:(size.width - 840 * zoom) / 2 }
  const visible = useMemo(() => nodes.filter(n =>
    n.id === expanded || ((n.x + n.w) * camera.zoom + camera.x > -20 &&
      (n.y + n.h) * camera.zoom + camera.y > -20 && n.x * camera.zoom + camera.x < size.width + 20 &&
      n.y * camera.zoom + camera.y < size.height + 20)),
    [nodes,expanded,size,camera.zoom,camera.x,camera.y])
  const scene = useMemo(() => geometry(nodes, network.edges, visible, selected), [nodes,network.edges,visible,selected])
  useLayoutEffect(() => {
    const canvas = ref.current!
    const resize = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect
      setSize({ width,height })
    })
    resize.observe(canvas)
    const init = () => {
      try {
        renderer.current = graphRenderer(canvas)
        setLost(false)
        redraw(v => v + 1)
      } catch (e) { report(e); setLost(true) }
    }
    const onLost = (e: Event) => { e.preventDefault(); setLost(true); renderer.current = undefined }
    canvas.addEventListener('webglcontextlost', onLost)
    canvas.addEventListener('webglcontextrestored', init)
    init()
    return () => {
      resize.disconnect()
      canvas.removeEventListener('webglcontextlost', onLost)
      canvas.removeEventListener('webglcontextrestored', init)
      renderer.current?.dispose()
    }
  }, [report])
  useLayoutEffect(() => {
    const target = card.current
    if (!target) return
    const observer = new ResizeObserver(() => setHeight(target.offsetHeight))
    observer.observe(target)
    return () => observer.disconnect()
  }, [expanded])
  useLayoutEffect(() => {
    if (size.width && size.height && !lost) renderer.current?.draw(scene.data, camera, size.width, size.height)
  }, [size,scene,camera.zoom,camera.x,camera.y,generation,lost])
  function zoomBy(factor: number) {
    const zoom = Math.min(3, Math.max(.2, camera.zoom * factor))
    const x = size.width / 2, y = size.height / 2
    setPosition({ zoom, x:x + (camera.x-x)*zoom/camera.zoom, y:y + (camera.y-y)*zoom/camera.zoom })
  }
  return <div className="net" onPointerDown={e => {
    if (e.button !== 0 || (e.target as Element).closest('button,.gx')) return
    start.current = { x:e.clientX, y:e.clientY, camera }
    e.currentTarget.setPointerCapture(e.pointerId)
  }} onPointerMove={e => {
    const old = start.current
    if (old) setPosition({ ...old.camera, x:old.camera.x+e.clientX-old.x, y:old.camera.y+e.clientY-old.y })
  }} onPointerUp={() => { start.current = undefined }} onLostPointerCapture={() => { start.current = undefined }}>
    <canvas ref={ref} data-groups="" aria-label="群间通信"/>
    <div className="group-world" style={{ transform:'translate(' + camera.x + 'px,' + camera.y + 'px) scale(' + camera.zoom + ')' }}>
      {visible.map(node => <div key={node.id} className="group-position"
        style={{ left:node.x, top:node.y, width:node.w }} ref={node.id === expanded ? card : undefined}>
        {node.id === 'human' ? <div className="you"><span className="av h">人</span>你</div> :
          node.id === expanded ? children : <GroupCard group={node.group!} open={() => expand(node.id)}/>}
      </div>)}
      {!lost && scene.labels.map(({point,edge,kind,points}) => {
        const name = label(edge.source) + ' 与 ' + label(edge.target) + ' · ' + edge.count + ' 条消息'
        return <div className="group-line" key={pair(edge)}>
          <svg width="840" height="620" aria-hidden="true"><polyline fill="none" stroke="transparent" strokeWidth={12}
            points={points.map(p => p.x + ',' + p.y).join(' ')} onPointerDown={e => e.stopPropagation()}
            onClick={() => choose(edge)}><title>{name}</title></polyline></svg>
          <button className={'elab c ' + kind} data-source={edge.source} data-target={edge.target}
            title={name} aria-label={name} style={{ left:point.x, top:point.y }}
            onClick={() => choose(edge)}>{edge.count}</button>
        </div>
      })}
    </div>
    <div className="zoomc">
      <button aria-label="放大" onClick={() => zoomBy(1.3)}><Icon name="plus" size={15}/></button>
      <button aria-label="缩小" onClick={() => zoomBy(1 / 1.3)}><Icon name="minus" size={15}/></button>
      <button aria-label="还原视图" onClick={() => setPosition(undefined)}><Icon name="target" size={15}/></button>
    </div>
    <Legend/>
    {lost && <div className="graph-status"><Chip state="图形已断开"/></div>}
  </div>
}
