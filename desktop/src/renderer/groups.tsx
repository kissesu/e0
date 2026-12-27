import { useEffect, useState } from 'react'
import type { EdgeDetail, GroupDetail, MonitorEvent, NetEdge, NetGroup } from '../monitor-api'
import { date, Empty, Id, roles, stamp } from './common'
import { Chip, Icon } from './icons'
import { logFor, short, useObserver, useQuery } from './observation'
import { Discuss, EventLink, memberSuffix, TaskLink } from './board'
import { ended, GroupCard, GroupMap, label, pair, RoleMark } from './org-graph'

function Expanded({ summary, detail }: { summary: NetGroup; detail?: GroupDetail }) {
  const { go, location } = useObserver()
  const { project_id, from, to } = location
  const params = { group_id: summary.id, project_id, from, to }
  const data = useQuery({ kind:'tasks', ...params, limit: 3 })
  const group = detail?.group ?? summary
  const members = group.members ?? []
  return <div className="gx" data-group={group.id}>
    <div className="gx-h"><Id>{group.id}</Id><b title={group.name} className="ellipsis">{group.name}</b>
      <Chip state={group.status} small/><small>{group.member_count} 人</small></div>
    {!!members.length && <div className="gx-m">
      {[false,true].map(checker => <ul key={String(checker)}>
        {members.filter(m => (m.role === 'ch') === checker).map(m => <li key={m.id}
          title={[m.name || roles[m.role as keyof typeof roles],m.id,m.target && '→ ' + m.target,m.status].filter(Boolean).join(' ')}>
          <RoleMark role={m.role}/><b className="ellipsis" title={m.id}>{memberSuffix(group.id, m.id)}</b>
          {m.target && <small className="ellipsis" title={m.target}>→ {memberSuffix(group.id, m.target)}</small>}
          <span className={'st' + (m.status === '已暂停' ? ' p' : '')}>
            {m.status === '已暂停' && <Icon name="pause" size={11}/>} {m.status}
          </span>
        </li>)}
      </ul>)}
    </div>}
    <div className="gx-t"><h5>任务
      {data?.has_more && <button className="lnk" onClick={() => go({ page:'tasks', ...params })}>
        全部 {data.total}<Icon name="right" size={12}/></button>}
    </h5><ul>
      {data?.tasks.map(t => <li key={t.id}>
        <button onClick={() => go({ page:'task', project_id:t.project_id, task_id:t.id })}>
          <Id>{t.id}</Id><span className="ellipsis" title={t.title}>{t.title}</span><Chip state={t.status} small/>
        </button></li>)}
    </ul>{data && !data.tasks.length && <Empty>暂无任务</Empty>}</div>
    <div className="gx-extra">
      {detail?.workspace && <details><summary>工作环境</summary><p>{detail.workspace}</p></details>}
      {(detail?.mission || detail?.condition || detail?.creator) && <details><summary>群定义</summary>
        {detail.creator && <p>创建者 {detail.creator}</p>}
        {detail.mission && <p>使命 {detail.mission}</p>}
        {detail.condition && <p>完成条件 {detail.condition}</p>}
      </details>}
      <button className="lnk" onClick={() => go({ page:'log', object_type:'group', object_id:group.id, project_id })}>
        变更日志<Icon name="right" size={12}/></button>
    </div>
  </div>
}

function Organization({ detail }: { detail: GroupDetail }) {
  const { go, location, report, head } = useObserver()
  const [prior, setPrior] = useState<GroupDetail>()
  const [busy, setBusy] = useState(false)
  const ordered = [...new Map([...prior?.events ?? [], ...detail.events].map(e => [e.id,e])).values()]
    .sort((a,b) => a.seq - b.seq)
  async function earlier() {
    setBusy(true)
    try {
      const { project_id, from, to } = location
      const page = await window.monitor.query({ kind: 'group', project_id, from, to, before: ordered[0].seq })
      if (page.dataset === head.dataset) setPrior({ ...page, events: [...ordered, ...page.events] })
    } catch (error) { report(error) }
    finally { setBusy(false) }
  }
  return <div className="olane chart">
    <div className="ol-h"><b><Icon name="lineage" size={14}/>组织事件</b>
      <small>创建、委派与重组 · 依据宿主的建群、委派与合并记录</small>
      {(prior ?? detail).has_more && <button className="lnk" disabled={busy} onClick={earlier}>查看更早的记录</button>}</div>
    {ordered.length ? <div className="org-events"><div>
      {ordered.map((e,i) => <button key={e.id} onClick={() => go(logFor(e))}
        title={[stamp(e.at),e.group_id,e.member_id,e.title,e.summary,e.id].filter(Boolean).join(' · ')}
        className={/解散|释放/.test(e.title) ? 'd' : /合并|移交|重组|拆分/.test(e.title) ? 'm' : ''}>
        <span className="ellipsis">{e.title} {short(e.group_id)}</span><i/>
        {(!i || date(e.at) !== date(ordered[i-1].at)) && <time>{date(e.at)}</time>}
      </button>)}
    </div></div> : <Empty>暂无组织事件</Empty>}
  </div>
}

function Messages({ edge, names, close }: { edge: NetEdge; names: Map<string,string>; close: () => void }) {
  const { go, location, report } = useObserver()
  const { from, to, project_id } = location
  const { source, target } = edge
  const params = { source, target, project_id, from, to, limit: 60 }
  const data = useQuery({ kind:'edge', ...params })
  const [history, setHistory] = useState<EdgeDetail>()
  const [loading, setLoading] = useState(false)
  const [filter, setFilter] = useState('')
  const [picked, pick] = useState('')
  const messages = [...new Map([...history?.messages ?? [], ...data?.messages ?? []].map(m => [m.id,m])).values()]
    .sort((a,b) => a.seq - b.seq)
  const shown = messages.filter(m => !filter || m.kind === filter)
  const active = picked ? shown.find(m => m.id === picked) : shown[0]
  const more = (history ?? data)?.has_more
  const kinds = [...new Set(messages.map(m => m.kind))].filter(Boolean)
  const earlier = async (wanted?: string) => {
    setLoading(true)
    try {
      let rows = messages
      let cursor = messages[0].seq
      do {
        const page = await window.monitor.query({ kind:'edge', ...params, before: cursor })
        if (page.dataset !== data?.dataset) return
        rows = [...rows,...page.messages]
        setHistory({ ...page, messages: rows })
        if (!wanted || page.messages.some(m => m.id === wanted)) return true
        const next = page.messages.at(-1)?.seq
        if (!page.has_more || !next || next >= cursor) return false
        cursor = next
      } while (true)
    } catch (err) { report(err) }
    finally { setLoading(false) }
  }
  async function locate(id: string) {
    const found = messages.some(m => m.id === id) || (more ? await earlier(id) : false)
    if (found == null) return
    if (!found) return report(new Error('当前范围内找不到原消息'))
    setFilter('')
    pick(id)
    requestAnimationFrame(() => document.getElementById('edge-' + id)?.scrollIntoView({ block:'nearest' }))
  }
  return <aside className="drw" aria-label="连线上的消息">
    <div className="drw-h"><div className="t"><Id>{label(source)}</Id><span className="faint">⇄</span>
      <Id>{label(target)}</Id><b>连线上的消息</b><button className="icb" aria-label="关闭连线" onClick={close}>
        <Icon name="x" size={16}/></button></div>
      <p>{names.get(source)}与{names.get(target)} · {data?.total ?? edge.count} 条
        {!more && messages.length > 0 && ' · ' + date(messages[0].at) + ' 起'}</p>
    </div>
    <div className="tabs">{['', ...kinds].map(k =>
      <button key={k} className={filter === k ? 'on' : ''} onClick={() => { setFilter(k); pick('') }}>{k || '全部'}
        {!k ? <small>{data?.total ?? edge.count}</small> :
          !more && <small>{messages.filter(m => m.kind === k).length}</small>}</button>)}</div>
    <ul className="eml">
      {more && <li><button className="cv-fold" disabled={loading} onClick={() => earlier()}>查看更早的消息</button></li>}
      {shown.map(m => <li key={m.id} id={'edge-' + m.id} className={m.id === active?.id ? 'highlight' : ''}>
        <button className="edge-message" aria-pressed={m.id === active?.id} onClick={() => pick(m.id)}>
          <span className="em-h"><Id>{label(m.source)}</Id>
            <span className="em-k"><Icon name={m.kind === '发布发现' ? 'spark' : m.kind === '请求帮助' ? 'hand'
              : m.kind === '接手工作' ? 'repeat' : 'chat'} size={12}/>{m.kind}</span>
            <time>{stamp(m.at)}</time></span>
          <span className="edge-text">{m.text}</span>
        </button>
        <div className="em-r">
          {m.reply_to && <button className="lnk" disabled={loading && !m.post_id}
            onClick={() => m.post_id ? go({ page:'board', project_id:m.project_id, post_id:m.reply_to }) :
              locate(m.reply_to!)}>回复<Id>{m.reply_to}</Id></button>}
          {m.task_id && <TaskLink project={m.project_id} id={m.task_id}/>}
          {m.post_id && <button className="lnk" onClick={() => go({ page:'board', project_id:m.project_id,
            post_id:m.post_id })}>帖子<Id>{m.post_id}</Id></button>}
          {m.event_id && <EventLink id={m.event_id}/>}
          {m.references?.map(id => <Id key={id}>{id}</Id>)}
        </div>
      </li>)}
      {data && !shown.length && <li><Empty>暂无消息</Empty></li>}
    </ul>
    {active && <div className="drw-f">
      {active.task_id && <small>沿任务查看成果</small>}
      <div className="b2">
        {active.task_id && <button className="btn" title={active.task_id} onClick={() => go({
          page:'task', task_id:active.task_id, project_id:active.project_id,
        })}><Icon name="list" size={15}/><span className="ellipsis">任务 {short(active.task_id)}</span></button>}
        <Discuss project={active.project_id} id={active.id}/>
      </div>
    </div>}
  </aside>
}

export function Groups() {
  const { location, go, network } = useObserver()
  const { project_id, from, to } = location
  const project = network.projects.find(p => p.id === project_id)
  const data = useQuery({ kind:'network', project_id, from, to })
  const groups = data?.groups ?? []
  const edges = data?.edges.filter(e => e.count > 0) ?? []
  const current = groups.filter(g => !ended(g))
  const actual = edges.filter(e => e.source !== 'human' && e.target !== 'human')
  const [list, setList] = useState(false)
  const [choice, setChoice] = useState<string | null>(() => {
    if (location.source && location.target) return pair({ source:location.source, target:location.target, count:0 })
    return window.matchMedia('(max-width: 1100px)').matches ? '' : null
  })
  const [selected, select] = useState(location.group_id)
  const edge = choice == null ? actual[0] ?? edges[0] : edges.find(e => pair(e) === choice)
  const related = (g: NetGroup) => edge && (edge.source === g.id || edge.target === g.id)
  const expanded = groups.find(g => g.id === selected) ?? current.find(g => g.id !== 'core' && related(g))
    ?? current.find(g => g.id !== 'core') ?? current[0] ?? groups[0]
  const detail = useQuery(expanded ? { kind:'group', group_id:expanded.id, project_id, from, to } : undefined)
  const names = new Map(groups.map(g => [g.id,g.name]))
  names.set('human','你')
  const members = current.reduce((sum,g) => sum + g.member_count,0)
  const count = actual.reduce((sum,e) => sum + e.count,0)
  const choose = (e: NetEdge) => setChoice(pair(e))
  const content = expanded && <Expanded summary={expanded} detail={detail}/>
  useEffect(() => {
    const close = (e: KeyboardEvent) => { if (e.key === 'Escape') setChoice('') }
    window.addEventListener('keydown', close)
    return () => window.removeEventListener('keydown', close)
  }, [])
  return <>
    <div className="ph">
      <div><div className="crumb">观测<Icon name="right" size={12}/>
        <button onClick={() => go({ page:'network' })}>协作网络</button>
        {project && <><Icon name="right" size={12}/>{project.id}</>}</div>
        <h1>群与连线</h1>
        {data && <div className="meta">{project && <><span className="ellipsis group-project" title={project.name}>
          {project.id} {project.name}</span><span className="sep"/></>}
          {groups.length} 个群 · 当前 {current.length} · 已结束 {groups.length - current.length}
          <span className="sep"/>在岗成员 {members}<span className="sep"/>群间消息 {count} 条
        </div>}
      </div>
      <div className="ph-a"><span className="seg2">
        <button className={!list ? 'on' : ''} onClick={() => setList(false)}><Icon name="network" size={13}/>网络</button>
        <button className={list ? 'on' : ''} onClick={() => setList(true)}><Icon name="list" size={13}/>列表</button>
      </span></div>
    </div>
    <div className="o2"><div className="o2-l">
      {data && (!groups.length ? <Empty>暂无群</Empty> : list ? <div className="group-list">
        <div className="group-roster">{groups.map(g => <GroupCard key={g.id} group={g} open={() => select(g.id)}/>)}</div>
        {content}
        {edges.map(item => <button key={pair(item)} className="result-row" onClick={() => choose(item)}>
          <Id>{label(item.source)}</Id><Icon name="repeat" size={14}/><Id>{label(item.target)}</Id>
          <span>{item.count} 条消息</span></button>)}
      </div> : <GroupMap network={data} expanded={expanded?.id} expand={select} selected={edge} choose={choose}>
        {content}
      </GroupMap>)}
      {detail && <Organization detail={detail}/>}
    </div>
      {edge && <Messages key={pair(edge)} edge={edge} names={names} close={() => setChoice('')}/>}
    </div>
  </>
}
