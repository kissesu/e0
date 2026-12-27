import { useCallback, useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import type { Message, Navigate, View } from '../api'
import { actions, currentTasks, explain, pending, Store, useWorkspace, type Page, type Route, type State } from './common'
import { Chip, Icon, Logo, type IconName } from './icons'
import { Chat } from './chat'
import { Goals, Projects } from './projects'
import { Artifacts, Decisions, Follows, Notices, Search } from './records'
import { Members } from './members'
import { Discussion } from './discussion'
import { Monitor } from './monitor'
import { Research } from './research'
import './design.css'
import './workspace.css'
import './monitor.css'
import './groups.css'
import './evolution.css'
import './research.css'

const navigation: [Page, IconName, string][] = [
  ['chat', 'chat', '沟通'],
  ['goal', 'target', '目标与授权'],
  ['decisions', 'inbox', '决策记录'],
  ['artifacts', 'box', '交付成果'],
  ['members', 'users', '成员与配置'],
  ['follows', 'clock', '跟进'],
]

function Header({ search, notices }: { search: () => void; notices: () => void }) {
  const { project, route, go, view, report } = useWorkspace()
  const home = route.page === 'projects'
  return <header className="tb">
    <div className="tb-l">
      <Logo/><b className="wm">e0<span>Next</span></b><i className="vr"/>
      <button className="prj" onClick={() => go(home ? 'chat' : 'projects', '')}>
        {home ? '全部项目' : project ? <>
          <span className="id" title={project.id}>{project.id}</span>
          <span className="ellipsis" title={project.name}>{project.name}</span>
          <Chip state={project.status} small/>
        </> : <span>总对话</span>}<Icon name="down" size={14}/>
      </button>
    </div>
    <nav className="modes" aria-label="模式">
      <button className="on" onClick={() => go('chat')}><Icon name="chat" size={15}/>工作</button>
      <button onClick={() => window.e0.openMonitor(project ? { project_id: project.id } : {}).catch(report)}>
        <Icon name="eye" size={15}/>观测
      </button>
      {typeof window.e0.openResearch === 'function' && <button onClick={() => window.e0.openResearch().catch(report)}>
        <Icon name="flask" size={15}/>研究
      </button>}
    </nav>
    <div className="tb-r">
      <button className="search" onClick={search} aria-label="搜索对象、ID 或消息">
        <Icon name="search" size={15}/><span>搜索对象、ID 或消息</span><kbd>⌘K</kbd>
      </button>
      <button className="icb" aria-label="通知" onClick={notices}><Icon name="bell" size={18}/>
        {!!view.notices.length && <i className="bd"/>}
      </button>
      <span className="me">我</span>
    </div>
  </header>
}

function Sidebar() {
  const { view, route, go, project } = useWorkspace()
  const decisions = view.decisions.filter(d => d.project_id === view.project_id)
  const totals: Partial<Record<Page, number>> = {
    chat: currentTasks(view).length,
    goal: decisions.filter(d => d.kind === 'proposal' && pending(d.status)).length,
    decisions: decisions.filter(d => d.kind !== 'idea').length,
    artifacts: view.artifacts.filter(a => a.project_id === view.project_id).length,
    members: view.members.filter(m => m.status !== '已停用').length,
    follows: view.follows.length,
  }
  return <aside className="sb" aria-label="工作区">
    <div className="sb-h">
      <span className="ellipsis" title={project?.id}>{project?.id ?? '核心群'}</span> · 工作
    </div>
    {navigation.map(([key, icon, label]) => {
      const badge = key === 'chat' || key === 'goal'
      return <button key={key} aria-label={label} className={'sb-i' + (route.page === key ? ' on' : '')}
        aria-current={route.page === key ? 'page' : undefined} title={label} onClick={() => go(key)}>
        <Icon name={icon} size={17}/><span>{label}</span>
        {(!badge || !!totals[key]) && <span className={badge ? 'b' : 'n'}>{totals[key]}</span>}
      </button>
    })}
    <div className="sb-h">项目</div>
    {project && <button className="sb-i" title="总对话" aria-label="总对话" onClick={() => go('chat', '')}>
      <Icon name="home" size={17}/><span>总对话</span>
    </button>}
    <button className="sb-i" title="全部项目" aria-label="全部项目" onClick={() => go('projects', '')}>
      <Icon name="list" size={17}/><span>全部项目</span><span className="n">{view.projects.length}</span>
    </button>
  </aside>
}

const pages = {
  projects: Projects, chat: Chat, goal: Goals, decisions: Decisions, artifacts: Artifacts,
  members: Members, follows: Follows,
}

function combine(previous: Message[], latest: Message[]) {
  const rows = new Map(previous.map(m => [m.id, m]))
  for (const m of latest) rows.set(m.id, m)
  return [...rows.values()].sort((a, b) => a.seq - b.seq)
}

function App() {
  const [route, setRoute] = useState<Route>({ page: 'chat', project_id: '' })
  const [view, setView] = useState<View>()
  const [problem, setProblem] = useState('')
  const [popup, setPopup] = useState<'search' | 'conversation' | 'notices'>()
  const [streams, setStreams] = useState<State['streams']>(new Map())
  const active = useRef(route)
  const last = useRef<View | undefined>(undefined)
  const report = useCallback((reason: unknown) => setProblem(explain(reason)), [])

  const navigate = useCallback((to: Route) => {
    active.current = to
    setRoute(to)
    setPopup(undefined)
    setProblem('')
  }, [])
  const go: State['go'] = (page, project_id = route.project_id, item) => navigate({ page, project_id, item })
  const chat = useCallback((to: Navigate) => navigate({ ...to, page: 'chat' }), [navigate])

  // 一次只读取当前对话的分页。旧窗口迟到的快照不能覆盖新项目或较新的提交。
  const read = useCallback(async (before?: number) => {
    const to = active.current
    const project_id = to.project_id
    let snapshot = await window.e0.read({ project_id, before })
    if (active.current.project_id !== project_id) return
    const old = last.current
    const cached = old?.project_id === project_id && old.dataset === snapshot.dataset &&
      old.messages.some(m => m.id === to.message_id)
    if (!before && to.message_id && !cached && !snapshot.messages.some(m => m.id === to.message_id)) {
      const page = await window.e0.read({ project_id, message_id: to.message_id })
      if (active.current.project_id !== project_id) return
      if (page.dataset === snapshot.dataset) {
        snapshot = { ...page, messages: combine(snapshot.messages, page.messages) }
      }
    }
    const known = last.current
    const same = known?.project_id === project_id && known.dataset === snapshot.dataset
    if (same) {
      const stale = snapshot.cursor < known.cursor
      const gotEarlier = (snapshot.messages[0]?.seq ?? Infinity) <= (known.messages[0]?.seq ?? Infinity)
      snapshot = {
        ...(stale ? known : snapshot),
        messages: stale ? combine(snapshot.messages, known.messages) : combine(known.messages, snapshot.messages),
        has_more: gotEarlier ? snapshot.has_more : known.has_more,
      }
    }
    last.current = snapshot
    setView(snapshot)
    const live = new Set(snapshot.tasks.filter(t => actions.has(t.status)).map(t => t.id))
    setStreams(map => {
      if ([...map.keys()].every(id => live.has(id))) return map
      return new Map([...map].filter(([id]) => live.has(id)))
    })
  }, [])

  useEffect(() => {
    if (last.current?.project_id !== route.project_id ||
        (route.message_id && !last.current?.messages.some(m => m.id === route.message_id))) {
      read().catch(report)
    }
  }, [route, read, report])

  useEffect(() => {
    let timer: number | undefined
    let dirty = false
    let reading = false
    let mounted = true
    const schedule = () => {
      dirty = true
      if (timer != null || reading) return
      timer = window.setTimeout(async () => {
        timer = undefined
        reading = true
        dirty = false
        try { await read() }
        catch (err) { report(err) }
        finally {
          reading = false
          if (dirty && mounted) schedule()
        }
      }, 70)
    }
    const unsubscribe = window.e0.subscribe(event => {
      const task = event.task_id
      if (event.kind !== 'delta') return schedule()
      const chunk = event.data.delta
      if (!task || !chunk || event.project_id !== active.current.project_id) return
      setStreams(prev => new Map(prev).set(task, {
        text: (prev.get(task)?.text ?? '') + chunk, member_id: event.member_id,
      }))
    })
    const stopNavigate = window.e0.onNavigate(chat)
    function shortcuts(e: KeyboardEvent) {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        if (!document.querySelector('dialog[open]')) setPopup('search')
      }
    }
    window.addEventListener('keydown', shortcuts)
    return () => {
      mounted = false
      unsubscribe()
      stopNavigate()
      clearTimeout(timer)
      window.removeEventListener('keydown', shortcuts)
    }
  }, [chat, read, report])

  if (!view || route.project_id !== view.project_id) return <div className="starting" role="status">
    <Logo/>{problem ? <><span>{problem}</span>
      <button className="btn" onClick={() => read().then(() => setProblem('')).catch(report)}>重新连接</button></> : '连接中'}
  </div>

  const context: State = {
    view,
    project: view.projects.find(p => p.id === route.project_id),
    route, go, chat, report, streams, refresh: read,
    search: () => setPopup('conversation'),
    loadEarlier: read,
    control: async action => {
      await window.e0.control({ request_id: crypto.randomUUID(), ...action })
      await read().catch(report)
    },
  }
  const PageView = pages[route.page]
  const close = () => setPopup(undefined)
  return <Store.Provider value={context}>
    <div className="app">
      <Header search={() => setPopup('search')} notices={() => setPopup('notices')}/>
      <div className="app-b">
        {route.page !== 'projects' && <Sidebar/>}
        <main className="app-m"><PageView key={route.project_id}/></main>
      </div>
      {popup === 'notices' && <Notices close={close}/>}
      {(popup === 'search' || popup === 'conversation') && <Search local={popup === 'conversation'} close={close}/>}
      {problem && <div role="alert" className="toast"><Icon name="alert" size={15}/>{problem}
        <button aria-label="关闭提示" className="icb" onClick={() => setProblem('')}><Icon name="x" size={14}/></button>
      </div>}
    </div>
  </Store.Provider>
}

if (window.discussion) document.body.classList.add('discussion')
createRoot(document.getElementById('root')!).render(
  window.discussion ? <Discussion/> : window.research ? <Research/> : window.monitor ? <Monitor/> : <App/>,
)
