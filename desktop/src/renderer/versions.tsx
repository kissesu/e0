import { useState } from 'react'
import type { Build, Call, Delivery, Gain, Usage } from '../monitor-api'
import { date, day, Dialog, Empty, Id, Panel, sameDay, stamp } from './common'
import { Chip, Icon } from './icons'
import { logFor, short, useObserver, useQuery } from './observation'
import { Claims, GroupBadge, useResearchLinks } from './abilities'
import { EventLink } from './board'

const count = (n: number) => n.toLocaleString('zh-CN')
const unit = (n: number) => n >= 1_000_000_000 ? '亿' : n >= 100_000 ? '万' : ''
const compact = (n: number) => unit(n) ? +(n / (unit(n) === '亿' ? 1e8 : 1e4)).toFixed(1) + unit(n) : count(n)

function VersionID({ id, current, event }: { id: string; current?: string; event?: string }) {
  const { report, go } = useObserver()
  const badge = <span className={id === current ? 'id b' : 'id'} title={id}>{id}</span>
  return event ? <button className="version-link" onClick={() =>
    window.monitor.query({ kind:'detail', event_id:event })
      .then(row => go(logFor(row.event))).catch(report)}>{badge}</button> : badge
}

function Builds({ rows, current }: { rows: Build[]; current?: string }) {
  return <Panel icon="box" title="可运行版本" extra={<small>团队在授权内构建并验证 · 通过验证后自动成为后续默认</small>}>
    {!rows.length ? <Empty>暂无版本记录</Empty> : <div className="vt-wrap">
      <table className="tbl vt">
        <colgroup><col className="c1"/><col/><col className="c3"/><col className="c4"/></colgroup>
        <thead><tr><th>版本</th><th>改进 · 构建者与来源</th><th>验证</th><th>默认使用</th></tr></thead>
        <tbody>{rows.map((b,i) => <tr key={b.id+'-'+i} className={b.id === current && b.to == null ? 'cur' : ''}>
          <td><div className="vv"><VersionID id={b.id} event={b.event_id} current={b.to == null ? current : undefined}/>
            <Chip state={b.status} small/></div></td>
          <td><div className="im"><b>{b.text}</b>
            <div className="src">{b.group_id && <GroupBadge id={b.group_id}/>}
              {b.source && <span className="vn">{b.source}</span>}
              {b.build && b.build !== b.id && <span className="hash" title={b.build}><Icon name="hash" size={12}/>
                <span className="ellipsis">{short(b.build)}</span></span>}</div></div></td>
          <td className="vf">{b.verification || '未知'}</td>
          <td className="vu" title={[b.from,b.to].flatMap(t => t == null ? [] : [stamp(t)]).join(' – ')}>
            {b.from != null ? date(b.from) + (b.to == null ? ' 起' : ' – ' + date(b.to)) :
              b.to != null ? date(b.to) + ' 前' : b.id === current ? '当前' : '未启用'}
          </td>
        </tr>)}</tbody>
      </table>
    </div>}
  </Panel>
}

function Calls({ rows, current }: { rows: Call[]; current?: string }) {
  const { location, go } = useObserver()
  return <Panel title="真实调用记录" icon="receipt" extra={<small>只按宿主回执统计</small>}>
    {rows.length ? <table className="tbl ct"><thead>
      <tr><th>对象</th><th className="r">调用</th><th>范围</th></tr>
    </thead><tbody>{rows.map(c => <tr key={c.kind+c.id}>
      <td>{c.kind === 'ability' ? <button className="version-link"
        onClick={() => go({ page:'abilities', project_id:location.project_id, ability_id:c.id })}>
        <Id>{c.id}</Id></button> : <VersionID id={c.id} current={current} event={c.event_id}/>}</td>
      <td className="mono r">{count(c.count)}</td>
      <td>{c.groups} 个群 · {c.projects} 个项目
        {c.human_calls != null && <span className="hum"><Icon name="user" size={12}/>人类指定 {c.human_calls}</span>}
        {c.kind === 'ability' && c.event_id && <EventLink id={c.event_id}/>}
      </td>
    </tr>)}</tbody></table> : <Empty>暂无调用回执</Empty>}
    <div className="ct-n"><Icon name="info" size={13}/>只有发布或已读记录的，不算使用。</div>
  </Panel>
}

const colors = { 'e0 独立完成':'#235ae9', '与人类共同完成':'#17253a', '人工接管':'#6f7d93', '未知':'#bfc8d6' }
const contribution = (row: Gain) => row.contribution && Object.hasOwn(colors,row.contribution) ? row.contribution : '未知'

function Outcomes({ gains, deliveries }: { gains: Gain[]; deliveries: Delivery[] }) {
  const [tasks,setTasks] = useState(false)
  const { go, location } = useObserver()
  const groups = (Object.keys(colors) as (keyof typeof colors)[]).map(label => ({
    label, color:colors[label], n:gains.filter(g => contribution(g) === label).length,
  }))
  const unknown = groups.find(c => c.label === '未知')!.n
  const shown = groups.filter(c => c.n || (!unknown && c.label !== '未知'))
  return <Panel title="实际成果" icon="flag" extra={<small>区分自行完成与人工接管</small>}>
    {gains.length ? <div className="gn6">
      <div className="gt"><b>{count(gains.length)}</b><span>项任务完成并通过复核</span>
        <button className="lnk" onClick={() => setTasks(true)}>查看任务<Icon name="right" size={12}/></button></div>
      <div className="gbar" role="img" aria-label={shown.map(c => c.label+' '+c.n).join('，')}>
        {shown.map(c => c.n > 0 && <i key={c.label} style={{ flex:c.n, background:c.color }}/>)}</div>
      <ul className="glg">{shown.map(c => <li key={c.label}>
        <i className={c.n ? '' : 'z'} style={{ background:c.n ? c.color : undefined }}/>
        {c.label}<b>{count(c.n)}</b></li>)}</ul>
    </div> : <Empty>暂无完成并通过复核的任务</Empty>}
    {deliveries.length > 0 && <div className="dlv">
      {deliveries.map((d,i) => <div className="dl" key={d.id+'-'+i}>
        <span className="k">{d.kind}</span><div><b>{d.name}{d.id && <Id>{d.id}</Id>}</b>
          <p>{d.text}{d.event_id && <EventLink id={d.event_id}/>}
            {d.ability_id && <button className="lnk" onClick={() => go({
              page:'abilities', project_id:location.project_id, ability_id:d.ability_id,
            })}>能力演化<Icon name="right" size={12}/></button>}</p>
        </div>
      </div>)}
    </div>}
    {tasks && <Dialog title="完成并通过复核的任务" icon="list" onClose={() => setTasks(false)} className="picker">
      <div className="result-list">{gains.map(g => <button key={g.task_id} className="result-row"
        onClick={() => go({ page:'task', project_id:g.project_id, task_id:g.task_id })}>
        <Id>{g.task_id}</Id><b className="ellipsis" title={g.title}>{g.title}</b><Chip state={contribution(g)} small/>
      </button>)}</div>
    </Dialog>}
  </Panel>
}

function UsageChart({ days }: { days: Usage[] }) {
  const peak = days.reduce((max,row) => Math.max(max, row.tokens ?? row.reported ?? 0),0)
  const step = Math.max(1,10 ** Math.floor(Math.log10(peak / 3 || 1)))
  const tick = Math.ceil(Math.max(1,peak / (step*3))) * step
  const width = Math.max(346,days.length*20 + 60)
  const slot = (width-60)/days.length, bar = Math.min(22,slot*.56)
  const y = (n: number) => 114 - 88*n/(3*tick)
  const stride = Math.ceil(40/slot)
  return <div className="v-chart chart">
    <svg width={width} height={138} role="img" aria-label="团队每日 Token 用量" viewBox={'0 0 '+width+' 138'}>
      {[0,tick,2*tick,3*tick].map(v => <g key={v}>
        <line x1="54" x2={width-4} y1={y(v)} y2={y(v)} stroke={v ? '#eef1f6' : '#c9d1dc'}/>
        <text x={46} y={y(v)+4} textAnchor="end" fontSize="11" fill="#6f7d93">{compact(v)}</text>
      </g>)}
      {days.map(({ at,tokens,reported,missing },i) => {
        const recorded = tokens ?? reported
        const cx = 54 + slot*(i+.5), top = y(recorded ?? 0), r = Math.min(4,(114-top)/2)
        const label = day(at) + ' · ' + (tokens != null ? count(tokens)+' Token' :
          (reported == null ? '' : '已记录 '+count(reported)+' Token · ') + (missing ? '缺报 '+missing+' 条 · ' : '')+'未知')
        return <g className="bar" key={at} aria-label={label}>
          <title>{label}</title>
          <rect x={cx-slot/2} y={26} width={slot} height={88} fill="transparent"/>
          {recorded != null ? <path d={'M'+(cx-bar/2)+' 114V'+(top+r)+'q0 -'+r+' '+r+' -'+r+'h'+
            (bar-2*r)+'q'+r+' 0 '+r+' '+r+'V114z'} fill="#235ae9" opacity={tokens == null || sameDay(at,Date.now()) ? .5 : 1}/> : null}
          {tokens == null && <text x={cx} y={recorded == null ? 108 : top-5} textAnchor="middle" fontSize="12" fill="#6f7d93">?</text>}
          {(i === days.length-1 || (i % stride === 0 && days.length-1-i >= stride)) &&
            <text x={Math.min(cx,width-17)} y={132} textAnchor="middle" fontSize="11" fill="#6f7d93">
              {sameDay(at,Date.now()) ? '今天' : date(at)}</text>}
        </g>
      })}
    </svg>
  </div>
}

function Resources({ usage, waits }: { usage: Usage[]; waits?: number }) {
  const [table,setTable] = useState(false)
  const days = usage.toSorted((a,b) => a.at-b.at)
  const total = days.length && days.every(d => d.tokens != null) ?
    days.reduce((n,d) => n + d.tokens!,0) : undefined
  const partial = days.some(d => d.reported != null)
  const missing = days.reduce((n,d) => n+(d.missing ?? 0),0)
  return <Panel title="资源用量" icon="cpu" extra={days.length > 0 && <span className="seg2">
    <button className={table ? '' : 'on'} onClick={() => setTable(false)}>图表</button>
    <button className={table ? 'on' : ''} onClick={() => setTable(true)}>表格</button></span>}>
    {days.length || waits ? <div className="rs6">
      <div><small>团队合计</small><b title={total == null ? '' : count(total)}>{total == null ? '未知' : compact(total)}</b><em>Token</em></div>
      <div><small>记录天数</small><b>{days.length}</b><em>天</em></div>
      <div><small>等待资源</small><b>{waits ?? '未知'}</b>{waits != null && <em>次</em>}</div>
    </div> : <Empty>暂无资源记录</Empty>}
    {missing > 0 && !table && <div className="ct-n">
      {partial && <>已记录 {count(days.reduce((n,d)=>n+(d.tokens ?? d.reported ?? 0),0))} Token · </>}缺报 {missing} 条
    </div>}
    {days.length > 0 && (table ? <div className="v-tbl"><table className="tview">
      <thead><tr><th>日期</th><th>Token</th>{partial && <th>已记录</th>}{missing>0 && <th>缺报</th>}</tr></thead>
      <tbody>{days.map(d => <tr key={d.at}><td>{day(d.at)}</td>
        <td>{d.tokens == null ? '未知' : count(d.tokens)}</td>
        {partial && <td>{d.tokens != null ? count(d.tokens) : d.reported == null ? '未知' : count(d.reported)}</td>}
        {missing>0 && <td>{d.missing ?? '未知'}</td>}</tr>)}</tbody>
    </table></div> : <UsageChart days={days}/>)}
  </Panel>
}

export function Versions() {
  const { location, network } = useObserver()
  const { project_id } = location
  const data = useQuery({ kind:'versions', project_id })
  const project = network.projects.find(p => p.id === project_id)
  const current = data?.version?.current
  const versions = new Set(data?.versions.map(v => v.id))
  const links = useResearchLinks()?.filter(link => link.versions.some(v => versions.has(v)))
  return <>
    <div className="ph version-head"><div>
      <div className="crumb">观测<Icon name="right" size={12}/>
        {project ? project.id+' '+project.name : project_id === '' ? '总对话' : '全部项目'}</div>
      <h1>版本与成果</h1>
      {data && <div className="meta">
        {current && <>当前默认<VersionID id={current} current={current}/>后续任务自动使用<span className="sep"/></>}
        {!!data.version?.retained.length && <>旧版保留对照<span className="sep"/></>}
        来源为宿主的版本、调用与资源记录
      </div>}
    </div></div>
    {data && <div className="o6">
      <div className="col">
        <Builds rows={data.versions} current={current}/>
        <div className="o6-b"><Calls rows={data.calls} current={current}/>
          <Panel title="对照结果" icon="scale" extra={<small>结论强度沿用研究空间</small>}>
            <Claims rows={[...(data.comparisons ?? []), ...(links ?? []).map(link => ({ ...link, link }))]}
              empty={links ? '暂无对照结果' : '未知'}/>
          </Panel>
        </div>
      </div>
      <div className="col">
        <Outcomes gains={data.gains} deliveries={data.deliveries}/>
        <Resources usage={data.usage} waits={data.waits}/>
      </div>
    </div>}
  </>
}
