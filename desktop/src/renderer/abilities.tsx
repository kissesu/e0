import { useEffect, useState } from 'react'
import type { Ability, AbilityStep, Claim } from '../monitor-api'
import type { ResearchLink } from '../research-api'
import { date, Dialog, Empty, Id, Panel, stamp } from './common'
import { Chip, Icon } from './icons'
import { EventLink, memberSuffix, TaskLink } from './board'
import { logFor, short, useObserver, useQuery } from './observation'
import { RoleMark } from './org-graph'

const groupName = (id: string) => id === 'core' ? '核心群' : short(id)

export function GroupBadge({ id }: { id: string }) {
  return <span className="id" title={id}>{groupName(id)}</span>
}

type EvidenceClaim = Claim & { group_id?: string; link?: ResearchLink }

export function useResearchLinks() {
  const { head, disconnected, report } = useObserver()
  const [results, setResults] = useState<ResearchLink[]>()
  useEffect(() => {
    if (typeof window.monitor.researchLinks !== 'function') { setResults([]); return }
    if (disconnected) return
    let ticket = 0
    const read = async () => {
      const id = ++ticket
      try {
        const links = await window.monitor.researchLinks()
        if (ticket === id) setResults(links)
      } catch (reason) {
        if (ticket === id) { setResults(undefined); report(reason) }
      }
    }
    void read()
    window.addEventListener('focus', read)
    return () => { ticket++; window.removeEventListener('focus', read) }
  }, [head.dataset, disconnected, report])
  return results
}

function visit({ study_id, experiment_id, page }: ResearchLink) {
  return window.monitor.openResearch({ study_id, experiment_id, page })
}

export function Claims({ rows, empty }: { rows: EvidenceClaim[]; empty: string }) {
  const { report } = useObserver()
  return rows.length ? <ul className="claims">
    {rows.map((c, i) => <li key={i}>
      <div className="q">{c.link ? <button className="study-link" title={c.link.study_id + ' · ' + c.link.experiment_id}
        onClick={() => visit(c.link!).catch(report)}>
        <Id>{c.link.experiment_id}</Id><b>{c.link.page === 'rounds' ? '跨轮评价' : '三版对照'} · {c.title}</b>
      </button> : <b title={c.group_id}>{c.title}</b>}<Chip state={c.status}/></div>
      <p>{c.text}{c.event_id && <EventLink id={c.event_id}/>}</p>
    </li>)}
  </ul> : <Empty>{empty}</Empty>
}

const labels: Record<AbilityStep['kind'], string> = {
  gap:'缺口', proposal:'登记', build:'构建', verify:'原例验证', adopt:'接入', share:'分享',
  read:'读取', call:'调用', disable:'禁用', retire:'弃用', restore:'恢复', effect:'对照实验',
}

function Stages({ ability, events, links }: { ability: Ability; events: AbilityStep[]; links?: ResearchLink[] }) {
  const first = (kind: AbilityStep['kind']) => events.find(e => e.kind === kind)
  const registration = first('proposal'), call = first('call')
  const stages: [string, AbilityStep?][] = [
    ['发现缺口', first('gap')], ['尝试创造', first('build')], ['原例验证', first('verify')],
    ['接入工作', first('adopt')], ['自主复用', events.find(e => e.kind === 'call' && e.autonomous === true)],
    ['贡献未明', events.find(e => e.kind === 'effect' && !['有据','获益有据'].includes(e.status ?? ''))],
    ['获益有据', events.find(e => e.kind === 'effect' && ['有据','获益有据'].includes(e.status ?? ''))],
    ['已弃用', first('retire')],
  ]
  return <div className="card cst">{stages.map(([name,e]) => {
    const current = ability.status === name
    const cls = current ? 'cur' : !e && name === '已弃用' ? 'alt' : !e ? 'todo' : ''
    const when = e?.kind === 'gap' && e.event_id === registration?.event_id ? '登记于 ' + date(e.at)
      : e ? date(e.at) : links?.length && name === '贡献未明' ? '已对照'
      : links?.length && name === '获益有据' ? '未知'
      : name === '获益有据' || name === '贡献未明' && call ? '待对照'
      : name === '自主复用' && events.some(s => s.kind === 'call' && s.autonomous == null) ? '未知' : '未发生'
    return <div className={'s ' + cls} key={name}>
      <i/><b>{!cls && <Icon name="check" size={12} weight={2.4}/>}{name}</b>
      <small>{current ? '当前' : when}</small>
    </div>
  })}</div>
}

function StepRecords({ rows, close }: { rows: AbilityStep[]; close: () => void }) {
  const { go } = useObserver()
  return <Dialog title="能力记录" icon="receipt" onClose={close} className="picker">
    <ul className="claims">{rows.map(e => <li key={e.event_id}>
      <div className="q"><b>{labels[e.kind]} · {stamp(e.at)}</b>{e.status && <Chip state={e.status}/>}</div>
      <p>{e.text}</p>
      <p>{e.group_id && <GroupBadge id={e.group_id}/>}
        {[e.member_id,e.version].map((id,i) => id && <Id key={i}>{id}</Id>)}</p>
      <p><EventLink id={e.event_id}/>
        {e.task_id && <TaskLink id={e.task_id} project={e.project_id ?? ''}/>}
        {e.post_id && e.project_id && <button className="lnk"
          onClick={() => go({ page:'board', project_id:e.project_id, post_id:e.post_id })}>
          帖子<Id>{e.post_id}</Id></button>}</p>
    </li>)}</ul>
  </Dialog>
}

type UsageGroup = { group: string; events: AbilityStep[]; calls: AbilityStep[] }
function usageGroups(events: AbilityStep[]) {
  const groups = new Map<string,UsageGroup>()
  for (const e of events) {
    if (!['call','read'].includes(e.kind)) continue
    const group = e.group_id ?? ''
    const item = groups.get(group) ?? { group, events:[], calls:[] }
    item.events.push(e)
    if (e.kind === 'call') item.calls.push(e)
    groups.set(group,item)
  }
  return [...groups.values()].sort((a,b) => Number(!a.calls.length) - Number(!b.calls.length))
}

function evidence(ability: Ability, groups: UsageGroup[], effects: AbilityStep[], links?: ResearchLink[]): EvidenceClaim[] {
  const rows: EvidenceClaim[] = [...ability.claims ?? []]
  for (const group of groups) {
    if (!group.group) continue
    const call = group.calls[0]
    rows.push({ group_id:group.group, title:groupName(group.group) + ' 使用过 ' + short(ability.id),
      status:call ? '有据' : '未知', event_id:(call ?? group.events[0]).event_id,
      text:call ? '调用回执' + (call.version ? ' · 经 ' + call.version : '') : '只有已读记录，没有调用回执' })
  }
  if (links) rows.push(...links.map(link => ({ ...link, link })))
  if (!effects.length && links && !links.length) rows.push({ title:'改善了新问题上的表现', status:'未知', text:'暂无对照实验' })
  return rows
}

function Lineage({ ability, events, groups, effects, summary, links }: {
  ability: Ability; events: AbilityStep[]; groups: UsageGroup[]; effects: AbilityStep[]; summary: string
  links?: ResearchLink[]
}) {
  const [records, setRecords] = useState<AbilityStep[]>()
  const { report, go } = useObserver()
  const at = (kind: AbilityStep['kind']) => events.filter(e => e.kind === kind)
  const gap = at('gap'), registration = at('proposal'), build = at('build'), verify = at('verify')
  const adopted = at('adopt')
  const changes = events.filter(e => ['disable','restore','retire'].includes(e.kind))
  const connects = (a: AbilityStep[], b: AbilityStep[]) =>
    a[0] && b[0] && a[0].event_id !== b[0].event_id && a[0].at <= b[0].at
  const share = at('share'), calls = at('call')
  const open = (steps: AbilityStep[]) => {
    const e = steps[0]
    if (steps.length > 1 || e.post_id) { setRecords(steps); return }
    window.monitor.query({ kind:'detail', event_id:e.event_id })
      .then(row => go(logFor(row.event))).catch(report)
  }
  const node = (column: number, row: number, steps: AbilityStep[]) => {
    if (!steps.length) return null
    const e = row === 2 ? steps.at(-1)! : steps[0]
    const member = memberSuffix(e.group_id ?? '', e.member_id ?? '')
    const role = /^(co|re|en|ch|ve)-\d+$/.exec(member)?.[1]
    const wasDefault = e.status === '后续默认使用' && ['保留对照','已暂停','已弃用'].includes(ability.status)
    const title = [labels[e.kind],stamp(e.at),e.text,e.group_id,e.member_id,e.version,e.status,e.event_id]
      .filter(Boolean).join(' · ')
    return <button className={'ln' + (e.kind === 'proposal' ? ' team' : '')}
      data-stage={e.kind} title={title} onClick={() => open(steps)}
      style={{ left:4+190*column, top:34+124*row, height:row ? 110 : 100 }}>
      <span className="k">{labels[e.kind]} · {stamp(e.at)}</span>
      <b>{e.text}</b>
      <span className="row">
        {role && (!e.status || e.status.length <= 4) && <RoleMark role={role}/>}
        {member && <span title={e.member_id}>{member}</span>}
        {e.status && (wasDefault ? <Chip state="保留对照" label="曾为默认" small/> : <Chip state={e.status} small/>)}
        {!e.status && (e.group_id && !e.version ? <GroupBadge id={e.group_id}/> : <Id>{e.version || e.event_id}</Id>)}
        {steps.length > 1 && <small>{steps.length} 条</small>}
      </span>
    </button>
  }
  const arrow = (path: string, dash = false) => <path d={path} fill="none"
    stroke={dash ? '#aeb8c7' : '#8aa6e8'} strokeWidth="1.5" strokeDasharray={dash ? '4 3' : undefined}
    markerEnd={dash ? 'url(#lg)' : 'url(#lb)'}/>
  const end = 432 + Math.max(0,groups.length-4)*92
  return <div className="lin"><div className="lin-inner" style={{ height:end+128 }}>
    <svg width="746" height={end+128} aria-hidden="true">
      <defs>{[['lb','#8aa6e8'],['lg','#aeb8c7']].map(([id,fill]) =>
        <marker key={id} id={id} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">
          <path d="M0 0 10 5 0 10z" fill={fill}/></marker>)}</defs>
      {connects(gap,registration) && arrow('M87 134V156')}
      {connects(registration,build) && arrow('M170 213C182 213 182 84 192 84')}
      {connects(build,verify) && arrow('M277 134V156')}
      {connects(verify,adopted) && arrow('M360 213C372 213 372 84 382 84')}
      {connects(adopted,share) && arrow('M467 134V156')}
      {groups.map((g,i) => {
        // 同群较早的已读不能替后来的调用声明发现来源。
        const e = g.calls[0] ?? g.events[0]
        const shared = e.post_id && share.some(s => e.event_id !== s.event_id && e.post_id === s.post_id)
        const viaVersion = !e.post_id && e.kind === 'call' && e.version && adopted.some(s => s.event_id !== e.event_id && s.at <= e.at)
        if (!shared && !viaVersion) return null
        const y = i ? 102+i*92 : 88
        const start = shared ? 213 : 84
        return <g key={g.group}>{arrow('M550 '+start+'C562 '+start+' 562 '+y+' 572 '+y,!g.calls.length)}</g>
      })}
    </svg>
    {['来源','构建与验证','接入与分享','使用 · 按群'].map((c,i) =>
      <span key={c} className="lcol" style={{ left:6+i*190 }}>{c}</span>)}
    {node(0,0,gap)}{node(0,1,registration)}{node(1,0,build)}{node(1,1,verify)}
    {node(2,0,adopted)}{node(2,1,share)}{node(2,2,changes)}
    {groups.map((g,i) => {
      const call = g.calls[0], item = call ?? g.events[0]
      const label = call ? (item.project_id && item.project_id !== ability.project_id ? '跨项目' : '调用') : '仅已读'
      return <button key={g.group} className={'ln' + (call ? '' : ' u')} title={[g.group,item.project_id,item.version].filter(Boolean).join(' · ')}
        style={{ left:574, top:i ? 62+i*92 : 34, height:i ? 80 : 108 }} onClick={() => open(g.events)}>
        <span className="k">{label} · {stamp(item.at)}</span>
        <b title={g.group}>{groupName(g.group) || '未知'}</b>
        <span className="row">{call ? <span className="rc"><Icon name="receipt" size={12}/>{g.calls.length} 条回执</span> :
          <Chip state="未知" label="是否使用：未知" small/>}</span>
        {!i && call?.version && <span className="row">经 <Id>{call.version}</Id></span>}
      </button>
    })}
    <span className="lcol" style={{ left:6,top:end-22 }}>效果 · 只接受对照实验作为证据</span>
    {links?.length ? <button className="ln eff" style={{ left:4,top:end,width:546,height:104 }}
      onClick={() => visit(links[0]).catch(report)} title={links[0].experiment_id + ' · ' + links[0].text}>
      <span className="k"><Icon name="scale" size={12}/>{short(links[0].experiment_id)}
        {' · '}{links[0].page === 'rounds' ? '跨轮评价' : '三版对照'}{links[0].at != null && ' · ' + stamp(links[0].at)}</span>
      <b>{links[0].title}</b>
      <span className="row"><Chip state={links[0].status} small/><span>{links[0].text}</span></span>
    </button> : effects.length ? <button className="ln eff" style={{ left:4,top:end,width:546,height:104 }}
      onClick={() => open(effects)} title={effects[0].text}>
      <span className="k"><Icon name="scale" size={12}/>对照实验 · {stamp(effects[0].at)}</span>
      <b>{effects[0].text}</b><span className="row"><Chip state={effects[0].status || '未知'} small/></span>
    </button> : <div className="ln u" style={{ left:4,top:end,width:546,height:104 }}>
      <span className="k"><Icon name="scale" size={12}/>对照实验</span>{links && <b>暂无对照实验</b>}
      <span className="row"><Chip state="未知" small/></span>
    </div>}
    <div className="ln" style={{ left:574,top:end,height:104 }}>
      <div className="k">调用统计</div><b>{summary}</b>
      {calls[0] && <div>首次 {stamp(calls[0].at)}</div>}
      {ability.human_calls != null && <div className="row"><Icon name="user" size={12}/>人类指定 {ability.human_calls} 次</div>}
    </div>
    {records && <StepRecords rows={records} close={() => setRecords(undefined)}/>}
  </div></div>
}

export function Abilities() {
  const { location, go } = useObserver()
  const data = useQuery({ kind:'abilities', project_id:location.project_id })
  const [picker,setPicker] = useState(false)
  const all = data?.abilities ?? []
  const ability = location.ability_id ? all.find(a => a.id === location.ability_id) : all[0]
  const links = useResearchLinks()?.filter(l => l.ability_id && l.ability_id === ability?.id)
    .sort((a,b) => Number(a.page === 'rounds') - Number(b.page === 'rounds'))
  const events = ability?.events.toSorted((a,b) => a.at-b.at) ?? []
  const registration = events.find(e => e.kind === 'proposal')
  const groups = usageGroups(events)
  const calls = events.filter(e => e.kind === 'call')
  const effects = events.filter(e => e.kind === 'effect')
  const summary = [calls.length+' 次', calls.every(e => e.group_id) && groups.filter(g => g.calls.length).length+' 个群',
    calls.every(e => e.project_id != null) && new Set(calls.map(e => e.project_id).filter(Boolean)).size+' 个项目'].filter(Boolean).join(' · ')
  return <>
    <div className="ph ability-head"><div>
      <div className="crumb">观测<Icon name="right" size={12}/>能力{ability &&
        <><Icon name="right" size={12}/>{short(ability.id)}</>}</div>
      <h1>{ability ? <><Id>{ability.id}</Id><span className="ellipsis" title={ability.name}>{ability.name}</span>
        <Chip state={ability.status}/></> : '能力演化'}</h1>
      {ability && <div className="meta">
        {ability.summary && <><span title={ability.summary} className="ellipsis">{ability.summary}</span><span className="sep"/></>}
        {registration && <>{registration.member_id
          ? <span title={registration.member_id}>登记成员 {memberSuffix(registration.group_id ?? '',registration.member_id)}</span>
          : '登记记录'}<EventLink id={registration.event_id}/><span className="sep"/></>}
        调用 {summary}
        {ability.human_calls != null && <><span className="sep"/>人类指定 {ability.human_calls} 次</>}
      </div>}
    </div><div className="ph-a">
      {(all.length > 1 || !ability && all.length > 0) && <button className="btn" onClick={() => setPicker(true)}>
        <Icon name="zap" size={15}/>能力 {all.length}<Icon name="down" size={13}/></button>}
      {ability?.task_id && <button className="btn" onClick={() => go({ page:'log', object_type:'task',
        project_id:ability.project_id, object_id:ability.task_id, task_id:ability.task_id })}>
        <Icon name="log" size={15}/>变更日志</button>}
    </div></div>
    {ability ? <div className="o5" key={ability.id}>
      <Stages ability={ability} events={events} links={links}/>
      <div className="o5-g">
        <Panel title="来源与传播" icon="lineage" extra={<small>每个节点都对应一条宿主记录或回执</small>}>
          <Lineage ability={ability} events={events} groups={groups} effects={effects} summary={summary} links={links}/>
        </Panel>
        <Panel title="证据核对" icon="scale" extra={<small>结论与证据强度一一对应</small>}>
          <Claims rows={evidence(ability,groups,effects,links)} empty="暂无证据"/>
          <div className="rule"><b>判读规则</b>　消息发布只能证明分享，找到调用回执才能确认使用。是否带来改善，需要对照实验。</div>
        </Panel>
      </div>
    </div> : data && <Empty>{location.ability_id ? '未找到这项能力' : '暂无能力记录'}</Empty>}
    {picker && <Dialog title="能力演化" icon="zap" onClose={() => setPicker(false)} className="picker">
      <div className="result-list">{all.map(a => <button className="result-row" key={a.id} onClick={() => {
        setPicker(false)
        go({ page:'abilities', project_id:location.project_id, ability_id:a.id })
      }}><Id>{a.id}</Id><b className="ellipsis">{a.name}</b><Chip state={a.status} small/></button>)}</div>
    </Dialog>}
  </>
}
