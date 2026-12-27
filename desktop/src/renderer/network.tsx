import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { Category, NetEdge, NetGroup, NetProject, Network } from '../monitor-api'
import { date, Dialog, Empty, Id, roles, sameDay, time } from './common'
import { Chip, Icon } from './icons'
import { graphRenderer, home, type Camera } from './graph'
import { clock, openEvent, short, symbol, tone, useEvents, useObserver, useQuery } from './observation'

interface Frame { project: NetProject; x: number; y: number; w: number; h: number }
interface Point { id: string; name: string; group?: NetGroup; x: number; y: number; r: number; room: number }
interface Line { source: Point; target: Point; weight: number; edge: NetEdge }
type Hit = { point: Point } | { line: Line } | { frame: Frame }
interface Size { width: number; height: number }
const clamp = (n: number, min: number, max: number) => Math.max(min, Math.min(max, n))
const radius = (r: number, zoom: number) => clamp(r * zoom ** .6, 1, 48)

function projectFrames(projects: NetProject[], { width, height }: Size) {
  if (!projects.length || !width || !height) return []
  const columns = Math.min(projects.length, Math.max(1, Math.round(Math.sqrt(projects.length * width / height * .68))))
  const rows = Math.ceil(projects.length / columns)
  const top = projects.length === 1 ? Math.max(90, height * .24) : 155
  const w = Math.max(206, (width - 16) / columns)
  const h = Math.max(148, (height - top) / rows)
  return projects.map((project, i) => ({ project, x: i % columns * w + 16,
    y: top + Math.floor(i / columns) * h, w: w - 16, h: h - 14 }))
}

function layout({ groups, edges }: Network, frames: Frame[], { width, height }: Size) {
  const points: Point[] = []
  const lines: Line[] = []
  const frameMap = new Map(frames.map(f => [f.project.id, f]))
  const core = groups.find(g => g.id === 'core')
  const solo = frames.length === 1 && !!core?.project_ids?.includes(frames[0].project.id)
  const empty = groups.length === 1 && (!frames.length || solo)
  if (core) {
    const y = !frames.length || solo && empty ? height * .56 : solo ? frames[0].y + 66 : 92
    points.push({ id: 'human', name: '你', x: width / 2, y: empty ? height * .14 : 30, r: 20, room: 100 })
    points.push({ id: core.id, name: core.name, group: core, x: width / 2, y,
      r: Math.min(30, 8 + core.member_count * 1.3), room: 220 })
  }
  const grouped = new Map<string, NetGroup[]>()
  for (const group of groups) {
    if (group.id === 'core') continue
    const key = group.project_id
    if (!grouped.has(key)) grouped.set(key, [])
    grouped.get(key)!.push(group)
  }
  for (const [key, list] of grouped) {
    const frame = frameMap.get(key)
    if (!frame) continue
    const start = solo ? 114 : 28
    const available = Math.max(40, frame.h - start)
    const columns = Math.max(1, Math.round(Math.sqrt(list.length * frame.w / available * .8)))
    const rows = Math.ceil(list.length / columns)
    const dy = available / rows
    list.forEach((group, i) => {
      const row = Math.floor(i / columns)
      const dx = frame.w / Math.min(columns, list.length - row * columns)
      const room = Math.min(dx, dy * 1.6)
      points.push({ id: group.id, name: group.name, group,
        x: frame.x + (i % columns + .5) * dx, y: frame.y + start + (row + .43) * dy,
        r: Math.min(Math.min(dx, dy) * .3, 8 + group.member_count * 1.3), room })
    })
  }
  const byId = new Map(points.map(p => [p.id, p]))
  for (const edge of edges) {
    const source = byId.get(edge.source)
    const target = byId.get(edge.target)
    if (source && target && edge.count > 0) {
      lines.push({ source, target, edge, weight: Math.min(4, .4 + edge.count / 48) })
    }
  }
  const data = new Float32Array((points.length + lines.length) * 8)
  let offset = 0
  for (const { source, target, weight } of lines) {
    const human = source.id === 'human' || target.id === 'human'
    data.set([source.x, source.y, target.x, target.y, weight, 0, human ? 1 : 0, 0], offset)
    offset += 8
  }
  for (const point of points) {
    const type = point.id === 'human' ? 3 : point.id === 'core' ? 2 : 1
    data.set([point.x, point.y, 0, 0, point.r, type, point.group?.status === '协作中' ? 1 : 0, 0], offset)
    offset += 8
  }
  return { points, lines, data }
}

function hit(scene: ReturnType<typeof layout>, frames: Frame[], camera: Camera, sx: number, sy: number): Hit | undefined {
  const x = (sx - camera.x) / camera.zoom
  const y = (sy - camera.y) / camera.zoom
  for (const p of scene.points) {
    const r = radius(p.r, camera.zoom)
    const dx = Math.abs(x - p.x) * camera.zoom
    const dy = (y - p.y) * camera.zoom
    if (dx * dx + dy * dy < (r + 5) ** 2) return { point: p }
  }
  for (const line of scene.lines) {
    const a = line.source, b = line.target
    const dx = b.x - a.x, dy = b.y - a.y
    const along = clamp(((x - a.x) * dx + (y - a.y) * dy) / (dx * dx + dy * dy), 0, 1)
    if (Math.hypot(x - a.x - along * dx, y - a.y - along * dy) * camera.zoom < 5) return { line }
  }
  const frame = frames.find(f => x > f.x && x < f.x + f.w && y > f.y && y < f.y + f.h)
  if (frame) return { frame }
}

function NetLabels({ scene, camera, size }: {
  scene: ReturnType<typeof layout>; camera: Camera; size: Size
}) {
  const { x, y, zoom } = camera
  return <>{scene.points.map(point => {
    const left = point.x * zoom + x
    let top = point.y * zoom + y
    if (left < 0 || left > size.width || top < 0 || top > size.height) return null
    const group = point.group
    if (!group) return <b key={point.id} className="you-label" style={{ left, top }}>你</b>
    const room = point.room * zoom
    if (room < 64 && group.id !== 'core') return null
    const simple = scene.points.length < 3 && group.id === 'core'
    top += radius(point.r, zoom) + (group.id === 'core' ? 10 : 5)
    return <div className="network-label" key={point.id} style={{ left, top, maxWidth: simple ? 290 : room - 5 }}>
      <span>{group.id === 'core' ? group.name : short(group.id) + ' ' + group.name}</span>
      {simple && <small>{group.member_count} 名成员 · {group.task_count} 项任务 · {group.status}</small>}
    </div>
  })}</>
}

function Graph({ project, group, from, to, network, setVisibleGroups }: {
  project?: string; group?: string; from?: number; to?: number; network: Network; setVisibleGroups: (groups: NetGroup[]) => void
}) {
  const { location, go, report, disconnected } = useObserver()
  const ref = useRef<HTMLCanvasElement>(null)
  const renderer = useRef<ReturnType<typeof graphRenderer> | undefined>(undefined)
  const drag = useRef<{ x: number; y: number; prev: Camera; moved: boolean } | undefined>(undefined)
  const [size, setSize] = useState<Size>({ width: 0, height: 0 })
  const [camera, setCamera] = useState(home)
  const [restores, setRestores] = useState(0)
  const [lost, setLost] = useState(false)
  const [tip, setTip] = useState<{ x: number; y: number; text: string }>()
  const [selection, select] = useState<Hit>()
  const projects = project == null ? network.projects : network.projects.filter(p => p.id === project)
  const frames = projectFrames(projects, size)
  const visible = frames.filter(f => (f.x + f.w) * camera.zoom + camera.x >= 0 &&
    (f.y + f.h) * camera.zoom + camera.y >= 0 && f.x * camera.zoom + camera.x <= size.width &&
    f.y * camera.zoom + camera.y <= size.height)
  const filtered = project != null || !!group || !!from || !!to
  const request = !!size.width && (filtered || !!visible.length)
  const page = useQuery(request ? {
    kind: 'network', project_id: project, group_id: group, from, to, visible_projects: visible.map(f => f.project.id),
  } : undefined)
  const saved = useRef<Network | undefined>(undefined)
  useEffect(() => { if (page) saved.current = page }, [page])
  const input = page ?? (disconnected ? saved.current : undefined) ?? network
  const ready = size.width > 0 && (!request || !!page)
  const scene = useMemo(() => layout(input, frames, size), [input, network.projects, project, size])
  useEffect(() => {
    if (ready && !group) setVisibleGroups(input.groups)
  }, [ready, group, input, setVisibleGroups])
  useEffect(() => {
    if (location.group_id && ready) {
      const point = scene.points.find(p => p.id === location.group_id)
      if (point) select({ point })
    }
  }, [location, ready])
  useLayoutEffect(() => {
    const canvas = ref.current!
    const resize = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect
      if (width && height) setSize({ width, height })
    })
    resize.observe(canvas)
    const init = () => {
      try {
        renderer.current = graphRenderer(canvas)
        setLost(false)
        setRestores(n => n + 1)
      } catch (error) {
        setLost(true)
        report(error)
      }
    }
    const onLost = (e: Event) => {
      e.preventDefault()
      renderer.current = undefined
      setLost(true)
    }
    const wheel = (e: WheelEvent) => {
      e.preventDefault()
      zoomAt(Math.exp(-clamp(e.deltaY, -120, 120) * .003), e.offsetX, e.offsetY)
    }
    canvas.addEventListener('webglcontextlost', onLost)
    canvas.addEventListener('webglcontextrestored', init)
    canvas.addEventListener('wheel', wheel, { passive: false })
    init()
    return () => {
      renderer.current?.dispose()
      resize.disconnect()
      canvas.removeEventListener('webglcontextlost', onLost)
      canvas.removeEventListener('webglcontextrestored', init)
      canvas.removeEventListener('wheel', wheel)
    }
  }, [report])
  useLayoutEffect(() => {
    const canvas = ref.current!
    if (lost || !size.width || !renderer.current) return
    renderer.current.draw(scene.data, camera, size.width, size.height)
    canvas.dataset.revision = String(Number(canvas.dataset.revision || 0) + 1)
  }, [size, scene, camera, restores, lost])
  function zoomAt(factor: number, x = size.width / 2, y = size.height / 2) {
    setTip(undefined)
    setCamera(c => {
      const zoom = clamp(c.zoom * factor, .22, 30)
      return { zoom, x: x + (c.x - x) * zoom / c.zoom, y: y + (c.y - y) * zoom / c.zoom }
    })
  }
  function activate(item?: Hit) {
    setTip(undefined)
    if (!item) return
    if ('frame' in item) {
      go({ page: 'groups', project_id: item.frame.project.id, from, to })
    } else if ('point' in item && item.point.group && (item.point.id !== 'core' || input.groups.length > 1)) {
      go({ page: 'groups', project_id: item.point.group.project_id || project, group_id: item.point.id, from, to })
    } else if ('line' in item && item.line.source.group && item.line.target.group) {
      const { source, target } = item.line
      go({ page: 'groups', project_id: project ?? (source.group!.project_id || target.group!.project_id),
        source: source.id, target: target.id, from, to })
    } else if ('point' in item && !item.point.group) {
      return
    } else select(item)
  }
  return <div className="gnet chart">
    {visible.map(f => <div className="pf" key={f.project.id} style={{
      left: f.x * camera.zoom + camera.x, top: f.y * camera.zoom + camera.y,
      width: f.w * camera.zoom, height: f.h * camera.zoom,
    }}>
      <button onClick={() => activate({ frame: f })}>
        <b className="ellipsis" title={f.project.id + ' ' + f.project.name}>
          {short(f.project.id)} {f.project.name}
        </b>
        <small>{f.project.status}{f.project.group_count > 0 &&
          ' · ' + f.project.group_count + ' 群 · ' + f.project.member_count + ' 人'}</small>
        <em>放大查看 ›</em>
      </button>
    </div>)}
    <canvas ref={ref} data-network="" aria-label="协作网络" role="img" data-ready={ready && !lost}
      data-nodes={scene.points.length} data-edges={scene.lines.length} data-lost={lost}
      onPointerDown={e => {
        if (e.button !== 0) return
        e.currentTarget.setPointerCapture(e.pointerId)
        drag.current = { x: e.clientX, y: e.clientY, prev: camera, moved: false }
        setTip(undefined)
      }}
      onPointerMove={e => {
        const start = drag.current
        if (start) {
          if (Math.hypot(e.clientX - start.x, e.clientY - start.y) >= 4) start.moved = true
          setCamera({ zoom: start.prev.zoom, x: start.prev.x + e.clientX - start.x, y: start.prev.y + e.clientY - start.y })
          return
        }
        const { offsetX: x, offsetY: y } = e.nativeEvent
        const target = hit(scene, frames, camera, x, y)
        let text = ''
        if (target && 'point' in target && target.point.group) {
          const g = target.point.group
          text = g.id + ' ' + g.name + ' · ' + g.member_count + ' 名成员 · ' + g.status
        } else if (target && 'line' in target) {
          const line = target.line
          text = line.source.name + ' ⇄ ' + line.target.name + ' · ' + line.edge.count + ' 条消息'
        }
        e.currentTarget.style.cursor = target ? 'pointer' : 'grab'
        setTip(text ? { x, y, text } : undefined)
      }}
      onPointerUp={e => {
        const start = drag.current
        drag.current = undefined
        if (start && !start.moved && Math.hypot(e.clientX - start.x, e.clientY - start.y) < 4) {
          activate(hit(scene, frames, camera, e.nativeEvent.offsetX, e.nativeEvent.offsetY))
        }
      }}
      onLostPointerCapture={() => { drag.current = undefined }}
      onPointerLeave={() => setTip(undefined)}/>
    {!lost && <NetLabels scene={scene} camera={camera} size={size}/>}
    {lost && <div className="graph-status"><Chip state="图形已断开"/></div>}
    {tip && <div className="network-tip" style={{ left: clamp(tip.x + 10, 4, size.width - 250),
      top: clamp(tip.y + 10, 4, size.height - 60) }}>{tip.text}</div>}
    <div className="zoomc">
      <button aria-label="放大" onClick={() => zoomAt(1.3)}><Icon name="plus" size={15}/></button>
      <button aria-label="缩小" onClick={() => zoomAt(1 / 1.3)}><Icon name="minus" size={15}/></button>
      <button aria-label="还原视图" onClick={() => { setCamera(home); setTip(undefined) }}><Icon name="target" size={15}/></button>
    </div>
    {selection && <Selected selection={selection} close={() => select(undefined)} from={from} to={to}/>}
  </div>
}

function Selected({ selection, close, from, to }: { selection: Hit; close: () => void; from?: number; to?: number }) {
  const { location, go } = useObserver()
  const group = 'point' in selection ? selection.point.group : undefined
  const details = useQuery(group ? { kind: 'network', group_id: group.id, project_id: location.project_id, from, to } : undefined)
  const tasks = useQuery(group ? {
    kind: 'tasks', project_id: location.project_id, group_id: group.id, limit: 40, from, to,
  } : undefined)
  if ('line' in selection) return <Communication line={selection.line} close={close} from={from} to={to}/>
  if (!group) return null
  const members = details?.groups.find(g => g.id === group.id)?.members
  return <Dialog title={group.name} icon="users" onClose={close} className="team-dialog"
    hint={group.member_count + ' 名成员 · ' + group.status}>
    {!!members?.length && <div className="net-members">
      {members.map(m => <div key={m.id}><span className={'av ' + (m.role === 'ch' ? 'ch' : '')}>
        {(roles[m.role as keyof typeof roles] ?? m.name)[0]}</span>
        {m.name || roles[m.role as keyof typeof roles]}<Id>{m.id}</Id><Chip state={m.status} small/>
      </div>)}
    </div>}
    <div className="net-heading"><b>任务</b>
      <button className="lnk" onClick={() => go({ page: 'log', object_type: 'group', object_id: group.id,
        project_id: location.project_id })}>变更日志<Icon name="right" size={12}/></button></div>
    {tasks?.tasks.map(t => <button key={t.id} className="result-row" onClick={() =>
      go({ page: 'task', task_id: t.id, project_id: t.project_id })}>
      <Id>{t.id}</Id><span className="ellipsis">{t.title}</span><Chip state={t.status} small/>
    </button>)}
    {tasks && !tasks.tasks.length && <Empty>暂无任务</Empty>}
    {tasks?.has_more && <button className="lnk" onClick={() => go({
      page: 'tasks', group_id: group.id, project_id: location.project_id, from, to,
    })}>全部任务<Icon name="right" size={12}/></button>}
  </Dialog>
}

function Communication({ line, close, from, to }: { line: Line; close: () => void; from?: number; to?: number }) {
  const { go, location } = useObserver()
  const page = useEvents({ communication: true, project_id: location.project_id, from, to })
  return <Dialog title={line.source.name + ' ⇄ ' + line.target.name} icon="chat" className="team-dialog" onClose={close}
    hint={line.edge.count + ' 条消息'}>
    {page.events.map(e => <button className="result-row" key={e.id} onClick={() => go(openEvent(e))}>
      <time>{date(e.at)} {time(e.at)}</time><span className="ellipsis">{e.summary || e.title}</span>
    </button>)}
    {page.more && <button className="cv-fold" onClick={page.earlier}>查看更早的消息</button>}
    {page.ready && !page.events.length && <Empty>暂无消息</Empty>}
  </Dialog>
}

function Recent({ project, group, from, to }: { project?: string; group?: string; from?: number; to?: number }) {
  const { go, disconnected } = useObserver()
  const [category, setCategory] = useState<Category>()
  const page = useEvents({ project_id: project, group_id: group, from, to, recent: true, category, limit: 36 })
  const kinds: Category[] = ['组织', '计划', '能力', '纠错', '成果']
  return <section className={'card feed-c' + (disconnected ? ' stale' : '')}>
    <div className="card-h"><h3><Icon name="flag"/>近期变化</h3>
      <small className="ellipsis">{project ?? '全部项目'}</small></div>
    <div className="tabs-s fd-t">
      <button className={!category ? 'on' : ''} onClick={() => setCategory(undefined)}>全部</button>
      {kinds.map(k => <button key={k} onClick={() => setCategory(k)}
        className={category === k ? 'on' : ''}>{k}</button>)}
    </div>
    <ul className="feed">
      {page.events.map(e => <li key={e.id}>
        <span className={'fi ' + tone(e)}><Icon name={symbol(e)}/></span>
        <button onClick={() => go(e.category === '组织' && e.project_id ?
          { page: 'groups', project_id: e.project_id, group_id: e.group_id, from, to } : openEvent(e))}>
          <small className="fc">{[e.category, short(e.project_id)].filter(Boolean).join(' · ')}</small>
          <b>{e.title}</b>
          {(e.summary || e.status) && <p>
            {e.summary && <span>{e.summary}</span>}{e.status && <Chip state={e.status} small/>}
          </p>}
        </button>
        <time>{sameDay(e.at, Date.now()) ? time(e.at) : date(e.at)}</time>
      </li>)}
      {page.ready && !page.events.length && <li className="empty-feed"><Empty>暂无变化</Empty></li>}
    </ul>
    {page.more && <button className="cv-fold" onClick={page.earlier}>查看更早的变化</button>}
  </section>
}

function Legend() {
  return <div className="gnet-f">
    <span><svg width="26" height="10"><path d="M1 5H25" stroke="#17253a" strokeWidth="2.4"/></svg>你与核心团队的消息</span>
    <span><svg width="26" height="10"><path d="M1 5H25" stroke="#9aa6b8" strokeWidth="2.4"/></svg>群间消息 · 线宽表示消息数</span>
    <span><svg width="20" height="18"><circle cx="10" cy="9" r="5" fill="#235ae9"/><circle cx="10" cy="9" r="8"
      fill="none" stroke="#17253a" strokeWidth="1.5"/></svg>核心团队</span>
    <span><svg width="30" height="12"><circle cx="6" cy="6" r="5" fill="#235ae9"/>
      <circle cx="22" cy="6" r="5" fill="#aab4c3"/></svg>协作中 · 暂时空闲</span>
    <em>悬停查看详情 · 点项目放大</em>
  </div>
}

function Offline({ since, duration, toWork }: { since: number; duration: string; toWork: () => void }) {
  const [online, setOnline] = useState(false)
  useEffect(() => {
    let live = true
    let timer: number
    async function check() {
      // 监控先断、工作区稍后停机时，不能沿用上一次成功的判断。
      timer = window.setTimeout(() => setOnline(false), 1500)
      const ok = await window.monitor.query({ kind: 'business' }).catch(() => false)
      if (!live) return
      clearTimeout(timer)
      setOnline(ok === true)
      timer = window.setTimeout(check, 1500)
    }
    void check()
    return () => { live = false; clearTimeout(timer) }
  }, [])
  return <div className="ofl">
    <Icon name="unplug" size={18}/><div><b>监控已断开 {duration}（{time(since)} 起）。</b>
      {online && '团队照常工作，你仍可随时与核心团队沟通。'}恢复后从宿主留存的记录补齐，补不上的标为未知。</div>
    <button className="btn sm" onClick={toWork}><Icon name="chat" size={13}/>去沟通</button>
  </div>
}

export function NetworkPage({ duration, toWork }: { duration: string; toWork: () => void }) {
  const { location, go, network, head, disconnected } = useObserver()
  const [groups, setGroups] = useState(network.groups)
  const [range, setRange] = useState<{ from?: number; to?: number }>({})
  const [filter, setFilter] = useState<'project' | 'group' | 'time'>()
  const project = location.project_id
  const group = location.group_id
  const options = useQuery(filter === 'group' ? { kind: 'network', project_id: project, ...range } : undefined)
  const scoped = useQuery(range.to || project != null ?
    { kind: 'network', project_id: project, ...range, visible_projects: [] } : undefined)
  const source = scoped ?? network
  const projects = project == null ? source.projects : source.projects.filter(p => p.id === project)
  const core = source.groups.find(g => g.id === 'core')
  const totals = projects.reduce((a, p) => ({ groups: a.groups + p.group_count, members: a.members + p.member_count,
    active: a.active + p.active_count }), { groups: core ? 1 : 0,
    members: core?.member_count ?? 0, active: core?.status === '协作中' ? 1 : 0 })
  const update = (p?: string, g?: string) => {
    setFilter(undefined)
    go({ page: 'network', project_id: p, group_id: g })
  }
  const current = project == null ? '全部 ' + projects.length : project === '' ? '总对话' : projects[0]?.name || short(project)
  return <>
    <div className="ph"><div><div className="crumb">观测</div><h1>协作网络</h1>
      <div className="meta">{projects.length} 个项目 · {totals.groups} 个群 · 协作中 {range.to ? '未知' : totals.active}
        {core && <><span className="sep"/>核心群 {core.member_count} 名成员</>}
        <span className="sep"/>在岗成员 {totals.members}
      </div></div>
    </div>
    {disconnected && <Offline key={disconnected} since={disconnected} duration={duration} toWork={toWork}/>}
    <div className="o1">
      <div className="fbar">
        <button className="fsel" aria-label="筛选项目" onClick={() => setFilter('project')}><Icon name="layers" size={14}/>
          项目<small className="ellipsis">{current}</small><Icon name="down" size={13}/></button>
        <button className="fsel" aria-label="筛选群" onClick={() => setFilter('group')}><Icon name="users" size={14}/>
          群<small className="ellipsis">{group ? groups.find(g => g.id === group)?.name ?? group : '当前 ' + totals.groups}</small>
          <Icon name="down" size={13}/></button>
        <button className="fsel" aria-label="筛选时间" onClick={() => setFilter('time')}><Icon name="clock" size={14}/>
          时间<small>{range.from && range.to ? date(range.from) + ' 至 ' + date(range.to) : '实时'}</small><Icon name="down" size={13}/></button>
        <span className="r">{disconnected ? <><Icon name="clock" size={13}/>最后同步 {clock(head.synced_at)} · 显示断开前的数据</> :
          <><Icon name="refresh" size={13}/>数据截至 {clock(range.to ?? head.synced_at)}</>}</span>
      </div>
      <div className="o1-g">
        <section className={'card gnet-c' + (disconnected ? ' stale' : '')}>
          <div className="card-h"><h3><Icon name="network"/>协作网络</h3><small>连线只表示通信，不表示管理关系</small></div>
          <Graph key={JSON.stringify([project,group,range])} project={project} group={group} {...range}
            network={source} setVisibleGroups={setGroups}/>
          <Legend/>
        </section>
        <Recent project={project} group={group} {...range}/>
      </div>
    </div>
    {filter === 'time' && <TimeRange {...range} close={() => setFilter(undefined)} apply={setRange}/>}
    {filter && filter !== 'time' && <Dialog title={filter === 'group' ? '群' : '项目'} icon="layers"
      className="picker" onClose={() => setFilter(undefined)}>
      <div className="result-list">
        <button className="result-row" onClick={() => update(filter === 'project' ? undefined : project)}>全部</button>
        {filter === 'group' ? (options?.groups ?? groups).map(g => <button className="result-row" key={g.id} onClick={() => update(project, g.id)}>
          <Id>{g.id}</Id>{g.name}<Chip state={g.status} small/></button>)
          : network.projects.map(p => <button className="result-row" key={p.id} onClick={() => update(p.id)}>
            <Id>{p.id}</Id>{p.name}<Chip state={p.status} small/></button>)}
      </div>
    </Dialog>}
  </>
}

function TimeRange({ from, to, close, apply }: {
  from?: number; to?: number; close: () => void; apply: (range: { from?: number; to?: number }) => void
}) {
  const local = (ms?: number) => ms ? new Date(ms - new Date(ms).getTimezoneOffset() * 60000).toISOString().slice(0,16) : ''
  const [start, setStart] = useState(local(from))
  const [end, setEnd] = useState(local(to ?? Date.now()))
  const a = Date.parse(start), b = Date.parse(end)
  return <Dialog title="时间" icon="clock" onClose={close} footer={<>
    <button className="lnk left" onClick={() => { apply({}); close() }}>实时</button>
    <button className="btn" onClick={close}>取消</button>
    <button className="btn pri" disabled={!(a < b && b <= Date.now())}
      onClick={() => { apply({ from: a, to: b }); close() }}>确定</button>
  </>}>
    <label className="field">从<input className="input" type="datetime-local" value={start} onChange={e => setStart(e.target.value)}/></label>
    <label className="field">至<input className="input" type="datetime-local" value={end} onChange={e => setEnd(e.target.value)}/></label>
  </Dialog>
}
