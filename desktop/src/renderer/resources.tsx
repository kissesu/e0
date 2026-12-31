import { useState } from 'react'
import type { WorkLedger } from '../monitor-api'
import { stamp } from './common'
import { Head, List, Section } from './kit'
import { goalName,short,useObserver,useQuery } from './observation'
import { amountLabel,basis,breakdown,sumSpend } from './spend'

const compact=new Intl.NumberFormat('en-US',{notation:'compact',maximumFractionDigits:2})
export function duration(ms:number){
  const h=Math.floor(ms/3600000),m=Math.floor(ms%3600000/60000)
  if(h)return h+' 小时 '+m+' 分'
  if(m)return m+' 分'
  return Math.max(0,Math.round(ms/1000))+' 秒'
}
export function Resources({days}:{days:number}){
  const {network,client,go,head}=useObserver()
  const start=new Date(head.synced_at)
  start.setHours(0,0,0,0);start.setDate(start.getDate()-days+1)
  const data=useQuery({kind:'resources',from:start.getTime()})
  const rows=data?.resources??[]
  const total=sumSpend(rows)
  return <>
    {!!rows.length&&<div className="kpi meter-cost task-cost" title={basis}>
      <b>花费 {amountLabel(total)}</b>{breakdown(total)&&<span>{breakdown(total)}</span>}
    </div>}
    <div className="rr h"><span>原任务 <button className="link" onClick={()=>go({page:'work_week'})}>工作周报</button></span><span>耗时</span><span>模型用量</span><span>花费</span><span>工具动作</span></div>
    <List rows={rows} empty={data?'这段时间还没有任务':'正在核对任务用量'} filter={t=>goalName(network,t.goal_id)}
      render={r=><button className="rr" key={r.id} title={r.title+' · '+r.id}
        onClick={()=>go({page:'task',task_id:r.id,goal_id:r.goal_id,group_id:r.group_id})}>
        <span className="nm"><b>{short(r.id)} {r.title}</b><small>{goalName(network,r.goal_id)} · 人工 {
          [r.corrections?r.corrections+' 次纠正':'',r.answered?r.answered+' 次决定':'',r.pending?'待决定 '+r.pending:''].filter(Boolean).join(' · ')||'无'}</small></span>
        <span>{duration(r.elapsed)}{!!r.waiting&&<small className="tw">等待资源</small>}</span>
        <span>{r.tokens==null?<span className="na">—</span>:compact.format(r.tokens)}</span>
        <span title={breakdown(sumSpend([r]))||undefined}>{amountLabel(r)}</span>
        <span>{r.actions} 次</span></button>}/>
    <div className="rr"><span className="nm"><b>监控自身</b><small>读取与图形计算 · 不调用模型</small></span><span>持续</span>
      <span>—</span><span>$0.00</span><span>CPU {client?.cpu==null?'未上报':client.cpu.toFixed(1)+'%'}</span></div>
    <div className="rr f"><span className="nm"><b>合计</b></span><span/><span/>
      <span>{rows.length?amountLabel(total):'—'}</span><span/></div>
  </>
}

function elapsed(ms:number|null){
  if(ms==null)return '—'
  if(ms>0&&ms<1000)return '不到 1 秒'
  const seconds=Math.floor(ms/1000)
  return [Math.floor(seconds/3600)+' 小时',Math.floor(seconds/60)%60+' 分',seconds%60+' 秒']
    .filter(s=>!s.startsWith('0 ')).join(' ')||'0 秒'
}

function counts(row:WorkLedger){
  return <span className="work-counts">
    <span>检查 {row.checks_run} 次</span><span>复用 {row.checks_reused} 次</span><span>打包 {row.packages} 次</span>
    <span>结果未知 {row.unknown} 次</span><span>复核 {row.review_rounds} 轮</span>
  </span>
}

const modes: Record<string,string>={question:'问答',planning:'待拆分',material:'资料',fix:'修复',code:'开发'}

export function WorkWeek(){
  const {go,head}=useObserver()
  const [previous,setPrevious]=useState<number[]>([])
  const report=useQuery({kind:'work_week',to:previous.at(-1)},Math.floor(head.synced_at/60000))
  const totals=report?.totals
  const rows=report?.items??[]
  const over=rows.filter(row=>row.over_twice)
  return <div id="work-week">
    <Head icon="clock" title="工作周报"
      sub={report?stamp(report.from)+' 至 '+stamp(report.to-1):'正在核对工作回执'}
      extra={<div className="seg">
        <button disabled={!report} onClick={()=>report&&setPrevious([...previous,report.from])}>前一周</button>
        <button disabled={!previous.length} onClick={()=>setPrevious(previous.slice(0,-1))}>后一周</button>
      </div>}/>
    {totals&&!!rows.length&&<>
      <div className="work-summary">{rows.length} 件事 · 已回复 {totals.answered} 件 · 清单完成 {totals.completed} 件</div>
      <div className="kpis">
        {([['平均首次回复',totals.first_reply_ms],['平均清单完成',totals.completed_ms],
          ['成员累计',totals.member_ms],['累计排队',totals.queue_ms]] as const)
          .map(([label,value])=><div className="kpi" key={label}><small>{label}</small><b>{elapsed(value)}</b></div>)}
      </div>
      <div className="work-summary">{counts(totals)}</div>
      <p>按收件时间归周，包含子任务，统计至 {stamp(report.as_of)}。共享检查和安装包在合计中只算一次。</p>
    </>}
    <Section title="逐件用时" right={!!over.length&&<span className="over-twice">{over.length} 件超过同类两倍</span>}>
      {!!rows.length&&<p>以本周同类其他已完成委托的平均成员用时为准。</p>}
      <List rows={[...over,...rows.filter(r=>!r.over_twice)]} filter={r=>modes[r.mode]} text={r=>r.title}
        empty={report?'这周还没有新委托':'正在读取'} render={r=><button className="work-entry" key={r.task_id}
          onClick={()=>go({page:'task',task_id:r.task_id,goal_id:r.goal_id,group_id:'core'})}>
          <span><b>{r.title}</b> <small>{modes[r.mode]} · {stamp(r.started_at)}</small></span>
          {r.over_twice&&<strong className="over-twice">超过同类两倍 · 同类均值 {elapsed(r.peer_ms)}</strong>}
          <span className="work-counts"><span>成员累计 {elapsed(r.member_ms)}</span><span>排队 {elapsed(r.queue_ms)}</span></span>
          <span className="work-counts"><span>{r.first_reply_ms==null?'尚未回复':'首次回复 '+elapsed(r.first_reply_ms)}</span>
            <span>{r.completed_ms==null?'清单未完成':'清单完成 '+elapsed(r.completed_ms)}</span></span>
          <small>{counts(r)}</small>
        </button>}/>
    </Section>
  </div>
}
