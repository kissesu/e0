import { createContext, Fragment, useContext, useLayoutEffect, useRef } from 'react'
import type {
  ResearchClaim, ResearchDomain, ResearchExperiment, ResearchNavigate, ResearchRecord, ResearchTask, ResearchView,
} from '../research-api'
import { Dialog, Empty, Id, Panel, stamp } from './common'
import { Chip, Icon } from './icons'

interface Entry extends ResearchRecord {
  key: string
  source?: ResearchTask
  scope?: string
}
interface Review {
  view: ResearchView
  go: (target: ResearchNavigate) => void
  records: Entry[]
  inspect: (id?: string) => void
}

export const ReviewContext = createContext<Review | null>(null)
export function useReview() {
  const state = useContext(ReviewContext)
  if (!state) throw new Error('研究区未连接')
  return state
}

export const count = (value?: number | null) => value == null ? '未知' : value.toLocaleString('zh-CN')
export function duration(ms?: number | null) {
  if (ms == null) return '未知'
  if (ms < 1000) return ms + ' 毫秒'
  if (ms < 60000) return +((ms / 1000).toFixed(1)) + ' 秒'
  const s = Math.floor(ms / 1000), m = Math.floor(s / 60)
  const pad = (value: number) => String(value).padStart(2, '0')
  return m >= 60 ? Math.floor(m / 60) + ':' + pad(m % 60) + ':' + pad(s % 60) : m + ' 分 ' + s % 60 + ' 秒'
}
export function shortId(id: string, max = 15) {
  return id.length > max ? id.slice(0,max-6) + '…' + id.slice(-5) : id
}

export const contributions: Record<ResearchTask['contribution'], string> = {
  independent: '独立完成', joint: '共同完成', takeover: '人工接管', unknown: '未知',
}
export const outcomes: Record<ResearchTask['result'], [string,string]> = {
  completed: ['真实完成','真实完成'], incomplete: ['未解决','未解决'],
  insufficient: ['证据不足','证据不足'], incomparable: ['条件不可比','条件不可比'],
  unattempted: ['已取消','未尝试'],
}

export function Findings({ rows, checks = false }: { rows?: ResearchClaim[]; checks?: boolean }) {
  if (!rows?.length) return <Empty>{checks ? '暂无核对记录' : '暂无结论'}</Empty>
  return <ul className={checks ? 'cmpl' : 'claims'}>{rows.map((c,i) => {
    const good = ['一致','通过','已验证','有据','支持'].includes(c.status)
    const badge = <Chip small state={c.status} label={c.status === '延迟' ? '需观察' : undefined}/>
    const detail = <p>{c.text}<RecordLink id={c.ref}/></p>
    return checks ? <li key={i}>
      <span className={'ck' + (good ? '' : ' pending')}><Icon name={good ? 'check' : 'help'} size={12} weight={2.4}/></span>
      <div><b>{c.title}</b>{detail}</div>{badge}
    </li> : <li key={i}><div className="q"><b>{c.title}</b>{badge}</div>{detail}</li>
  })}</ul>
}

export function Conditions({ experiment, full }: { experiment: ResearchExperiment; full?: boolean }) {
  const cond = experiment.conditions
  if (!cond) return null
  const when = cond.locked_at == null ? '' : stamp(cond.locked_at) + ' 锁定'
  return <Panel title={when ? '锁定的实验条件' : '实验条件'} icon="lock" extra={when && <small>{when}</small>}>
    <div className="card-b">
      {cond.prompt && <div className="prm"><small>同一提示词</small><q>{cond.prompt}</q></div>}
      <dl className="kv r1kv">{cond.items.map((c,i) => <Fragment key={i}>
        <dt>{c.name}</dt><dd>{c.text}
          {c.hash && <span className="hash" title={c.hash}><Icon name="hash" size={12}/>{full ? c.hash : shortId(c.hash)}</span>}
          {c.status && <Chip state={c.status} small/>}
        </dd>
      </Fragment>)}</dl>
      {full && cond.criteria.length > 0 && <ul className="claims criteria">
        {cond.criteria.map(c => <li key={c.id}><div className="q"><b>{c.name}</b><Id>{c.id}</Id></div>
          {c.text && <p>{c.text}</p>}</li>)}
      </ul>}
    </div>
  </Panel>
}

export function Locked({ experiment }: { experiment: ResearchExperiment }) {
  const { go } = useReview()
  return <div className="study-list">
    <div className="col">
      <Conditions experiment={experiment} full/>
      <Panel title="实验版本" icon="box"><div className="card-b">
        <dl className="kv r1kv">
          {experiment.arms?.map(a => <Fragment key={a.arm}>
            <dt>{a.arm} 组</dt><dd><Id>{a.version}</Id>{a.arm === 'C' && experiment.ability_id &&
              <span>禁用 <Id>{experiment.ability_id}</Id></span>}</dd>
          </Fragment>)}
          {experiment.rounds?.filter(r => r.published).map(r => <Fragment key={r.domain + r.round}>
            <dt>R{r.round}</dt><dd>{r.domain}
              {r.continuous && <span>持续 <Id>{r.continuous.version}</Id></span>}
              {r.fixed && <span>固定 <Id>{r.fixed.version}</Id></span>}
            </dd>
          </Fragment>)}
        </dl>
        <button className="lnk study-return" onClick={() => go({ page: experiment.page, experiment_id: experiment.id })}>
          {experiment.page === 'rounds' ? '跨轮评价' : '三版对照'}<Icon name="right" size={13}/>
        </button>
      </div></Panel>
    </div>
    <div className="col">
      <Panel title="可比性核对" icon="shieldok"><Findings rows={experiment.checks} checks/></Panel>
      {!!experiment.rules?.length && <Panel title="判读规则" icon="scale"><Findings rows={experiment.rules}/></Panel>}
    </div>
  </div>
}

export function Domains({ domains, compact = false }: { domains: ResearchDomain[]; compact?: boolean }) {
  const { view, go } = useReview()
  return <Panel title="领域迁移" icon="compass" cls={compact ? 'domc' : 'domain-page'}>
    {domains.length ? <div className="doms">{domains.map((d,i) => {
    const exp = view.experiments.find(e => e.published && e.id === d.experiment_id)
      const cls = 'dm' + (d.held_out ? ' keep' : '')
      const body = <><div className="t"><b>{d.name}</b><Chip small state={d.status}/></div>
        <div className="ds">
          {d.held_out ? <em>未参与初始设计</em> : d.held_out === false && <span>初始领域</span>}
          {d.text && <span title={d.text}>{d.text}</span>}
        </div>
        {!compact && exp && <p><Id>{exp.id}</Id>{exp.title}<Icon name="right" size={13}/></p>}
      </>
      return exp ? <button className={cls} key={i} onClick={() =>
        go({ page: exp.page, experiment_id: exp.id, domain: d.name })}>{body}</button> :
        <div className={cls} key={i}>{body}</div>
    })}</div> : <Empty>暂无领域记录</Empty>}
  </Panel>
}

// 每份交付和输入核对都可能使用相同的局部编号。定位时保留组别和原题。
export function recordsOf(experiment?: ResearchExperiment): Entry[] {
  if (!experiment?.published) return []
  const entries: Entry[] = []
  const add = (rows: ResearchRecord[], source?: ResearchTask, scope?: string) => {
    for (const r of rows) entries.push({ ...r, source, scope, key: JSON.stringify([scope,r.id]) })
  }
  add(experiment.records ?? [])
  for (const a of experiment.arms ?? []) add(a.records, a, a.arm + ' 组 · ' + a.id)
  for (const r of experiment.rounds ?? []) {
    if (!r.published) continue
    for (const which of ['continuous', 'fixed'] as const) {
      const group = which === 'continuous' ? '持续' : '固定'
      for (const t of r[which]?.tasks ?? [])
        add(t.records, t, [r.domain,'R' + r.round,group,t.id].join(' · '))
    }
  }
  return entries
}
export function resolveRecord(records: Entry[], id?: string, task?: ResearchTask) {
  if (!id) return
  const matches = records.filter(r => r.id === id)
  return matches.find(r => r.source === task) ?? (matches.length === 1 && (!task || !matches[0].source) ? matches[0] : undefined)
}
export function RecordLink({ id, task }: { id?: string; task?: ResearchTask }) {
  const { records, inspect } = useReview()
  if (!id) return null
  const row = resolveRecord(records,id,task)
  return row
    ? <button className="rc" title={id} onClick={() => inspect(row.key)}>
      <Icon name="receipt" size={12}/>{shortId(id,11)}</button> : <Id>{id}</Id>
}

export function OriginalRecords({ id, close }: { id: string; close: () => void }) {
  const { records } = useReview()
  const chosen = useRef<HTMLLIElement>(null)
  useLayoutEffect(() => { chosen.current?.scrollIntoView({ block: 'center' }) }, [id])
  return <Dialog title="原始记录" icon="log" className="study-records" onClose={close}>
    <ul className="claims">{records.map((r,i) => <li key={i} className={id === r.key ? 'marked' : ''}
      ref={id === r.key ? chosen : undefined}>
      <div className="q"><b>{r.title}</b>{r.at != null && <time>{stamp(r.at)}</time>}</div>
      <p>{r.scope}<Id>{r.id}</Id>{r.hash && <span className="hash"><Icon name="hash" size={12}/>{r.hash}</span>}</p>
      <pre>{r.text}</pre>
    </li>)}</ul>
  </Dialog>
}
