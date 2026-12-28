import { List } from './kit'
import { goalName,short,useObserver,useQuery } from './observation'

const compact=new Intl.NumberFormat('en-US',{notation:'compact',maximumFractionDigits:2})
const dollars=(usd:number)=>usd>0&&usd<.01?'<$0.01':'$'+usd.toFixed(2)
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
  const billable=rows.filter(r=>!r.subscription)
  const reported=billable.filter(r=>r.usd!=null)
  const missing=billable.length-reported.length
  const total=reported.reduce((sum,r)=>sum+r.usd!,0)
  return <>
    <div className="rr h"><span>原任务</span><span>耗时</span><span>模型用量</span><span>花费</span><span>工具动作</span></div>
    <List rows={rows} empty={data?'这段时间还没有任务':'正在核对任务用量'} filter={t=>goalName(network,t.goal_id)}
      render={r=><button className="rr" key={r.id} title={r.title+' · '+r.id}
        onClick={()=>go({page:'task',task_id:r.id,goal_id:r.goal_id,group_id:r.group_id})}>
        <span className="nm"><b>{short(r.id)} {r.title}</b><small>{goalName(network,r.goal_id)} · 人工 {
          [r.corrections?r.corrections+' 次纠正':'',r.answered?r.answered+' 次决定':'',r.pending?'待决定 '+r.pending:''].filter(Boolean).join(' · ')||'无'}</small></span>
        <span>{duration(r.elapsed)}{!!r.waiting&&<small className="tw">等待资源</small>}</span>
        <span>{r.tokens==null?<span className="na">未上报</span>:compact.format(r.tokens)}</span>
        <span>{r.subscription?'订阅内':r.usd==null?<span className="na">未上报</span>:dollars(r.usd)}</span>
        <span>{r.actions} 次</span></button>}/>
    <div className="rr"><span className="nm"><b>监控自身</b><small>读取与图形计算 · 不调用模型</small></span><span>持续</span>
      <span>—</span><span>$0.00</span><span>CPU {client?.cpu==null?'未上报':client.cpu.toFixed(1)+'%'}</span></div>
    <div className="rr f"><span className="nm"><b>已上报合计</b><small>{missing?
      missing+' 项花费未计全，未计入合计':'订阅内不折算花费'}</small></span><span/><span/><span>{reported.length?dollars(total):rows.length&&!billable.length?'订阅内':'未上报'}</span><span/></div>
    <div className="ufoot"><span>一次任务的多次重试合并计入该任务</span><span>按模型标准单价或费用回执估算</span></div>
  </>
}
