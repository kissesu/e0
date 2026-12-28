import { useEffect, useState } from 'react'
import type { Goal, Role, View, WorkGroup } from '../api'
import { actions, memberSuffix, pending, roles, useWorkspace } from './common'
import { Icon, type IconName } from './icons'
import { color, Tile, vars } from './kit'
import { Face, hosts } from './profile'
import { Scene, type Delivery, type Frame, type Link, type NodeCard } from './scene'

export const roleIcon: Record<Role, IconName>={co:'route',re:'search',en:'code',ve:'verify',ch:'scan'}
export const effortLabel=(v:string)=>({none:'不启用',minimal:'极低',low:'低',medium:'中',high:'高',xhigh:'极高',max:'最大推理',ultra:'超强推理',persistent:'持续工作',auto:'自动',default:'原生默认'} as Record<string,string>)[v]??v
export const goalColor=(id:string,i:number)=>id==='e0-self'?color.violet:['#0f9f9a','#e39a2d','#7b5cff','#d9558b','#217fcb'][Math.max(0,i)%5]
export function groupLook(g:WorkGroup,i:number):[IconName,string] {
  if(g.kind==='service')return ['inbox','#5f6f88']
  if(g.status==='released')return ['broom','#8a9bb5']
  if(g.goal_id==='e0-self')return g.name.includes('验证')?['verify',color.violet]:['code','#d9558b']
  return i%3===0?['shield','#0f9f9a']:i%3===1?['loop','#7b5cff']:['box','#e39a2d']
}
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
  const working=members.filter(m=>m.status==='工作中').length
  const owners=members.filter(m=>m.role==='co')
  const {provider,effort,model}=view.model
  const active=view.goal_state?.overview??[]
  return <>
    <div className="nh"><Tile icon="spark" solid/><div className="tt"><div className="tl"><b>核心群</b>
      <span className="st live">{working?working+' 人在工作':'待命'}</span></div>
      <small>{profile.name?'唯一与'+profile.name+'直接对话':'唯一直接对话的群'} · {members.length} 名成员</small></div></div>
    <div className="roster">{members.map(m=><button key={m.id} className={'mt '+(m.status==='工作中'?'on':m.status==='已暂停'?'wt':'')}
      aria-label={roles[m.role]+' '+m.id} data-label={roles[m.role]+' '+m.id}
      data-hint={[m.status,view.tasks.find(t=>t.member_id===m.id&&actions.has(t.status))?.progress].filter(Boolean).join(' · ')}
      onClick={()=>pick('member',undefined,m.id)}><Icon name={roleIcon[m.role]} size={13}/>
      {roles[m.role].slice(0,2)}{m.role==='ch'||m.role==='co'&&owners.length>1?' '+m.id.split('-').at(-1):''}</button>)}</div>
    <div className="cline"><Icon name="route" size={13}/><span>
      {owners.length>1?owners.length+' 名协调者':'协调者 '+(owners[0]?.id??'待安排')} 分管 {active.length} 个目标</span>
      <span>·</span><span>{hosts[provider]} · {model||'自动选型'} · {effortLabel(effort)}</span></div>
  </>
}

function ServiceNode({group:g}:{group:WorkGroup}) {
  const {view}=useWorkspace()
  const counts=view.collaboration?.signals
  return <>
    <div className="nh"><Tile icon="inbox" c="#5f6f88"/><div className="tt">
      <div className="tl"><b>{g.name}</b><span className="st wait">服务群</span></div>
      <small>不属于任何目标 · 只收窄信号</small></div></div>
    <div className="nf"><span>{counts&&g.id==='problems'?'今日 '+counts.today+' 条信号'+(counts.clusters?' · 共 '+counts.clusters+' 个问题':''):g.mission}</span></div>
  </>
}
function GoalNode({goal:g,c}:{goal:Goal;c:string}) {
  const {view}=useWorkspace()
  const preset=g.id==='e0-self'
  const dir=view.approval?.policies.source.value.directory
  const status=goalStatus(g,view)
  const task=view.tasks.find(t=>t.goal_id===g.id&&actions.has(t.status))
  return <>
    <div className="nh"><Tile icon={preset?'folder':'target'} c={c}/><div className="tt"><div className="tl">
      <b>{preset?'源码目录':task?.title||'目标与授权'}</b>
      <span className={'st '+(preset&&dir?'':'wait')}>{preset?(dir?'已指定':'未指定'):status}</span>
    </div><small className={preset&&dir?'mono':''}>{preset?(dir||'未指定时只收集信号、立项'):g.progress||g.goal}</small></div></div>
    <div className="nf">{preset&&!dir?<span className="tag" style={vars({'--tc':c})}><Icon name="plus" size={12}/>指定目录</span>
      :<span>{preset?'按运行版本导出工作副本':(g.coordinator||'核心群')+' · 目标 v'+g.goal_rev}</span>}</div>
  </>
}
function GroupNode({group:g,i,paused}:{group:WorkGroup;i:number;paused:boolean}) {
  const {view,chat,go}=useWorkspace()
  const [icon,c]=groupLook(g,i)
  const members=view.collaboration?.roster.filter(m=>m.group_id===g.id&&m.status!=='disabled')??[]
  const status=paused?'暂停':groupStatus(g)
  const percent=g.total?Math.round(g.done/g.total*100):undefined
  const decision=view.decisions.find(d=>d.goal_id===g.goal_id&&pending(d.status))
  const run=view.improvement?.runs.find(r=>r.fix_group===g.id||r.check_group===g.id)
  return <>
    <div className="nh"><Tile icon={icon} c={c}/><div className="tt"><div className="tl">
      <b>{g.name}</b>{status==='协作中'&&percent!=null?<span className="st" title="已完成的任务占比">{percent}%</span>:
        <span className="st wait">{status}</span>}</div><small>{g.mission}</small></div></div>
    {g.status==='released'?<div className="nf"><span>交付 → 留存 → 释放 → 核对</span></div>:<>
      <div className={'pb'+(status==='协作中'?' run':'')} title={g.done+' / '+g.total+' 项任务已完成'}>
        <i style={{width:(percent??0)+'%'}}/></div>
      <div className="nf"><span>{members.length} 名成员</span><span className="sp"/>
        {decision?<button className="tag ask" onClick={()=>chat({goal_id:decision.conversation_id??g.goal_id,message_id:decision.message_id})}>
          <Icon name="flag"/>目标待决定</button>:run?<button className="tag vio" onClick={()=>go('run',g.goal_id,run.id)}>
          <Icon name="layers"/>{run.check_group===g.id?'独立复跑':'查看修复'}</button>:
          <span className="tag">{g.total>0&&<Icon name={g.done===g.total?'check':'dot'}/>}{g.total?g.done+' / '+g.total+' 项':'等待安排'}</span>}
      </div>
      <div className="more"><div><div className="mrow">{members.map(m=>
        <span key={m.id} className="tag" data-label={m.name+' · '+m.id} data-hint={roles[m.role]+' · '+(m.status==='paused'?'已暂停':'已登记')}>
          {roles[m.role].slice(0,2)} {memberSuffix(g.id,m.id)}</span>)}</div></div></div></>}
  </>
}

function useDeliveries(){
  const [items,set]=useState<Delivery[]>([])
  useEffect(()=>{
    const reduced=matchMedia('(prefers-reduced-motion:reduce)')
    let timer:number|undefined
    const unsubscribe=window.e0.subscribe(({kind,seq,data,member_id})=>{
      if(reduced.matches||document.hidden)return
      const edge=kind==='group.message'?[data.from_group,data.to_group]:
        kind==='message.delivered'&&member_id&&member_id!=='host'?['core','me']:
        kind==='message.received'?['me','core']:[]
      const [source,target]=edge
      if(!source||!target||source===target)return
      set(prev=>[...prev.slice(-11),{seq,source,target}])
      clearTimeout(timer)
      timer=window.setTimeout(()=>set([]),950)
    })
    return ()=>{unsubscribe();clearTimeout(timer)}
  },[])
  return items
}

export function WorkspaceScene({zoomed}:{zoomed?:string}) {
  const {view,route,pick,profile,chat,zoom}=useWorkspace()
  const deliveries=useDeliveries()
  const groups=view.collaboration?.groups??[]
  const services=groups.filter(g=>g.kind==='service'&&g.status!=='released')
  const goals=view.goals.filter(g=>g.id===zoomed||g.id===route.goal_id||!['已终止','已完成'].includes(g.status))
  const empty=goals.every(g=>g.id==='e0-self')&&!groups.some(g=>g.kind==='work'&&g.status!=='released')
  const nodes:NodeCard[]=[
    {id:'me',button:true,cls:'me',center:true,name:'称呼与个人',x:550,y:14,c:color.ink,
      pick:()=>pick('personal'),content:<><Face profile={profile}/><b>{profile.name||'…'}</b></>},
    {id:'core',cls:'core',name:'核心群',x:300,y:92,w:500,c:color.blue,pick:()=>pick('members'),content:<CoreNode/>},
  ]
  const links:Link[]=[{a:'me',b:'core',name:'与核心群的对话',width:3,pick:()=>chat({goal_id:view.goal_id}),
    active:view.tasks.some(t=>actions.has(t.status))}]
  const frames:Frame[]=[]
  services.forEach((g,i)=>{
    nodes.push({id:g.id,cls:'grp',name:g.name,x:852+i*244,y:100,w:224,c:'#5f6f88',
      pick:()=>pick('group','',g.id),content:<ServiceNode group={g}/>})
    links.push({a:g.id,b:'core',name:g.name+' 与核心群',kind:'h',width:.8,pick:()=>pick('group','',g.id)})
  })
  const visible=goals.slice(0,9)
  for(const g of goals)if(!visible.includes(g)&&[zoomed,route.goal_id,'e0-self'].includes(g.id))visible.push(g)
  let left=24,y=296,bottom=0,index=0
  const dims=visible.map(g=>{
    const rows=groups.filter(m=>m.goal_id===g.id)
    const active=rows.filter(m=>m.status!=='released')
    const shown=[...active,...rows.filter(m=>m.status==='released')].slice(0,6)
    const selected=rows.find(m=>route.page==='group'&&m.id===route.item)
    if(selected&&!shown.includes(selected))shown[shown.length-1]=selected
    const w=shown.length>=3||shown.length===2&&visible.length<=2?520:254
    const rowsNeeded=zoomed?Math.max(1,...active.map(group=>Math.ceil((view.collaboration?.roster.filter(m=>
      m.group_id===group.id&&m.status!=='disabled').length??0)/3))):1
    const stride=170+(rowsNeeded-1)*26
    return {g,w,shown,total:active.length,stride}
  })
  const width=dims.reduce((n,d)=>n+d.w+14,-14)
  if(width<1040)left=Math.round(550-width/2)
  const offset=Math.max(0,Math.ceil((view.members.length-7)/6))*31
  y+=offset
  for(const {g,w,shown,total,stride} of dims){
    if(left+w>1090){left=24;y=bottom+46}
    const preset=g.id==='e0-self',paused=g.status==='人工暂停',c=goalColor(g.id,view.goals.indexOf(g))
    const cols=w===520?2:1
    const frame:Frame={id:g.id,x:empty?420:left,y:empty?300+offset:y,w:empty?260:w,h:empty?180:Math.max(384,Math.ceil(shown.length/cols)*stride+44),
      name:g.name,c,cls:(preset?'preset ':'')+(paused?'paused':''),
      pick:()=>pick('goal',g.id),zoom:()=>zoom(g.id),
      content:<><Tile icon={preset?'refresh':'frame'} size="sm" c={c}/><span className="frame-name">{g.name}</span>
        <small>{preset?'预设 · ':''}{goalStatus(g,view)}{!preset||total?' · '+total+' 个群':''}</small></>}
    frames.push(frame)
    const list=shown.length?shown:[undefined]
    list.forEach((group,j)=>{
      const id=group?.id??'scope:'+g.id, n=index++
      const x=frame.x+(frame.w-(cols*248-16))/2+(j%cols)*248
      const activate=()=>group?pick('group',g.id,group.id):pick('grant',g.id)
      const released=group?.status==='released'
      nodes.push({id,x,y:frame.y+54+Math.floor(j/cols)*stride,w:232,cls:'grp'+(released?' past':paused?' paused':''),
        c:group?groupLook(group,n)[1]:c,name:group?.name??(preset?'源码目录':'目标与授权'),hint:group?.mission,
        pick:activate,zoom:frame.zoom,content:group?<GroupNode group={group} i={n} paused={paused}/>:<GoalNode goal={g} c={c}/>})
      links.push({a:'core',b:id,kind:'v',dash:released||!group,active:!paused&&!!group?.active,
        name:'核心群与'+(group?.name||g.name),
        pa:empty?.5:Math.max(.12,Math.min(.88,(x+116)/1100)),width:1.3,pick:activate})
    })
    bottom=Math.max(bottom,frame.y+frame.h);left+=frame.w+14
  }
  const selected=({personal:'me',members:'core',member:'core',health:'core',follows:'core',group:route.item,
    goal:route.goal_id,task:route.goal_id,artifacts:route.goal_id,grant:route.goal_id||'core',run:'e0-self',
    build:'e0-self',issue:'e0-self',signals:'problems'} as Record<string,string|undefined>)[route.page]
  const related=new Set<string>()
  if(selected){
    related.add(selected);related.add('core')
    if(route.page!=='member')for(const e of links)if(e.a===selected||e.b===selected){related.add(e.a);related.add(e.b)}
    if(route.page==='members')for(const g of visible)related.add(g.id)
    if(route.goal_id&&!['me','core'].includes(selected)){
      related.add(route.goal_id);related.add('scope:'+route.goal_id)
      for(const g of groups)if(g.goal_id===route.goal_id)related.add(g.id)
    }
  }
  const extra=Math.max(0,services.length-1)*244
  return <Scene deliveries={deliveries} w={1100+extra} h={Math.max(700,bottom+20)} nodes={nodes} links={links} frames={frames} zoom={zoomed}
    selected={selected} related={related} clear={()=>pick('now')}
    view={empty?{x:280,y:0,w:810+extra,h:520+offset}:{x:20,y:4,w:1060+extra,h:684+offset}}/>
}
