import type { ReactNode } from 'react'
import type { Role } from '../api'
import type { NetEdge,NetGoal,NetGroup,MonitorTask,Network } from '../monitor-api'
import { roles } from './common'
import { goalColor,roleIcon } from './canvas'
import { color,Grow,List,Row } from './kit'
import { Icon,type IconName } from './icons'
import { groupName,goalName,isReleased,short,useObserver } from './observation'

export const columns=[
  ['pending','待接手','#e39a2d'],['claimed','已接手','#2b64fa'],['result','有结果','#7b5cff'],['verified','已验证','#1d9a62'],
] as const
export const roleOf=(code:string)=>roles[code as Role]??code
export const iconOf=(code:string)=>roleIcon[code as Role]??'user'
export const boardId=(id:string)=>'board:'+id
export const edgeId=(a:string,b:string)=>'link:'+JSON.stringify([a,b].sort())
export const goalHue=(goal:NetGoal,i:number)=>goalColor(goal.id,i)
export function look(g:NetGroup,index=0):[IconName,string]{
  if(g.id==='core')return ['spark',color.blue]
  if(isReleased(g))return ['broom','#8a9bb5']
  if(g.kind==='service')return ['inbox','#5f6f88']
  if(g.goal_id==='e0-self')return g.name.includes('验证')?['verify',color.violet]:['code','#d9558b']
  return index%3===0?['shield','#0f9f9a']:index%3===1?['loop','#7b5cff']:['box','#e39a2d']
}
export function stateOf(g:NetGroup){
  return isReleased(g)?'已释放':g.status==='暂时空闲'?'待命':g.status
}
export function board(n:Network,id:string) {
  return n.boards?.find(b=>b.goal_id===id)??{goal_id:id,posts:0,pending:0,claimed:0,result:0,verified:0}
}
export function BoardRow({goal:g,full}:{goal:NetGoal;full?:boolean}){
  const {network,go}=useObserver(),stats=board(network,g.id)
  const sub=columns.slice(0,full?4:2).map(([key,title])=>title+' '+stats[key]).join(' · ')
  return <Row icon="board" c="#e39a2d" label={full?'消息板 · '+stats.posts+' 帖':g.name}
    sub={stats.posts?(full?'':stats.posts+' 帖 · ')+sub:'还没有帖子'} badge={<span className="lk">展开</span>}
    onClick={()=>go({page:'board',goal_id:g.id,panel:true})}/>
}
export function TaskRow({task:t}:{task:MonitorTask}){
  const {go,network}=useObserver()
  return <button className="row" title={t.title+' · '+t.id} onClick={()=>go({page:'task',task_id:t.id,group_id:t.group_id,goal_id:t.goal_id,label:short(t.id)})}>
    <span className="idf">{short(t.id)}</span><Grow label={t.title} sub={[groupName(network,t.group_id),
      t.action_count!=null?'动作 '+t.action_count:null,t.receipt_count!=null?'回执 '+t.receipt_count:null].filter(Boolean).join(' · ')}/>
    <Badge state={t.status}/></button>
}
export function Badge({state}:{state:string}){
  const kind=/失败|拒|不通过|冲突/.test(state)?'err':/待|暂停|未|疑/.test(state)?'ask':
    /完成|验证|通过|采用|正常/.test(state)?'ok':/协作中|执行中|工作中|复核|已接/.test(state)?'acc':'wait'
  return <span className={'chip '+kind}>{state}</span>
}
export function LinkRow({edge:e}:{edge:NetEdge}){
  const {network,profile,go,period}=useObserver()
  const o=network.groups.find(g=>(g.id===e.source||g.id===e.target)&&!!g.goal_id)
  const title=[e.source,e.target].map(id=>id==='human'?profile.name:groupName(network,id)).join(' ⇄ ')
  return <Row icon="link" c="#5f84c4" label={title} sub={e.source==='human'?'对话在工作区':
    [o?goalName(network,o.goal_id):'',period.label,e.last_seq?'最近 #'+e.last_seq:null].filter(Boolean).join(' · ')}
    badge={<span className="pct">{e.count}</span>}
    onClick={()=>go({page:'edge',source:e.source,target:e.target,goal_id:o?.goal_id,label:title})}/>
}
export function Discuss({goal='',ids=[],children='讨论'}:{goal?:string;ids?:string[];children?:ReactNode}){
  const {report,disconnected}=useObserver()
  return <button className="ghost" disabled={!!disconnected} onClick={()=>window.monitor.toCore({
    goal_id:goal,references:ids.filter(Boolean),discuss:true}).catch(report)}><Icon name="chat" size={14}/>{children}</button>
}
export function OpenWork({goal='',message,children='在工作区打开'}:{goal?:string;message?:string;children?:ReactNode}){
  const {report}=useObserver()
  return <button className="ghost" onClick={()=>window.monitor.toCore({goal_id:goal,message_id:message}).catch(report)}>
    {children} <Icon name="ext" size={13}/></button>
}
export function EventLink({id,children}:{id?:string;children?:ReactNode}){
  const {go}=useObserver()
  return id?<button className="lk" title={id} onClick={()=>go({page:'log',event_id:id})}>{children??short(id)}</button>:null
}
export function TaskLink({id,goal,children}:{id?:string;goal?:string;children?:ReactNode}){
  const {go}=useObserver()
  return id?<button className="lk" title={id} onClick={()=>go({page:'task',goal_id:goal,task_id:id})}>{children??short(id)}</button>:null
}


export function GoalScope({page}:{page:'abilities'|'versions'|'groups'}){
  const {network,location:l,go}=useObserver()
  return <details className="goal-scope">
    <summary>查看范围 · {goalName(network,l.goal_id)}</summary>
    <Row label="全部目标" icon="layers" selected={l.goal_id==null} onClick={()=>go({page})}/>
    <List rows={network.goals} size={5} render={g=><Row key={g.id} label={g.name} icon="frame" selected={l.goal_id===g.id}
      sub={g.status} onClick={()=>go({page,goal_id:g.id,label:g.name})}/>}/>
  </details>
}
