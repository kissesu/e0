import { Fragment, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { ResearchExperiment, ResearchNavigate, ResearchPage, ResearchView } from '../research-api'
import { Dialog, Empty, explain, Id, stamp } from './common'
import { Chip, Icon, Logo, type IconName } from './icons'
import { Domains, Locked, OriginalRecords, recordsOf, ReviewContext, shortId } from './experiment'
import { Compare } from './compare'
import { Rounds } from './rounds'

const pages: Record<ResearchPage, [string, IconName]> = {
  compare: ['三版对照', 'flask'], rounds: ['跨轮评价', 'activity'],
  domains: ['领域迁移', 'compass'], conditions: ['实验条件', 'lock'],
}
type Popup = 'study' | 'experiment' | 'notices' | 'search' | { record: string }
type Entry = { title: string; id: string; text?: string; open: () => void }

function Search({ rows, close }: { rows: Entry[]; close: () => void }) {
  const [q, setQ] = useState('')
  const word = q.trim().toLowerCase()
  const results = rows.filter(r => [r.title, r.id, r.text].join(' ').toLowerCase().includes(word))
  return <Dialog title="搜索" icon="search" className="picker" onClose={close}>
    <input data-focus className="input" type="search" aria-label="搜索对象、ID 或消息" placeholder="搜索对象、ID 或消息"
      value={q} onChange={event => setQ(event.target.value)}/>
    <div className="result-list">{results.map((r,i) => <button key={i} className="result-row" onClick={r.open}>
      {r.id && <Id>{r.id}</Id>}<span className="ellipsis">{r.title}</span><Icon name="right" size={13}/>
    </button>)}
      {!results.length && <Empty>没有匹配的记录</Empty>}</div>
  </Dialog>
}

function Heading({ experiment: e, page, report, children }: {
  experiment?: ResearchExperiment; page: ResearchPage; report: (reason: unknown) => void; children?: ReactNode
}) {
  const active = e?.published ? e : undefined
  const rounds = active?.rounds ?? []
  const closed = rounds.filter(r => r.published)
  const pending = rounds.filter(r => !r.published)
  const meta = active && [
    page === 'rounds' && rounds.length > 0 && '已完成 ' + new Set(closed.map(r => r.round)).size + ' 轮',
    ...pending.map(r => 'R' + r.round + ' ' + r.domain + ' ' + r.status + '，未计入'),
    active.designer && '实验设计者 ' + active.designer,
    active.reviewer && '独立评价者 ' + active.reviewer,
    [active.started_at, active.ended_at].flatMap(t => t == null ? [] : [stamp(t)]).join(' 至 '),
    active.ability_id && <button className="lnk" title={active.ability_id} onClick={() =>
      window.research.openMonitor({ page: 'abilities', ability_id: active.ability_id }).catch(report)}>
      被检能力 {shortId(active.ability_id)} {active.ability_name}</button>,
    active.domain, page === 'rounds' && '按原始任务统计',
  ].filter(Boolean)
  const locked = active?.conditions?.locked_at != null
  return <div className="ph"><div>
    <div className="crumb">研究<Icon name="right" size={12}/>{pages[page][0]}{e &&
      <><Icon name="right" size={12}/><span title={e.id}>{shortId(e.id)}</span></>}</div>
    <h1>{e && <Id>{e.id}</Id>}
      <span className="ellipsis" title={active?.title}>{active && page !== 'conditions' ? active.title : pages[page][0]}</span>
      {e && (!active || e.status && e.status !== '已完成') && <Chip state={e.status}/>}
      {(locked || page === 'rounds' && active) && <span className="ro"><Icon name="lock" size={13}/>
        {page === 'rounds' ? '留出任务不公开' : active?.conditions?.blind ? '条件已锁定 · 盲评' : '条件已锁定'}
      </span>}
    </h1>
    {!!meta?.length && <div className="meta">{meta.map((item,i) =>
      <Fragment key={i}>{i > 0 && <span className="sep"/>}{item}</Fragment>)}</div>}
  </div><div className="ph-a">{children}</div></div>
}

export function Research() {
  const [to, setTo] = useState<ResearchNavigate>({})
  const [view, setView] = useState<ResearchView>()
  const [error, setError] = useState('')
  const [popup, setPopup] = useState<Popup>()
  const request = useRef(0)
  const pending = useRef(false)
  const currentStudy = useRef<string | undefined>(undefined)
  const report = useCallback((reason: unknown) => setError(explain(reason)), [])
  const read = useCallback(async (target: ResearchNavigate) => {
    const query = ++request.current
    pending.current = true
    try {
      const data = await window.research.query(target)
      if (query !== request.current) return
      if (target.study_id && target.study_id !== data.study_id) throw new Error('未找到这项研究')
      setView(data)
      setError('')
    } catch (reason) { if (query === request.current) report(reason) }
    finally { if (query === request.current) pending.current = false }
  }, [report])
  const navigate = useCallback((target: ResearchNavigate) => {
    setPopup(undefined)
    setTo(target)
    setError('')
  }, [])
  const close = () => setPopup(undefined)
  // 空库返回空串。首份报告公布后，空串不能覆盖宿主选中的真实编号。
  const studyId = to.study_id || view?.study_id
  const go = (target: ResearchNavigate) => {
    const next = { study_id: studyId, ...target }
    navigate(next)
    // 同一研究的已公布结果不可更改。切页、筛选和查看证据复用已核对的投影。
    if (!view || view.study_id !== next.study_id) void read(next)
    else if (studyId !== next.study_id) {
      // 尚在取另一项研究时返回已缓存的研究，不让迟到的结果覆盖当前选择。
      request.current++
      pending.current = false
    }
  }
  const inspect = (id = '') => setPopup({ record: id })
  useEffect(() => {
    const off = window.research.onNavigate(target => {
      const next = { ...target, study_id: target.study_id || currentStudy.current }
      navigate(next)
      void read(next)
    })
    if (!request.current) void read({})
    return () => { request.current++; off() }
  }, [read,navigate])
  useEffect(() => {
    currentStudy.current = studyId
    const focus = () => { if (!pending.current) void read({ study_id:studyId }) }
    const shortcut = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault()
        setPopup('search')
      }
    }
    window.addEventListener('focus', focus)
    window.addEventListener('keydown', shortcut)
    return () => {
      window.removeEventListener('focus', focus)
      window.removeEventListener('keydown', shortcut)
    }
  }, [studyId,read])

  const study = view?.studies.find(s => s.id === studyId)
  const loaded = view && view.study_id === studyId ? view : undefined
  const all = loaded?.experiments ?? []
  const selected = all.find(e => e.id === to.experiment_id)
  const page = to.page ?? selected?.page ?? 'compare'
  const eligible = all.filter(e => page === 'conditions' || e.page === page)
  const current = to.experiment_id ? eligible.find(e => e.id === to.experiment_id) : eligible[0]
  const records = useMemo(() => recordsOf(current), [current])
  const badges: Partial<Record<ResearchPage,number>> = {
    compare: all.filter(e => e.page === 'compare').length,
    domains: loaded?.domains.filter(d => d.held_out).length,
    conditions: all.filter(e => e.published && e.conditions).length,
  }
  const open = (e: ResearchExperiment, p: ResearchPage = e.page) => go({ page: p, experiment_id: e.id })
  const searchRows = (): Entry[] => [
    ...(view?.studies ?? []).map(s => ({ id: s.id, title: s.name, open: () => go({ study_id: s.id }) })),
    ...all.flatMap(e => [
      { id: e.id, title: e.published ? e.title : pages[e.page][0], open: () => open(e) },
      ...recordsOf(e).map(r => ({ id: r.id, title: [r.scope,r.title].filter(Boolean).join(' · '),
        text: r.text, open: () => { open(e); inspect(r.key) } })),
    ]),
    ...(loaded?.domains ?? []).map(d => ({ id: '', title: d.name, open: () => go({ page: 'domains' }) })),
  ]
  const key = JSON.stringify([studyId, page, current?.id, to.domain, to.round])
  const notices = view?.notices
  return <div className="app research">
    <header className="tb">
      <div className="tb-l">
        <Logo/><b className="wm">e0<span>Next</span></b><i className="vr"/>
        <button className="prj" onClick={() => setPopup('study')}>
          {study && <Id>{study.id}</Id>}<span className="ellipsis" title={study?.name}>{study?.name ?? '研究'}</span>
          <Icon name="down" size={14}/>
        </button>
      </div>
      <nav className="modes" aria-label="模式">
        <button onClick={() => window.research.toCore({ project_id: '' }).catch(report)}><Icon name="chat" size={15}/>工作</button>
        <button onClick={() => window.research.openMonitor().catch(report)}><Icon name="eye" size={15}/>观测</button>
        <button className="on" onClick={() => go({ page: 'compare' })}><Icon name="flask" size={15}/>研究</button>
      </nav>
      <div className="tb-r">
        <button className="search" aria-label="搜索对象、ID 或消息" onClick={() => setPopup('search')}>
          <Icon name="search" size={15}/><span>搜索对象、ID 或消息</span><kbd>⌘K</kbd>
        </button>
        {notices && <button className="icb" aria-label="通知" onClick={() => setPopup('notices')}>
          <Icon name="bell" size={18}/>{!!notices.length && <i className="bd"/>}
        </button>}
        <span className="me">我</span>
      </div>
    </header>
    <div className="app-b">
      <aside className="sb" aria-label="研究区">
        <div className="sb-h">研究 · 跨项目</div>
        {(Object.keys(pages) as ResearchPage[]).map(p => {
          const [label, icon] = pages[p]
          return <button key={p} className={'sb-i' + (p === page ? ' on' : '')} aria-label={label} title={label}
            aria-current={p === page ? 'page' : undefined} onClick={() => go({ page: p,
              experiment_id: p === 'conditions' || p === current?.page ? current?.id : undefined })}>
            <Icon name={icon} size={17}/><span>{label}</span>{!!badges[p] && <span className="n">{badges[p]}</span>}
          </button>
        })}
        <div className="sb-f"><b><Icon name="scale" size={14}/>独立评价</b>
          成功条件事前锁定，留出任务不向运行中的群公开。</div>
      </aside>
      <main className="app-m" key={key}>
        <Heading experiment={current} page={page} report={report}>
          {(eligible.length > 1 || !current && eligible.length > 0) && <button className="btn" onClick={() => setPopup('experiment')}>
            <Icon name="flask" size={15}/>实验 {eligible.length}<Icon name="down" size={13}/></button>}
          {records.length > 0 && <button className="btn" onClick={() => inspect()}><Icon name="log" size={15}/>原始记录</button>}
        </Heading>
        {loaded && <ReviewContext.Provider value={{ view: loaded, go, inspect, records }}>
          {page === 'domains' ? <div className="page-scroll"><Domains domains={loaded.domains}/></div>
            : !current ? <Empty>{to.experiment_id ? '未找到这项实验' : '暂无实验记录'}</Empty>
            : !current.published ? <Empty>尚未公布</Empty>
            : page === 'compare' ? <Compare experiment={current}/>
            : page === 'rounds' ? <Rounds experiment={current} target={to}/>
            : <Locked experiment={current}/>}
          {typeof popup === 'object' && <OriginalRecords id={popup.record} close={close}/>}
        </ReviewContext.Provider>}
      </main>
    </div>
    {popup === 'study' && <Dialog title="研究" className="picker" icon="flask" onClose={close}>
      <div className="result-list">{view?.studies.map(s => <button className="result-row" key={s.id}
        onClick={() => go({ study_id: s.id, page })}><Id>{s.id}</Id><b className="ellipsis">{s.name}</b>
      </button>)}{!view?.studies.length && <Empty>暂无研究记录</Empty>}</div>
    </Dialog>}
    {popup === 'experiment' && <Dialog title="实验" className="picker" icon="flask" onClose={close}>
      <div className="result-list">{eligible.map(e => <button className="result-row" key={e.id} onClick={() => open(e,page)}>
        <Id>{e.id}</Id><b className="ellipsis">{e.published ? e.title : pages[e.page][0]}</b><Chip small state={e.status}/>
      </button>)}</div>
    </Dialog>}
    {popup === 'search' && <Search rows={searchRows()} close={close}/>}
    {popup === 'notices' && <Dialog title="通知" icon="bell" className="picker" onClose={close}>
      <div className="result-list">{notices?.map(n => <button className="result-row" key={n.message_id}
        onClick={() => window.research.toCore({ project_id: n.project_id, message_id: n.message_id }).then(close).catch(report)}>
        <Chip state={{ reminder:'到期提醒', failure:'确认失败', decision:'待人类决定' }[n.kind]} small/>
        <span className="ellipsis">{n.text}</span><time>{stamp(n.created_at)}</time>
      </button>)}{!notices?.length && <Empty>暂无通知</Empty>}</div>
    </Dialog>}
    {error && <div role="alert" className="toast"><Icon name="alert" size={15}/>{error}
      <button className="icb" aria-label="关闭提示" onClick={() => setError('')}><Icon name="x" size={14}/></button>
    </div>}
  </div>
}
