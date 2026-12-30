import { useEffect, useState } from 'react'
import type { Goal, View, WorkGroup } from '../api'
import { actions, pending, useWorkspace } from './common'
import { Icon } from './icons'
import { LiveCard } from '../live/live'
import { color, Tile, vars } from './kit'
import { Face } from './profile'
import { goalColor, groupLook as look } from './marks'
import { NodeHeader, Scene, type Delivery, type Frame, type Link, type NodeCard } from './scene'
import { messageHint, pair } from './traffic'
import { plainLine, plainSummary } from './body'

export { roleIcon } from '../live/activity'
export const effortLabel=(v:string)=>({none:'不启用',minimal:'极低',low:'低',medium:'中',high:'高',xhigh:'极高',max:'最大推理',ultra:'超强推理',persistent:'持续工作',auto:'自动',default:'原生默认'} as Record<string,string>)[v]??v
export { goalColor } from './marks'
export const groupLook=(g:WorkGroup)=>look(g,g.status==='released')
export function goalStatus(g:Goal,view:View) {
  if(g.status==='人工暂停')return '已暂停'
  if(g.status==='已终止'||g.status==='已完成')return g.status
  if(g.id==='e0-self'&&!view.approval?.policies.source.value.directory)return '未指定目录'
  if(view.decisions.some(d=>d.goal_id===g.id&&d.kind!=='idea'&&pending(d.status))||
    view.approval?.pending.some(p=>p.goal_id===g.id))return '待决定'
  return g.status
}
export const taskProgress=(progress:string)=>/^(已完成|已取消|确认失败|已暂停|已接手|待接手|已收件|复核中|排队中|执行中|等待资源|待决定|核对成果|推进中|进行中|结果未知)$/.test(progress)?'上次任务'+progress:progress
export const groupCount=(g:Pick<Goal,'group_count'>)=>g.group_count+' 个工作群 + 核心群'
export function groupStatus(g:WorkGroup) {
  if(g.status==='released')return '已释放'
  if(g.status==='paused')return '已暂停'
  return g.active?'协作中':g.waiting?'等待资源':g.total&&g.total===g.done?'已完成':'待命'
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

function useDeliveries(){
  const [items,set]=useState<Delivery[]>([])
  useEffect(()=>window.e0.subscribe(({kind,seq,member_id})=>{
    if(document.hidden)return
    const [source,target]=kind==='message.received'?['me','core']:
      kind==='message.delivered'&&member_id&&member_id!=='host'?['core','me']:[]
    if(source&&target&&source!==target)set(previous=>[...previous.slice(-11),{seq,source,target}])
  }),[])
  return items
}

export function WorkspaceScene({zoomed}:{zoomed?:string}) {
  const {view,route,pick,go,profile,chat,zoom}=useWorkspace()
  const deliveries=useDeliveries()
  const groups=view.collaboration?.groups??[]
  const services=groups.filter(g=>g.kind==='service'&&g.status!=='released')
  const visible=view.goals.filter(g=>g.id===zoomed||!['已终止','已完成'].includes(g.status)||
    groups.some(m=>m.goal_id===g.id&&m.status!=='released'))
  function live(id:string){
    const card=view.collaboration?.cards?.find(c=>c.id===id)
    if(!card)return null
    const counts=view.collaboration?.signals
    const run=view.improvement?.runs.find(r=>r.fix_group===id||r.check_group===id)
    const sub=id==='core'&&profile.name?'唯一与'+profile.name+'直接对话 · '+card.members.length+' 名成员':
      id==='problems'&&counts?'服务群 · 今日 '+counts.today+' 条信号 · '+counts.clusters+' 个问题':undefined
    return <LiveCard group={card} sub={sub} index={view.collaboration!.cards!.indexOf(card)}
      openMember={id==='core'?member=>pick('member',undefined,member):undefined}
      extra={run&&<button className="lk" onClick={()=>go('run',card.goal_id,run.id)}>{run.check_group===id?'独立复跑':'查看修复'}</button>}/>
  }
  const nodes:NodeCard[]=[
    {id:'me',button:true,cls:'me',name:(profile.name?profile.name+' · ':'')+'称呼与个人',c:color.ink,
      pick:()=>pick('personal'),content:<><Face profile={profile} size="sm"/><b title={profile.name}>{profile.name||'…'}</b></>},
    {id:'core',cls:'core live-node',name:'核心群',c:color.blue,pick:()=>pick('members'),content:live('core')},
  ]
  const links:Link[]=[{id:pair('me','core'),a:'me',b:'core',name:'与核心群的对话',c:color.blue,pick:()=>chat({goal_id:view.goal_id})}]
  const frames:Frame[]=[]
  const messages=new Map(view.collaboration?.links?.map(m=>[pair(m.source,m.target),m]))
  for(const g of visible){
    const rows=groups.filter(m=>m.kind==='work'&&m.goal_id===g.id)
    const active=rows.filter(m=>m.status!=='released')
    const preset=g.id==='e0-self',paused=g.status==='人工暂停',c=goalColor(g.id)
    const focus=()=>zoom(g.id),grant=()=>pick('grant',g.id)
    const cards:NodeCard[]=active.map(group=>{
      return {id:group.id,cls:'grp live-node'+(paused?' paused':''),c:groupLook(group)[1],name:plainLine(group.name)||'工作群',hint:plainSummary(group.mission),
        pick:()=>pick('group',g.id,group.id),zoom:focus,content:live(group.id)}
    })
    if(!cards.length)cards.push({id:'scope:'+g.id,cls:'grp',c,name:preset?'源码目录':'目标与授权',pick:grant,zoom:focus,
      content:<GoalNode goal={g} c={c}/>})
    const name=preset?'改进 e0':plainLine(g.name)||'目标'
    frames.push({id:g.id,c,name,cls:(preset?'preset ':'')+(paused?'paused':''),cards,columns:cards.length,
      pick:()=>pick('goal',g.id),zoom:focus,released:rows.length-active.length,showGroups:()=>go('goalGroups',g.id),
      source:preset&&active.length?grant:undefined,
      content:<><Tile icon={preset?'e0':'frame'} size="sm" c={c}/><span className="frame-name" title={name}>{name}</span>
        <small>{preset?'预设 · ':''}{goalStatus(g,view)} · {groupCount(g)}</small>
        {preset&&<span className="frame-sub">用日常使用中发现的问题修复 e0</span>}</>})
  }
  function connect(a:string,b:string,goal:string,name:string,c:string,fallback:()=>void,horizontal?:boolean){
    const id=pair(a,b),item=messages.get(id)
    const pick=item?()=>go('exchange',goal,JSON.stringify([item.source,item.target])):fallback
    links.push({id,a,b,name,c,pick,horizontal,hint:messageHint(item),
      stamp:item?.last_seq??item?.at,count:item?.count,reverse:(item?.last_target??item?.target)===a})
  }
  for(const g of services){
    const show=()=>pick('group','',g.id)
    const name=plainLine(g.name)||'服务群'
    nodes.push({id:g.id,cls:'grp service live-node',name,c:groupLook(g)[1],pick:show,content:live(g.id)})
    connect(g.id,'core','',name+' 与核心群',groupLook(g)[1],show,true)
  }
  for(const f of frames)for(const card of f.cards){
    const group=groups.find(g=>g.id===card.id)
    connect('core',card.id,f.id,'核心群与'+(group?card.name:f.name),card.c,card.pick)
  }
  const displayed=new Set(frames.flatMap(f=>f.cards.map(c=>c.id)).concat(services.map(s=>s.id)))
  for(const m of messages.values()){
    if(!displayed.has(m.source)||!displayed.has(m.target)||m.source===m.target)continue
    const g=groups.find(group=>group.id===m.source)!
    connect(m.source,m.target,g.goal_id,g.name+' 的群间交流',groupLook(g)[1],()=>pick('group',g.goal_id,g.id))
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
    selected={selected} related={related} clear={()=>pick('canvas')} workspace/>
}
