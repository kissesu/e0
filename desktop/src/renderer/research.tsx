import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { ResearchExperiment, ResearchNavigate, ResearchPage, ResearchView } from '../research-api'
import { Dialog, Empty, explain, Id, stamp } from './common'
import { Chip, Icon, type IconName } from './icons'
import { Domains, Locked, OriginalRecords, recordsOf, ReviewContext, shortId } from './experiment'
import { Compare } from './compare'
import { Rounds } from './rounds'
import { Brand } from './kit'
import { Studies, Study } from './studies'
import { studyResults } from '../research-summary'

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
  const [fromTeam, setFromTeam] = useState<string>()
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
  const leave=()=>void (fromTeam?window.research.openMonitor({}):window.research.close()).catch(report)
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
    const off = window.research.onNavigate(({fromTeam,...target}) => {
      setFromTeam(fromTeam)
      const next = { ...target, study_id: target.study_id || currentStudy.current }
      navigate(next)
      void read(next)
    })
    if (!request.current) void read({})
    return () => { request.current++; off() }
  }, [read,navigate])
  useEffect(() => {
    currentStudy.current = to.study_id || (to.page ? studyId : undefined)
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
  }, [studyId,read,to])

  const detail=!!(to.page||to.experiment_id||to.study_id)
  const drilling=!!(to.page||to.experiment_id)
  const results=useMemo(()=>view?studyResults(view):undefined,[view])
  const study = view?.studies.find(s => s.id === studyId)
  const loaded = view && view.study_id === studyId ? view : undefined
  const anonymous=results?.summary.live&&results.questions.every(q=>q.hidden)
  const all = anonymous?[]:loaded?.experiments ?? []
  const selected = all.find(e => e.id === to.experiment_id)
  const page = to.page ?? selected?.page ?? 'compare'
  const eligible = all.filter(e => e.published).filter(e => page === 'conditions' || e.page === page)
  const current = to.experiment_id ? (selected&&!selected.published?selected:eligible.find(e => e.id === to.experiment_id)) : eligible[0]
  const records = useMemo(() => recordsOf(current), [current])
  const badges: Partial<Record<ResearchPage,number>> = {
    compare: all.filter(e => e.page === 'compare').length,
    domains: loaded?.domains.filter(d => d.held_out).length,
    conditions: all.filter(e => e.published && e.conditions).length,
  }
  const open = (e: ResearchExperiment, p: ResearchPage = e.page) => go({ page: p, experiment_id: e.id })
  const searchRows = (): Entry[] => [
    ...(view?.notices?.length?[{id:'',title:'通知',open:()=>setPopup('notices')}]:[]),
    ...(view?.studies ?? []).map(s => ({ id: s.id, title: s.name, open: () => go({ study_id: s.id }) })),
    ...all.filter(e=>e.published).flatMap(e => [
      { id: e.id, title: e.published ? e.title : pages[e.page][0], open: () => open(e) },
      ...recordsOf(e).map(r => ({ id: r.id, title: [r.scope,r.title].filter(Boolean).join(' · '),
        text: r.text, open: () => { open(e); inspect(r.key) } })),
    ]),
    ...(loaded?.domains ?? []).map(d => ({ id: '', title: d.name, open: () => go({ page: 'domains' }) })),
  ]
  const key=JSON.stringify([detail,drilling,studyId,page,current?.id,to.domain,to.round])
  const notices=view?.notices
  const main=useRef<HTMLElement>(null)
  const previous=useRef(0)
  const list=()=>{
    if(view&&view.study_id!==studyId){request.current++;pending.current=false}
    navigate({})
  }
  const up=()=>drilling?go({study_id:studyId}):list()
  useLayoutEffect(()=>{
    if(main.current)main.current.scrollTop=detail&&!drilling?previous.current:0
  },[key])
  useEffect(()=>{
    // Esc、⌘[ 和鼠标侧键与工作区一致：先关弹层，再回到上一级。
    const back=(event:KeyboardEvent)=>{
      if(event.defaultPrevented||popup)return
      if(event.key==='Escape'||((event.metaKey||event.ctrlKey)&&event.key==='[')){event.preventDefault();detail?up():leave()}
    }
    const side=(event:MouseEvent)=>{if(event.button===3&&!popup){event.preventDefault();detail?up():leave()}}
    window.addEventListener('keydown',back)
    window.addEventListener('mouseup',side)
    return ()=>{window.removeEventListener('keydown',back);window.removeEventListener('mouseup',side)}
  })
  const action=(target:ResearchNavigate)=>{
    previous.current=main.current?.scrollTop??0
    go(target)
  }
  const title=study?.name??'研究'
  return <div className="app research">
    <Brand name="研究区">
      {detail?<><button className="bk" onClick={list}><Icon name="left" size={14}/>全部研究</button>
        <button className="cur prj" aria-label="切换研究" title={study?.id} onClick={()=>setPopup('study')}>{title}</button></>:
        <button title="搜索研究  ⌘K" aria-label="搜索对象、ID 或消息" onClick={()=>setPopup('search')}>
          <span className="cur">全部研究</span><span className="cnt">{view?.studies.length??'…'}</span></button>}
    </Brand>
    <div id="tr">
      {drilling&&!!notices?.length&&<button className="pill" aria-label="通知" onClick={()=>setPopup('notices')}><Icon name="bell"/>{notices.length}</button>}
      <button className="pill" onClick={leave} aria-label={'返回'+(fromTeam||'工作区')}>
        <Icon name="left"/><span>{fromTeam||'工作区'}</span></button>
      {fromTeam&&<button className="pill" onClick={()=>window.research.close().catch(report)}>
        <Icon name="chat"/><span>工作区</span></button>}
    </div>
    <main id="rmain" className={drilling?'drill':''} ref={main}>
      {view&&results&&!detail?<div id="rw" className="rw" key="list">
        <Studies view={view} results={results} open={id=>{previous.current=0;go({study_id:id})}}/></div>:
        !loaded||!results?<div className="rw"><div className="rpanel">{error||'正在读取已公布的研究'}</div></div>:
        !drilling?<div id="rw" className="rw" key={studyId}><Study view={loaded} results={results} go={action} report={report}/>
</div>:
        <div key={key} className="review">
          <nav className="modes" aria-label="研究明细">
            <button className="bk" onClick={up}><Icon name="left" size={14}/>研究详情</button>
            {(Object.keys(pages) as ResearchPage[]).map(p=>{
              const [label,icon]=pages[p]
              return <button key={p} className={p===page?'on':''} aria-label={label} aria-current={p===page?'page':undefined}
                onClick={()=>go({page:p,experiment_id:p==='conditions'||p===current?.page?current?.id:undefined})}>
                <Icon name={icon} size={15}/>{label}{!!badges[p]&&<small>{badges[p]}</small>}</button>
            })}
            <button aria-label="搜索对象、ID 或消息" onClick={()=>setPopup('search')}><Icon name="search" size={15}/>⌘K</button>
          </nav>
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
        </div>}
    </main>
    {popup === 'study' && <Dialog title="研究" className="picker" icon="flask" onClose={close}>
      <div className="result-list">{view?.studies.map(s => <button className="result-row" key={s.id}
        onClick={() => {previous.current=0;go({ study_id:s.id, page:drilling?page:undefined })}}><Id>{s.id}</Id><b className="ellipsis">{s.name}</b>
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
        onClick={() => window.research.toCore({ goal_id: n.goal_id, message_id: n.message_id }).then(close).catch(report)}>
        <Chip state={{ answer:'答复',reminder:'到期提醒', failure:'确认失败', decision:'待决定' }[n.kind]} small/>
        <span className="ellipsis">{n.text}</span><time>{stamp(n.created_at)}</time>
      </button>)}{!notices?.length && <Empty>暂无通知</Empty>}</div>
    </Dialog>}
    {error && <div role="alert" id="toast" className="show err"><Icon name="alert" size={15}/>{error}
      <button className="icb" aria-label="关闭提示" onClick={() => setError('')}><Icon name="x" size={14}/></button>
    </div>}
  </div>
}
