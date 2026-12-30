import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import type { LiveGroup, LiveStep, View } from '../api'
import { decisionsForUser, memberSuffix, time, useWorkspace } from './common'
import { clockText } from './canvas'
import { roleIcon } from '../live/activity'
import { Icon, type IconName } from './icons'
import { Tile, vars } from './kit'
import { groupLook } from './marks'
import type { Box } from './canvas-detail'

export interface Region {x:number;y:number;h:number;columns:number;lines:number}
export interface Selection {group:string;step?:string;member?:string;wire?:string;other?:string}
const tones:Record<LiveStep['tone'],[string,string,IconName]>={
  run:['#2b64fa','运行','play'],look:['#0f9f9a','查看','search'],edit:['#c97a12','修改','pen'],
  check:['#1d9a62','检查','verify'],wait:['#7d8ea8','在等','clock'],ask:['#c97a12','待决定','flag'],say:['#6a4ce2','消息','chat'],
}
const width=226,gap=10,keep=20000,fade=260
const priority=(step:LiveStep)=>step.tone==='ask'?2:step.finished_at==null?1:0
const timeOf=(step:LiveStep)=>step.finished_at??step.at

// 待决定和「实时」共用同一份去重后的清单。消息先认宿主写入的收件群，再看正文明确提及的群。
export function feedSteps(view:View,groups:LiveGroup[]){
  const {questions,changes,proposals}=decisionsForUser(view)
  const steps=[...view.collaboration?.feed??[]]
  for(const d of [...questions,...changes,...proposals]){
    const author='author' in d?d.author:d.member_id
    const from=groups.find(g=>g.members.some(m=>m.id===author))
    steps.push({id:d.id,group_id:from?.id??'core',member_id:author??'',tone:'ask',at:d.created_at,
      text:'reason' in d?d.reason:[d.title,d.text].filter(Boolean).join('\n')})
  }
  const names=groups.filter(g=>g.name).toSorted((a,b)=>b.name.length-a.name.length)
  return steps.filter(s=>groups.some(g=>g.id===s.group_id)).map(s=>{
    if(s.target)return s
    const to=names.find(g=>g.id!==s.group_id&&s.text.includes(g.name))
    return to?{...s,target:to.id}:s
  }).sort((a,b)=>priority(b)-priority(a)||timeOf(b)-timeOf(a))
}

export function related(selection:Selection|undefined,groups:LiveGroup[],steps:LiveStep[]){
  if(!selection)return
  const nodes=new Set(['me','core']),rows=new Set<string>(),lines=new Set(['me-core'])
  const up=(id:string)=>{
    nodes.add(id)
    if(id!=='core')lines.add('core-'+id)
  }
  const step=(s:LiveStep,targets:boolean)=>{
    nodes.add(s.id);lines.add('from-'+s.id)
    if(s.member_id)rows.add(s.member_id)
    if(targets&&s.target){nodes.add(s.target);lines.add('to-'+s.id)}
  }
  const {group,member,wire,other}=selection
  if(wire)lines.add(wire)
  up(group)
  if(selection.step){
    const item=steps.find(s=>s.id===selection.step)
    if(item)step(item,true)
  }else if(member){
    rows.add(member)
    for(const s of steps)if(s.member_id===member&&s.group_id===group)step(s,false)
  }else if(group==='core'){
    for(const g of groups)up(g.id)
    for(const s of steps)if(s.group_id==='core')step(s,true)
  }else{
    if(other)up(other)
    for(const s of steps){
      if(s.group_id===group||other&&s.group_id===other)step(s,false)
      if(s.target===group||other&&s.target===other){
        nodes.add(s.group_id);step(s,true)
      }
    }
  }
  return {nodes,rows,lines}
}

// 只向后换列，展开时为它原来的闭合尺寸留空。其余卡片继续按时间排入空位。
function fall(items:LiveStep[],heights:number[],area:Region,pin?:Box){
  const out=new Map<string,Box>()
  let col=0,y=area.y
  for(const [i,s] of items.entries()){
    const h=heights[i]
    while(col<area.columns){
      const x=area.x+col*(width+gap)
      if(pin&&pin.x===x&&y<pin.y+pin.h+gap&&y+h+gap>pin.y)y=pin.y+pin.h+gap
      if(y+h<=area.y+area.h){
        out.set(s.id,{x,y,w:width,h})
        y+=h+gap
        break
      }
      col++;y=area.y
    }
    if(col===area.columns)break
  }
  return out
}

type World=RefObject<HTMLDivElement|null>
function useWaterfall(svg:RefObject<SVGSVGElement|null>,regions:Map<string,Region>,steps:LiveStep[],expanded?:LiveStep){
  const [positions,place]=useState(new Map<string,Box>())
  const pin=expanded&&positions.get(expanded.id)
  const order=steps.map(s=>s.id).join('|')
  useLayoutEffect(()=>{
    const cards=new Map([...svg.current!.parentElement!.querySelectorAll<HTMLElement>('.tf')].map(e=>[e.dataset.step!,e]))
    // 全局 [hidden] 会把高度变成零。先恢复上次溢出的卡，在同一帧内量完再隐藏。
    for(const el of cards.values())el.hidden=false
    const next=new Map<string,Box>()
    if(expanded&&pin)next.set(expanded.id,pin)
    for(const area of new Set(regions.values())){
      const list=steps.filter(s=>regions.get(s.group_id)===area&&s!==expanded)
      if(!list.length)continue
      const elements=list.map(s=>cards.get(s.id)!)
      const active=list.filter(s=>priority(s)>0).length
      // 输出较多时先少显示几行，确保在做的工作不被已完成记录挤掉。
      for(let n=area.lines;n>=1;n--){
        for(const el of elements)el.style.setProperty('--lines',String(n))
        const placed=fall(list,elements.map(e=>e.offsetHeight),area,pin)
        if(placed.size<active&&n>1)continue
        for(const [id,b] of placed)next.set(id,b)
        break
      }
    }
    for(const [id,el] of cards){
      const box=next.get(id)
      el.hidden=!box
      if(!box)continue
      const old=positions.get(id)
      el.classList.toggle('settle',!!old&&old.x===box.x&&old.y>box.y&&id!==expanded?.id)
      el.style.left=box.x+'px'
      el.style.top=box.y+'px'
    }
    place(next)
  },[regions,order,expanded?.id])
  return positions
}

const calm=()=>matchMedia('(prefers-reduced-motion:reduce)').matches
// 光只在新消息或内容变化时经过。沿同一条曲线绘制外晕和内芯，结束即移除。
export function packet(path:SVGPathElement,c:string,reverse=false,arrive?:()=>void){
  if(calm())return
  const length=path.getTotalLength(),seg=Math.min(30,length*.45)
  const duration=900+length*3
  const offsets=[seg,-length]
  if(reverse)offsets.reverse()
  for(const [size,opacity] of [[7,.16],[2.2,1]]){
    const light=document.createElementNS('http://www.w3.org/2000/svg','path')
    light.setAttribute('d',path.getAttribute('d')!)
    light.setAttribute('class','packet')
    Object.assign(light.style,{stroke:c,strokeWidth:size,opacity,strokeDasharray:seg+' '+(length+seg)})
    path.parentElement!.append(light)
    const anim=light.animate(offsets.map(strokeDashoffset=>({strokeDashoffset})),{duration,easing:'cubic-bezier(.45,0,.2,1)'})
    anim.onfinish=()=>{
      light.remove()
      if(size!==7&&path.isConnected&&arrive)arrive()
    }
  }
}
function ring(path:SVGPathElement,c:string){
  const end=path.getPointAtLength(path.getTotalLength())
  const circle=document.createElementNS('http://www.w3.org/2000/svg','circle')
  circle.setAttribute('cx',String(end.x));circle.setAttribute('cy',String(end.y))
  circle.setAttribute('stroke',c);circle.setAttribute('stroke-width','1.5')
  path.parentElement!.append(circle)
  circle.animate([{r:'3px',opacity:.75},{r:'16px',opacity:0}],{duration:650,easing:'ease-out'}).onfinish=()=>circle.remove()
}
function delivery(svg:SVGSVGElement,id:string,c:string,reverse=false){
  const path=svg.querySelector<SVGPathElement>('[data-path="'+CSS.escape(id)+'"]')
  if(!path)return
  const duration=calm()?350:900+path.getTotalLength()*3
  path.animate([{stroke:'#8ea5cc',opacity:1},{stroke:'#8ea5cc',opacity:1}],{duration})
  packet(path,c,reverse)
}

type Lights=ReturnType<typeof related>
interface Props{
  world:World;groups:LiveGroup[];regions:Map<string,Region>;boxes:Map<string,Box>;rows:Map<string,number>
  steps:LiveStep[];now:number;lit:Lights;expanded?:LiveStep;choose:(s:Selection,item?:LiveStep)=>void
}
export function Flow({world,groups,regions,boxes,rows,steps,now,lit,expanded,choose}:Props){
  const {go,profile,view}=useWorkspace()
  const svg=useRef<SVGSVGElement>(null)
  const items=steps.filter(s=>s.finished_at==null||s.finished_at+keep+fade>now||s===expanded)
  if(expanded&&!items.includes(expanded))items.push(expanded)
  const positions=useWaterfall(svg,regions,items,expanded)
  const prior=useRef<Set<string>|undefined>(undefined)
  const stamps=useRef(new Map<string,number>())
  useEffect(()=>window.e0.subscribe(e=>{
    if(document.hidden||!svg.current)return
    if(e.kind==='message.received')delivery(svg.current,'me-core','#0f9f9a')
    if(e.kind==='message.delivered'&&e.member_id&&e.member_id!=='host')delivery(svg.current,'me-core','#2b64fa',true)
  }),[])
  useLayoutEffect(()=>{
    const paths=svg.current!
    const seen=prior.current
    prior.current=new Set(items.map(s=>s.id))
    if(!seen||document.hidden||calm())return
    for(const s of items){
      if(!positions.has(s.id)||seen.has(s.id))continue
      const path=paths.querySelector<SVGPathElement>('[data-path="from-'+CSS.escape(s.id)+'"]')
      if(!path)continue
      const c=tones[s.tone][0]
      packet(path,c,false,()=>{
        ring(path,c)
        const card=world.current?.querySelector<HTMLElement>('[data-step="'+CSS.escape(s.id)+'"]')
        card?.animate([{boxShadow:'inset 0 0 0 1.5px '+c+',0 0 18px '+c+'55'},{}],{duration:700})
        const target=paths.querySelector<SVGPathElement>('[data-path="to-'+CSS.escape(s.id)+'"]')
        if(target)packet(target,c,false,()=>ring(target,c))
      })
    }
  },[positions])
  useLayoutEffect(()=>{
    for(const link of view.collaboration?.links??[]){
      const target=link.last_target??link.target
      const source=target===link.target?link.source:link.target
      if(source!=='core'&&target!=='core')continue
      const group=source==='core'?target:source
      const id='core-'+group,stamp=link.last_seq??link.at
      const last=stamps.current.get(id)
      stamps.current.set(id,stamp)
      if(last!=null&&stamp>last&&!document.hidden){
        const from=groups.find(g=>g.id===source)
        delivery(svg.current!,id,from?groupLook(from,false)[1]:'#2b64fa',source!=='core')
      }
    }
  },[view])
  const paths:ReactNode[]=[],hits:ReactNode[]=[]
  function line(id:string,a:string,b:string,x:number,y:number,u:number,v:number,pick:Selection,label:string,dx=(u-x)/2,bend=false){
    const d='M'+x+' '+y+'C'+(x+dx)+' '+y+' '+(u+(bend?dx:-dx))+' '+v+' '+u+' '+v
    const bright=lit?.lines.has(id)?' lit':''
    paths.push(<path key={id} data-path={id} d={d} className={(pick.step?'thin':'wire')+bright}/>)
    if(pick.step)paths.push(<circle key={'dot-'+id} className={'end'+bright} cx={u} cy={v} r="1.6"/>)
    const click=()=>choose({...pick,wire:id})
    hits.push(<path key={id} className="ehit" data-from={a} data-to={b} data-wire={id} d={d} role="button" tabIndex={0}
      aria-label={label} onClick={click} onKeyDown={e=>{if(e.key==='Enter'||e.key===' '){e.preventDefault();click()}}}/>)
  }
  const me=boxes.get('me')!,core=boxes.get('core')!
  line('me-core','me','core',me.x+me.w,me.y+me.h/2,core.x,core.y+core.h/2,{group:'me'},'本人和核心群')
  const byGoal=new Map<string,LiveGroup>()
  for(const g of groups){
    if(g.id==='core')continue
    const b=boxes.get(g.id)!
    line('core-'+g.id,'core',g.id,core.x+core.w,core.y+core.h/2,b.x,b.y+Math.min(56,b.h/2),{group:g.id},'核心群与'+g.name)
    if(!g.goal_id)continue
    const previous=byGoal.get(g.goal_id)
    if(previous){
      const a=boxes.get(previous.id)!
      const same=a.x===b.x
      line('peer-'+g.id,previous.id,g.id,same?a.x:a.x+a.w,a.y+a.h-18,b.x,b.y+18,
        {group:g.id,other:previous.id},previous.name+'与'+g.name,same?-28:17,same)
    }
    byGoal.set(g.goal_id,g)
  }
  for(const s of items){
    const b=positions.get(s.id),g=boxes.get(s.group_id)
    if(!b||!g)continue
    const target=s.target&&boxes.get(s.target)
    const pick={group:s.group_id,step:s.id}
    line('from-'+s.id,s.group_id,s.id,g.x+g.w,rows.get(s.member_id)??g.y+22,b.x,b.y+16,pick,'来自'+(s.member_id||s.group_id)+'的动态')
    if(target&&s.target!==s.group_id){
      const right=target.x>b.x
      line('to-'+s.id,s.id,s.target!,right?b.x+b.w:b.x,right?b.y+16:b.y+b.h-14,right?target.x:target.x+target.w,
        s.target==='core'?target.y+target.h-22:target.y+Math.min(56,target.h/2),pick,'动态提到'+groups.find(g=>g.id===s.target)?.name)
    }
  }
  return <>
    <svg className="flow-wires" ref={svg} width="100%" height="100%"><g>{paths}</g><g>{hits}</g></svg>
    {items.map(s=>{
      const [c,label,icon]=tones[s.tone]
      const group=groups.find(g=>g.id===s.group_id)!
      const member=group.members.find(m=>m.id===s.member_id)
      const who=s.member_id==='human'?profile.name:s.member_id==='host'?'宿主':memberSuffix(s.group_id,s.member_id)||group.name
      const open=s===expanded,live=s.finished_at==null,leaving=!open&&s.finished_at!=null&&s.finished_at+keep<=now
      const click=()=>choose({group:s.group_id,step:s.id},s)
      const command=s.command
      const lines=regions.get(s.group_id)!.lines
      return <article key={s.id} role="button" tabIndex={0} data-step={s.id} data-group={s.group_id} data-sender={s.member_id}
        className={'tf '+s.tone+(live?' running':'')+(open?' open':'')+(leaving?' leaving':'')+(lit?.nodes.has(s.id)?' lit':'')}
        aria-expanded={open} style={vars({'--tone':c,width})} onClick={click} onKeyDown={e=>{
          if(e.target===e.currentTarget&&(e.key==='Enter'||e.key===' ')){e.preventDefault();click()}
        }}>
        <div className="hd"><Icon name={icon} size={13}/><span className="lb">{label}</span>
          {live?<span className="elapsed" data-clock>{s.tone==='wait'||s.tone==='ask'?'已等':'进行中'} {clockText(s.at,now)}</span>:
            <time>{s.result&&s.result+' · '}{time(s.finished_at!)}</time>}
        </div>
        {command?<div className="bd mono"><code>$ {command}</code>{s.output&&<pre>{open?s.output:s.output.split('\n').slice(1-lines).join('\n')}</pre>}</div>:
          <div className="bd">{s.text}</div>}
        <div className="ft">{member&&<Tile icon={roleIcon[member.role]} size="xs" c="#8a9bb5"/>}<span>{who}</span>
          {s.tone==='ask'&&<button className="answer" onClick={e=>{e.stopPropagation();go('now','','pending')}}>去回答</button>}
        </div>
      </article>
    })}
  </>
}
