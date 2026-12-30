import { useState } from 'react'
import type { Usage,Versions as VersionsData } from '../monitor-api'
import { date, day, sameDay, stamp } from './common'
import { groupName, short, useObserver, useQuery } from './observation'
import { Claims, useResearchLinks } from './abilities'
import { groupHue, Badge,Discuss,EventLink,GoalScope } from './net-parts'
import { jumpColor, Head,List,Row,Section,color } from './kit'
import { stageName } from './activity'
import { plainLine } from './body'
import { Details } from './cards'
import { candidateName, RunFacts } from './improvement'
import { Changes } from './timeline'

const count = (n: number) => n.toLocaleString('zh-CN')
const unit = (n: number) => n >= 1_000_000_000 ? '亿' : n >= 100_000 ? '万' : ''
const compact = (n: number) => unit(n) ? +(n / (unit(n) === '亿' ? 1e8 : 1e4)).toFixed(1) + unit(n) : count(n)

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
        <line x1="54" x2={width-4} y1={y(v)} y2={y(v)} stroke="var(--line)"/>
        <text x={46} y={y(v)+4} textAnchor="end" fontSize="11" fill="var(--mute)">{compact(v)}</text>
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
            (bar-2*r)+'q'+r+' 0 '+r+' '+r+'V114z'} fill="var(--acc)" opacity={tokens == null || sameDay(at,Date.now()) ? .5 : 1}/> : null}
          {tokens == null && <text x={cx} y={recorded == null ? 108 : top-5} textAnchor="middle" fontSize="12" fill="var(--mute)">?</text>}
          {(i === days.length-1 || (i % stride === 0 && days.length-1-i >= stride)) &&
            <text x={Math.min(cx,width-17)} y={132} textAnchor="middle" fontSize="11" fill="var(--mute)">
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
  return <Section title="资源用量" right={days.length > 0 && <span className="seg">
    <button className={table ? '' : 'on'} onClick={() => setTable(false)}>图表</button>
    <button className={table ? 'on' : ''} onClick={() => setTable(true)}>表格</button></span>}>
    {days.length || waits!=null ? <div className="rs6">
      <div><small>团队合计</small><b title={total == null ? '' : count(total)}>{total == null ? '未知' : compact(total)}</b><em>Token</em></div>
      <div><small>记录天数</small><b>{days.length}</b><em>天</em></div>
      <div><small>等待资源</small><b>{waits ?? '未知'}</b>{waits != null && <em>次</em>}</div>
    </div> : <p className="hint">暂无资源记录</p>}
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
  </Section>
}

export function Outcomes({goal}:{goal?:string}){
  const {go,survey}=useObserver()
  const outputs=useQuery({kind:'outputs',goal_id:goal})
  const abilities=useQuery({kind:'abilities',goal_id:goal})
  const r=!goal||goal==='e0-self'?survey?.improvement?.runs[0]:undefined
  const a=outputs?.artifacts[0],b=abilities?.abilities[0]
  const calls=b?.events.filter(e=>e.kind==='call')??[]
  return <>
    <Row icon="doc" c={color.green} label={a?.name||'交付成果'} sub={a?a.status:'查看全部成果'}
      onClick={()=>go({page:'output',goal_id:goal??a?.goal_id,artifact_id:a?.id})}/>
    <Row icon="hex" c={color.violet} label={b?.name||'能力目录'} sub={b?b.status+' · 调用 '+calls.length+' 次':'查看接入、调用与效果'}
      onClick={()=>go({page:'abilities',goal_id:goal??b?.goal_id,ability_id:b?.id,group_id:b?.events.find(e=>e.kind==='build')?.group_id})}/>
    <Row icon="box" c={color.blue} label={r?'e0 · '+candidateName(survey?.improvement,r):'版本记录与成果'}
      sub={r?stageName(r.stage):'可运行版本、对照与用量'} onClick={()=>go({page:'versions',goal_id:goal??(r?'e0-self':undefined),build:r?.id})}/>
  </>
}
function Past({data:d}:{data:VersionsData}){
  const {go,location:l,network}=useObserver()
  const current=d.version?.current
  const ids=new Set(d.versions.map(v=>v.id))
  const links=useResearchLinks()?.filter(r=>r.versions.some(v=>ids.has(v)))
  const total=d.gains.length
  return <>
    <Section title="可运行版本" count={d.versions.length}>
      <p className="hint">{current?'后续任务自动使用当前版本':'未记录默认版本'}{!!d.version?.retained.length&&' · 旧版保留对照'}</p>
      <List rows={d.versions} size={4} filter={b=>b.status} empty="暂无版本记录" render={(b,i)=>
        <details className="rerun" data-current={b.id===current&&b.to==null} key={i}><summary className="row">
          <span className="grow"><b>{plainLine(b.text)||'版本记录'}</b><small>{b.from!=null?stamp(b.from):b.verification}</small></span><Badge state={b.status}/></summary>
          <div className="kv"><span>版本</span><span>{b.id}</span><span>构建</span><span>{b.build||'未上报'}</span>
            <span>构建者与来源</span><span>{[b.group_id&&groupName(network,b.group_id),b.source].filter(Boolean).join(' · ')||'未上报'}</span>
            <span>验证</span><span>{b.verification||'未知'}</span><span>默认使用</span>
            <span>{b.from!=null?stamp(b.from)+(b.to==null?' 起':' – '+stamp(b.to)):b.to!=null?stamp(b.to)+' 前':b.id===current?'当前':'未启用'}</span>
            {b.event_id&&<><span>记录</span><EventLink id={b.event_id}>{short(b.event_id)}</EventLink></>}</div>
        </details>}/>
    </Section>
    <Section title="真实调用记录" count={d.calls.length}>
      <List rows={d.calls} filter={c=>c.kind==='ability'?'能力':'版本'} empty="还没有调用" render={c=>
        <div key={c.kind+c.id} className="row"><button className="grow" title={c.id} disabled={c.kind==='version'&&!c.event_id}
          onClick={()=>go(c.kind==='ability'?{page:'abilities',goal_id:l.goal_id,ability_id:c.id}:{page:'log',event_id:c.event_id})}>
          <b>{c.kind==='ability'?d.deliveries.find(v=>v.ability_id===c.id)?.name||'能力调用':
            plainLine(d.versions.find(v=>v.id===c.id)?.text||'')||'版本调用'} · {count(c.count)} 次</b><small>{c.groups} 个群 · {c.goals} 个目标{c.human_calls!=null&&' · 指定使用 '+c.human_calls+' 次'}</small>
        </button>{c.event_id&&<EventLink id={c.event_id}>查看回执</EventLink>}<Details values={{编号:c.id}}/></div>}/>
      <p className="hint">只统计实际调用，只发布或只读过的不算。</p>
    </Section>
    <Section title="对照结果"><Claims rows={[...(d.comparisons??[]),...(links??[]).map(link=>({...link,link}))]}
      empty={links?'暂无对照结果':'未知'}/></Section>
    <Section title="实际成果" count={total} id="delivery">
      <div className="kv">{['e0 独立完成','共同完成','人工接管','未知'].map(label=><div key={label} style={{display:'contents'}}>
        <span>{label}</span><span>{d.gains.filter(g=>(g.contribution||'未知')===label).length} 项</span></div>)}</div>
      <List rows={d.gains} filter={g=>g.contribution||'未知'} size={4} empty="暂无完成并通过复核的任务"
        render={g=><Row key={g.task_id} label={plainLine(g.title)} badge={<Badge state={g.contribution||'未知'}/>}
          onClick={()=>go({page:'task',goal_id:g.goal_id,task_id:g.task_id})}/>}/>
      <List rows={d.deliveries} empty="" filter={d=>d.kind} render={(a,i)=><div key={i} className="row">
        <div className="grow wrap"><b>{a.kind} · {a.name}</b><small>{plainLine(a.text)}</small><Details values={{交付编号:a.id}}/>
          {a.ability_id&&<button className="lk" onClick={()=>go({page:'abilities',ability_id:a.ability_id,goal_id:l.goal_id})}>能力演化</button>}</div>
        {a.event_id&&<EventLink id={a.event_id}>查看回执</EventLink>}</div>}/>
    </Section>
    <Resources usage={d.usage} waits={d.waits}/>
  </>
}

export function Versions(){
  const {network,location:l,go,survey}=useObserver()
  const d=useQuery({kind:'versions',goal_id:l.goal_id})
  const data=!l.goal_id||l.goal_id==='e0-self'?survey?.improvement:undefined
  const r=l.build?data?.runs.find(r=>r.id===l.build):data?.runs[0]
  const current=d?.versions.find(b=>b.id===d.version?.current&&b.to==null)
  return <>
    <Head icon="box" c={color.blue} title={<>e0 <span className="idf">{r?candidateName(data,r)+' · '+stageName(r.stage):'版本记录与成果'}</span></>}
      sub={<>{r?.fix_group&&<><button {...jumpColor(groupHue(network,r.fix_group))} className="lk" onClick={()=>go({page:'groups',goal_id:'e0-self',group_id:r.fix_group})}>
        {groupName(network,r.fix_group)}</button> · </>}{current?'正在运行 · '+(plainLine(current.text)||'当前默认版本'):'当前版本未上报'}</>}/>
    <Details values={{当前版本:current?.id,当前构建:current?.build,修复记录:r?.id,问题编号:r?.issue,候选构建:r?.new_build}}/>
    {r&&data?<><RunFacts run={r} data={data} inspect={event_id=>go({page:'log',event_id})}/>
    <Changes filter={{task_id:r.check_task||r.fix_task}}/>
    <div className="acts"><Discuss goal="e0-self" ids={[r.check_task||r.fix_task]}/></div>
    {data.runs.length>1&&<Section title="其他候选"><List rows={data.runs.filter(v=>v!==r)} filter={v=>stageName(v.stage)}
      render={v=><Row key={v.id} label={candidateName(data,v)} sub={stamp(v.updated_at)} badge={<Badge state={stageName(v.stage)}/>}
        onClick={()=>go({...l,build:v.id})}/>}/></Section>}</>:<p className="hint">{l.build?'当前记录中未找到这次候选。':'暂无候选构建记录。'}</p>}
    {d&&<Past data={d}/>}
    <GoalScope page="versions"/>
  </>
}
