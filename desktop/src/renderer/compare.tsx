import { Fragment, useState, type ReactNode } from 'react'
import type { ResearchArm, ResearchEvent, ResearchExperiment } from '../research-api'
import { Empty, Id, Panel } from './common'
import { Chip, Icon } from './icons'
import { Conditions, contributions, count, duration, Findings, outcomes, RecordLink, resolveRecord, shortId, useReview } from './experiment'

const arms: Record<ResearchArm['arm'], [string, string]> = {
  A: ['改进前', '原来能独立做到什么？'],
  B: ['改进后', '能否自己识别问题、选择方法、调整计划并解决？'],
  C: ['禁用新增能力', '拿掉这项能力，会损失什么？'],
}
const judgments = {
  pass: ['通过','通过'], fail: ['确认失败','未通过'], unknown: ['未知','未知'], skipped: ['已取消','未进行'],
}
function Result({ row }: { row: ResearchArm }) {
  const [state,label] = outcomes[row.result] ?? ['未知','未知']
  return <Chip small state={state} label={label}/>
}

function Matrix({ experiment: e, rows }: { experiment: ResearchExperiment; rows: ResearchArm[] }) {
  const criteria = e.conditions?.criteria ?? []
  const row = (label: string, cell?: (r: ResearchArm) => ReactNode, sub?: string) =>
    <tr className={cell ? '' : 'gh'} key={label}><td className="k">{label}{sub && <small>{sub}</small>}</td>
      {rows.map(r => <td key={r.arm} className={r.arm === 'B' ? 'hl' : ''}>
        {cell && <div className="cell">{cell(r)}</div>}
      </td>)}
    </tr>
  const name = (r: ResearchArm) => r.arm === 'C' && e.ability_id ? '禁用 ' + shortId(e.ability_id,9) : arms[r.arm][0]
  const subtitle = e.conditions?.blind ? '评价者不知道各组版本' : e.domain
  return <Panel title={rows.length === 3 ? '三组对照' : rows.length + ' 组对照'} icon="scale"
    extra={subtitle && <small>{subtitle}</small>}>
    <div className="mx-wrap">
      <table className="mx">
        <colgroup><col className="c0"/>{rows.map(r => <col key={r.arm}/>)}</colgroup>
        <thead><tr><th className="k">{e.conditions?.locked_at != null ? '按锁定条件判定' : '评价结果'}</th>
          {rows.map(r => <th key={r.arm} className={r.arm === 'B' ? 'hl' : ''}>
            <div className="an"><span className="ab">{r.arm}</span><b title={r.arm === 'C' ? e.ability_id : ''}>{name(r)}</b>
              <span className="id" title={r.version}>{shortId(r.version,14)}</span>
            </div><p>{arms[r.arm][1]}</p>
          </th>)}
        </tr></thead>
        <tbody>
          {criteria.length > 0 && row('成功条件 · ' + criteria.length + ' 项')}
          {criteria.map(c => <Fragment key={c.id}>{row(c.name, r => {
            const result = r.criteria.find(item => item.id === c.id)
            const [state,label] = judgments[result?.status ?? 'unknown']
            return <><span title={result?.note}><Chip small state={state} label={label}/></span>
              {result?.note && (!result.ref || result.status !== 'pass') && <span className="sub" title={result.note}>{result.note}</span>}
              <RecordLink id={result?.ref} task={r}/></>
          }, c.text)}</Fragment>)}
          {row('结果与过程')}
          {row('结果', r => <><Result row={r}/>
            {r.result === 'completed' && <span className="sub">{contributions[r.contribution]}</span>}
            {r.incomparable && e.status !== '条件不可比' && r.result !== 'incomparable' && <Chip small state="条件不可比"/>}</>)}
          {row('用时', r => <span className="v">{duration(r.elapsed_ms)}</span>)}
          {row('计算', r => <span className="v">{count(r.tokens)}
            {r.tokens == null && !!r.reported_tokens && <small>已记录 {count(r.reported_tokens)}</small>}</span>, 'Token')}
          {row('错误宣告完成', r => <><span className="v">{count(r.false_declarations)}</span>
            <RecordLink id={r.events.find(item => item.kind === 'false')?.ref} task={r}/></>, '次')}
          {row('计划调整', r => <span className="v">{count(r.plans)}</span>, '次')}
          {row('能力调用', r => <><span className="v">{count(r.calls)}</span>
            <RecordLink id={r.events.find(item => item.kind === 'capability')?.ref} task={r}/></>, '次')}
          {row('人工介入', r => <span className="v">{count(r.interventions)}</span>, '次')}
          {row('尝试', r => <span className="v">{count(r.attempts)}</span>, '次')}
        </tbody>
      </table>
    </div>
  </Panel>
}

const events: Record<ResearchEvent['kind'], string> = {
  plan: '计划调整', capability: '能力调用', false: '错误宣告完成', completed: '真实完成',
  human: '人工介入', limit: '中断或未知',
}
function Marker({ kind }: { kind: ResearchEvent['kind'] }) {
  switch (kind) {
    case 'plan': return <rect x="-4.5" y="-4.5" width="9" height="9" transform="rotate(45)"
      fill="#235ae9" stroke="#fff" strokeWidth="1.5"/>
    case 'capability': return <circle r="5" fill="#fff" stroke="#235ae9" strokeWidth="2"/>
    case 'false': case 'completed': return <>
      <circle r="7.5" fill={kind === 'false' ? '#dc3c3d' : '#0aac23'} stroke="#fff" strokeWidth="1.5"/>
      <path d={kind === 'false' ? 'M-2.8-2.8l5.6 5.6m0-5.6-5.6 5.6' : 'M-3.2 0l2.2 2.3 4.2-4.5'}
        stroke="#fff" strokeWidth="1.7" fill="none" strokeLinecap="round" strokeLinejoin="round"/>
    </>
    default: return <rect x="-6" y="-6" width="12" height="12" rx="2.5"
      fill={kind === 'human' ? '#17253a' : '#6f7d93'} stroke="#fff" strokeWidth="1.5"/>
  }
}

function Process({ rows }: { rows: ResearchArm[] }) {
  const { records, inspect } = useReview()
  const [tip, setTip] = useState<{ arm: string; event: ResearchEvent }>()
  const times = rows.flatMap(r => [r.elapsed_ms, ...r.events.map(v => v.elapsed_ms)]).filter(t => t != null)
  if (!times.length) return null
  const max = Math.max(...times)
  const unit = max >= 3600000 ? 3600000 : max >= 60000 ? 60000 : max >= 1000 ? 1000 : 1
  const step = Math.max(1, Math.ceil(max / unit / 6))
  const n = Math.max(1, Math.ceil(max / unit / step))
  const ticks = Array.from({ length: n + 1 }, (_,i) => i * step)
  const x = (value: number) => 10 + 424 * value / (step * n * unit)
  const label = (t: number) => t + (unit === 3600000 ? ':00' : unit === 60000 ? ' 分' : unit === 1000 ? ' 秒' : ' ms')
  const kinds = new Set(rows.flatMap(r => r.events.filter(v => v.elapsed_ms != null).map(v => v.kind)))
  return <section className="card">
    <div className="strip-h"><h3><Icon name="activity"/>过程对照 · 同一时间轴</h3>
      <div className="slg">{(Object.keys(events) as ResearchEvent['kind'][]).filter(k => kinds.has(k)).map(k =>
        <span key={k}><svg width="14" height="14" viewBox="-8 -8 16 16"><Marker kind={k}/></svg>{events[k]}</span>)}
      </div>
    </div>
    <div className="chart lanes">{rows.map(r => <div className="lane" key={r.arm}>
      <div className="l"><span className="ab">{r.arm}</span><div>
        <b>{arms[r.arm][0]}</b><small title={r.version}>{shortId(r.version,17)}</small></div>
      </div>
      <svg viewBox="0 0 444 44" role="img" aria-label={r.arm + ' 组过程'}>
        {ticks.map(t => <line key={t} x1={x(t * unit)} x2={x(t * unit)} y1="0" y2="44" stroke="#eef1f6"/>)}
        {r.elapsed_ms != null && <rect x="10" y="19" width={x(r.elapsed_ms) - 10} height="6" rx="3" fill="#c9d8fb"/>}
        {r.events.map((v,i) => {
          if (v.elapsed_ms == null) return null
          const record = resolveRecord(records,v.ref,r)
          const click = record ? () => inspect(record.key) : undefined
          return <g key={i} className={'mk' + (tip?.event === v ? ' hov' : '')} transform={'translate('+x(v.elapsed_ms)+' 22)'}
            onMouseEnter={() => setTip({ arm:r.arm, event:v })} onMouseLeave={() => setTip(undefined)}
            onFocus={() => setTip({ arm:r.arm, event:v })} onBlur={() => setTip(undefined)}
            tabIndex={0} role={click && 'button'} aria-label={events[v.kind]} onClick={click}
            onKeyDown={ev => { if (ev.key === 'Enter') click?.() }}>
            <circle className="h" r="11"/><Marker kind={v.kind}/>
          </g>
        })}
      </svg>
      <div className="r"><Result row={r}/>{duration(r.elapsed_ms)}</div>
    </div>)}
      <div className="lane-ax"><i/><div>{ticks.map(t =>
        <span key={t} style={{left: x(t * unit) / 4.44 + '%'}}>{label(t)}</span>)}</div></div>
      {tip && <div className="study-tip" role="tooltip">
        <b>{tip.arm} 组 · {duration(tip.event.elapsed_ms)} · {events[tip.event.kind]}</b>
        <p>{tip.event.text}</p>{tip.event.ref && <Id>{tip.event.ref}</Id>}
      </div>}
    </div>
  </section>
}

export function Compare({ experiment: e }: { experiment: ResearchExperiment }) {
  const { view, go } = useReview()
  const rows = e.arms?.toSorted((a,b) => a.arm.localeCompare(b.arm)) ?? []
  const related = view.experiments.filter(r => r.page === 'rounds')
  return <div className="r1">
    <div className="col">{rows.length ? <><Matrix experiment={e} rows={rows}/><Process rows={rows}/></> :
      <Empty>暂无对照结果</Empty>}</div>
    <div className="col">
      <Conditions experiment={e}/>
      <Panel title="结论" icon="flag" extra={e.domain && <small>{e.domain}</small>}>
        <Findings rows={e.claims}/>
        {related.length > 0 && <button className="lnk view-rounds" onClick={() =>
          go({ page: 'rounds', experiment_id: related[0].id })}>
          看跨轮评价{related.length === 1 && <Id>{related[0].id}</Id>}<Icon name="right" size={12}/>
        </button>}
        {!!e.rules?.length && <div className="rule rl3"><b>判读规则{e.conditions?.locked_at != null && ' · 事前约定'}</b>
          {e.rules.map((r,i) => <div className={'rr' + (['通过','有据','支持','一致'].includes(r.status) ? '' : ' pending')} key={i}>
            <Icon name={['通过','有据','支持','一致'].includes(r.status) ? 'check' : 'help'} size={13} weight={2.2}/>
            <span>{r.title}<em>{r.text}</em></span>
          </div>)}</div>}
      </Panel>
      {!!e.checks?.length && <Panel title="可比性核对" icon="shieldok"><Findings rows={e.checks} checks/></Panel>}
    </div>
  </div>
}
