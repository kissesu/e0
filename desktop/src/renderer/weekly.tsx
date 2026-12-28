import { useMemo, useState } from 'react'
import type { WeekAccount } from '../monitor-api'
import { date, Empty, stamp, time } from './common'
import { clock, useObserver, useQuery } from './observation'
import './weekly.css'

const compact = new Intl.NumberFormat('en-US', { notation:'compact', maximumFractionDigits:2 })
const exact = (n: number | null) => n == null ? '—' : Math.round(n).toLocaleString('zh-CN')
function count(n: number | null) {
  if (n == null || n < 1000) return exact(n)
  return <span title={exact(n) + ' Token'}>{compact.format(Math.round(n))}</span>
}
const percent = (n: number) => Math.round(n * 100) / 100 + '%'

function Account({ row }: { row: WeekAccount }) {
  const { provider, account, current: w, history } = row
  return <article className="card week-account">
    <header>
      <h2>{provider === 'codex' ? 'Codex' : 'Claude Code'} <code>{account}</code></h2>
      <span>{w.reset ? '本周 ' + stamp(w.start) + ' 起 · ' + stamp(w.reset) + ' 重置' : '近 7 天 · 未取得订阅周读数'}</span>
    </header>
    <div className="quota-spend">{w.reset ? '周额度花费' : '近 7 天花费'} <strong>{money(w.usd,w.tokens,w.subscription)}</strong>
      {w.reset == null && <span>等待账号上报周额度周期</span>}
    </div>
    <dl>
      <div><dt>e0 已记录 Token</dt><dd>{count(w.tokens)}</dd></div>
      <div><dt>其中缓存读取</dt><dd>{count(w.cached)}</dd></div>
      <div><dt>每 1% 约合 Token</dt><dd>{count(w.per_point)}</dd></div>
      <div><dt>整周估算 Token</dt><dd>{count(w.capacity)}</dd></div>
      <div><dt>剩余估算 Token</dt><dd>{count(w.remaining)}</dd></div>
    </dl>
    {w.used != null && w.sample_at != null && <>
      <div className="week-summary"><b>账号周额度已用 {percent(w.used)}</b>
        <span>剩余 {percent(100 - w.used)}</span><time>最后读数 {stamp(w.sample_at)}</time></div>
      <div className="week-track" role="meter" aria-label="账号周额度已用" aria-valuenow={w.used}
        aria-valuemin={0} aria-valuemax={100}><i style={{ width: w.used + '%' }}/></div>
    </>}
    <p>{w.unreliable ? '检测到读数回退或超额使用，暂停估算。' :
      w.used == null ? '近 7 天仅统计 e0 收到的回执，暂时无法估算整周和剩余用量。' :
      w.per_point == null ? '需两次读数间至少消耗 2 个百分点，并有对应的 Token 回执，才显示估算。' :
      '本周采样 ' + w.samples + ' 次，期间账号额度消耗 ' + percent(w.points!) + '。'}</p>
    {history.length > 0 && <table>
      <thead><tr><th>往期订阅周</th><th>周额度花费</th><th>最后读数</th><th>e0 已记录 Token</th><th>每 1% 约合</th><th>整周估算</th></tr></thead>
      <tbody>{history.map(h => <tr key={h.reset}>
        <td>{date(h.start)} 至 {date(h.reset!)}</td><td>{money(h.usd,h.tokens,h.subscription)}</td><td>{percent(h.used!)}</td>
        <td>{count(h.tokens)}</td><td>{count(h.per_point)}</td><td>{count(h.capacity)}</td>
      </tr>)}</tbody>
    </table>}
  </article>
}

type Amount = number | null
type Item = { provider: WeekAccount['provider']; tokens: Amount; usd: Amount; subscription?:boolean }
type Sample = { at: number; codex: Amount; claude: Amount; total: Amount }
type Point = { tokens: Sample; usd: Sample; subscription:Record<'codex'|'claude'|'total',boolean> }
const dollars = new Intl.NumberFormat('en-US',{style:'currency',currency:'USD'})
function money(n: Amount, tokens: Amount, included=false) {
  if(included)return '订阅内'
  if (n == null) return tokens == null ? '—' : '未计全'
  return n > 0 && n < .01 ? '<$0.01' : dollars.format(n)
}
const sum = (values: Amount[]) => values.reduce<Amount>(
  (a,b) => b == null ? a : (a ?? 0) + b, null)

// 有用量但缺少单价时，不能将其余回执的小计当作完整花费。
function point(at: number, items: Item[]): Point {
  function sample(key: 'tokens' | 'usd'): Sample {
    const by = (rows: Item[]) => {
      if(key==='tokens')return sum(rows.map(r=>r.tokens))
      const billed=rows.filter(r=>!r.subscription)
      return billed.some(r=>r.tokens!=null&&r.usd==null)?null:sum(billed.map(r=>r.usd))
    }
    return {at, total:by(items), codex:by(items.filter(r=>r.provider==='codex')),
      claude:by(items.filter(r=>r.provider==='claude'))}
  }
  const included=(host?:Item['provider'])=>{
    const active=items.filter(r=>r.tokens!=null&&(!host||r.provider===host))
    return !!active.length&&active.every(r=>r.subscription)
  }
  return {tokens:sample('tokens'),usd:sample('usd'),
    subscription:{total:included(),codex:included('codex'),claude:included('claude')}}
}
function series(accounts: WeekAccount[], end: number, field: 'daily' | 'minutes'): Point[] {
  const days = field === 'daily'
  const length = days ? 30 : 60
  return Array.from({ length }, (_, i) => {
    const at = new Date(end)
    const ago = length - 1 - i
    if (days) {
      at.setHours(12,0,0,0)
      at.setDate(at.getDate() - ago)
    } else at.setTime((Math.floor(end / 60000) - ago) * 60000)
    return point(at.getTime(),accounts.map(a=>({provider:a.provider,tokens:a[field][i],
      subscription:(days?a.daily_subscription:a.minutes_subscription)?.[i],
      usd:(days ? a.daily_usd : a.minutes_usd)[i]})))
  })
}
function combine(rows: Point[], at = 0) {
  return point(at,rows.flatMap(r=>(['codex','claude'] as const).map(provider=>({
    provider,tokens:r.tokens[provider],usd:r.usd[provider],subscription:r.subscription[provider]
  }))))
}
function monday(at: number) {
  const d = new Date(at)
  d.setHours(12,0,0,0)
  d.setDate(d.getDate() - (d.getDay()+6)%7)
  return d.getTime()
}
function calendar(accounts: WeekAccount[], daily: Point[]) {
  const old = new Map<number, Item[]>()
  for (const a of accounts) for (const row of a.earlier) {
    const at = new Date(row.date+'T12:00:00').getTime()
    const items = old.get(at) ?? []
    items.push({...row,provider:a.provider})
    old.set(at,items)
  }
  const days = [...Array.from(old,([at,items])=>point(at,items)),...daily]
    .filter(d=>d.tokens.total != null).sort((a,b)=>b.tokens.at-a.tokens.at)
  function group(key:(at:number)=>number) {
    const groups = new Map<number,Point[]>()
    for (const d of days) {
      const at = key(d.tokens.at)
      const rows = groups.get(at) ?? []
      rows.push(d)
      groups.set(at,rows)
    }
    return Array.from(groups,([at,rows])=>combine(rows,at))
  }
  return {days, weeks:group(monday), months:group(at=>new Date(at).setDate(1)), all:combine(days)}
}
const amount = (p: Point) => money(p.usd.total,p.tokens.total,p.subscription.total)
function SpendTable({rows,period}:{rows:Point[];period:'每日'|'每周'|'每月'}) {
  return <table><thead><tr><th>{period==='每周' ? '周一开始' : '日期'}</th><th>Codex</th>
    <th>Claude Code</th><th>合计花费</th><th>合计 Token</th></tr></thead>
    <tbody>{rows.map(p=>{
      const {tokens:t,usd:u}=p
      const day = new Date(t.at).getFullYear()+'-'+date(t.at)
      return <tr key={t.at}><td>{period==='每月'?day.slice(0,7):day}</td>
        <td>{money(u.codex,t.codex,p.subscription.codex)}</td><td>{money(u.claude,t.claude,p.subscription.claude)}</td>
        <td>{amount(p)}</td><td>{count(t.total)}</td></tr>
    })}</tbody></table>
}

function Trend({ points, cost, live = false }: { points: Point[]; cost: boolean; live?: boolean }) {
  const rows = points.map(p=>cost?p.usd:p.tokens)
  const value = (n: Amount, i: number) => cost ? money(n,points[i].tokens.total,points[i].subscription.total) : exact(n) + ' Token'
  const unit = cost ? '花费' : 'Token 用量'
  const unpriced = cost && points.some(p=>p.tokens.total != null && p.usd.total == null&&!p.subscription.total)
  const [inspect, setInspect] = useState<number>()
  const point = rows.find(row => row.at === inspect) ?? rows.at(-1)!
  const index = rows.indexOf(point)
  const part = (provider:'codex'|'claude') => cost ? money(point[provider],points[index].tokens[provider],points[index].subscription[provider]) : count(point[provider])
  const label = live ? time : date
  const top = Math.max(...rows.map(row => row.total ?? 0))
  const step = 10 ** Math.floor(Math.log10(top || 1) - 1)
  const scale = cost ? Math.ceil((top || 1) / (4*step)) * 4 * step : Math.max(4, Math.ceil(top / 4) * 4)
  const empty = rows.every(row => row.total == null)
  const stride = live ? 15 : rows.length <= 7 ? 1 : rows.length <= 14 ? 3 : 6
  return <>
    <div className="usage-plot" aria-label={(live ? '每分钟' : '每日') + unit}>
      {[0,1,2,3,4].map(i => <span key={i} className="usage-rule" style={{ bottom: i * 25 + '%' }}>
        <small>{empty ? '' : cost ? '$'+(scale>=1000?compact.format(i*scale/4):Number((i*scale/4).toPrecision(2))) : compact.format(i * scale / 4)}</small></span>)}
      <div className={live ? 'usage-bars live' : 'usage-bars'} onMouseLeave={() => setInspect(undefined)}
        onBlur={() => setInspect(undefined)}>
        {rows.map((r,i) => <button key={r.at} type="button"
          title={points[i].tokens.total == null ? undefined : exact(points[i].tokens.total) + ' Token'}
          aria-label={label(r.at) + ' · ' + (points[i].tokens.total == null ? '无回执' : value(r.total,i))}
          onMouseEnter={() => setInspect(r.at)} onFocus={() => setInspect(r.at)} onClick={() => setInspect(r.at)}
          className={point.at === r.at && !empty ? 'active' : ''}>
          <span className="usage-stack" style={{ height: (r.total ?? 0) / scale * 100 + '%' }}>
            {r.claude != null && <i className="u-claude" style={{ height: r.claude / (r.total || 1) * 100 + '%' }}/>}
            {r.codex != null && <i className="u-codex" style={{ height: r.codex / (r.total || 1) * 100 + '%' }}/>}
          </span>
          {(i === 0 || (rows.length - 1 - i) % stride === 0 && i >= stride / 2) &&
            <small>{label(r.at)}</small>}
        </button>)}
      </div>
      {empty && <span className="usage-empty">{unpriced ? '缺少计价信息' : cost&&points.some(p=>p.subscription.total)?'订阅内，不折算花费':live ? '最近 60 分钟暂无用量回执' : '所选日期暂无用量回执'}</span>}
    </div>
    <div className="usage-legend">
      <time>{label(point.at)}</time><strong>{cost ? value(point.total,index) : <>{count(point.total)} Token</>}</strong>
      <span><i className="u-codex"/>Codex {part('codex')}</span>
      <span><i className="u-claude"/>Claude Code {part('claude')}</span>
    </div>
  </>
}

export function Weekly({ now }: { now: number }) {
  const { disconnected } = useObserver()
  const data = useQuery({ kind: 'weekly' }, Math.floor(now / 60000))
  const [range, setRange] = useState(7)
  const [cost,setCost] = useState(true)
  const [period,setPeriod] = useState<'每日'|'每周'|'每月'>('每周')
  const {daily,minutes,history} = useMemo(()=>{
    const accounts = data?.accounts ?? []
    const at = data?.as_of ?? Date.now()
    const daily = series(accounts,at,'daily')
    return {daily,minutes:series(accounts,at,'minutes'),history:calendar(accounts,daily)}
  },[data])
  const accounts = data?.accounts ?? []
  const visible = daily.slice(-range)
  const liveSpend = amount(combine(minutes))
  const last = Math.max(0,...accounts.map(a=>a.last_at ?? 0))
  const total = (rows: Point[]) => count(sum(rows.map(r=>r.tokens.total)))
  const weekStart = monday(data?.as_of ?? now)
  const thisWeek = combine(daily.filter(d=>d.tokens.at>=weekStart))
  const previous = new Date(weekStart)
  previous.setDate(previous.getDate()-7)
  const lastWeek = combine(daily.filter(d=>d.tokens.at>=previous.getTime() && d.tokens.at<weekStart))
  const historyRows = period==='每周' ? history.weeks : period==='每月' ? history.months : history.days
  return <>
    <header className="week-header"><div><h2>Token 用量</h2>
      <div className="meta">全部目标 · 本地时间 · 花费（美元）<span className="chip sm">估算</span></div>
    </div><div className="usage-status">{data && (last ? '最近回执 ' + stamp(last) : '等待首次用量回执')}</div></header>
    <section className="week-list">
      {!data ? <Empty>正在核对用量回执</Empty> : <>
        <dl className="card usage-summary spend-summary">
          <div><dt>实时花费 · 近 60 分钟</dt><dd>{liveSpend}</dd><small>{total(minutes)} Token</small></div>
          <div><dt>今日花费</dt><dd>{amount(daily.at(-1)!)}</dd><small>昨日 {amount(daily.at(-2)!)}</small></div>
          <div><dt>本周花费 · 周一起</dt><dd>{amount(thisWeek)}</dd><small>上周 {amount(lastWeek)}</small></div>
          <div><dt>历史花费</dt><dd>{amount(history.all)}</dd><small>{count(history.all.tokens.total)} Token</small></div>
        </dl>
        <div className="spend-controls">
          <div className="usage-range">{['花费','Token'].map((label,i)=>
            <button key={label} aria-pressed={cost===(i===0)} onClick={()=>setCost(i===0)}>{label}</button>)}</div>
          <span>今日 {total(daily.slice(-1))} · 昨日 {total(daily.slice(-2,-1))} · 近 7 天 {total(daily.slice(-7))} · 近 30 天 {total(daily)} Token</span>
        </div>
        <div className="usage-charts">
          <article className="card usage-chart">
            <header><h2>{cost?'实时花费':'实时用量'}</h2><span className="usage-status">{disconnected ? '更新已暂停' : '截至 ' + clock(data.as_of)}</span></header>
            <div className="usage-caption">近 60 分钟 · {liveSpend} · <b>{total(minutes)}</b> Token</div>
            <Trend points={minutes} cost={cost} live/>
          </article>
          <article className="card usage-chart">
            <header><h2>{cost?'每日花费':'每日用量'}</h2><div className="usage-range">
              {[7,14,30].map(n => <button key={n} aria-pressed={range === n} onClick={() => setRange(n)}>{n} 天</button>)}
            </div></header>
            <div className="usage-caption">近 {range} 天 · {amount(combine(visible))} · <b>{total(visible)}</b> Token</div>
            <Trend points={visible} cost={cost}/>
          </article>
        </div>
        <details className="card usage-days">
          <summary>每日明细 <span>{date(visible[0].tokens.at)} 至 {date(visible.at(-1)!.tokens.at)}</span></summary>
          <SpendTable rows={[...visible].reverse()} period="每日"/>
        </details>
        <article className="card usage-days spend-history">
          <header><h2>历史花费</h2><div className="usage-range">
            {(['每日','每周','每月'] as const).map(p=><button key={p} aria-pressed={p===period} onClick={()=>setPeriod(p)}>{p}</button>)}
          </div></header>
          {historyRows.length ? <div className="spend-scroll"><SpendTable rows={historyRows} period={period}/></div>
            : <p>暂无{period}花费记录</p>}
        </article>
        <h2 className="quota-heading">周额度花费 <span>按各账号的订阅重置时间统计</span></h2>
        {!accounts.length && <div className="card quota-empty">等待账号上报周额度周期和用量回执</div>}
        {accounts.map(row => <Account key={row.provider + row.account} row={row}/>)}
      </>}
    </section>
  </>
}
