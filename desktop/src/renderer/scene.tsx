import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import type { MemberActivity } from '../api'
import { memberSuffix } from './common'
import { plainLine } from './body'
import { Icon, type IconName } from './icons'
import { Tile, vars } from './kit'
import { useMesh, type Delivery, type Link } from './mesh'
export type { Delivery, Link } from './mesh'

interface Target {
  id:string; c:string; cls?:string; name:string; hint?:string; content:ReactNode; pick:()=>void
}
export type NodeCard=Target & {button?:boolean;zoom?:()=>void}
export type Frame=Target & {
  zoom:()=>void;cards:NodeCard[];columns:number;released?:number;showGroups?:()=>void;source?:()=>void
}
interface Layout {
  frames:Frame[]; nodes:NodeCard[]; links:Link[]; deliveries?:Delivery[]; period?:string; cursor?:number
  zoom?:string; selected?:string; related:Set<string>; clear:()=>void; far?:()=>void; workspace?:boolean
}

export function NodeHeader({icon,c,solid,title,sub,badge,hint,mono}:{
  icon:IconName;c?:string;solid?:boolean;title:string;sub:string;badge:ReactNode;hint?:string;mono?:boolean
}) {
  return <div className="nh" title={hint}><Tile icon={icon} c={c} solid={solid} size="lg"/>
    <div className="tt"><div className="tl"><b title={title}>{title}</b>{badge}</div>
      <small className={mono?'mono':''} title={sub}>{sub}</small></div></div>
}

export function memberTone(now:MemberActivity[]|undefined,id:string,status:string){
  const state=now?.find(m=>m.member_id===id)?.state
  if(state)return state==='working'?'on':'wt'
  if(now)return ''
  return status==='工作中'?'on':/等待|暂停|未知/.test(status)?'wt':''
}
function activityText(m:MemberActivity,time:number){
  const seconds=Math.max(0,Math.floor((time-m.since)/1000))
  const elapsed=seconds<60?seconds+' 秒':Math.floor(seconds/60)+' 分'
  return memberSuffix(m.group_id,m.member_id)+' '+plainLine(m.action)+' · '+elapsed
}
export function LiveLine({rows}:{rows?:MemberActivity[]}) {
  const [stamp,tick]=useState(Date.now)
  const [index,select]=useState(0)
  const previous=useRef(rows)
  const hold=useRef(false)
  const count=rows?.length??0
  useLayoutEffect(()=>{
    const before=previous.current
    previous.current=rows
    const changed=rows?.findIndex(m=>!before?.some(v=>m.member_id===v.member_id&&v.since===m.since&&v.action===m.action))
    if(changed!=null&&changed>=0){select(changed);tick(Date.now())}
  },[rows])
  useEffect(()=>{
    if(!count)return
    let n=0
    const timer=window.setInterval(()=>{
      tick(Date.now())
      if(count>1&&!hold.current&&++n%4===0)select(i=>(i+1)%count)
    },1000)
    return ()=>clearInterval(timer)
  },[count])
  if(!rows?.length)return null
  const m=rows[index%count]
  return <div className={'now-line '+m.state} data-label="此刻" data-hint={activityText(m,stamp)}
    onMouseEnter={()=>{hold.current=true}} onMouseLeave={()=>{hold.current=false}}>{activityText(m,stamp)}</div>
}

// 工作区详情浮在全景上。观测区有常驻分栏，由画布自己的内边距界定。
export function available(stage:HTMLElement){
  const width=stage.clientWidth,height=stage.clientHeight
  // 收起时外框仍在回弹，底部输入条始终占据收起后的实际位置。
  const talk=document.querySelector('#talk.open, #talk:not(.open) .bar2')?.getBoundingClientRect()
  const foot=document.getElementById('mfoot')?.getBoundingClientRect()
  const status=document.querySelector('#state.show')?.getBoundingClientRect()
  const top=Math.max(60,(status?.bottom??0)+12)
  const left=width<980?14:30
  const right=width-parseFloat(getComputedStyle(stage).paddingRight)-18
  let bottom=Math.min(height-18,(foot?.top??height)-12)
  if(talk&&talk.height){
    if(talk.top-top<bottom-top&&talk.right+18<right&&talk.top-top<(bottom-top)*(right-talk.right-18)/(right-left))
      return {x:talk.right+18,y:top,w:right-talk.right-18,h:Math.max(1,bottom-top)}
    bottom=Math.min(bottom,talk.top-16)
  }
  return {x:left,y:top,w:Math.max(1,right-left),h:Math.max(1,bottom-top)}
}

// 首帧和真实画布共用全景的缩放及居中计算。人工平移只影响当前视图。
export function fittedViewport(el:HTMLElement,field:HTMLElement,frame?:HTMLElement){
  const bounds=frame?{x:frame.offsetLeft-20,y:frame.offsetTop-42,w:frame.offsetWidth+40,h:frame.offsetHeight+62}
    :{x:0,y:0,w:field.offsetWidth,h:field.offsetHeight}
  const free=available(el)
  const k=Math.min(free.w/bounds.w,free.h/bounds.h,frame?1.7:2)
  return {k,x:free.x+free.w/2-(bounds.x+bounds.w/2)*k,y:free.y+free.h/2-(bounds.y+bounds.h/2)*k}
}

function useCamera(stage:RefObject<HTMLElement|null>,world:RefObject<HTMLDivElement|null>,zoom:string|undefined,
  selected:string|undefined,selectedFrame:boolean,far:Layout['far'],hide:()=>void){
  const shifted=useRef(false)
  const toFar=useRef(far)
  const clicked=useRef<string|undefined>(undefined)
  const center=useRef<(id:string,group:boolean)=>void>(()=>{})
  useLayoutEffect(()=>{toFar.current=far})
  useLayoutEffect(()=>{
    const el=stage.current!,field=world.current!
    const frame=zoom?[...field.querySelectorAll<HTMLElement>('.fr')].find(f=>f.dataset.k===zoom):undefined
    let k=1,k0=1,x=0,y=0,timer:number|undefined
    let drag:{x:number;y:number;left:number;top:number}|undefined
    let manual=false,fittedOpen=false
    let talk=document.getElementById('talk'),status=document.getElementById('state')
    const live=field.classList.contains('live-world')
    const paint=()=>{
      field.style.transform='translate('+x.toFixed(2)+'px,'+y.toFixed(2)+'px) scale('+k.toFixed(5)+')'
      el.dispatchEvent(new Event('scene-move'))
    }
    const fit=()=>{
      // 先按展开高度排布。群多时让行列比接近窗口，宽屏也给小目标更多列。
      if(live){
        const ratio=el.clientWidth/el.clientHeight
        const width=Math.max(1440,Math.round(900*ratio))
        let count=0
        for(const goal of field.querySelectorAll<HTMLElement>('.fr'))count=Math.max(count,Number(goal.style.getPropertyValue('--cols')))
        const cols=Math.max(2+Math.ceil((width-1440)/328),Math.round(Math.sqrt(count*ratio)))
        field.style.setProperty('--row-width',width+'px')
        field.style.setProperty('--max-cols',String(cols))
        field.removeAttribute('data-compact')
        field.style.removeProperty('--spread')
        // 高度限制了全景时，让目标横向换排。取面积不变时的宽度，避免纵向长列表一口气铺成单行。
        if(!frame&&field.querySelector('.scene-goals>.fr+.fr')){
          const free=available(el)
          const room=Math.floor(Math.sqrt(field.offsetWidth*field.offsetHeight*free.w/free.h))
          if(room>width)field.style.setProperty('--row-width',room+'px')
        }
      }
      let fit=fittedViewport(el,field,frame)
      if(live&&fit.k<.55){
        field.dataset.compact='true'
        fit=fittedViewport(el,field,frame)
      }
      // 超宽窗口的高度已经用满时，将剩余宽度分给头部和目标框之间的间距。
      if(live&&!frame&&el.clientWidth*10>el.clientHeight*16){
        const spread=Math.floor(available(el).w*.9/fit.k)
        if(spread>field.offsetWidth){
          field.style.setProperty('--spread',spread+'px')
          fit=fittedViewport(el,field)
        }
      }
      fittedOpen=!!talk?.classList.contains('open')
      k0=k=fit.k
      x=fit.x
      y=fit.y
      manual=false
      paint()
    }
    center.current=(id,group)=>{
      if(!group&&!manual)return
      const target=[...field.querySelectorAll<HTMLElement>('.fr,.nd')].find(n=>n.dataset.k===id)
      if(!target)return
      const r=target.getBoundingClientRect()
      const panel=document.getElementById('card')?.getBoundingClientRect()
      if(group){
        // 只在画布上直接点开的群被详情挡住时平移。保留倍率、纵坐标与手动视角。
        if(panel&&r.right>panel.left&&r.left<panel.right&&r.bottom>panel.top&&r.top<panel.bottom){
          x-=r.right-panel.left
          paint()
        }
        return
      }
      const free=available(el)
      if(live&&panel)free.w=Math.min(free.w,panel.left-free.x-18)
      if(r.left<free.x||r.right>free.x+free.w)x+=free.x+(free.w-r.width)/2-r.left
      if(r.top<free.y||r.bottom>free.y+free.h)y+=free.y+(free.h-r.height)/2-r.top
      paint()
    }
    if(!field.style.transform){
      field.style.transition='none';fit();void field.offsetWidth;field.style.transition=''
    }else fit()
    const ro=new ResizeObserver(entries=>{
      // 对话开合不移动画布，展开时适配过窗口才在收起后恢复全景。
      if(!entries.some(({target})=>target!==talk||fittedOpen&&!talk?.classList.contains('open')))return
      if(!manual||entries.some(e=>e.target===el))fit()
    })
    ro.observe(el);ro.observe(field)
    if(talk)ro.observe(talk)
    if(status)ro.observe(status)
    if(frame)ro.observe(frame)
    // 只在浮层节点被替换时重绑，后续窗口缩放和对话收起仍从当前节点读尺寸。
    const panels=new MutationObserver(()=>{
      const rebound=(before:HTMLElement|null,id:string)=>{
        const current=document.getElementById(id)
        if(before!==current){
          if(before)ro.unobserve(before)
          if(current)ro.observe(current)
        }
        return current
      }
      talk=rebound(talk,'talk')
      const current=rebound(status,'state')
      if(status&&!current&&!manual)fit()
      status=current
    })
    if(el.parentElement)panels.observe(el.parentElement,{childList:true})
    const wheel=(e:WheelEvent)=>{
      if(!e.ctrlKey&&!e.metaKey){
        const cell=(e.target as Element).closest<HTMLElement>('.mrow.one')
        if(cell&&cell.scrollWidth>cell.clientWidth&&Math.abs(e.deltaX)>Math.abs(e.deltaY))return
      }
      e.preventDefault()
      manual=true;hide()
      field.style.transition='none'
      if(e.ctrlKey||e.metaKey){
        const before=k,mx=e.clientX,my=e.clientY
        k=Math.max(k0*.35,Math.min(2.4,before*Math.exp(-e.deltaY*.01)))
        if(toFar.current&&k<k0*.64){toFar.current();return}
        if(live&&(k<.55||k>before&&k>.58))field.toggleAttribute('data-compact',k<.55)
        x=mx-(mx-x)*k/before;y=my-(my-y)*k/before
      }else{x-=e.deltaX;y-=e.deltaY}
      paint()
      clearTimeout(timer);timer=window.setTimeout(()=>{field.style.transition=''},120)
    }
    const down=(e:PointerEvent)=>{
      if(e.button!==0||(e.target as Element).closest('.nd,button,.ehit'))return
      shifted.current=false;drag={x:e.clientX,y:e.clientY,left:x,top:y}
    }
    const move=(e:PointerEvent)=>{
      if(!drag)return
      const dx=e.clientX-drag.x,dy=e.clientY-drag.y
      if(!shifted.current&&Math.hypot(dx,dy)<5)return
      manual=shifted.current=true;field.style.transition='none';el.style.cursor='grabbing'
      x=drag.left+dx;y=drag.top+dy;paint()
    }
    const up=()=>{
      if(!drag)return
      drag=undefined;el.style.cursor='';field.style.transition=''
      window.setTimeout(()=>{shifted.current=false},30)
    }
    const shortcut=(e:KeyboardEvent)=>{
      if((!e.metaKey&&!e.ctrlKey)||e.key!=='0'||document.querySelector('dialog[open]'))return
      e.preventDefault()
      field.style.transition=''
      fit()
    }
    window.addEventListener('keydown',shortcut)
    el.addEventListener('wheel',wheel,{passive:false})
    el.addEventListener('pointerdown',down)
    window.addEventListener('pointermove',move)
    window.addEventListener('pointerup',up)
    window.addEventListener('pointercancel',up)
    return ()=>{
      panels.disconnect();ro.disconnect();clearTimeout(timer);field.style.transition=''
      window.removeEventListener('keydown',shortcut)
      el.removeEventListener('wheel',wheel);el.removeEventListener('pointerdown',down)
      window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',up)
      window.removeEventListener('pointercancel',up)
    }
  },[zoom])
  // 建立回执可能比工作区快照先到。新框实际出现时补定位，后续刷新保留手动平移。
  useLayoutEffect(()=>{
    if(selected&&(selected===clicked.current||!zoom&&selectedFrame))center.current(selected,selected===clicked.current)
    clicked.current=undefined
  },[selected,zoom,selectedFrame])
  return {shifted,clicked}
}

export function Scene({frames,nodes,links,zoom,selected,related,clear,far,workspace,deliveries,period,cursor}:Layout) {
  const stage=useRef<HTMLElement>(null), world=useRef<HTMLDivElement>(null)
  const [hover,show]=useState<{x:number;y:number;name:string;hint?:string}>()
  const tip=useRef<HTMLDivElement>(null)
  useLayoutEffect(()=>{
    if(!tip.current||!hover)return
    const {offsetHeight:h,offsetWidth:w}=tip.current
    tip.current.style.top=Math.min(innerHeight+4,Math.max(h+20,hover.y))+'px'
    tip.current.style.left=Math.max(w/2+8,Math.min(innerWidth-w/2-8,hover.x))+'px'
  },[hover])
  const focus=frames.find(f=>f.id===zoom)
  const prior=useRef(new Set(frames.map(f=>f.id)))
  const selectedFrame=!!workspace&&!!selected&&!prior.current.has(selected)&&frames.some(f=>f.id===selected)
  const {shifted,clicked}=useCamera(stage,world,focus?.id,selected,selectedFrame,far,()=>show(undefined))
  useLayoutEffect(()=>{
    if(workspace&&!matchMedia('(prefers-reduced-motion:reduce)').matches){
      for(const el of world.current!.querySelectorAll<HTMLElement>('.fr')){
        if(!prior.current.has(el.dataset.k!))el.animate([{opacity:0,transform:'translateY(16px) scale(.96)'},{opacity:1,transform:'none'}],
          {duration:420,easing:'cubic-bezier(.2,.8,.2,1)'})
      }
    }
    prior.current=new Set(frames.map(f=>f.id))
  },[frames])
  const canvas=useMesh(stage,links,deliveries,period,cursor)
  const cls=(f:Target)=>' '+(f.cls||'')+(related.has(f.id)?' rel':'')+(selected===f.id?' sel':'')
  const node=(n:NodeCard)=>{
    const Element=n.button?'button':'div'
    const select=()=>{
      if(workspace&&n.cls?.includes('live-node'))clicked.current=n.id
      n.pick()
    }
    return <Element key={n.id} data-k={n.id} data-anchor={n.id} className={'nd'+cls(n)}
      aria-label={n.name} data-scene-tip={n.hint?true:undefined} role={n.button?undefined:'button'} tabIndex={0} onClick={e=>{
        if(!(e.target as HTMLElement).closest('button:not(.nd)'))select()
      }} onDoubleClick={n.zoom} onKeyDown={e=>{if(e.target===e.currentTarget&&e.key==='Enter'&&!n.button)select()}}
      onMouseOver={e=>{
        const inner=(e.target as HTMLElement).closest<HTMLElement>('[data-hint]')
        if(!inner&&!n.hint){show(undefined);return}
        const rect=(inner??e.currentTarget).getBoundingClientRect()
        show({x:rect.x+rect.width/2,y:rect.y,name:inner?.dataset.label||n.name,hint:inner?.dataset.hint??n.hint})
      }} onMouseLeave={()=>show(undefined)} style={vars({'--c':n.c})}>{n.content}</Element>
  }
  const left=workspace&&frames.length>2?frames.find(f=>f.cards.length===1&&f.cards[0].cls?.includes('live-node')):undefined
  const frame=(f:Frame)=><div key={f.id} data-k={f.id} className={'fr'+cls(f)+(f.id===zoom?' expanded':'')}
    style={vars({'--cols':f.columns,'--c':f.c})}>
    <button className={'fl'+cls(f)} data-k={f.id} data-anchor={f.id} onClick={f.pick} onDoubleClick={f.zoom} title={f.name}>
      {f.content}</button>
    {f.source&&<button className="source-entry" onClick={f.source}>源码目录</button>}
    {f.cards.map(node)}
    {!!f.released&&<button className="release-entry" onClick={f.showGroups}>已释放 {f.released} 个群 ›</button>}
  </div>
  // 框的留白可选择目标，但不拦截下层连线。实体卡片直接接收指针。
  const background=(e:React.MouseEvent,double=false)=>{
    if(shifted.current||(e.target as Element).closest('.nd,button,.ehit'))return
    const hit=[...world.current!.querySelectorAll<HTMLElement>('.fr')].find(el=>{
      const r=el.getBoundingClientRect()
      return e.clientX>=r.left&&e.clientX<=r.right&&e.clientY>=r.top&&e.clientY<=r.bottom
    })
    const frame=frames.find(f=>f.id===hit?.dataset.k)
    if(frame)(double?frame.zoom:frame.pick)()
    else if(!double)clear()
  }
  return <>
    <main id="stage" ref={stage} onClick={e=>background(e)} onDoubleClick={e=>background(e,true)} onMouseLeave={()=>show(undefined)}>
      <canvas className="mesh" ref={canvas} aria-hidden="true"/>
      <div id="world" ref={world} className={(workspace?'live-world ':'')+(related.size?'focus ':'')+(focus?'zoomed':'')}>
        <div id="nodes">
          <div className="scene-head">
            {nodes.filter(n=>!n.cls?.includes('service')).map(node)}
            {left&&frame(left)}
            <div className="scene-services">{nodes.filter(n=>n.cls?.includes('service')).map(node)}</div>
          </div>
          <div className="scene-goals">
            {frames.filter(f=>f!==left).map(frame)}
          </div>
        </div>
      </div>
      {/* 这里只保留透明命中区，让曲线同样可用键盘选中。所有可见路径和动画都由 canvas 绘制。 */}
      <svg id="edges" width="100%" height="100%">
        {links.map(e=><path key={e.id} className={'ehit'+(e.count?' ecount':'')} role="button" tabIndex={0} aria-label={e.name}
          aria-description={e.hint} data-count={e.count}
          data-from={e.a} data-to={e.b} onClick={e.pick}
          onKeyDown={ev=>{if(ev.key==='Enter'||ev.key===' '){ev.preventDefault();e.pick()}}}
          onMouseEnter={ev=>show({x:ev.clientX,y:ev.clientY,name:e.name,hint:e.hint})} onMouseLeave={()=>show(undefined)}/>)}
      </svg>
    </main>
    {hover&&<div id="hov" className="show" ref={tip}>
      <b>{hover.name}</b>{hover.hint&&<small>{hover.hint}</small>}</div>}
  </>
}
