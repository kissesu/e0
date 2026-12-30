import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { Goal, LiveGroup, LiveMember, LiveStep, View, WorkGroup } from '../api'
import { memberSuffix, pending, time, useWorkspace, type Route } from './common'
import { Icon } from './icons'
import { roleIcon } from '../live/activity'
import { color, Tile } from './kit'
import { Face } from './profile'
import { groupLook as look } from './marks'
import { useCamera } from './scene'
import { plainLine } from './body'
import { CanvasDetail, type Box } from './canvas-detail'
import { Flow, feedSteps, related, type Selection, type Region } from './waterfall'
import './canvas.css'

export { roleIcon }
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

// 画布按花名册留位。工具输出、状态切换和面板开关均不参与群卡尺寸计算。
const heightOf=(g:LiveGroup)=>62+27*Math.max(1,g.members.length)
const style=(b:Box)=>({left:b.x,top:b.y,width:b.w,height:b.h})
const core='core'
function layout(view:View,cards:LiveGroup[]){
  const groups=view.collaboration?.groups??[]
  const byId=new Map(groups.map(g=>[g.id,g]))
  const resident=(g:LiveGroup)=>g.kind==='service'||byId.get(g.id)?.temporary===0
  const main=cards.find(g=>g.id===core)!
  const permanent=cards.filter(g=>g.id!==core&&resident(g))
  // 宿主按目标、建群时间排列。同一目标的群在列内相邻，只有放不下时才换列。
  const temporary=cards.filter(g=>g.id!==core&&!resident(g))
  const released=groups.filter(g=>g.status==='released').sort((a,b)=>(b.released_at??0)-(a.released_at??0))
  const boxes=new Map<string,Box>(),regions=new Map<string,Region>()
  const span=(list:LiveGroup[])=>list.reduce((sum,g)=>sum+heightOf(g)+34,0)
  const count=permanent.length+temporary.length
  // 样稿的六张群卡占一列。按编制预留高度，大群提前分列，避免窄长的画布。
  const lanes=Math.max(1,Math.min(Math.ceil(Math.sqrt(count)),Math.ceil(Math.max(count/6,(span(permanent)+span(temporary))/1100))))
  const feedX=1500+(lanes-1)*334
  let y=0
  const block=(list:LiveGroup[])=>{
    if(!list.length)return
    const top=y
    let remaining=span(list),columns=Math.min(lanes,list.length),x=1150,used=0,h=220
    const area={x:feedX,y:top,h,columns:3,lines:4}
    for(const [i,g] of list.entries()){
      const height=heightOf(g)
      if(used&&columns>1&&(used+height/2>remaining/columns||list.length-i<columns)){
        remaining-=used
        columns--
        used=0
        x+=334
      }
      boxes.set(g.id,{x,y:top+used,w:300,h:height})
      regions.set(g.id,area)
      used+=height+34
      h=Math.max(h,used-34)
    }
    area.h=h
    y=top+h+60
  }
  block(permanent)
  block(temporary)
  const source=view.goals.some(g=>g.id==='e0-self')&&!view.approval?.policies.source.value.directory
  const start=!view.goals.some(g=>g.id!=='e0-self')
  if(source){
    boxes.set('source',{x:1150,y,w:394,h:44})
    y+=104
  }
  if(released.length){
    const h=44+Math.min(4,released.length)*26
    boxes.set('released',{x:1150,y,w:300,h})
    y+=h+60
  }
  const height=Math.max(640,y-60,heightOf(main)+120)
  const h=Math.min(height-20,Math.max(620,Math.ceil(main.members.length/2)*108))
  regions.set(core,{x:600,y:Math.round((height-h)/2),h,columns:2,lines:7})
  boxes.set(core,{x:230,y:Math.round((height-heightOf(main))/2),w:290,h:heightOf(main)})
  boxes.set('me',{x:40,y:Math.round((height-104)/2),w:120,h:104})
  if(start)boxes.set('start',{x:190,y:boxes.get(core)!.y+heightOf(main)+34,w:370,h:44})
  return {width:feedX+738,height,boxes,regions,released,permanent,groups:[main,...permanent,...temporary]}
}

export function detailAnchor(route:Route,view:View){
  const cards=view.collaboration?.cards??[]
  switch(route.page){
    case 'members':return core
    case 'member':return cards.find(g=>g.members.some(m=>m.id===route.item))?.id??core
    case 'personal':return 'me'
    case 'group':return cards.some(g=>g.id===route.item)?route.item:
      view.collaboration?.groups.some(g=>g.id===route.item&&g.status==='released')?'released':core
    case 'grant':case 'goal':{
      if(!route.goal_id)return core
      return cards.find(g=>g.goal_id===route.goal_id)?.id??
        (route.goal_id==='e0-self'&&!view.approval?.policies.source.value.directory?'source':core)
    }
  }
}

export function clockText(since:number,now:number){
  const seconds=Math.max(0,Math.floor((now-since)/1000))
  return Math.floor(seconds/60)+':'+String(seconds%60).padStart(2,'0')
}
export function memberState(m:LiveMember,group:LiveGroup,steps:LiveStep[]){
  const current=steps.find(a=>a.member_id===m.id&&a.group_id===group.id&&a.finished_at==null)
  if(current?.tone==='ask')return {label:'待决定',since:current.at,action:current.text}
  if(m.activity)return {label:m.activity.state==='waiting'?'在等':'在做',since:current?.at??m.activity.since,
    action:current?.text??m.activity.action}
  return {label:m.status==='paused'||group.status==='paused'?'暂停':'待命'}
}
export function WorkspaceScene({zoomed,children,previous,identity,scroll}:{
  zoomed?:string;children?:ReactNode;previous?:string;identity?:string;scroll?:number
}){
  const {view,route,pick,go,open,profile,zoom}=useWorkspace()
  const cards=view.collaboration?.cards??[]
  const stage=useRef<HTMLElement>(null),world=useRef<HTMLDivElement>(null)
  const plan=useMemo(()=>layout(view,cards),[view])
  const {groups,boxes,regions,released,permanent}=plan
  const focus=zoomed&&(regions.has(zoomed)?zoomed:groups.find(g=>g.goal_id===zoomed)?.id)
  const shifted=useCamera(stage,world,focus)
  const [now,tick]=useState(Date.now)
  const [chosen,select]=useState<Selection>()
  const [expanded,expand]=useState<LiveStep>()
  const anchor=detailAnchor(route,view)
  const member=route.page==='member'?route.item:undefined
  const steps=useMemo(()=>feedSteps(view,groups),[view])
  const current=expanded&&regions.has(expanded.group_id)?steps.find(s=>s.id===expanded.id)??expanded:undefined
  const selection=anchor?{group:anchor,member}:chosen
  const lit=related(selection,groups,current&&!steps.includes(current)?[current,...steps]:steps)
  const close=()=>{select(undefined);expand(undefined);pick('canvas')}
  const clear=()=>{select(undefined);expand(undefined)}
  useLayoutEffect(()=>{if(route.page!=='canvas')clear()},[route.page])
  useEffect(()=>{
    if(!steps.length&&!view.collaboration?.now?.length)return
    const timer=setInterval(()=>tick(Date.now()),250)
    return ()=>clearInterval(timer)
  },[!!steps.length,!!view.collaboration?.now?.length])
  useEffect(()=>{
    if(!selection)return
    const key=(e:KeyboardEvent)=>{
      if(e.key!=='Escape'||e.isComposing||document.querySelector('dialog[open],#drawer.show'))return
      e.preventDefault();close()
    }
    const outside=(e:PointerEvent)=>{
      if(current&&!(e.target as Element).closest('.tf.open'))clear()
    }
    window.addEventListener('keydown',key,true)
    document.addEventListener('pointerdown',outside,true)
    return ()=>{window.removeEventListener('keydown',key,true);document.removeEventListener('pointerdown',outside,true)}
  })
  const toggle=(id:string,who?:string)=>{
    if(anchor===id&&who===member&&['personal','group','member','members'].includes(route.page)&&!route.section)return close()
    clear()
    const g=groups.find(g=>g.id===id)
    if(who){
      const enter=anchor===id&&['members','group','member'].includes(route.page)?go:pick
      enter('member',g?.goal_id,who)
    }else if(id==='me')pick('personal')
    else if(id===core)pick('members','')
    else pick('group',g?.goal_id,id)
  }
  const choose=(s:Selection,step?:LiveStep)=>{
    if(route.page!=='canvas')pick('canvas')
    const again=!!chosen&&chosen.wire===s.wire&&chosen.step===s.step&&chosen.group===s.group
    select(again?undefined:s);expand(again?undefined:step)
  }
  const cls=(id:string)=>(anchor===id?' sel':'')+(lit?.nodes.has(id)?' rel':'')
  const nameOf=(id:string)=>plainLine(view.goals.find(g=>g.id===id)?.name||'')
  const rows=new Map<string,number>()
  const groupCards=groups.map(g=>{
    const isCore=g.id===core,service=g.kind==='service',resident=isCore||permanent.includes(g)
    const [icon,c]=isCore?['hub' as const,color.blue]:look(g,false)
    const box=boxes.get(g.id)!
    const people=g.members.map(m=>({m,...memberState(m,g,steps)}))
    const visible=people.filter(p=>isCore||p.since!=null)
    const active=people.filter(p=>p.since!=null).length
    const title=plainLine(g.name)
    const waiting=people.some(p=>p.label==='待决定')
    const idle=['待命','暂停'].flatMap(label=>{
      const count=people.filter(p=>p.label===label).length
      return count?[count+' 人'+label]:[]
    }).join(' · ')
    const quota=g.quota&&('停在'+g.quota.step+' · '+time(g.quota.resume_at)+' 恢复')
    const preset=service||g.goal_id==='e0-self'
    const sub=isCore?'唯一与'+profile.name+'直接对话':service?'服务群 · 今日 '+(view.collaboration?.signals?.today??0)+' 条信号':nameOf(g.goal_id)
    return <div key={g.id} data-k={g.id} data-anchor={g.id} role="button" tabIndex={0} aria-label={title}
      className={'nd vgc '+(isCore?'core':'grp')+(service?' service':'')+(preset?' preset':'')+cls(g.id)}
      style={style(box)} onClick={e=>{if(!(e.target as Element).closest('button'))toggle(g.id)}}
      onDoubleClick={e=>{if(!(e.target as Element).closest('button')){clear();zoom(g.id)}}}
      onKeyDown={e=>{if(e.target===e.currentTarget&&e.key==='Enter')toggle(g.id)}}>

      <div className="vhd"><Tile icon={icon} solid={isCore} c={preset?'#8a9bb5':c} size="sm"/>
        <span className="vnm"><b><span title={title}>{title}</span><em>{resident?'常驻':'临时'}</em></b>
          {g.goal_id?<button title={sub} onClick={()=>go('goal',g.goal_id)}>{sub}</button>:<small title={sub}>{sub}</small>}</span>
        {quota&&!idle?<span className="vpc ask" title={quota}>{time(g.quota!.resume_at)} 恢复</span>:isCore?<span className="vpc acc">{active} 人在工作</span>:waiting?<span className="vpc ask">待决定</span>:
          g.total>0&&<span className="vpc">{Math.round(g.done/g.total*100)}%</span>}
      </div>
      {!!g.total&&!isCore&&<div className="group-progress"><i style={{width:g.done/g.total*100+'%',background:c}}/></div>}
      <div className="people">{visible.map(({m,label,since},i)=>{
        rows.set(m.id,box.y+53+i*27+13.5)
        return <button key={m.id} data-member={m.id} className={'vcr'+(since==null?' idle':'')+
          (member===m.id?' sel':'')+(lit?.rows.has(m.id)?' lit':'')} onClick={()=>toggle(g.id,m.id)}>
          <Tile icon={roleIcon[m.role]} size="xs" c="#8a9bb5"/><b>{memberSuffix(g.id,m.id)}</b>
          <span>{label}</span>{since!=null&&<span className={'vtm'+(label==='在做'?'':' wait')} data-clock><i/>{clockText(since,now)}</span>}
        </button>
      })}{!isCore&&idle&&<div className="standby">{idle}{quota&&<span title={quota}>{quota}</span>}</div>}</div>
    </div>
  })
  return <main id="stage" ref={stage} onClick={e=>{
    if(!shifted.current&&!(e.target as Element).closest('.nd,button,.ehit,.tf,.canvas-detail'))close()
  }}>
    <div id="world" ref={world} className={'columns'+(lit?' focus':'')} style={{width:plan.width,height:plan.height}}>
      <button data-k="me" data-anchor="me" className={'nd me'+cls('me')} aria-label={profile.name+' · 称呼与个人'}
        style={style(boxes.get('me')!)} onClick={()=>toggle('me')}><Face profile={profile}/><b title={profile.name}>{profile.name}</b></button>
      {groupCards}
      {groups.map(g=>{
        const a=boxes.get(g.id)!,r=regions.get(g.id)!
        return <div key={g.id} data-focus={g.id} style={{position:'absolute',left:a.x,top:Math.min(a.y,r.y),
          width:r.x+r.columns*236-10-a.x,height:Math.max(a.y+a.h,r.y+r.h)-Math.min(a.y,r.y)}}/>
      })}
      {boxes.has('source')&&<div className={'nd prompt preset'+cls('source')} data-anchor="source" style={style(boxes.get('source')!)}>
        <button onClick={()=>go('goal','e0-self')}>改进 e0 · 指定源码目录后开始</button>
        <button className="btn sm pri" onClick={()=>go('grant','e0-self')}>指定目录</button></div>}
      {boxes.has('start')&&<div className="nd prompt" style={style(boxes.get('start')!)}>
        在左下角告诉核心群想做的事<button className="btn sm pri" onClick={()=>open('establish')}><Icon name="plus" size={13}/>新目标</button></div>}
      {!!released.length&&<div className={'nd recycled'+cls('released')} data-anchor="released" style={style(boxes.get('released')!)}>
        <div><b>已回收的群</b><em>已回收</em><small>{released.length} 个</small></div>
        <div className="recycled-list">{released.map(g=><button key={g.id} onClick={()=>go('group',g.goal_id,g.id)}>
          <Tile icon="box" size="xs" c="#8a9bb5"/><b>{plainLine(g.name)}</b><span>{nameOf(g.goal_id)}</span>
          {g.released_at&&<small>{new Date(g.released_at).toLocaleDateString('zh-CN',{month:'2-digit',day:'2-digit'})} 回收</small>}</button>)}</div>
      </div>}
      <Flow {...{world,groups,regions,boxes,rows,steps,now,lit,choose}} expanded={current}/>
      {anchor&&children&&<CanvasDetail key={anchor} rowY={member?rows.get(member):undefined}
        {...{anchor,member,previous,identity,scroll,world,stage,close}}>{children}</CanvasDetail>}
    </div>
  </main>
}
