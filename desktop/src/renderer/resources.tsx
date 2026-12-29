import { List } from './kit'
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
    <div className="rr h"><span>原任务</span><span>耗时</span><span>模型用量</span><span>花费</span><span>工具动作</span></div>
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
