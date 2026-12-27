import { useCallback, useEffect, useRef, useState } from 'react'
import type { MonitorHead, MonitorNavigate, MonitorResult } from '../monitor-api'
import { Dialog, Empty, explain, Id, stamp } from './common'
import { Chip, Icon, Logo } from './icons'
import { ago, clock, logFor, mergeNetwork, Observer, openEvent, useObserver, useQuery,
  type Location } from './observation'
import { NetworkPage } from './network'
import { LogPage, TaskPage, TaskPicker } from './timeline'
import { Groups } from './groups'
import { Board } from './board'
import { Abilities } from './abilities'
import { Versions } from './versions'
import { Weekly } from './weekly'

function Search({ close }: { close: () => void }) {
  const { go, network } = useObserver()
  const [term, setTerm] = useState('')
  const [query, setQuery] = useState('')
  useEffect(() => {
    const timer = window.setTimeout(() => setQuery(term.trim()), 150)
    return () => window.clearTimeout(timer)
  }, [term])
  const events = useQuery(query ? { kind: 'events', query, limit: 60 } : undefined)
  const tasks = useQuery(query ? { kind: 'tasks', query, limit: 30 } : undefined)
  const match = (id: string, label: string) => !!query && (id + ' ' + label).toLowerCase().includes(query.toLowerCase())
  const projects = network.projects.filter(p => match(p.id, p.name))
  const all = useQuery(query ? { kind: 'network' } : undefined)
  const groups = (all?.groups ?? network.groups).filter(g => match(g.id, g.name))
  return <Dialog title="搜索对象、ID 或消息" icon="search" className="picker" onClose={close}>
    <input type="search" className="input" data-focus aria-label="搜索内容" value={term}
      onChange={e => setTerm(e.target.value)}/>
    <div className="result-list">
      {projects.map(p => <button className="result-row" key={p.id} onClick={() => go({ page: 'network', project_id: p.id })}>
        <span>项目</span><Id>{p.id}</Id><b className="ellipsis">{p.name}</b></button>)}
      {groups.map(g => <button className="result-row" key={g.id} onClick={() => go({
        page: 'groups', project_id: g.project_id || undefined, group_id: g.id,
      })}><span>团队</span><Id>{g.id}</Id>{g.name}</button>)}
      {tasks?.tasks.map(t => <button className="result-row" key={t.id}
        onClick={() => go({ page: 'task', project_id: t.project_id, task_id: t.id })}>
        <span>任务</span><Id>{t.id}</Id><b className="ellipsis">{t.title}</b></button>)}
      {events?.events.map(e => <button className="result-row" key={e.id} onClick={() => go(openEvent(e))}>
        <Id>{e.id}</Id><span className="ellipsis">{e.title} {e.summary}</span><time>{stamp(e.at)}</time></button>)}
      {events && tasks && !events.total && !tasks.total && !groups.length && !projects.length &&
        <Empty>没有匹配的记录</Empty>}
    </div>
  </Dialog>
}

function Chrome() {
  const { network, location, go, disconnected, head, report } = useObserver()
  const [now, setNow] = useState(Date.now)
  const [search, setSearch] = useState(false)
  const [picker, setPicker] = useState<false | 'network' | 'groups' | 'board' | 'abilities' | 'versions'>(false)
  const [notifications, setNotifications] = useState(false)
  const notices = useQuery({ kind: 'notices' })
  const project = network.projects.find(p => p.id === location.project_id)
  const globalPage = location.page === 'abilities' || location.page === 'versions' ? location.page : 'network'
  const scoped = location.page === 'groups' || location.page === 'board' ? location.page : globalPage
  function chooseProject(page: 'groups' | 'board') {
    if (!project && network.projects.length > 1) setPicker(page)
    else go({ page, project_id: project?.id ?? network.projects[0]?.id })
  }
  const groupCount = project ? project.group_count + (network.groups.some(g => g.id === 'core') ? 1 : 0)
    : network.projects.reduce((sum, p) => sum + p.group_count, network.groups.some(g => g.id === 'core') ? 1 : 0)
  const tasks = location.page === 'tasks' || location.page === 'task'
  const toWork = () => window.monitor.toCore({ project_id: location.project_id ?? '' }).catch(report)
  const showTasks = () => go({ page: 'tasks', project_id: location.project_id })
  const showLog = () => location.task_id ?
    go({ page: 'log', project_id: location.project_id, object_type: 'task',
      task_id: location.task_id, object_id: location.task_id, event_id: location.event_id }) :
    go({ page: 'log', project_id: location.project_id })
  useEffect(() => {
    setSearch(false)
    setPicker(false)
    setNotifications(false)
  }, [location])
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    const shortcut = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setPicker(false)
        setSearch(true)
      }
    }
    window.addEventListener('keydown', shortcut)
    return () => { window.clearInterval(timer); window.removeEventListener('keydown', shortcut) }
  }, [])
  const count = useQuery(project ? { kind: 'tasks', project_id: project.id, limit: 1 } : undefined)
  const duration = disconnected && ago(now - disconnected)
  const lag = Math.max(0, now - head.synced_at)
  return <>
    <header className="tb">
      <div className="tb-l">
        <Logo/><b className="wm">e0<span>Next</span></b><i className="vr"/>
        <button className="prj" onClick={() => setPicker(scoped)}>{project ? <>
          <Id>{project.id}</Id><span className="ellipsis">{project.name}</span><Chip state={project.status} small/>
        </> : <span>{location.project_id === '' ? '总对话' : '全部项目'}</span>}<Icon name="down" size={14}/></button>
      </div>
      <nav className="modes" aria-label="模式">
        <button onClick={toWork}><Icon name="chat" size={15}/>工作</button>
        <button className="on" onClick={() => go({ page: 'network' })}><Icon name="eye" size={15}/>观测</button>
        {typeof window.monitor.openResearch === 'function' && <button onClick={() => window.monitor.openResearch().catch(report)}>
          <Icon name="flask" size={15}/>研究
        </button>}
      </nav>
      <div className="tb-r">
        <button className="search" aria-label="搜索对象、ID 或消息" onClick={() => setSearch(true)}>
          <Icon name="search" size={15}/><span>搜索对象、ID 或消息</span><kbd>⌘K</kbd>
        </button>
        {disconnected ? <span className="mon off"><i/>监控已断开<b>{duration}</b></span> :
          <span className="mon"><i/>{head.backlog ? '监控补齐中' : '监控采集正常'}
            <b>{head.backlog ? head.backlog + ' 条' : (lag / 1000).toFixed(1) + 's'}</b></span>}
        <button className="icb" aria-label="通知" onClick={() => setNotifications(true)}>
          <Icon name="bell" size={18}/>{!!notices?.notices.length && <i className="bd"/>}
        </button>
        <span className="me">我</span>
      </div>
    </header>
    <div className="app-b">
      <aside className="sb" aria-label="观测区">
        <div className="sb-h">观测</div>
        <button className={'sb-i' + (location.page === 'network' ? ' on' : '')} aria-label="协作网络" title="协作网络"
          onClick={() => go({ page: 'network' })}><Icon name="network" size={17}/><span>协作网络</span></button>
        <button className={'sb-i' + (location.page === 'weekly' ? ' on' : '')} aria-label="Token 用量" title="Token 用量"
          onClick={() => go({ page: 'weekly' })}><Icon name="activity" size={17}/><span>Token 用量</span></button>
        <div className="sb-h"><span className="ellipsis">{project ? project.id + ' ' + project.name :
          location.project_id === '' ? '总对话' : '全部项目'}</span></div>
        <button className={'sb-i' + (location.page === 'groups' ? ' on' : '')} title="群与连线" aria-label="群与连线"
          onClick={() => chooseProject('groups')}>
          <Icon name="users" size={17}/><span>群与连线</span><span className="n">{groupCount}</span>
        </button>
        <button className={'sb-i' + (tasks ? ' on' : '')} title="任务" aria-label="任务" onClick={showTasks}>
          <Icon name="list" size={17}/><span>任务</span><span className="n">{count?.total ?? (!project ? network.task_count : '')}</span>
        </button>
        <button className={'sb-i' + (location.page === 'board' ? ' on' : '')} title="消息板" aria-label="消息板"
          onClick={() => chooseProject('board')}>
          <Icon name="grid" size={17}/><span>消息板</span>
        </button>
        <button className={'sb-i' + (location.page === 'abilities' ? ' on' : '')} title="能力演化" aria-label="能力演化"
          onClick={() => go({ page:'abilities', project_id:location.project_id })}>
          <Icon name="zap" size={17}/><span>能力演化</span>
        </button>
        <button className={'sb-i' + (location.page === 'versions' ? ' on' : '')} title="版本与成果" aria-label="版本与成果"
          onClick={() => go({ page:'versions', project_id:location.project_id })}>
          <Icon name="box" size={17}/><span>版本与成果</span>
        </button>
        <button className={'sb-i' + (location.page === 'log' ? ' on' : '')} title="变更日志" aria-label="变更日志" onClick={showLog}>
          <Icon name="log" size={17}/><span>变更日志</span>
        </button>
      </aside>
      <main className="app-m">
        {disconnected && location.page !== 'network' && <div className="ofl"><Icon name="unplug" size={18}/>
          <b>监控已断开 {duration}</b>最后同步 {clock(head.synced_at)}
          <button className="btn sm" onClick={toWork}><Icon name="chat" size={13}/>去沟通</button>
        </div>}
        {location.page === 'network' && <NetworkPage duration={duration || ''} toWork={toWork}/>}
        {location.page === 'weekly' && <Weekly now={now}/>}
        {location.page === 'groups' && <Groups key={JSON.stringify(location)}/>}
        {location.page === 'board' && <Board key={location.project_id}/>}
        {location.page === 'abilities' && <Abilities key={location.project_id}/>}
        {location.page === 'versions' && <Versions key={location.project_id}/>}
        {location.page === 'tasks' && <TaskPicker/>}
        {location.page === 'task' && <TaskPage key={location.task_id}/>}
        {location.page === 'log' && <LogPage key={[location.object_id,location.attempt_id,location.event_id].join('/')}/>}
      </main>
    </div>
    {search && <Search close={() => setSearch(false)}/>}
    {notifications && <Dialog title="通知" icon="bell" className="picker" onClose={() => setNotifications(false)}>
      <div className="result-list">
        {notices?.notices.map(note => <button className="result-row" key={note.message_id} onClick={() =>
          window.monitor.toCore({ project_id: note.project_id, message_id: note.message_id })
            .then(() => setNotifications(false)).catch(report)}>
          <Chip state={{ reminder: '到期提醒', failure: '确认失败', decision: '待人类决定' }[note.kind]} small/>
          <span className="ellipsis">{note.text}</span><time>{stamp(note.created_at)}</time>
        </button>)}
        {notices && !notices.notices.length && <Empty>暂无通知</Empty>}
      </div>
    </Dialog>}
    {picker && <Dialog title="项目" icon="layers" className="picker" onClose={() => setPicker(false)}>
      <div className="result-list">
        <button className="result-row" onClick={() => go({ page: globalPage })}>全部项目</button>
        <button className="result-row" onClick={() => go({ page: globalPage, project_id: '' })}>总对话</button>
        {network.projects.map(p => <button className="result-row" key={p.id}
          onClick={() => go({ page: picker, project_id: p.id })}>
          <Id>{p.id}</Id><b className="ellipsis">{p.name}</b><Chip state={p.status} small/>
        </button>)}
      </div>
    </Dialog>}
  </>
}

export function Monitor() {
  const [location, setLocation] = useState<Location>({ page: 'network' })
  const [network, setNetwork] = useState<MonitorResult<'network'>>()
  const [head, setHead] = useState<MonitorHead>()
  const [disconnected, setDisconnected] = useState<number>()
  const [error, setError] = useState('')
  const initial = useRef<MonitorNavigate | undefined>(undefined)
  const report = useCallback((err: unknown) => setError(explain(err)), [])
  const go = useCallback((next: Location) => { setLocation(next); setError('') }, [])
  useEffect(() => {
    let live = true
    let retry: number | undefined
    let unsubscribe: (() => void) | undefined
    const navigate = (to: MonitorNavigate) => {
      initial.current = to
      if (to.page) go({ ...to, page: to.page })
      else if (to.task_id) go({ ...to, page: 'task' })
      else if (to.event_id) {
        window.monitor.query({ kind: 'detail', event_id: to.event_id }).then(result => {
          if (live && initial.current === to) go(logFor(result.event))
        }).catch(report)
      } else go({ ...to, page: 'network' })
    }
    const off = window.monitor.onNavigate(navigate)
    let latest: MonitorHead | undefined
    let snapshot: MonitorResult<'network'> | undefined
    let loading = false
    const connect = async () => {
      if (loading || !live) return
      clearTimeout(retry)
      retry = undefined
      loading = true
      try {
        const page = await window.monitor.query({ kind: 'network', visible_projects: [], after: snapshot?.cursor })
        if (!live) return
        if (snapshot && snapshot.dataset !== page.dataset) {
          snapshot = undefined
          latest = undefined
          unsubscribe?.()
          unsubscribe = undefined
          go({ page: 'network' })
          return
        }
        if (!snapshot) setError('')
        snapshot = snapshot ? { ...page, ...mergeNetwork(snapshot, page) } : page
        setNetwork(snapshot)
        if (!latest || latest.cursor <= page.cursor) setHead(page)
        setDisconnected(undefined)
        if (!unsubscribe) {
          unsubscribe = window.monitor.subscribe({ dataset: page.dataset, cursor: page.cursor, note_cursor: page.note_cursor },
            update => {
              if (!live) return
              if (!('dataset' in update) || update.disconnected_since) {
                setDisconnected(current => current ?? update.disconnected_since ?? Date.now())
                return
              }
              setDisconnected(undefined)
              latest = update
              if (snapshot && update.dataset === snapshot.dataset) setHead(update)
              if (update.dataset !== snapshot?.dataset || update.cursor > snapshot.cursor || update.backlog) void connect()
            })
        }
      } catch (err) {
        if (!live) return
        setDisconnected(current => current ?? Date.now())
        if (!snapshot) report(err)
        retry = window.setTimeout(connect, 1500)
      } finally {
        loading = false
        if (live && !retry && (!snapshot || (latest && latest.cursor > snapshot.cursor))) {
          queueMicrotask(connect)
        }
      }
    }
    void connect()
    return () => { live = false; off(); unsubscribe?.(); clearTimeout(retry) }
  }, [go, report])

  if (!head || !network) return <div className="starting"><Logo/>
    {error ? <><span>监控已断开 · {error}</span><button className="btn"
      onClick={() => window.monitor.toCore({ project_id: location.project_id ?? '' }).catch(report)}>去沟通</button></> : '连接中'}
  </div>
  return <Observer.Provider value={{ location, go, head, network, disconnected, report }}>
    <div className="app monitor-app" key={head.dataset} data-cursor={head.cursor} data-dataset={head.dataset}
      data-note-cursor={head.note_cursor} data-backlog={head.backlog}>
      <Chrome/>
      {error && <div role="alert" className="toast"><Icon name="alert"/>{error}
        <button aria-label="关闭提示" className="icb" onClick={() => setError('')}><Icon name="x"/></button>
      </div>}
    </div>
  </Observer.Provider>
}
