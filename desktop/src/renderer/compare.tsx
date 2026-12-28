import { Fragment, useState, type ReactNode } from 'react'
import type { ResearchArm, ResearchEvent, ResearchExperiment } from '../research-api'
import { Empty, Id, Panel } from './common'
import { List } from './kit'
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
// 按证据类型比较三组原始任务。没有用时的事件仍然可以查看。
function Process({rows}:{rows:ResearchArm[]}) {
  const {records,inspect}=useReview()
  const [tip,setTip]=useState<{arm:string;event:ResearchEvent}>()
  if(!rows.some(r=>r.events.length))return null
  return <section className="card">
    <div className="strip-h"><h3><Icon name="activity"/>过程对照</h3></div>
    <div className="lanes">{rows.map(r=><div className="lane" key={r.arm}>
      <div className="l"><span className="ab">{r.arm}</span><div>
        <b>{arms[r.arm][0]}</b><small title={r.version}>{shortId(r.version,17)}</small></div>
      </div>
      <div className="markers">
        <List rows={r.events} size={6} filter={v=>events[v.kind]} empty="没有过程记录" render={(v,i)=>{
          const record=resolveRecord(records,v.ref,r)
          const El=record?'button':'span'
          return <El key={i} className={'mk '+v.kind} aria-label={events[v.kind]} tabIndex={0}
            onClick={record?()=>inspect(record.key):undefined} onBlur={()=>setTip(undefined)}
            onMouseEnter={()=>setTip({arm:r.arm,event:v})} onMouseLeave={()=>setTip(undefined)}
            onFocus={()=>setTip({arm:r.arm,event:v})}>
            <Icon name={v.kind==='plan'?'route':v.kind==='capability'?'hex':v.kind==='false'?'x':
              v.kind==='completed'?'check':v.kind==='human'?'user':'dot'} size={13}/>{events[v.kind]}
            <small>{v.elapsed_ms==null?'未上报':duration(v.elapsed_ms)}</small>
          </El>
        }}/>
      </div>
      <div className="r"><Result row={r}/>{duration(r.elapsed_ms)}</div>
    </div>)}
    {tip&&<div className="study-tip" role="tooltip">
      <b>{tip.arm} 组 · {duration(tip.event.elapsed_ms)} · {events[tip.event.kind]}</b>
      <p>{tip.event.text}</p>{tip.event.ref&&<Id>{tip.event.ref}</Id>}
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
