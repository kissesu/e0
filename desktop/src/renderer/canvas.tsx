import { useEffect, useState } from 'react'
import type { Goal, Role, View, WorkGroup } from '../api'
import { actions, memberSuffix, pending, roles, useWorkspace } from './common'
import { Icon, type IconName } from './icons'
import { memberColor, color, Tile, vars } from './kit'
import { Face } from './profile'
import { clientName, goalColor, groupLook as look } from './marks'
import { LiveLine, memberTone, NodeHeader, Scene, type Delivery, type Frame, type Link, type NodeCard } from './scene'
import { messageHint, pair } from './traffic'
import { plainLine, plainSummary } from './body'

export const roleIcon: Record<Role, IconName>={co:'route',re:'search',en:'code',ve:'shieldok',ch:'scan'}
export const effortLabel=(v:string)=>({none:'不启用',minimal:'极低',low:'低',medium:'中',high:'高',xhigh:'极高',max:'最大推理',ultra:'超强推理',persistent:'持续工作',auto:'自动',default:'原生默认'} as Record<string,string>)[v]??v
export { goalColor } from './marks'
export const groupLook=(g:WorkGroup)=>look(g,g.status==='released')
export function goalStatus(g:Goal,view:View) {
  if(g.status==='人工暂停')return '已暂停'
  if(g.status==='已终止'||g.status==='已完成')return g.status
  if(g.id==='e0-self'&&!view.approval?.policies.source.value.directory)return '未指定目录'
  if(view.decisions.some(d=>d.goal_id===g.id&&pending(d.status)))return '待决定'
  return g.status
}
export function groupStatus(g:WorkGroup) {
  if(g.status==='released')return '已释放'
  if(g.status==='paused')return '已暂停'
  return g.active?'协作中':g.waiting?'等待资源':g.total&&g.total===g.done?'已完成':'待命'
}

function CoreNode() {
  const {view,pick,profile}=useWorkspace()
  const members=view.members.filter(m=>m.status!=='已停用')
  const rows=view.collaboration?.now?.filter(m=>m.group_id==='core')
  const working=members.filter(m=>memberTone(rows,m.id,m.status)==='on').length
  const owners=members.filter(m=>m.role==='co')
  const {provider,effort,model}=view.model
  const active=view.goal_state?.overview??[]
  return <>
    <NodeHeader icon="hub" solid title="核心群" sub={(profile.name?'唯一与'+profile.name+'直接对话':'唯一直接对话的群')+' · '+members.length+' 名成员'}
      badge={<span className={'st '+(working?'live':'wait')}>{working?working+' 人在工作':'待命'}</span>}/>
    <LiveLine rows={rows}/>
    <div className="roster">{members.map(m=><button key={m.id} data-role={m.role} style={vars({'--person':memberColor(m.role,m.id)})} className={'mt '+memberTone(rows,m.id,m.status)}
      aria-label={roles[m.role]+' '+m.id} data-label={roles[m.role]+' '+m.id}
      data-hint={plainLine(rows?.find(r=>r.member_id===m.id)?.action??(rows?'待命':m.status))}
      onClick={()=>pick('member',undefined,m.id)}><Icon name={roleIcon[m.role]} size={13}/>
      {roles[m.role].slice(0,2)}{m.role==='ch'||m.role==='co'&&owners.length>1?' '+m.id.split('-').at(-1):''}</button>)}</div>
    <div className="cline"><Icon name="route" size={13}/><span>
      {owners.length>1?owners.length+' 名协调者':'协调者 '+(owners[0]?.id??'待安排')} 分管 {active.length} 个目标</span>
      <span>·</span><span>{clientName(provider)} · {model||'自动选型'} · {effortLabel(effort)}</span></div>
  </>
}

function ServiceNode({group:g}:{group:WorkGroup}) {
  const {view}=useWorkspace()
  const counts=view.collaboration?.signals
  return <>
    <NodeHeader icon="inbox" c="#5f6f88" title={plainLine(g.name)||'服务群'} sub="汇总各处的问题，不读取目标资料" badge={<span className="st wait">服务群</span>}/>
    <LiveLine rows={view.collaboration?.now?.filter(m=>m.group_id===g.id)}/>
    <div className="nf"><span>{counts&&g.id==='problems'?'今日 '+counts.today+' 条信号'+(counts.clusters?' · 共 '+counts.clusters+' 个问题':''):plainLine(g.mission||'')}</span></div>
  </>
}
function GoalNode({goal:g,c}:{goal:Goal;c:string}) {
  const {view}=useWorkspace()
  const preset=g.id==='e0-self'
  const dir=view.approval?.policies.source.value.directory
  const status=goalStatus(g,view)
  const task=view.tasks.find(t=>t.goal_id===g.id&&actions.has(t.status))
  const progress=g.progress&&!/^(已完成|推进中|已暂停|待决定|进行中)$/.test(g.progress.trim())?g.progress:g.goal
  return <>
    <NodeHeader icon={preset?'folder':'target'} c={c} title={preset?'源码目录':plainLine(task?.title||'')||'目标与授权'}
      sub={preset?(dir||'指定后才能改进 e0'):plainSummary(progress||'')} mono={preset&&!!dir}
      badge={<span className={'st '+(preset&&dir?'':'wait')}>{preset?(dir?'已指定':'未指定'):status}</span>}/>
    <div className="nf">{preset&&!dir?<span className="tag" style={vars({'--tc':c})}><Icon name="plus" size={12}/>指定目录</span>
      :<span>{preset?'按运行版本导出工作副本':(g.coordinator||'核心群')+' · 目标 v'+g.goal_rev}</span>}</div>
  </>
}

function GroupNode({group:g,paused}:{group:WorkGroup;paused:boolean}) {
  const {view,go}=useWorkspace()
  const [icon,c]=groupLook(g)
  const members=view.collaboration?.roster.filter(m=>m.group_id===g.id&&m.status!=='disabled')??[]
  const rows=view.collaboration?.now?.filter(m=>m.group_id===g.id)
  const status=paused?'暂停':groupStatus(g)
  const percent=g.total?Math.round(g.done/g.total*100):undefined
  const run=view.improvement?.runs.find(r=>r.fix_group===g.id||r.check_group===g.id)
  return <>
    <NodeHeader icon={icon} c={c} title={plainLine(g.name)||'工作群'} sub={plainSummary(g.mission||'')} badge={status==='协作中'&&percent!=null?
      <span className="st" title="已完成的任务占比">{percent}%</span>:<span className="st wait">{status}</span>}/>
    <LiveLine rows={rows}/>
    <div className={'pb'+(status==='协作中'?' run':'')} title={g.done+' / '+g.total+' 项任务已完成'}>
      <i style={{width:(percent??0)+'%'}}/></div>
    <div className="nf"><span>{members.length} 名成员</span><span className="sp"/>
      {run?<button className="tag vio" onClick={()=>go('run',g.goal_id,run.id)}>
        <Icon name="layers"/>{run.check_group===g.id?'独立复跑':'查看修复'}</button>:
        <span className="tag">{g.total>0&&<Icon name={g.done===g.total?'check':'dot'}/>}{g.total?g.done+' / '+g.total+' 项':'等待安排'}</span>}
    </div>
    <div className="more"><div><div className="mrow">{members.map(m=>
      <span key={m.id} data-role={m.role} style={vars({'--person':memberColor(m.role,m.id)})} className={'tag '+memberTone(rows,m.id,m.status)} data-label={m.name+' · '+memberSuffix(g.id,m.id)}
        data-hint={plainLine(rows?.find(r=>r.member_id===m.id)?.action??(m.status==='paused'?'已暂停':'待命'))}>
        <Icon name={roleIcon[m.role]} size={12}/>{roles[m.role].slice(0,2)} {memberSuffix(g.id,m.id)}</span>)}</div></div></div>
  </>
}

// 总对话直接用到达事件。群与核心群之间用最新消息序号，其他工作群之间保持原图无连线。
function useDeliveries(){
  const [items,set]=useState<Delivery[]>([])
  useEffect(()=>window.e0.subscribe(({kind,seq,member_id,data})=>{
    if(document.hidden)return
    const [source,target]=kind==='message.received'?['me','core']:
      kind==='message.delivered'&&member_id&&member_id!=='host'?['core','me']:
      kind==='group.message'&&data.from_group!=='core'&&data.to_group!=='core'?[data.from_group,data.to_group]:[]
    if(source&&target&&source!==target)set(previous=>[...previous.slice(-11),{seq,source,target}])
  }),[])
  return items
}

export function WorkspaceScene({zoomed}:{zoomed?:string}) {
  const {view,route,pick,go,profile,chat,zoom}=useWorkspace()
  const deliveries=useDeliveries()
  const groups=view.collaboration?.groups??[]
  const services=groups.filter(g=>g.kind==='service'&&g.status!=='released')
  const goals=view.goals.filter(g=>g.id===zoomed||g.id===route.goal_id||!['已终止','已完成'].includes(g.status))
  const nodes:NodeCard[]=[
    {id:'me',button:true,cls:'me',name:(profile.name?profile.name+' · ':'')+'称呼与个人',c:color.ink,
      pick:()=>pick('personal'),content:<><Face profile={profile} size="lg"/><b title={profile.name}>{profile.name||'…'}</b></>},
    {id:'core',cls:'core',name:'核心群',c:color.blue,pick:()=>pick('members'),content:<CoreNode/>},
  ]
  const links:Link[]=[{id:pair('me','core'),a:'me',b:'core',name:'与核心群的对话',c:color.blue,pick:()=>chat({goal_id:view.goal_id}),
    busy:view.collaboration?.now?.some(m=>m.group_id==='core'&&m.state==='working')??view.tasks.some(t=>t.status==='执行中'&&!t.goal_id)}]
  const frames:Frame[]=[]
  const visible=goals.slice(0,9)
  for(const g of goals)if(!visible.includes(g)&&[zoomed,route.goal_id,'e0-self'].includes(g.id))visible.push(g)
  const messages=new Map(view.collaboration?.links?.map(m=>[pair(m.source,m.target),m]))
  for(const g of visible){
    const rows=groups.filter(m=>m.kind==='work'&&m.goal_id===g.id)
    const active=rows.filter(m=>m.status!=='released')
    const preset=g.id==='e0-self',paused=g.status==='人工暂停',c=goalColor(g.id)
    const focus=()=>zoom(g.id),grant=()=>pick('grant',g.id)
    const shown=active.slice(0,6)
    const chosen=active.find(m=>route.page==='group'&&m.id===route.item)
    if(chosen&&!shown.includes(chosen))shown[shown.length-1]=chosen
    const cards:NodeCard[]=shown.map(group=>{
      return {id:group.id,cls:'grp'+(paused?' paused':''),c:groupLook(group)[1],name:plainLine(group.name)||'工作群',hint:plainSummary(group.mission),
        pick:()=>pick('group',g.id,group.id),zoom:focus,content:<GroupNode group={group} paused={paused}/>}
    })
    if(!cards.length)cards.push({id:'scope:'+g.id,cls:'grp',c,name:preset?'源码目录':'目标与授权',pick:grant,zoom:focus,
      content:<GoalNode goal={g} c={c}/>})
    const name=preset?'改进 e0':plainLine(g.name)||'目标'
    frames.push({id:g.id,c,name,cls:(preset?'preset ':'')+(paused?'paused':''),cards,columns:cards.length>=3||cards.length===2&&visible.length<=2?2:1,
      pick:()=>pick('goal',g.id),zoom:focus,released:rows.length-active.length,showGroups:()=>go('goalGroups',g.id),
      source:preset&&active.length?grant:undefined,
      content:<><Tile icon={preset?'e0':'frame'} size="sm" c={c}/><span className="frame-name" title={name}>{name}</span>
        <small>{preset?'预设 · ':''}{goalStatus(g,view)} · {active.length} 个群</small>
        {preset&&<span className="frame-sub">用日常使用中发现的问题修复 e0</span>}</>})
  }
  function connect(a:string,b:string,goal:string,name:string,c:string,fallback:()=>void,busy=false,horizontal=false){
    const id=pair(a,b),item=messages.get(id)
    const pick=item?()=>go('exchange',goal,JSON.stringify([item.source,item.target])):fallback
    links.push({id,a,b,name,c,pick,horizontal,busy:item?.busy??busy,blocked:item?.blocked,hint:messageHint(item),
      stamp:item?.last_seq??item?.at,count:item?.count,reverse:(item?.last_target??item?.target)===a})
  }
  for(const g of services){
    const show=()=>pick('group','',g.id)
    const name=plainLine(g.name)||'服务群'
    nodes.push({id:g.id,cls:'grp service',name,c:'#5f6f88',pick:show,content:<ServiceNode group={g}/>})
    connect(g.id,'core','',name+' 与核心群','#5f6f88',show,!!g.active,true)
  }
  for(const f of frames)for(const card of f.cards){
    const group=groups.find(g=>g.id===card.id)
    const busy=group?.status==='active'&&!!group.active&&!f.cls?.includes('paused')
    connect('core',card.id,f.id,'核心群与'+(group?card.name:f.name),card.c,card.pick,busy)
  }
  let selected=({personal:'me',members:'core',member:'core',health:'core',follows:'core',group:route.item,
    goal:route.goal_id,goalGroups:route.goal_id,task:route.goal_id,artifacts:route.goal_id,grant:route.goal_id||'core',run:'e0-self',
    build:'e0-self',issue:'e0-self',signals:'problems'} as Record<string,string|undefined>)[route.page]
  if(route.page==='exchange')selected=links.find(e=>{
    const item=messages.get(e.id)
    return item&&JSON.stringify([item.source,item.target])===route.item
  })?.id
  const related=new Set<string>()
  if(selected){
    related.add(selected);related.add('core')
    const goal=frames.find(f=>f.id===selected)
    for(const e of links){
      if(e.a===selected||e.b===selected||e.id===selected||goal?.cards.some(n=>n.id===e.b)){
        related.add(e.a);related.add(e.b)
      }else e.dim=true
    }
    if(selected==='core')for(const g of visible)related.add(g.id)
    if(route.goal_id&&!['me','core'].includes(selected)){
      related.add(route.goal_id);related.add('scope:'+route.goal_id)
      if(selected===route.goal_id)for(const g of groups)if(g.goal_id===route.goal_id)related.add(g.id)
    }
  }
  return <Scene cursor={view.cursor} deliveries={deliveries} nodes={nodes} links={links} frames={frames} zoom={zoomed}
    selected={selected} related={related} clear={()=>pick('now')} workspace/>
}
