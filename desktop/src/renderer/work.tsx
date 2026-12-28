import {useEffect,useState} from 'react'
import type { Attempt, Goal, View } from '../api'
import {actions,isPast,explain,Feedback,locate,pending,stamp,Stop,useWorkspace} from './common'
import { Chip, Icon } from './icons'
import { color, Grow, Head, List, Row, Section } from './kit'
import { Story,type Step } from './story'
import { clientName } from './marks'
import { effortLabel,goalColor,groupLook,groupStatus } from './canvas'
import { Changes } from './activity'
import { SignalSummary } from './improvement'

export const defaultWorkspaces=(view:View)=>(view.collaboration?.groups??[])
  .filter(g=>g.workspace&&g.goal_id===view.goal_id&&g.kind==='work'&&g.status!=='released')
export const workFor=(view:View)=>[...view.tasks,...(view.collaboration?.assignments??[])]
  .filter(t=>t.goal_id===view.goal_id).sort((a,b)=>b.updated_at-a.updated_at)
export function GoalStory({goal:g}:{goal:Goal}) {
  const {view,go,chat,profile,report}=useWorkspace()
  const steps:Step[]=[]
  if(g.origin_id)steps.push({icon:'chat',label:'原话 · '+profile.name+(g.origin_at?' · '+stamp(g.origin_at):''),text:g.origin||g.origin_media,
    onClick:()=>chat({goal_id:'',message_id:g.origin_id})})
  steps.push({icon:'target',label:'目标 v'+g.goal_rev,text:g.goal||g.name,
    onClick:()=>document.getElementById('s-goal')?.scrollIntoView({block:'nearest'})})
  const task=workFor(view)[0]
  if(task)steps.push({icon:'route',c:color.teal,label:'负责 · '+(task.member_id||task.group_id||g.coordinator),text:task.title,
    onClick:()=>go('task',g.id,task.id)})
  const a=view.artifacts.find(x=>x.goal_id===g.id)
  if(a)steps.push({icon:'doc',c:color.green,label:'结果 · '+a.status,text:a.name,onClick:()=>go('artifacts',g.id,a.id)})
  else if(task?.progress)steps.push({icon:'pulse',label:'当前进展 · '+task.status,c:color.teal,text:task.progress,
    onClick:()=>window.e0.openMonitor({task_id:task.id,goal_id:g.id}).catch(report)})
  const d=view.decisions.find(x=>x.goal_id===g.id&&pending(x.status))
  if(d)steps.push({icon:'flag',kind:'ask',label:'待决定',c:color.orange,text:d.title,badge:<span className="chip ask">去对话</span>,
    onClick:()=>chat(locate(d))})
  return <Section title="来龙去脉" id="s-story" right={<button className="r" onClick={()=>window.e0.openMonitor({goal_id:g.id}).catch(report)}>看全部 <Icon name="ext" size={12}/></button>}>
    <Story steps={steps}/></Section>
}
export function TaskList({group}:{group?:string}) {
  const {view,go}=useWorkspace()
  const [choice,select]=useState(0)
  const tasks=workFor(view).filter(t=>!group||t.group_id===group)
  const filters=[tasks,tasks.filter(t=>t.status!=='已完成'),tasks.filter(t=>t.public),tasks.filter(t=>t.status==='已完成')]
  return <Section title="任务" id="s-task">
    {!!tasks.length&&<div className="cf">{['全部','未完成','公开任务','已完成'].map((name,i)=>
      <button key={name} className={choice===i?'on':''} onClick={()=>select(i)}>{name}<small>{filters[i].length}</small></button>)}</div>}
    <List incremental key={choice} rows={filters[choice]} size={5} placeholder="查找任务" empty="暂无任务" render={t=>
      <button key={t.id} className="row" onClick={()=>go('task',t.goal_id,t.id)} title={t.id}>
        <span className="idf">{t.id.slice(-6)}</span><Grow label={t.title} sub={[t.member_id,t.progress].filter(Boolean).join(' · ')||undefined}/>
        <span className={'chip '+(t.status==='已完成'?'ok':/等|待/.test(t.status)?'ask':actions.has(t.status)?'acc':'wait')}>{t.status}</span></button>}/>
  </Section>
}

export function TaskCard() {
  const {view,goal,route,go,chat,report}=useWorkspace()
  const t=workFor(view).find(t=>t.id===route.item)
  const [rows,set]=useState<Attempt[]>()
  const [error,issue]=useState('')
  useEffect(()=>{
    if(!t)return
    let live=true
    window.e0.attempts(t.id,t.goal_id).then(a=>{if(live){set(a);issue('')}}).catch(e=>{if(live)issue(explain(e))})
    return ()=>{live=false}
  },[t?.id,t?.updated_at,view.cursor])
  if(!t)return <p className="hint">当前范围没有这项任务。</p>
  const group=view.collaboration?.groups.find(g=>g.id===t.group_id)
  const status:Record<string,string>={accepted:'已受理',started:'已开始',done:'已完成',completed:'已完成',running:'执行中',
    failed:'失败',sent:'已发送',claimed:'已认领',stopped:'已停止',finished:'已结束',unknown:'未核清'}
  const amount=(key:'actions'|'turns')=>rows?.reduce((n,r)=>n+r[key],0)??'未上报'
  return <>
    <Head icon="route" c={goalColor(t.goal_id)} title={t.title} sub={<>
      <span className="idf">{t.id}</span> · <button className="lk" onClick={()=>go(goal?'goal':'members',t.goal_id)}>
        {goal?.name||'核心群'}</button>
      {group&&<> · <button className="lk" onClick={()=>go('group',group.goal_id,group.id)}>{group.name}</button></>}</>}/>
    <Section title="状态"><div className="row"><Chip state={t.status}/><span className="grow">
      <small>{t.public?'公开任务 · 接手只是登记，不排他':t.member_id||'待接手'}</small></span></div>
      {t.progress&&<p className="quote">{t.progress}</p>}
      <div className="trio quad">{[['任务',1],['尝试',rows?.length??'未上报'],['模型回合',amount('turns')],['工具动作',amount('actions')]].map(([k,n])=>
        <div key={k}><small>{k}</small><b>{n}</b></div>)}</div><Feedback error={error}/></Section>
    {!!rows?.length&&<Section title="尝试"><List rows={rows} filter={r=>r.member_id} render={r=>
      <Row key={r.id} icon="loop" label={status[r.state]||r.state} title={r.id} wrap
        sub={[stamp(r.created_at),r.member_id,clientName(r.provider),r.model,r.effort].filter(Boolean).join(' · ')}
        badge={<span className="idf">{r.id.slice(-6)}</span>}/>}/>
      <p className="hint">模型说“完成”只代表这一轮有了结果。任务是否完成，看成果和原目标是否吻合。</p>
    </Section>}
    {t.message_id&&<button className="more2" onClick={()=>chat(locate(t))}>查看来源消息</button>}
    <div className="acts">
      <button className="btn" onClick={()=>window.e0.openMonitor({task_id:t.id,goal_id:t.goal_id}).catch(report)}>在协作网络里看来龙去脉 <Icon name="ext" size={13}/></button>
      {!isPast(goal)&&<><button className="ghost vis" onClick={()=>chat({goal_id:t.goal_id,references:[t.id]})}>在对话里提</button>
      {actions.has(t.status)&&<button className="btn" onClick={()=>chat({goal_id:t.goal_id,task_id:t.id})}>一起处理</button>}
      <Stop task={t}/></>}
    </div>
    <Changes type="task" id={t.id}/>
  </>
}

export function GroupCard() {
  const {view,route,go,goal,chat,open,report}=useWorkspace()
  const groups=view.collaboration?.groups??[]
  const g=groups.find(g=>g.id===route.item)
  if(!g)return <p className="hint">未找到群。</p>
  const [icon,c]=groupLook(g)
  const service=g.kind==='service'
  const roster=view.collaboration?.roster.filter(m=>m.group_id===g.id)??[]
  const tasks=workFor(view).filter(t=>t.group_id===g.id)
  const current=tasks.find(t=>actions.has(t.status))??tasks[0]
  const model=tasks.find(t=>t.provider)
  const percent=g.total?Math.round(g.done/g.total*100):undefined
  const status:Record<string,string>={active:'可接手',disabled:'已停用',paused:'已暂停'}
  return <>
    <Head icon={icon} c={c} title={g.name} sub={service?'服务群 · 不属于任何目标 · 长期存在':<>
      <button className="lk" onClick={()=>go('goal',g.goal_id)}>{goal?.name||g.goal_id}</button> · 工作群 · {g.temporary?'临时':'长期'} · {roster.length} 名成员</>}/>
    <Section title="使命"><p className="quote">{g.mission}</p>
      {g.exit_when&&<small>完成条件为{g.exit_when}</small>}</Section>
    {service?<><Section title="边界">
      <p className="quote">汇总各处报告的问题类型、相关记录、影响次数和复现步骤，不读取目标资料。</p>
      </Section>{g.id==='problems'&&<SignalSummary/>}</>:
      <Section title="当前任务" id="s-task"><b>{current?.title||groupStatus(g)}</b>
        {percent!=null&&<div className="bar" style={{color:c}}><i style={{width:percent+'%'}}/></div>}
        <small>{groupStatus(g)} · {g.done} / {g.total} 项完成</small></Section>}
    <Section title="成员"><div className="tags" style={{margin:0}}>
      {roster.map(m=><span className="chip" key={m.id}>{m.name||m.role} {m.id} · {status[m.status]||m.status}</span>)}</div>
    </Section>
    {!service&&<>
      <Section title="客户端与模型"><div className="kv"><span>客户端</span><b>{model?.provider?clientName(model.provider):'未上报'}</b>
        <span>模型</span><button className="lk mono" onClick={()=>open('usage',model?.model?model.provider+'|'+model.model:'')}>{model?.model||(model?'自动选型':'未上报')}</button>
        <span>{model?.effort==='persistent'?'工作方式':'思考深度'}</span><b>{model?.effort?effortLabel(model.effort)+' · '+model.effort:'未上报'}</b></div>
        <small>按任务快照显示 · 创建方为{g.creator==='core'?'核心群':groups.find(m=>m.id===g.creator)?.name||g.creator}</small></Section>
      {!!tasks.length&&<TaskList group={g.id}/>}
    </>}
    <div className="acts">
      <button className="btn" onClick={()=>window.e0.openMonitor({group_id:g.id,goal_id:g.goal_id}).catch(report)}>在协作网络里查看 <Icon name="ext" size={12}/></button>
      {!isPast(view.goals.find(m=>m.id===g.goal_id))&&<button className="ghost vis" onClick={()=>chat({goal_id:g.goal_id,references:[g.id]})}>在对话里提</button>}
    </div>
    <Changes type="group" id={g.id}/>
  </>
}
