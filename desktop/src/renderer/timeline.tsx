import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { EventDetail, Gap, LogType, MonitorEvent, MonitorTask, TaskList } from '../monitor-api'
import { date, day, Dialog, Empty, Feedback, Id, roles, stamp, time, useSubmit } from './common'
import { Chip, Icon } from './icons'
import { clock, human, logFor, objectId, short, symbol, tone, types, useEvents, useObserver, useQuery } from './observation'

function TaskRow({ task }: { task: MonitorTask }) {
  const { go } = useObserver()
  return <button className="task-picker-row result-row" onClick={() =>
    go({ page: 'task', task_id: task.id, project_id: task.project_id })}>
    <Id>{task.id}</Id><b className="ellipsis">{task.title}</b><Chip state={task.status} small/>
    <time>{stamp(task.updated_at)}</time>
  </button>
}

export function TaskPicker() {
  const { location, report } = useObserver()
  const [query, setQuery] = useState('')
  const [term, setTerm] = useState('')
  const [prior, setPrior] = useState<TaskList>()
  const params = { project_id: location.project_id, group_id: location.group_id, query: term || undefined, limit: 60,
    from: location.from, to: location.to }
  const data = useQuery({ kind: 'tasks', ...params })
  const rows = [...data?.tasks ?? [], ...prior?.tasks ?? []]
  useEffect(() => {
    const id = window.setTimeout(() => { setTerm(query.trim()); setPrior(undefined) }, 150)
    return () => window.clearTimeout(id)
  }, [query, location])
  async function earlier() {
    try {
      const page = await window.monitor.query({ kind: 'tasks', ...params, before: (prior ?? data)?.next })
      if (data?.dataset === page.dataset) setPrior({ ...page, tasks: [...prior?.tasks ?? [], ...page.tasks] })
    } catch (err) { report(err) }
  }
  return <>
    <div className="ph">
      <div><div className="crumb">观测</div><h1>任务</h1></div>
      <input type="search" className="input task-search" value={query} aria-label="搜索任务" placeholder="搜索任务"
        onChange={e => setQuery(e.target.value)}/>
    </div>
    <div className="page-scroll">
      <div className="card task-index">
        {rows.map(t => <TaskRow key={t.id} task={t}/>)}
        {(prior ?? data)?.has_more && <button className="cv-fold" onClick={earlier}>查看更早的任务</button>}
        {data && !rows.length && <Empty>暂无任务</Empty>}
      </div>
    </div>
  </>
}

function Unknown({ children }: { children: ReactNode }) {
  return <span className="unk"><Icon name="help" size={13}/>{children}</span>
}
// 只滚动列表本身，窄窗的页面位置和右侧原文不受选中影响。
function useSelection<T extends HTMLElement>(id: string | undefined, shown: boolean) {
  const list = useRef<T>(null)
  useLayoutEffect(() => {
    const panel = list.current
    const row = panel?.querySelector('.sel')
    if (!panel || !row) return
    const rect = row.getBoundingClientRect()
    const box = panel.getBoundingClientRect()
    const header = panel.querySelector('thead')?.getBoundingClientRect().height ?? 0
    if (rect.top < box.top + header || rect.bottom > box.bottom) {
      panel.scrollTop += rect.top - box.top - (box.height - rect.height - header) / 2
    }
  }, [id, shown])
  return list
}
const gapLabel = (gap: Gap) => [
  gap.from_at ? stamp(gap.from_at) : '', gap.to_at ? '至 ' + stamp(gap.to_at) : '',
  gap.recovered ? '补齐 ' + gap.recovered + ' 条' : '', gap.unknown ? '未知 ' + gap.unknown + ' 条' : '',
].filter(Boolean).join(' · ')

function Strip({ task, data, events, gaps, pick }: {
  task: MonitorTask; data: TaskList; events: MonitorEvent[]; gaps: Gap[]; pick: (id: string) => void
}) {
  const attempts = data.attempts ?? []
  const members = [...new Set(attempts.map(a => a.member_id))]
  const rowColor = (member: string) => member === task.member_id ? '#235ae9' : '#bcd0fc'
  const start = Math.min(task.created_at, ...events.map(e => e.at))
  const end = Math.max(start + 1, task.updated_at, ...events.map(e => e.at))
  const x = (ts: number) => 130 + Math.max(0, Math.min(1, (ts - start) / (end - start))) * 994
  const height = Math.max(143, members.length * 23 + 64)
  const markers = events.filter(e => human(e) || e.kind === 'plan.submitted' || e.kind === 'verification.submitted')
  return <div className="card trace-card">
    <div className="strip-h"><h3><Icon name="activity"/>路线与关键事件</h3>
      <div className="slg">
        <span><i className="plan"/>计划变更</span><span><i className="human"/>人类介入</span>
        <span><i className="failed"/>验证失败</span><span><i className="verified"/>验证通过</span>
        <span><i className="gap"/>监控中断</span>
      </div>
    </div>
    <div className="strip-plot"><svg viewBox={'0 0 1166 ' + height} width="100%" aria-label="任务时间轴">
      {[0,1,2,3,4].map(i => {
        const at = start + (end - start) * i / 4
        return <g key={i}>
          <line x1={x(at)} x2={x(at)} y1={26} y2={height - 13} stroke="#e4e8f0" strokeDasharray="3 4"/>
          <text textAnchor="middle" x={x(at)} y={17}>{end - start > 86400000 ? date(at) : clock(at)}</text>
        </g>
      })}
      {gaps.filter(g => g.from_at && g.to_at).map(g =>
        <rect key={g.from_seq} y={26} height={height - 40} x={x(g.from_at!)} width={Math.max(3, x(g.to_at!) - x(g.from_at!))}
          fill="#e9edf3" stroke="#9aa6b8" strokeDasharray="2 2"><title>{gapLabel(g)}</title></rect>)}
      {members.map((member, row) => <g key={member}>
        <text x={18} y={72 + row * 23}>{short(member)}</text>
        <path d={'M130 ' + (68 + row * 23) + 'H1124'} stroke="#eef1f6"/>
      </g>)}
      {attempts.map(a => <rect key={a.id} x={x(a.created_at)} y={61 + members.indexOf(a.member_id) * 23}
        rx={4} width={Math.max(4, x(a.completed_at ?? a.created_at) - x(a.created_at))} height={14}
        fill={a.state === 'failed' ? '#fdeeee' : rowColor(a.member_id)} stroke={a.state === 'failed' ? '#dc3c3d' : '#8fb0f7'}>
        <title>{[a.id, a.member_id, a.provider, a.model, a.effort].filter(Boolean).join(' · ')}</title></rect>)}
      <path d="M130 39H1124" stroke="#d3dae6" strokeWidth={2}/>
      <text x={18} y={43}>关键事件</text>
      {markers.map(e => <g key={e.id} onClick={() => pick(e.id)} transform={'translate(' + x(e.at) + ' 39)'}>
        <title>{stamp(e.at) + ' ' + e.title}</title>
        {human(e) ? <rect x={-6} y={-6} width={12} height={12} rx={3} fill="#17253a"/> :
          e.kind === 'plan.submitted' ? <rect x={-5} y={-5} width={10} height={10} transform="rotate(45)" fill="#235ae9"/> :
            <circle r={6} fill={tone(e) === 'b' ? '#dc3c3d' : tone(e) === 'g' ? '#0aac23' : '#9aa6b8'}/>}
      </g>)}
    </svg></div>
  </div>
}

function Receipt({ detail }: { detail: EventDetail }) {
  const { go, report } = useObserver()
  const event = detail.event
  const raw = detail.raw as { data?: { item?: { tool?: string; command?: string; type?: string }; operation?: string } }
  const item = raw?.data?.item
  const stages = [...new Set((detail.related ?? []).map(row => row.status).filter(Boolean))]
  return <section className="card insp">
    <div className="insp-h"><div className="t"><Icon name="receipt" size={14}/>
      {event.action_id ? '动作' : '事件'}<Id>{event.action_id || event.id}</Id>
      {event.status && <Chip state={event.status}/>}</div>
      <b>{event.title}</b>
    </div>
    {!!stages.length && <div className="asteps">{stages.map(state =>
      <span key={state} className={state === '确认成功' ? 'ok' : state === '确认失败' ? 'failed' : 'open'}>{state}</span>)}</div>}
    <dl className="kv">
      {event.member_id && <><dt>执行者</dt><dd>{human(event) ? '你' : event.member_id} · {event.group_id}</dd></>}
      {item && <><dt>工具</dt><dd className="mono">{item.tool || item.type}</dd></>}
      {event.attempt_id && <><dt>尝试</dt><dd><Id>{event.attempt_id}</Id></dd></>}
      {event.cause && <><dt>原因事件</dt><dd><Id>{event.cause}</Id></dd></>}
      {event.corrects && <><dt>更正对象</dt><dd><Id>{event.corrects}</Id></dd></>}
    </dl>
    {detail.message && <div className="receipt-message">{detail.message.text}</div>}
    <div className="rcpt"><div className="h"><span>{event.kind === 'receipt' ? '宿主回执' : event.source} {short(event.id)} · {clock(event.at)}</span><em>原文</em></div>
      {raw ? <pre>{JSON.stringify(raw.data ?? raw, null, 2)}</pre> : <Unknown>宿主未留存</Unknown>}
    </div>
    <div className="insp-f">
      {detail.message && <button className="btn" onClick={() => window.monitor.toCore({
        project_id: detail.message!.project_id, message_id: detail.message!.id,
      }).catch(report)}>在沟通中查看</button>}
      <button className="btn" onClick={() => go(logFor(event))}><Icon name="log" size={15}/>变更日志</button>
    </div>
  </section>
}

type Tab = '时间线' | '动作与回执' | '子任务' | '版本' | '关联对象'
export function TaskPage() {
  const { location, go, report, head } = useObserver()
  const data = useQuery({ kind: 'tasks', task_id: location.task_id })
  const task = data?.tasks[0]
  const page = useEvents({ task_id: location.task_id, limit: 120 })
  const [tab, setTab] = useState<Tab>('时间线')
  const [picked, setPicked] = useState(location.event_id)
  const recent = useMemo(() => page.events.toReversed().filter(e => tab !== '动作与回执' || e.kind === 'receipt'),
    [page.events, tab])
  const selected = picked ?? recent.findLast(e => e.kind === 'receipt')?.id ?? recent.at(-1)?.id
  const detail = useQuery(selected ? { kind: 'detail', event_id: selected } : undefined)
  const current = detail?.event
  const rows = current && current.task_id === task?.id && !recent.some(e => e.id === selected)
    ? [current, ...recent] : recent
  const list = useSelection<HTMLElement>(selected, !!task && page.ready && rows.some(e => e.id === selected) &&
    (tab === '时间线' || tab === '动作与回执'))
  useEffect(() => { setPicked(location.event_id) }, [location])
  if (!task) return data ? <Empty>暂无任务</Empty> : null
  const log = () => go({ page: 'log', project_id: task.project_id, task_id: task.id,
    object_type: 'task', object_id: task.id, event_id: selected })
  const discuss = () => window.monitor.toCore({ project_id: task.project_id, discuss: true,
    references: [task.id, current?.action_id || current?.id].filter((id): id is string => !!id) }).catch(report)
  const related = [data?.original_message, data?.source_message].filter((m,i,a) => m && a.findIndex(x => x?.id === m.id) === i)
  const gaps = head.gaps.filter(g => g.from_at && g.from_at <= task.updated_at && (g.to_at ?? task.updated_at) >= task.created_at)
  const tabs: [Tab | '变更日志', number?][] = [
    ['时间线'], ['动作与回执', task.action_count], ['子任务', data?.children?.length],
    ['版本', data?.artifacts?.length], ['变更日志'], ['关联对象'],
  ]
  return <>
    <div className="ph tabbed">
      <div><div className="crumb">观测<Icon name="right" size={12}/>
        <button onClick={() => go({ page: 'tasks', project_id: task.project_id })}>任务</button>
        <Icon name="right" size={12}/>{task.id}</div>
        <h1><Id>{task.id}</Id><span className="ellipsis" title={task.title}>{task.title}</span><Chip state={task.status}/></h1>
        <div className="meta">负责 {task.group_id} {task.member_id}
          <span className="sep"/>{stamp(task.created_at)} → {stamp(task.updated_at)}
          {task.action_count != null && <><span className="sep"/>动作 {task.action_count} · 回执 {task.receipt_count}</>}
          {!!task.unknown_count && <Unknown>{task.unknown_count} 条未知</Unknown>}
          {!!data?.recurrences && <><span className="sep"/>同类误判 {data.recurrences} 次</>}
        </div>
      </div>
      <div className="ph-a"><button className="btn" onClick={discuss}><Icon name="chat" size={15}/>与核心团队讨论</button>
        <button className="btn" onClick={log}><Icon name="log" size={15}/>变更日志</button></div>
    </div>
    <div className="tabs">{tabs.map(([name,count]) => <button key={name} className={name === tab ? 'on' : ''}
      onClick={() => {
        if (name === '变更日志') return log()
        setTab(name)
        setPicked(undefined)
      }}>{name}{count != null && <small>{count}</small>}</button>)}</div>
    {data && (tab === '时间线' || tab === '动作与回执') ? <div className="o3">
      {tab === '时间线' && <Strip task={task} data={data} events={rows} gaps={gaps} pick={setPicked}/>}
      <div className="o3-g"><section className="card evl" ref={list}>
        {page.more && <button className="cv-fold" onClick={page.earlier}>查看更早的记录</button>}
        {gaps.map(g => <div className="evd" key={g.from_seq}><Unknown>监控中断</Unknown>{gapLabel(g)}</div>)}
        {rows.map((e,i) => <Fragment key={e.id}>
          {(!i || date(rows[i-1].at) !== date(e.at)) && <div className="evd">{day(e.at)}</div>}
          <button className={'ev' + (selected === e.id ? ' sel' : '')} onClick={() => setPicked(e.id)}>
            <time>{time(e.at)}</time><span className={'ei ' + tone(e)}><Icon name={symbol(e)} size={15}/></span>
            <div className="tx"><b>{e.title}</b><p>{[human(e) ? '你' : e.member_id, e.summary].filter(Boolean).join(' · ')}</p></div>
            <div className="tg">{human(e) ? <span className="hum"><Icon name="user" size={12}/>你</span> :
              e.status ? <Chip state={e.status} small/> : e.action_id && <Id>{short(e.action_id)}</Id>}</div>
          </button>
        </Fragment>)}
        {page.ready && !rows.length && <Empty>暂无记录</Empty>}
      </section>
      {detail && <Receipt detail={detail}/>}</div>
    </div> : <div className="page-scroll"><div className="card task-index">
      {tab === '子任务' && (data?.children?.length ? data.children.map(t => <TaskRow task={t} key={t.id}/>) : <Empty>暂无子任务</Empty>)}
      {tab === '版本' && (data?.artifacts?.length ? data.artifacts.map(a => <div key={a.id} className="result-row">
        <Id>{a.id}</Id><b>{a.name}</b><Chip state={a.status} small/><span className="mono ellipsis">{a.hash}</span>
        {a.message_id && <button className="lnk" onClick={() => window.monitor.toCore({
          project_id: task.project_id, message_id: a.message_id,
        }).catch(report)}>在沟通中查看</button>}
      </div>) : <Empty>暂无版本</Empty>)}
      {tab === '关联对象' && <>
        {related.map(m => m && <button className="result-row" key={m.id} onClick={() =>
          window.monitor.toCore({ project_id: m.project_id, message_id: m.id }).catch(report)}>
          {m.id === data?.original_message?.id ? '起点' : '来源'}<Id>{m.id}</Id>{m.text}</button>)}
        {task.parent_id && <button className="result-row" onClick={() =>
          go({ page: 'task', task_id: task.parent_id, project_id: task.project_id })}>上游任务<Id>{task.parent_id}</Id></button>}
        {data?.participants?.map(member => <div className="result-row" key={member.id}>
          <Id>{member.id}</Id>{member.name || roles[member.role as keyof typeof roles]}<Chip state={member.status} small/>
        </div>)}
        {data?.attempts?.map(attempt => <div className="result-row" key={attempt.id}><Id>{attempt.id}</Id>
          {attempt.member_id} · {attempt.provider} {attempt.model} {attempt.effort}
          {attempt.build && <span className="hash" title={attempt.build}>{short(attempt.build)}</span>}
          <time>{stamp(attempt.created_at)}</time></div>)}
        {data?.usage?.total_tokens != null && <div className="result-row">用量 {data.usage.total_tokens} Token</div>}
      </>}
    </div></div>}
  </>
}

function Inspector({ detail }: { detail: EventDetail }) {
  const { go } = useObserver()
  const e = detail.event
  const refs = types.filter(([type]) => objectId(e, type))
  return <section className="card insp">
    <div className="insp-h"><div className="t"><Icon name="log" size={14}/>条目 {e.seq}
      {e.source && <span className="chip">{e.source}</span>}</div><b>{e.title}</b></div>
    <div className="sec-t">原始事件</div>
    {detail.raw ? <pre className="raw">{JSON.stringify(detail.raw, null, 2).split(/("(?:\\.|[^"\\])*")/g)
      .map((part,i,all) => i % 2 ? <span key={i} className={all[i + 1]?.startsWith(':') ? 'k' : 's'}>{part}</span> : part)}</pre>
      : <div className="insp-r"><Unknown>宿主未留存</Unknown></div>}
    {detail.message && <div className="receipt-message">{detail.message.text}</div>}
    <div className="sec-t"><Icon name="hash" size={13}/>哈希</div>
    <div className="hrow"><small>本条</small><span className="mono" title={e.hash}>{short(e.hash)}</span></div>
    <div className="hrow"><small>独立副本</small>{detail.independent_hash ?
      <><span className="mono" title={detail.independent_hash}>{short(detail.independent_hash)}</span>
        <Chip state={detail.independent_hash === e.hash ? '一致' : '差异'} small/></> : <Unknown>无法核对</Unknown>}</div>
    <div className="sec-t"><Icon name="link" size={13}/>同一事实出现在 {refs.length} 份日志</div>
    <div className="objl">{refs.map(([type,label,icon]) => <button key={type} onClick={() => go(logFor(e,type))}>
      <span><Icon name={icon} size={13}/>{label}<Id>{objectId(e,type)}</Id></span></button>)}</div>
  </section>
}

function Integrity({ type, id, attempt }: { type: LogType; id: string; attempt?: string }) {
  const [revision, verify] = useState(0)
  const result = useQuery({ kind: 'verify', object_type: type, object_id: id, attempt_id: attempt }, revision)
  const mismatch = result && result.different > 0
  const unknown = !result || !!result.unverified || !!result.missing || !result.matched
  return <div className={'card integ' + (mismatch ? ' different' : unknown ? ' unknown' : '')}>
    <span className="ico"><Icon name={mismatch ? 'alert' : unknown ? 'help' : 'shieldok'} size={19}/></span>
    <div><b>{mismatch ? '与独立留存副本有差异' : unknown ? '无法核对' : '与独立留存副本一致'}</b>
      {result && <p>{stamp(result.checked_at)} 核对 · {result.matched} 条一致 · {result.different} 条差异
        {!!result.missing && <Unknown>{result.missing} 条宿主未留存</Unknown>}
        {!!result.unverified && <Unknown>{result.unverified} 条无法核对</Unknown>}</p>}
    </div><div className="r"><button className="btn sm" onClick={() => verify(v => v + 1)}>
      <Icon name="refresh" size={13}/>重新核对</button></div></div>
}

function AnnotationForm({ event, refresh }: { event: MonitorEvent; refresh: () => void }) {
  const [kind, setKind] = useState<'note' | 'correction'>('note')
  const [text, setText] = useState('')
  const { run, busy, error } = useSubmit()
  const request = useMemo(() => crypto.randomUUID(), [text, kind, event.id])
  return <div className="lgc">
    <div className="hd"><div className="seg2">
      <button className={kind === 'note' ? 'on' : ''} disabled={busy} onClick={() => setKind('note')}>追加说明</button>
      <button className={kind === 'correction' ? 'on' : ''} disabled={busy} onClick={() => setKind('correction')}>更正</button>
    </div><span className="faint">针对条目 {event.seq}</span></div>
    <textarea className="ta" aria-label="监控标注" value={text} readOnly={busy}
      onChange={e => setText(e.target.value)} placeholder={kind === 'note' ? '写下说明…' : '写下更正和理由…'}/>
    <Feedback error={error}/>
    <div className="ft"><Icon name="note" size={14}/>说明与更正只保存在监控侧。
      <button className="btn sm" disabled={busy || !text.trim()} onClick={() => run(async () => {
        await window.monitor.annotate({ event_id: event.id, request_id: request, kind, text })
        setText('')
        refresh()
      })}>追加到监控侧</button></div>
  </div>
}

export function LogPage() {
  const { go, location, head } = useObserver()
  const type = location.object_type ?? 'task'
  const [revision, refresh] = useState(0)
  const [choice, setChoice] = useState<LogType>()
  const [picked, setPicked] = useState(location.event_id)
  const [query, setQuery] = useState('')
  const index = useQuery(!location.object_id || choice ?
    { kind: 'events', project_id: location.project_id, limit: 120, query: query || undefined } : undefined)
  const id = location.object_id ?? objectId(index?.events.find(e => objectId(e,type)) ?? {} as MonitorEvent, type)
  const params = id ? { object_type: type, object_id: id, attempt_id: location.attempt_id }
    : { project_id: location.project_id }
  const page = useEvents({ ...params, limit: 120 }, revision)
  const selected = picked ?? page.events[0]?.id
  const detail = useQuery(selected ? { kind: 'detail', event_id: selected } : undefined, revision)
  const rows = detail && !page.events.some(e => e.id === selected) ? [...page.events, detail.event] : page.events
  const list = useSelection<HTMLDivElement>(selected, !!detail && page.ready && rows.some(e => e.id === selected))
  const access = (target: LogType) => {
    if (detail && objectId(detail.event,target)) go(logFor(detail.event, target))
    else { setChoice(target); setQuery('') }
  }
  const options = new Map<string, MonitorEvent>()
  if (choice) for (const event of index?.events ?? []) {
    const key = objectId(event, choice)
    if (key && !options.has(key)) options.set(key, event)
  }
  return <>
    <div className="ph">
      <div><div className="crumb">观测<Icon name="right" size={12}/>{types.find(t => t[0] === type)?.[1]}
        <Icon name="right" size={12}/>变更日志</div>
        <h1>{id && <><button onClick={() => { setChoice(type); setQuery('') }}><Id>{id}</Id></button>的</>}变更日志
          <span className="ro"><Icon name="lock" size={13}/>唯一 · 只追加</span></h1>
        <div className="meta">{page.total} 条<span className="sep"/>来源为宿主消息、操作回执、版本与资源记录</div>
      </div>
      <div className="ph-a"><div className="seg2">{types.map(([key,label]) =>
        <button key={key} className={key === type ? 'on' : ''} onClick={() => access(key)}>{label}</button>)}</div></div>
    </div>
    <div className="o4">
      {id && <Integrity type={type} id={id} attempt={location.attempt_id}/>}
      <div className="o4-g">
        <div className="card logw">
          <div className="log-scroll" ref={list}>
            <table className="lgt">
              <colgroup>{[1,2,3,4,5,6].map(n => <col key={n} className={'c' + n}/>)}</colgroup>
              <thead><tr><th>#</th><th>时间</th><th>来源</th><th>事件</th><th>关联对象</th><th>哈希</th></tr></thead>
              <tbody>
                {head.gaps.filter(g => !!g.unknown).map(g => <tr className="u" key={g.from_seq}><td colSpan={6}>
                  <Unknown>宿主未留存</Unknown> {gapLabel(g)}</td></tr>)}
                {rows.map(e => {
                  const refs = types.map(([key]) => objectId(e,key)).filter(Boolean)
                  return <Fragment key={e.id}><tr className={e.id === selected ? 'sel' : ''} onClick={() => setPicked(e.id)}>
                    <td className="n">{e.seq}</td><td className="t">{stamp(e.at)}</td>
                    <td><span className={'src ' + (e.kind === 'receipt' ? 'r' : e.kind.startsWith('message') ? 'm' : '')}>
                      <i/>{e.source}</span></td>
                    <td className="e" title={e.title}><button onClick={() => setPicked(e.id)}>{e.title}</button></td>
                    <td><span className="objs">{refs.slice(0,3).map((r,i) => <Id key={i}>{r}</Id>)}
                      {refs.length > 3 && <span>+{refs.length - 3}</span>}</span></td>
                    <td className="h" title={e.hash}>{short(e.hash)}</td>
                  </tr>
                    {(e.id === selected && detail?.annotations || page.annotations).filter(n => n.event_id === e.id).map(note =>
                      <tr key={note.id} className="nt"><td colSpan={6}><div className="note">
                        <div className="nh"><Icon name={note.kind === 'correction' ? 'pen' : 'note'} size={13}/>
                          监控侧{note.kind === 'correction' ? '更正' : '说明'} · {note.author}
                          <span>{stamp(note.at)} · 仅存于监控侧</span>
                        </div>{note.text}</div></td></tr>)}
                  </Fragment>
                })}
              </tbody>
            </table>
            {page.more && <button className="cv-fold" onClick={page.earlier}>查看更早的记录</button>}
            {page.ready && !rows.length && <Empty>暂无记录</Empty>}
          </div>
          {detail && <AnnotationForm key={detail.event.id} event={detail.event} refresh={() => refresh(r => r + 1)}/>}
        </div>
        {detail && <Inspector detail={detail}/>}
      </div>
    </div>
    {choice && <Dialog title="选择日志对象" icon="log" className="picker" onClose={() => setChoice(undefined)}>
      <input className="input" data-focus aria-label="搜索对象" type="search" value={query} onChange={e => setQuery(e.target.value)}/>
      <div className="result-list">{[...options].map(([key,event]) => <button className="result-row"
        key={key} onClick={() => { setChoice(undefined); go(logFor(event,choice)) }}>
        <Id>{key}</Id><span className="ellipsis">{event.title}</span></button>)}
        {index && !options.size && <Empty>没有匹配的记录</Empty>}
      </div>
    </Dialog>}
  </>
}
