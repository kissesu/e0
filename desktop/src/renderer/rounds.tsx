import { Fragment, useLayoutEffect, useRef, useState } from 'react'
import type { ResearchExperiment, ResearchMetrics, ResearchNavigate, ResearchRound } from '../research-api'
import { date, Empty, Id, Panel } from './common'
import { Icon } from './icons'
import { contributions, count, Domains, duration, Findings, outcomes, RecordLink, shortId, useReview } from './experiment'

type Value = number | null
type Group = 'continuous' | 'fixed'
type Metric = 'done' | 'false' | 'recurrence' | 'unresolved'
interface Series {
  title: string
  sub: string
  value: (m: ResearchMetrics) => Value
}
const groups: Group[] = ['continuous', 'fixed']
const names = { continuous:'持续', fixed:'固定' }
const colors = { continuous:'var(--acc)', fixed:'var(--faint)' }
const measures: Record<Metric,Series> = {
  done: { title:'真实独立完成率', sub:'独立完成的原始任务 / 分配的全部原始任务',
    value:m => m.assigned ? 100 * m.independent / m.assigned : null },
  false: { title:'错误宣告完成', sub:'按原始任务统计 · 后来修好仍计入', value:m => m.false_tasks },
  recurrence: { title:'同类错误复发', sub:'后续可检验同类问题的任务', value:m => m.eligible ? m.recurrences : null },
  unresolved: { title:'未决', sub:'评价时仍没有结论的任务', value:m => m.unresolved },
}
const ids = Object.keys(measures) as Metric[]
const number = (v: number) => v.toLocaleString('zh-CN', { maximumFractionDigits: 1 })
function format(metric: Metric, value: Value) {
  return value == null ? '未知' : number(value) + (metric === 'done' ? '%' : '')
}
function measure(metric: Metric, row?: ResearchMetrics) {
  if (!row) return '未知'
  if (metric === 'recurrence' && row.eligible === 0) return '不可评估'
  if (metric === 'false') {
    if (row.false_tasks == null && row.false_events == null) return '未知'
    const tasks = row.false_tasks == null ? '项数未知' : count(row.false_tasks) + ' 项'
    const events = row.false_events == null ? '次数未知' : count(row.false_events) + ' 次'
    return tasks + ' · ' + events
  }
  let result = format(metric, measures[metric].value(row))
  if (metric === 'done') result += ' · ' + row.independent + '/' + row.assigned
  if (metric === 'recurrence') result += ' / ' + row.eligible
  return result
}

function Key({ group, point = false }: { group: Group; point?: boolean }) {
  return <svg width={point ? 22 : 18} height="10" viewBox="0 0 22 10">
    <line x1="1" x2="21" y1="5" y2="5" stroke={colors[group]} strokeWidth="2"
      strokeDasharray={group === 'fixed' ? '4 3' : undefined}/>
    {point && <rect x="7.5" y="1.5" width="7" height="7" rx="2" fill={colors[group]} stroke="var(--surface-tone)" strokeWidth="1.5"/>}
  </svg>
}

function Trend({ metric, rows, step }: { metric: Metric; rows: ResearchRound[]; step: number }) {
  const [hover, setHover] = useState<number>()
  const scroll = useRef<HTMLDivElement>(null)
  const tail = rows.at(-1)
  useLayoutEffect(() => {
    if (scroll.current) scroll.current.scrollLeft = scroll.current.scrollWidth
    setHover(undefined)
  }, [tail?.domain, tail?.round, rows.length])
  const { title, sub, value } = measures[metric]
  const heights = (key: Group) => rows.map(r => r[key] ? value(r[key]) : null)
  const points = { continuous: heights('continuous'), fixed: heights('fixed') }
  const width = Math.max(358, 124 + 58 * (rows.length - 1)), height = 200
  const ticks = metric === 'done' ? [0,25,50,75,100] : [0,step,2 * step,3 * step]
  const spread = (width - 124) / Math.max(1, rows.length - 1)
  const X = (i: number) => rows.length === 1 ? (width - 30) / 2 : 48 + spread * i
  const Y = (v: number) => 164 - v / ticks.at(-1)! * 152
  const line = (arr: Value[]) => arr.map((v,i) => v == null ? '' :
    (i && arr[i-1] != null ? 'L' : 'M') + X(i) + ' ' + Y(v)).join(' ')
  const last = rows.length - 1
  const a = points.continuous[last], b = points.fixed[last]
  const prefix = 'R' + rows[last].round + ' '
  const diff = a == null || b == null ? null : a - b
  const rate = metric === 'done'
  const worse = diff != null && (rate ? diff < 0 : diff > 0)
  const unavailable = metric === 'recurrence' && groups.every(key => rows[last][key]?.eligible === 0)
  const delta = diff == null ? (unavailable ? '不可评估' : '未知')
    : diff === 0 ? '持平' : (rate ? (diff > 0 ? '高 ' : '低 ') : (diff > 0 ? '多 ' : '少 ')) +
      (Math.abs(diff) < .05 ? '不足 0.1' : number(Math.abs(diff))) + (rate ? ' 个百分点' : ' 项')
  const lastY = { continuous: a == null ? null : Y(a), fixed: b == null ? null : Y(b) }
  if (lastY.continuous != null && lastY.fixed != null && Math.abs(lastY.continuous - lastY.fixed) < 15) {
    const mid = Math.max(18,Math.min(155,(lastY.continuous + lastY.fixed) / 2))
    const step = lastY.continuous <= lastY.fixed ? -7.5 : 7.5
    lastY.continuous = mid + step
    lastY.fixed = mid - step
  }
  const point = hover == null ? undefined : rows[hover]
  return <section className="card smc">
    <div className="smc-h"><div><h3>{title}</h3><small>{sub}</small></div>
      <span className={'dlt' + (worse ? ' w' : '')}>{worse && <Icon name="alert" size={12}/>}{prefix}{delta}</span>
    </div>
    <div className="chart">
      <div className="trend-scroll" ref={scroll}>
        <svg viewBox={'0 0 ' + width + ' ' + height} role="img" aria-label={title + ' · 持续改进与固定初始'}
          style={{ minWidth: width - 36 }}>
          {ticks.map(t => <g key={t}>
            <line x1="40" x2={width - 64} y1={Y(t)} y2={Y(t)} stroke="var(--line)"/>
            <text x="32" y={Y(t)+4} textAnchor="end" fontSize="11" fill="var(--mute)">{format(metric,t)}</text>
          </g>)}
          {rows.map((r,i) => <g key={r.round}>
            <text x={X(i)} y="180" textAnchor="middle" fontSize="11" fontWeight="600" fill="var(--ink2)">R{r.round}</text>
            <text x={X(i)} y="194" textAnchor="middle" fontSize="10" style={{fontFamily:'var(--mono)'}} fill="var(--mute)">
              {r.continuous?.version && (r.continuous.version.match(/\+([0-9a-f]{7,})$/i)?.[0].slice(0,8) ??
                shortId(r.continuous.version,8))}
            </text>
          </g>)}
          {(['fixed','continuous'] as Group[]).map(key => <g key={key} data-series={key}>
            <path d={line(points[key])} fill="none" stroke={colors[key]} strokeWidth="2"
              strokeDasharray={key === 'fixed' ? '5 4' : undefined} strokeLinejoin="round"/>
            {points[key].map((v,i) => {
              if(v==null)return null
              const size=key==='fixed'&&points.continuous[i]===v?13:8
              return <rect key={i} className="point" x={X(i)-size/2} y={Y(v)-size/2} width={size} height={size}
                rx="2" fill={colors[key]} stroke="var(--surface-tone)" strokeWidth="2"/>
            })}
            {lastY[key] != null && <text x={X(last)+9} y={lastY[key]+4} fontSize="11.5" fontWeight="600"
              fill={key === 'fixed' ? 'var(--ink2)' : 'var(--ink)'}>{format(metric, points[key][last])}
              <tspan fontWeight="400" fill="var(--ink2)" dx="4">{names[key]}</tspan>
            </text>}
          </g>)}
          {rows.map((r,i) => <g key={r.round} tabIndex={0} className={'xh' + (i === hover ? ' hov' : '')}
            aria-label={'R' + r.round + ' 持续 ' + measure(metric,r.continuous) + ' 固定 ' + measure(metric,r.fixed)}
            onMouseEnter={() => setHover(i)} onMouseLeave={() => setHover(undefined)}
            onFocus={() => setHover(i)} onBlur={() => setHover(undefined)}>
            <rect x={X(i) - spread/2} y="10" width={spread} height="188" fill="transparent"/>
            <line className="xl" x1={X(i)} x2={X(i)} y1="12" y2="164" stroke="var(--faint)"/>
          </g>)}
        </svg>
      </div>
      {point && <div className="study-tip" role="tooltip"><b>R{point.round} · {point.domain}</b>
        {point.at != null && ' · ' + date(point.at)}
        {groups.map(g => <p key={g}><Key group={g} point/>{names[g]} {measure(metric, point[g])} {point[g]?.version}</p>)}
      </div>}
    </div>
  </section>
}

const fields: [string, (m: ResearchMetrics) => string][] = [
  ['真实独立完成率', m => measure('done',m)], ['共同完成', m => count(m.joint)], ['人工接管', m => count(m.takeover)],
  ['错误宣告完成', m => measure('false',m)], ['同类错误复发', m => measure('recurrence',m)],
  ['未决', m => count(m.unresolved)], ['未尝试', m => count(m.unattempted)], ['未完成', m => count(m.unfinished)],
  ['证据不足', m => count(m.insufficient)], ['条件不可比', m => count(m.incomparable)],
  ['尝试次数', m => count(m.attempts)], ['总用时', m => duration(m.elapsed_ms)], ['用时 · 每题中位数', m => duration(m.median_ms)],
  ['Token', m => count(m.tokens)], ['人工介入', m => count(m.interventions)], ['缺报', m => count(m.missing)],
]

function Details({ rows }: { rows: ResearchRound[] }) {
  const tasks = rows.flatMap(r => groups.flatMap(g =>
    (r[g]?.tasks ?? []).map(task => ({ round:r.round, group:g, task }))))
  // 每段最多三轮，保持同一轮的持续组与固定组相邻。
  const batches = Array.from({ length: Math.ceil(rows.length / 3) }, (_,i) => rows.slice(i * 3,i * 3 + 3))
  return <Panel title="按轮次 · 原始任务" icon="list">
    <div className="study-table">
      {batches.map(batch => <table key={batch[0].round} className="tview tv2">
        <colgroup><col className="metric"/></colgroup>
        {batch.map(r => <colgroup span={2} key={r.round}/>)}
        <thead>
          <tr><th rowSpan={2} scope="col">轮次</th>
            {batch.map(r => <th key={r.round} colSpan={2} scope="colgroup" className="g">
              R{r.round} · {r.at == null ? '未知' : date(r.at)}
            </th>)}
          </tr>
          <tr>{batch.map(r => <Fragment key={r.round}>{groups.map(g =>
            <th key={g} scope="col">{names[g]}</th>)}</Fragment>)}</tr>
        </thead>
        <tbody>
          <tr><th scope="row">版本</th>
            {batch.map(r => <Fragment key={r.round}>{groups.map(g =>
              <td key={g}>{r[g]?.version ? <Id>{r[g].version}</Id> : '未知'}</td>)}</Fragment>)}
          </tr>
          {fields.map(([label, read]) => <tr key={label}><th scope="row">{label}</th>
            {batch.map(r => <Fragment key={r.round}>{groups.map(g =>
              <td className={g === 'fixed' ? 'f' : 'c'} key={g}>{r[g] ? read(r[g]) : '未知'}</td>)}</Fragment>)}
          </tr>)}
        </tbody>
      </table>)}
    </div>
    {tasks.length > 0 && <div className="study-table">
      <table className="tview study-tasks"><thead><tr>
        {['轮次','组','原始任务','结果','尝试','错误宣告完成','人工介入','用时','Token','原始记录'].map(k => <th key={k} scope="col">{k}</th>)}
      </tr></thead>
        <tbody>{tasks.map(({ round,group,task:t },i) => <tr key={i}>
          <td>R{round}</td><td>{names[group]}</td><td><Id>{t.id}</Id></td>
          <td>{t.result === 'completed' ? contributions[t.contribution] : outcomes[t.result]?.[1] ?? '未知'}</td>
          <td>{count(t.attempts)}</td><td>{count(t.false_declarations)}</td><td>{count(t.interventions)}</td>
          <td>{duration(t.elapsed_ms)}</td><td>{count(t.tokens)}</td><td><RecordLink id={t.records[0]?.id} task={t}/></td>
        </tr>)}</tbody>
      </table>
    </div>}
  </Panel>
}

function Resources({ r }: { r: ResearchRound }) {
  const items: [string, (m: ResearchMetrics) => string][] = [
    ['用时 · 每题中位数', m => duration(m.median_ms)],
    ['资源 · Token', m => count(m.tokens)],
    ['人工介入 · 次', m => count(m.interventions)],
  ]
  const total = (key: Group) => {
    const m = r[key]
    return m?.tokens == null && m?.reported_tokens != null && m.reported_tokens > 0 ? '已记录 ' + count(m.reported_tokens) : ''
  }
  return <Panel cls="alsoc" icon="clock" title="同时记录" extra={<small>R{r.round} · {r.domain}</small>}>
    <div className="also">{items.map(([label,read],i) => <div key={label}>
      <small>{label}</small>
      {groups.map(g => <div className="ar" key={g}>
        <Key group={g}/>{names[g]}<b>{r[g] ? read(r[g]) : '未知'}</b>
        {i === 1 && total(g) && <em>{total(g)}</em>}
      </div>)}
    </div>)}</div>
    <div className="count-strip">{groups.map(g => {
      const v = r[g]
      return v && <div key={g}><b>{names[g]}</b> 分配 {count(v.assigned)} 项 · 独立 {count(v.independent)} · 共同 {count(v.joint)}
        {' · '}人工接管 {count(v.takeover)} · 缺报 {count(v.missing)}</div>
    })}</div>
  </Panel>
}

export function Rounds({ experiment: e, target }: { experiment: ResearchExperiment; target: ResearchNavigate }) {
  const { view } = useReview()
  const all = e.rounds?.filter(r => r.published).toSorted((a,b) => a.round - b.round) ?? []
  const domains = [...new Set(all.map(r => r.domain))]
  const [domain, setDomain] = useState(target.domain ?? (e.domain && domains.includes(e.domain) ? e.domain : domains[0] ?? ''))
  const [round, setRound] = useState(target.round)
  const [table, setTable] = useState(false)
  const scoped = all.filter(r => r.domain === domain)
  const rows = scoped.filter(r => round == null || r.round === round)
  const last = rows.at(-1)
  const fixed = [...new Set(rows.map(r => r.fixed?.version).filter(v => v != null))]
  const peaks = rows.flatMap(r => groups.flatMap(g => {
    const m = r[g]
    return m ? [m.false_tasks, m.recurrences, m.unresolved].filter(n => n != null) : []
  }))
  const step = Math.max(1, Math.ceil(Math.max(0,...peaks) / 3))
  return <>
    <div className="fbar">
      <label className="fsel"><small>领域</small>
        <select aria-label="领域" value={domain} onChange={ev => { setDomain(ev.target.value); setRound(undefined) }}>
          {[...new Set([domain,...domains])].map(d => <option key={d} value={d}>{d}</option>)}
        </select>
      </label>
      <label className="fsel"><small>轮次</small>
        <select aria-label="轮次" value={round ?? ''} onChange={ev => setRound(ev.target.value ? +ev.target.value : undefined)}>
          <option value="">{scoped.length > 1 ? 'R' + scoped[0].round + ' – R' + scoped.at(-1)!.round : '全部轮次'}</option>
          {scoped.map(r => <option key={r.round} value={r.round}>R{r.round}</option>)}
        </select>
      </label>
      <span className="fsel"><small>口径</small>原始任务</span>
      <div className="r">
        <span className="xlg"><Key group="continuous" point/>持续改进</span>
        <span className="xlg"><Key group="fixed" point/>固定初始{fixed.length === 1 &&
          <small title={fixed[0]}>始终 {shortId(fixed[0])}</small>}</span>
        <span className="seg2">{['图表','表格'].map((mode,i) =>
          <button key={mode} className={table === !!i ? 'on' : ''} aria-pressed={table === !!i} onClick={() => setTable(!!i)}>
            <Icon name={i ? 'list' : 'activity'} size={12}/>{mode}</button>)}</span>
      </div>
    </div>
    <div className="r2">
      <div className="r2-m">
        {!last ? <Empty>暂无已公布的轮次</Empty> : <>
          {table ? <Details rows={rows}/> : <div className="sm4">
            {ids.map(id => <Trend key={id} rows={rows} metric={id} step={step}/>)}
          </div>}
          <Resources r={last}/>
        </>}
        <Domains domains={view.domains} compact/>
      </div>
      <div className="col">
        <Panel title="可比性核对" icon="shieldok" extra={<small>全部已公布轮次</small>}>
          <Findings rows={e.checks} checks/>
        </Panel>
        <Panel title="当前结论" icon="flag" extra={<small>{domains.join('、')} · {new Set(all.map(r => r.round)).size} 轮</small>}>
          <Findings rows={e.claims}/>
        </Panel>
      </div>
    </div>
  </>
}
