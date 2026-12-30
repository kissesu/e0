import {useEffect,useState} from 'react'
import type { Attempt, Goal, View, WorkGroup } from '../api'
import {actions,isPast,explain,Feedback,locate,memberSuffix,pending,roles,stamp,Stop,useWorkspace} from './common'
import { Chip, Icon } from './icons'
import { jumpColor, color, Filter, Grow, Head, Row, Section } from './kit'
import { Story,type Step } from './story'
import { clientName } from './marks'
import { effortLabel,goalColor,groupLook,groupStatus } from './canvas'
import { ChangeEntry,Changes } from './activity'
import { SignalSummary } from './improvement'
import { Body,plainLine } from './body'
import { CardList,Details,Entry,useCardFilter } from './cards'
import { ActivityFeed,CardSettings,GroupActivity,RoleAvatar } from './turn-feed'

export const defaultWorkspaces=(view:View,id:string)=>(view.collaboration?.groups??[])
  .filter(g=>g.workspace&&g.goal_id===id&&g.kind==='work'&&g.status!=='released')
export const workFor=(view:View,id:string)=>[...view.tasks,...(view.collaboration?.assignments??[])]
  .filter(t=>t.goal_id===id).sort((a,b)=>b.updated_at-a.updated_at)
export function GoalStory({goal:g}:{goal:Goal}) {
  const {view,go,chat,profile,report}=useWorkspace()
  const steps:Step[]=[]
  if(g.origin_id)steps.push({icon:'chat',label:'原话 · '+profile.name+(g.origin_at?' · '+stamp(g.origin_at):''),text:plainLine(g.origin||g.origin_media||'原始消息'),
    onClick:()=>chat({goal_id:g.origin_conversation_id??'',message_id:g.origin_id})})
  steps.push({icon:'target',label:'目标 v'+g.goal_rev,text:plainLine(g.goal||g.name),
    onClick:()=>go('goal',g.id,undefined,'goal')})
  const task=workFor(view,g.id)[0]
  if(task)steps.push({icon:'route',c:color.teal,label:'负责 · '+(memberSuffix(task.group_id||'',task.member_id||'')||
    plainLine(view.collaboration?.groups.find(m=>m.id===task.group_id)?.name||'')||g.coordinator||'核心群'),text:plainLine(task.title),
    onClick:()=>go('task',g.id,task.id)})
  const a=view.artifacts.find(x=>x.goal_id===g.id)
  if(a)steps.push({icon:'doc',c:color.green,label:'结果 · '+a.status,text:plainLine(a.name),onClick:()=>go('artifacts',g.id,a.id)})
  else if(task?.progress)steps.push({icon:'pulse',label:'当前进展 · '+task.status,c:color.teal,text:plainLine(task.progress),
    onClick:()=>window.e0.openMonitor({task_id:task.id,goal_id:g.id}).catch(report)})
  const d=view.decisions.find(x=>x.goal_id===g.id&&pending(x.status))
  if(d)steps.push({icon:'flag',kind:'ask',label:'待决定',c:color.orange,text:plainLine(d.title),badge:<span className="chip ask">去对话</span>,
    onClick:()=>chat(locate(d))})
  return <Section title="来龙去脉" id="s-story" right={<button className="r" onClick={()=>window.e0.openMonitor({goal_id:g.id}).catch(report)}>看全部 <Icon name="ext" size={12}/></button>}>
    <Story steps={steps}/></Section>
}
export function TaskList({group}:{group?:string}) {
  const {view,go,route}=useWorkspace()
  const [filter,change]=useCardFilter('任务')
  const choice=Number(filter.kind),query=filter.query.trim().toLowerCase()
  const tasks=workFor(view,route.goal_id).filter(t=>!group||t.group_id===group)
    .sort((a,b)=>Number(a.status==='已完成')-Number(b.status==='已完成'))
  const filters=[tasks,tasks.filter(t=>t.status!=='已完成'),tasks.filter(t=>t.public),tasks.filter(t=>t.status==='已完成')]
  const matches=query?filters[choice].filter(t=>JSON.stringify(t).toLowerCase().includes(query)):filters[choice]
  const limit=5+filter.page*30
  return <Section title="任务" id="s-task">
    {!!tasks.length&&<div className="cf">{['全部','未完成','公开任务','已完成'].map((name,i)=>
      <button key={name} className={choice===i?'on':''} onClick={()=>change({kind:String(i)})}>{name}<small>{filters[i].length}</small></button>)}</div>}
    <Filter value={filter.query} set={query=>change({query})} placeholder="查找任务"/>
    {matches.slice(0,limit).map(t=>
      <button key={t.id} className="row" onClick={()=>go('task',t.goal_id,t.id)} title={plainLine(t.title)}>
        <Icon name="route"/><Grow label={plainLine(t.title)||'任务'} sub={[memberSuffix(t.group_id||'',t.member_id||''),plainLine(t.progress||'')].filter(Boolean).join(' · ')||undefined}/>
        <span className={'chip '+(t.status==='已完成'?'ok':/等|待/.test(t.status)?'ask':actions.has(t.status)?'acc':'wait')}>{t.status}</span></button>)}
    {!matches.length&&<div className="hint">{query?'没有找到符合条件的记录':'暂无任务'}</div>}
    {matches.length>limit?<button className="more2" onClick={()=>change({page:filter.page+1})}>
      再显示 {Math.min(30,matches.length-limit)} 条 · 共 {matches.length.toLocaleString('en-US')} 条</button>:
      filter.page>0&&<button className="more2" onClick={()=>change({page:0})}>收起</button>}
  </Section>
}

export function TaskCard() {
  const {view,goal,route,go,chat,report}=useWorkspace()
  const t=workFor(view,route.goal_id).find(t=>t.id===route.item)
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
    <Head icon="route" c={goalColor(t.goal_id)} title={plainLine(t.title)||'任务'} sub={<>
      <button {...jumpColor(goal?goalColor(goal.id):color.blue)} className="lk" onClick={()=>go(goal?'goal':'members',t.goal_id)}>{plainLine(goal?.name||'核心群')}</button>
      {group&&<> · <button {...jumpColor(groupLook(group)[1])} className="lk" onClick={()=>go('group',group.goal_id,group.id)}>{plainLine(group.name)}</button></>}</>}/>
    <Details values={{任务:t.id,群:t.group_id,来源:t.message_id}}/>
    <Section title="状态"><div className="row"><Chip state={t.status}/><span className="grow">
      <small>{t.public?'公开任务 · 接手只是登记，不排他':memberSuffix(t.group_id||'',t.member_id||'待接手')}</small></span></div>
      {t.progress&&<div className="quote"><Body text={t.progress} lines={3}/></div>}
      <div className="trio quad">{[['任务',1],['尝试',rows?.length??'未上报'],['模型回合',amount('turns')],['工具动作',amount('actions')]].map(([k,n])=>
        <div key={k}><small>{k}</small><b>{n}</b></div>)}</div><Feedback error={error}/></Section>
    {!!rows?.length&&<Section title="尝试"><CardList name="尝试" rows={rows} category={r=>memberSuffix(t.group_id||'',r.member_id)} render={r=>
      <div key={r.id}><Row icon="loop" label={status[r.state]||r.state} wrap
        sub={[stamp(r.created_at),memberSuffix(t.group_id||'',r.member_id),clientName(r.provider),r.model,effortLabel(r.effort)].filter(Boolean).join(' · ')}/>
        <Details values={{尝试:r.id}}/></div>}/>
      <p className="hint">模型说“完成”只代表这一轮有了结果。任务是否完成，看成果和原目标是否吻合。</p>
    </Section>}
    {t.message_id&&<button className="more2" onClick={()=>chat(locate(t))}>查看来源消息</button>}
    <div className="acts">
      <button className="btn" onClick={()=>window.e0.openMonitor({task_id:t.id,goal_id:t.goal_id}).catch(report)}>在团队中查看任务过程 <Icon name="ext" size={13}/></button>
      {!isPast(goal)&&<><button className="ghost vis" onClick={()=>chat({goal_id:t.goal_id,references:[t.id]})}>在对话里提</button>
      {actions.has(t.status)&&<button className="btn" onClick={()=>chat({goal_id:t.goal_id,task_id:t.id})}>一起处理</button>}
      <Stop task={t}/></>}
    </div>
    <Changes type="task" id={t.id}/>
  </>
}

export function GroupCard(){
  const {view,route,go,goal,chat,open}=useWorkspace()
  const groups=view.collaboration?.groups??[]
  const g=groups.find(g=>g.id===route.item&&g.goal_id===route.goal_id)
  if(!g)return <p className="hint">未找到群。</p>
  const [icon,c]=groupLook(g)
  const service=g.kind==='service',released=g.status==='released'
  const roster=view.collaboration?.roster.filter(m=>m.group_id===g.id)??[]
  const tasks=workFor(view,route.goal_id).filter(t=>t.group_id===g.id)
  const current=tasks.find(t=>actions.has(t.status))??tasks[0]
  const model=tasks.find(t=>t.provider)
  const percent=g.total?Math.round(g.done/g.total*100):undefined
  const status:Record<string,string>={active:'可接手',disabled:'已停用',paused:'已暂停'}
  const rows=view.collaboration?.now?.filter(m=>m.group_id===g.id)??[]
  const name=plainLine(g.name)||'工作群'
  const client=model?.provider?clientName(model.provider):'未上报'
  const modelName=model?.model||(model?'自动选型':'未上报')
  const creator=g.creator==='core'?'核心群':plainLine(groups.find(m=>m.id===g.creator)?.name||'')||'未记录'
  const network=<NetworkLink group_id={g.id} goal_id={g.goal_id}/>
  const query={goal_id:g.goal_id,group_id:g.id}
  if(route.section==='release')return <Release g={g}/>
  if(route.section)return <>
    <Head icon={icon} c={c} title={name} sub={groupStatus(g)+' · '+(service?'服务群':'工作群')}/>
    {route.section==='discussion'&&<Section title="群内交流" id="s-discussion"><ActivityFeed query={query} card="list"/></Section>}
    {route.section==='mission'&&<>
      <Section title="使命"><Body text={g.mission} lines={3}/></Section>
      {g.exit_when&&<Section title="完成条件"><Body text={g.exit_when} lines={3}/></Section>}
      {service&&<Section title="边界"><p className="quote">汇总各处报告的问题类型、相关记录、影响次数和复现步骤，不读取目标资料。</p></Section>}
      <Section title="建立记录">
        <div className="kv"><span>创建方</span><b>{creator}</b><span>建立时间</span><span>{stamp(g.created_at)}</span>
          <span>存续</span><span>{service?'长期存在，不属于任何目标':g.temporary?'临时群':'长期群'}</span></div>
        <Details values={{群:g.id,创建方:g.creator,目标:g.goal_id}}/>
      </Section>
    </>}
    {route.section==='roster'&&<Section title="成员" count={roster.length} id="s-members">
      <CardList name="成员" rows={roster} category={m=>roles[m.role]} text={m=>[m.name,roles[m.role],m.id,status[m.status]].join(' ')}
        render={m=>{
          const activity=rows.find(r=>r.member_id===m.id)
          return <Row key={m.id} lead={<RoleAvatar id={m.id}/>} label={(plainLine(m.name)||roles[m.role])+' · '+memberSuffix(g.id,m.id)}
            wrap sub={activity?plainLine(activity.action):roles[m.role]} onClick={released?undefined:()=>go('member',g.goal_id,m.id)}
            badge={<Chip state={activity?activity.state==='working'?'工作中':'等待资源':status[m.status]||m.status}/>}/>
        }}/>
    </Section>}
    {route.section==='model'&&<Section title="客户端与模型" id="s-model">
      <div className="kv"><span>客户端</span><b>{client}</b>
        <span>模型</span><button className="lk mono" onClick={()=>open('usage',model?.model?model.provider+'|'+model.model:'')}>{modelName}</button>
        <span>{model?.effort==='persistent'?'工作方式':'思考深度'}</span><b>{model?.effort?effortLabel(model.effort):'未上报'}</b></div>
      <small>按任务快照显示 · 创建方为{creator}</small>
    </Section>}
    {route.section==='tasks'&&<>
      <Section title="当前任务"><b>{current?plainLine(current.title):groupStatus(g)}</b>
        {percent!=null&&<div className="bar" style={{color:c}}><i style={{width:percent+'%'}}/></div>}
        <small>{groupStatus(g)} · {g.done} / {g.total} 项完成</small>
      </Section>
      <TaskList group={g.id}/>
    </>}
    {route.section==='changes'&&<Changes type="group" id={g.id}/>}
    {network}
  </>
  return <div className="card-summary">
    <Head icon={icon} c={c} title={<span title={name}>{name}</span>} extra={<Chip state={groupStatus(g)}/>}
      sub={service?'服务群 · 不属于任何目标 · 长期存在':<>
        <button {...jumpColor(goalColor(g.goal_id))} className="lk" title={plainLine(goal?.name||'所属目标')} onClick={()=>go('goal',g.goal_id)}>{plainLine(goal?.name||'所属目标')}</button>
        {' · '+(g.temporary?'临时':'长期')+'群 · '+roster.length+' 名成员'}</>}/>
    {released?<><div className="card-menu"><Entry id="s-release" icon="archive" label="释放记录" section="release"
      value={g.released_at!=null?stamp(g.released_at):'释放时间未记录'}/></div>
    <Section title={<button onClick={()=>go('group',g.goal_id,g.id,'discussion')}>群内交流</button>} id="s-discussion"
      right={<button className="r" onClick={()=>go('group',g.goal_id,g.id,'discussion')}>查看全部 <Icon name="right" size={12}/></button>}>
      <ActivityFeed query={query} card="summary"/>
    </Section></>:<GroupActivity id={g.id}/> }
    <CardSettings>
      <Entry id="s-mission" icon="flag" label="使命" value={plainLine(g.mission)||'查看使命'} section="mission"/>
      {!service&&<Entry id="s-task" icon="route" label="任务" value={[current&&plainLine(current.title),g.done+'/'+g.total+' 项完成'].filter(Boolean).join(' · ')} section="tasks"/>}
      <Entry id="s-members" icon="users" label="成员" value={roster.length} section="roster"/>
      {!service&&<Entry id="s-model" icon="cpu" label="客户端与模型" value={model?[client,modelName,model.effort&&effortLabel(model.effort)].filter(Boolean).join(' · '):'未上报'} section="model"/>}
      <ChangeEntry type="group" id={g.id}/>
    </CardSettings>
    {service&&g.id==='problems'&&<SignalSummary/>}
    <div className="acts">{network}
      {!isPast(goal)&&<button className="ghost vis" onClick={()=>chat({goal_id:g.goal_id,references:[g.id]})}>在对话里提</button>}
    </div>
  </div>
}

function NetworkLink({goal_id,group_id}:{goal_id:string;group_id?:string}){
  const {report,view}=useWorkspace()
  const group=view.collaboration?.groups.find(g=>g.id===group_id)
  const target=group?groupLook(group)[1]:group_id==='core'?color.blue:goal_id?goalColor(goal_id):undefined
  return <button className="btn" {...jumpColor(target)} onClick={()=>window.e0.openMonitor({goal_id,group_id}).catch(report)}>
    在团队中查看 <Icon name="ext" size={12}/>
  </button>
}

export function Exchange(){
  const {view,route}=useWorkspace()
  const link=view.collaboration?.links?.find(m=>JSON.stringify([m.source,m.target])===route.item)
  if(!link)return <p className="hint">未找到这组往来。</p>
  const name=(id:string)=>id==='core'?'核心群':plainLine(view.collaboration?.groups.find(g=>g.id===id)?.name||'群')
  const {source,target}=link
  return <>
    <Head icon="swap" title="群间交流" sub={name(source)+' ⇄ '+name(target)}/>
    <Section title="原消息" count={link.count}>
      <ActivityFeed query={{goal_id:route.goal_id,pair:[source,target]}} card="list"/>
    </Section>
    <NetworkLink goal_id={route.goal_id} group_id={source==='core'?target:source}/>
  </>
}

function phases(g:WorkGroup){
  return [['交付',g.delivered_at],['留存',g.retained_at],['释放',g.released_at],['核对',g.verified_at]] as const
}
function Release({g}:{g:WorkGroup}){
  const {go}=useWorkspace()
  return <>
    <Head icon="archive" c={color.gray} title="释放记录" sub={<button {...jumpColor(groupLook(g)[1])} className="lk" onClick={()=>go('group',g.goal_id,g.id)}>{plainLine(g.name)}</button>}/>
    <Section title="使命">
      <Body text={g.mission} lines={3}/>
      {g.release_reason&&<><div className="uh">释放原因</div><Body text={g.release_reason} lines={3}/></>}
    </Section>
    <Section title="交付 → 留存 → 释放 → 核对">
      {phases(g).map(([step,at])=><Row key={step} label={step}
        icon={at!=null?'check':'minus'} c={at!=null?color.green:color.gray}
        badge={<small>{at!=null?stamp(at):'未记录'}</small>}/>)}
      {g.cleanup_at!=null&&<p className="hint">开始清理于 {stamp(g.cleanup_at)}</p>}
      {g.released_at==null&&<p className="hint">释放时间未记录</p>}
      <Details values={{群:g.id,目标:g.goal_id}}/>
    </Section>
    <div className="acts">
      <button className="ghost vis" {...jumpColor(groupLook(g)[1])} onClick={()=>go('group',g.goal_id,g.id)}>查看群</button>
      <NetworkLink group_id={g.id} goal_id={g.goal_id}/>
    </div>
  </>
}
export function GoalGroups(){
  const {view,goal:g,go}=useWorkspace()
  if(!g)return <p className="hint">未找到目标。</p>
  const all=view.collaboration?.groups.filter(m=>m.goal_id===g.id&&m.kind==='work')??[]
  const live=all.filter(m=>m.status!=='released')
  const past=all.filter(m=>m.status==='released').sort((a,b)=>(b.released_at??0)-(a.released_at??0))
  const row=(m:WorkGroup)=>{
    const released=m.status==='released'
    const label=plainLine(m.name),mission=plainLine(m.mission)
    return <button key={m.id} className="group-record" {...jumpColor(groupLook(m)[1])} onClick={()=>go('group',g.id,m.id,released?'release':undefined)}>
      <span><b title={label}>{label}</b><small>{released?(m.released_at!=null?stamp(m.released_at):'释放时间未记录'):groupStatus(m)}</small></span>
      <span title={mission}>{mission}</span>
      <small className="steps">{phases(m).map(([name,at],i)=><span key={name}>{i>0&&' → '}
        <span className={at!=null?'recorded':''} title={at!=null?stamp(at):'未记录'}>{name}</span></span>)}</small>
      <Icon name="right" size={14}/>
    </button>
  }
  return <>
    <Head title="目标下的群" icon="users" c={goalColor(g.id)} sub={plainLine(g.name)}/>
    <div id="s-groups" className="sec">
      <CardList name="群" rows={[...live,...past]} size={12} category={groupStatus} empty="由核心群直接推进"
        text={m=>[m.name,m.mission,groupStatus(m),m.released_at&&stamp(m.released_at)].join(' ')}
        render={row} group={(rows,render)=>{
          const active=rows.filter(m=>m.status!=='released'),released=rows.filter(m=>m.status==='released')
          return <>
            {!!active.length&&<Section title="在做" count={live.length}>{active.map(render)}</Section>}
            {!!released.length&&<Section title="已释放" count={past.length}>{released.map(render)}</Section>}
          </>
        }}/>
    </div>
    <NetworkLink goal_id={g.id}/>
  </>
}
