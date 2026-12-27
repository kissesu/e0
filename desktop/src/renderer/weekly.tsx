import { useState } from 'react'
import type { WeekAccount } from '../monitor-api'
import { date, Empty, stamp, time } from './common'
import { Icon } from './icons'
import { clock, useObserver, useQuery } from './observation'
import './weekly.css'

const count = (n: number | null) => n == null ? '—' : Math.round(n).toLocaleString('zh-CN')
const percent = (n: number) => Math.round(n * 100) / 100 + '%'

function Account({ row }: { row: WeekAccount }) {
  const { provider, account, current: w, history } = row
  return <article className="card week-account">
    <header>
      <h2>{provider === 'codex' ? 'Codex' : 'Claude Code'} <code>{account}</code></h2>
      <span>{w.reset ? '本周 ' + stamp(w.start) + ' 起 · ' + stamp(w.reset) + ' 重置' : '近 7 天 · 未取得订阅周读数'}</span>
    </header>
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
      <thead><tr><th>往期订阅周</th><th>最后读数</th><th>e0 已记录 Token</th><th>每 1% 约合</th><th>整周估算</th></tr></thead>
      <tbody>{history.map(h => <tr key={h.reset}>
        <td>{date(h.start)} 至 {date(h.reset!)}</td><td>{percent(h.used!)}</td>
        <td>{count(h.tokens)}</td><td>{count(h.per_point)}</td><td>{count(h.capacity)}</td>
      </tr>)}</tbody>
    </table>}
  </article>
}

type Sample = { at: number; codex: number | null; claude: number | null; total: number | null }
const sum = (values: (number | null)[]) => values.reduce<number | null>(
  (a,b) => b == null ? a : (a ?? 0) + b, null)

function series(accounts: WeekAccount[], end: number, field: 'daily' | 'minutes'): Sample[] {
  const days = field === 'daily'
  const length = days ? 30 : 60
  return Array.from({ length }, (_, i) => {
    const at = new Date(end)
    const ago = length - 1 - i
    if (days) {
      at.setHours(12,0,0,0)
      at.setDate(at.getDate() - ago)
    } else at.setTime((Math.floor(end / 60000) - ago) * 60000)
    const by = (provider: WeekAccount['provider']) =>
      sum(accounts.filter(a => a.provider === provider).map(a => a[field][i]))
    const codex = by('codex'), claude = by('claude')
    return { at: at.getTime(), codex, claude, total: sum([codex, claude]) }
  })
}

const compact = new Intl.NumberFormat('en', { notation:'compact', maximumFractionDigits:1 })
function Trend({ rows, live = false }: { rows: Sample[]; live?: boolean }) {
  const [inspect, setInspect] = useState<number>()
  const point = rows.find(row => row.at === inspect) ?? rows.at(-1)!
  const label = live ? time : date
  const top = Math.max(...rows.map(row => row.total ?? 0))
  const scale = Math.max(4, Math.ceil(top / 4) * 4)
  const empty = rows.every(row => row.total == null)
  const stride = live ? 15 : rows.length <= 7 ? 1 : rows.length <= 14 ? 3 : 6
  return <>
    <div className="usage-plot" aria-label={live ? '每分钟 Token 用量' : '每日 Token 用量'}>
      {[0,1,2,3,4].map(i => <span key={i} className="usage-rule" style={{ bottom: i * 25 + '%' }}>
        <small>{empty ? '' : compact.format(i * scale / 4)}</small></span>)}
      <div className={live ? 'usage-bars live' : 'usage-bars'} onMouseLeave={() => setInspect(undefined)}
        onBlur={() => setInspect(undefined)}>
        {rows.map((r,i) => <button key={r.at} type="button"
          aria-label={label(r.at) + ' · ' + (r.total == null ? '无回执' : count(r.total) + ' Token')}
          onMouseEnter={() => setInspect(r.at)} onFocus={() => setInspect(r.at)} onClick={() => setInspect(r.at)}
          className={point.at === r.at && !empty ? 'active' : ''}>
          <span className="usage-stack" style={{ height: (r.total ?? 0) / scale * 100 + '%' }}>
            {r.claude != null && <i className="u-claude" style={{ flex: r.claude }}/>}
            {r.codex != null && <i className="u-codex" style={{ flex: r.codex }}/>}
          </span>
          {(i === 0 || (rows.length - 1 - i) % stride === 0 && i >= stride / 2) &&
            <small>{label(r.at)}</small>}
        </button>)}
      </div>
      {empty && <span className="usage-empty">{live ? '最近 60 分钟暂无用量回执' : '所选日期暂无用量回执'}</span>}
    </div>
    <div className="usage-legend">
      <time>{label(point.at)}</time><strong>{count(point.total)} Token</strong>
      <span><i className="u-codex"/>Codex {count(point.codex)}</span>
      <span><i className="u-claude"/>Claude Code {count(point.claude)}</span>
    </div>
  </>
}

export function Weekly({ now }: { now: number }) {
  const { disconnected } = useObserver()
  const data = useQuery({ kind: 'weekly' }, Math.floor(now / 60000))
  const [range, setRange] = useState(7)
  const accounts = data?.accounts ?? []
  const daily = series(accounts, data?.as_of ?? now, 'daily')
  const minutes = series(accounts, data?.as_of ?? now, 'minutes')
  const visible = daily.slice(-range)
  const last = Math.max(0, ...accounts.map(a => a.last_at ?? 0))
  const total = (rows: Sample[]) => count(sum(rows.map(r => r.total)))
  return <>
    <header className="ph"><div><h1>Token 用量</h1>
      <div className="meta">全部项目 · 本机记录 · 按本地时间统计</div>
    </div><div className="usage-status">{last ? '最近回执 ' + stamp(last) : '等待首次用量回执'}</div></header>
    <section className="week-list">
      {!data ? <Empty>正在核对用量回执</Empty> : <>
        <dl className="card usage-summary">
          <div><dt>今日用量</dt><dd>{total(daily.slice(-1))}</dd></div>
          <div><dt>昨日用量</dt><dd>{total(daily.slice(-2,-1))}</dd></div>
          <div><dt>近 7 天</dt><dd>{total(daily.slice(-7))}</dd></div>
          <div><dt>近 30 天</dt><dd>{total(daily)}</dd></div>
        </dl>
        <div className="usage-charts">
          <article className="card usage-chart">
            <header><h2>实时用量</h2><span className="usage-status">{disconnected ? '更新已暂停' : '截至 ' + clock(data.as_of)}</span></header>
            <div className="usage-caption">近 60 分钟 <b>{total(minutes)}</b> Token · 每分钟汇总</div>
            <Trend rows={minutes} live/>
          </article>
          <article className="card usage-chart">
            <header><h2>每日用量</h2><div className="usage-range">
              {[7,14,30].map(n => <button key={n} aria-pressed={range === n} onClick={() => setRange(n)}>{n} 天</button>)}
            </div></header>
            <div className="usage-caption">近 {range} 天 <b>{total(visible)}</b> Token · 按回执日期汇总</div>
            <Trend rows={visible}/>
          </article>
        </div>
        <details className="card usage-days">
          <summary>每日明细 <span>{date(visible[0].at)} 至 {date(visible.at(-1)!.at)}</span></summary>
          <table><thead><tr><th>日期</th><th>Codex</th><th>Claude Code</th><th>合计 Token</th></tr></thead>
            <tbody>{[...visible].reverse().map(row => <tr key={row.at}>
              <td>{date(row.at)}</td><td>{count(row.codex)}</td><td>{count(row.claude)}</td><td>{count(row.total)}</td>
            </tr>)}</tbody></table>
        </details>
        {accounts.map(row => <Account key={row.provider + row.account} row={row}/>)}
        <div className="week-note"><Icon name="info" size={15}/>
          <div>仅统计 e0 收到的 Token 增量，含缓存读取。新回执到达时自动更新，未上报的时段显示「—」。
            <br/>百分比来自账号。每 1% 的估算取同一订阅周内两次读数间的 Token 除以消耗百分点，受模型、缓存和其他设备使用影响。</div>
        </div>
      </>}
    </section>
  </>
}
