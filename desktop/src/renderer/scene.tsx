import { Fragment, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { vars } from './kit'

export type Rect={x:number;y:number;w:number;h:number}
interface Target {
  id:string; c:string; cls?:string; name:string; hint?:string; content:ReactNode; pick:()=>void
}
export type Frame=Target & Rect & {zoom:()=>void;right?:boolean}
export type NodeCard=Target & {x:number;y:number;w?:number;center?:boolean;button?:boolean;zoom?:()=>void}
export type Link={
  a:string;b:string;id?:string;kind?:'h'|'v'|'bend';pa?:number;pb?:number;dash?:boolean;width?:number
  count?:number;active?:boolean;name:string;hint?:string;pick:()=>void
}
export type Delivery={seq:number;source:string;target:string}
interface Layout {
  deliveries?:Delivery[]
  w:number; h:number; view:Rect; frames:Frame[]; nodes:NodeCard[]; links:Link[]
  zoom?:string;selected?:string;related:Set<string>;clear:()=>void;far?:()=>void
}
// 相邻卡片沿设计曲线相连。隔着其他群时，在两列之间找不经过卡片的通道。
function curve(a:Rect,b:Rect,e:Link,boxes:Record<string,Rect>) {
  const toRight=b.x>a.x
  let x=a.x+a.w*(e.pa??.5),y=a.y+a.h,u=b.x+b.w*(e.pb??.5),v=b.y
  let d=''
  if(e.kind==='h'){
    x=toRight?a.x+a.w:a.x;y=a.y+a.h*(e.pa??.5);u=toRight?b.x:b.x+b.w;v=b.y+b.h*(e.pb??.5)
    const k=Math.max(30,Math.abs(u-x)*.5)*(toRight?1:-1)
    d=`M${x} ${y}C${x+k} ${y} ${u-k} ${v} ${u} ${v}`
  }else if(e.kind==='bend'){
    x=a.x+a.w*(e.pa??(toRight?.72:.28));u=toRight?b.x:b.x+b.w;v=b.y+b.h*(e.pb??.5)
    const q=toRight?u-30:u+30
    d=`M${x} ${y}C${x} ${v} ${x} ${v} ${q} ${v}L${u} ${v}`
  }else{
    const k=Math.max(36,(v-y)*.55)
    d=`M${x} ${y}C${x} ${y+k} ${u} ${v-k} ${u} ${v}`
  }
  const midX=(x+u)/2,midY=(y+v)/2
  if(e.kind==='v'&&v-y>60){
    const around=Object.values(boxes).filter(r=>r!==a&&r!==b&&r.y+r.h>y&&r.y<v)
    const k=(v-y)*.55
    const blocked=around.some(r=>{
      if(Math.min(u,x)>r.x+r.w+7||Math.max(u,x)<r.x-7)return false
      for(let i=1;i<40;i++){
        const t=i/40,q=1-t,s=t*t*(1+2*q)
        const cx=x+(u-x)*s,cy=y+(v-y)*s+3*q*t*k*(q-t)
        if(cx>=r.x-7&&cx<=r.x+r.w+7&&cy>=r.y-7&&cy<=r.y+r.h+7)return true
      }
      return false
    })
    if(blocked){
      const lanes=[x,u,midX,...around.flatMap(r=>[r.x-14,r.x+r.w+14])].sort((p,q)=>Math.abs(p-midX)-Math.abs(q-midX))
      const clear=(p:number,q:number,h:number)=>!around.some(r=>h>=r.y-4&&h<=r.y+r.h+4&&Math.min(p,q)<r.x+r.w+4&&Math.max(p,q)>r.x-4)
      for(const col of lanes){
        if(around.some(r=>col>r.x-8&&col<r.x+r.w+8&&r.y+r.h>y+14&&r.y<v-14))continue
        if(!clear(x,col,y+12)||!clear(col,u,v-12))continue
        const dx=Math.sign(col-x)*Math.min(10,Math.abs(x-col)/2),du=Math.sign(col-u)*Math.min(10,Math.abs(u-col)/2)
        d=`M${x} ${y} Q${x} ${y+12} ${x+dx} ${y+12} H${col-dx} Q${col} ${y+12} ${col} ${y+24} V${v-24} Q${col} ${v-12} ${col-du} ${v-12} H${u+du} Q${u} ${v-12} ${u} ${v}`
        return {x,y,u,v,d,midX:col,midY}
      }
    }
  }
  return {x,y,u,v,d,midX,midY}
}

export function Scene({w,h,frames,nodes,links,zoom,view,selected,related,clear,far,deliveries=[]}:Layout) {
  const stage=useRef<HTMLElement>(null), world=useRef<HTMLDivElement>(null)
  const [boxes,setBoxes]=useState<Record<string,Rect>>({})
  const [hover,show]=useState<{x:number;y:number;name:string;hint?:string}>()
  const shifted=useRef(false)
  const fitted=useRef(false)
  const center=useRef<(id:string)=>void>(()=>{})
  const toFar=useRef(far)
  const frame=frames.find(f=>f.id===zoom)
  const bounds=frame?{x:frame.x-30,y:frame.y-40,w:frame.w+60,h:frame.h+70}:view
  const key=JSON.stringify(nodes.map(n=>[n.id,n.x,n.y,n.w]))
  useLayoutEffect(()=>{toFar.current=far})
  useLayoutEffect(()=>{
    const items=Array.from(world.current!.querySelectorAll<HTMLElement>('.nd'))
    const measure=()=>{
      const data:Record<string,Rect>={}
      for(const el of items){
        const w=el.offsetWidth
        data[el.dataset.k!]={x:el.offsetLeft-(el.hasAttribute('data-center')?w/2:0),y:el.offsetTop,w,h:el.offsetHeight}
      }
      setBoxes(data)
    }
    const observer=new ResizeObserver(measure)
    items.forEach(el=>observer.observe(el))
    measure()
    return ()=>observer.disconnect()
  },[key])
  useLayoutEffect(()=>{
    const el=stage.current!,field=world.current!
    let k=1,k0=1,x=0,y=0,timer:number|undefined
    let drag:{x:number;y:number;left:number;top:number}|undefined
    const paint=()=>{field.style.transform=`translate(${x.toFixed(1)}px,${y.toFixed(1)}px) scale(${k.toFixed(4)})`}
    // 侧栏能选中画布首屏以外的对象。只在对象出界时平移，不打断滚轮缩放。
    center.current=id=>{
      const target=Array.from(field.querySelectorAll<HTMLElement>('.fr,.nd')).find(el=>el.dataset.k===id)
      if(!target)return
      const w=target.offsetWidth*k,h=target.offsetHeight*k
      const left=target.offsetLeft*k-(target.hasAttribute('data-center')?w/2:0),top=target.offsetTop*k
      const sw=el.clientWidth,sh=el.clientHeight
      let dx=0,dy=0
      if(left+x<-2||left+x+w>sw+2)dx=(sw-w)/2-left-x
      if(top+y<-2||top+y+h>sh+2)dy=(sh-h)/2-top-y
      if(dx||dy){x+=dx;y+=dy;paint()}
    }
    const fit=()=>{
      const sw=el.clientWidth,sh=el.clientHeight
      const whole=Math.min(sw/bounds.w,sh/bounds.h,zoom?1.7:1.25)
      // 常规窗口（宽 1100 以上）里字不缩到看不清：最小 0.8 倍，放不下的部分可以拖动查看。
      k0=k=innerWidth>=1100?Math.max(whole,.8):whole
      x=sw/2-(bounds.x+bounds.w/2)*k
      y=k>whole&&bounds.h*k>sh?16-bounds.y*k:sh/2-(bounds.y+bounds.h/2)*k
      if(!fitted.current){
        field.style.transition='none';paint();void field.offsetWidth;field.style.transition='';fitted.current=true
      }else paint()
    }
    fit()
    const ro=new ResizeObserver(fit);ro.observe(el)
    const wheel=(e:WheelEvent)=>{
      if(!e.ctrlKey&&!e.metaKey){
        const cell=(e.target as Element).closest<HTMLElement>('.mrow.one,.fl b,.frame-name,.tl b,.tt small')
        if(cell&&(Math.abs(e.deltaX)>Math.abs(e.deltaY)?cell.scrollWidth>cell.clientWidth:cell.scrollHeight>cell.clientHeight))return
      }
      e.preventDefault()
      show(undefined)
      field.style.transition='none'
      if(e.ctrlKey||e.metaKey){
        const before=k,r=el.getBoundingClientRect(),mx=e.clientX-r.left,my=e.clientY-r.top
        k=Math.max(k0*.35,Math.min(2.4,before*Math.exp(-e.deltaY*.01)))
        if(toFar.current&&k<k0*.64){toFar.current();return}
        x=mx-(mx-x)*k/before;y=my-(my-y)*k/before
      }else{x-=e.deltaX;y-=e.deltaY}
      paint()
      clearTimeout(timer);timer=window.setTimeout(()=>{field.style.transition=''},120)
    }
    const down=(e:PointerEvent)=>{
      if(e.button!==0||(e.target as Element).closest('.nd,.fl,.ehit'))return
      shifted.current=false;drag={x:e.clientX,y:e.clientY,left:x,top:y}
    }
    const move=(e:PointerEvent)=>{
      if(!drag)return
      const dx=e.clientX-drag.x,dy=e.clientY-drag.y
      if(!shifted.current&&Math.hypot(dx,dy)<5)return
      shifted.current=true;field.style.transition='none';el.style.cursor='grabbing'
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
      ro.disconnect();clearTimeout(timer);field.style.transition=''
      window.removeEventListener('keydown',shortcut)
      el.removeEventListener('wheel',wheel);el.removeEventListener('pointerdown',down)
      window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',up)
      window.removeEventListener('pointercancel',up)
    }
  },[bounds.x,bounds.y,bounds.w,bounds.h,zoom])
  useLayoutEffect(()=>{
    if(!zoom&&selected)center.current(selected)
  },[selected,zoom,key,bounds.w,bounds.h])
  const colors=new Map(nodes.map(n=>[n.id,n.c]))
  const curves=links.flatMap((e,i)=>{
    const a=boxes[e.a],b=boxes[e.b]
    if(!a||!b)return []
    const rel=selected===e.id&&!!selected||related.has(e.a)&&related.has(e.b)
    return [{e,i,rel:rel?' rel':'',...curve(a,b,e,boxes)}]
  })
  const cls=(f:Target)=>' '+(f.cls||'')+(related.has(f.id)?' rel':'')+(selected===f.id?' sel':'')
  const svg={width:w,height:h,viewBox:`0 0 ${w} ${h}`}
  return <>
    <main id="stage" ref={stage} onClick={e=>{
      if(!shifted.current&&!(e.target as Element).closest('.nd,.fl,.fr,.ehit'))clear()
    }} onMouseLeave={()=>show(undefined)}>
      <div id="world" ref={world} style={{width:w,height:h}} className={(related.size?'focus ':'')+(frame?'zoomed':'')}>
        <div id="frames">{frames.map(f=><div key={f.id} data-k={f.id} className={'fr'+cls(f)}
          onClick={()=>{if(!shifted.current)f.pick()}} onDoubleClick={f.zoom}
          style={{left:f.x,top:f.y,width:f.w,height:f.h,...vars({'--c':f.c})}}/>)}</div>
        <svg id="edges" {...svg}>
          {curves.map(({e,i,rel,d,x,y,u,v,midX,midY})=><Fragment key={e.id||i}>
            <defs><linearGradient id={'eg'+i} gradientUnits="userSpaceOnUse" x1={x} y1={y} x2={u} y2={v}>
              <stop offset="0" stopColor={colors.get(e.a)}/><stop offset="1" stopColor={colors.get(e.b)}/></linearGradient></defs>
            <path className={'eg'+rel+(e.dash?' dash':'')} d={d}/>
            <path className="ehit" d={d} onClick={e.pick} role="button" tabIndex={0} aria-label={e.name}
              onKeyDown={ev=>{if(ev.key==='Enter')e.pick()}}
              onMouseEnter={ev=>show({x:ev.clientX,y:ev.clientY,name:e.name,hint:e.hint})} onMouseLeave={()=>show(undefined)}/>
            {e.active&&<path d={d} pathLength="100" className="pz flowing" stroke={`url(#eg${i})`} strokeWidth={2.6}/>}
            {deliveries.filter(m=>m.source===e.a&&m.target===e.b||m.source===e.b&&m.target===e.a).map(m=>
              <path key={m.seq} d={d} pathLength="100" className="pz passing" data-from={m.source} data-to={m.target}
                stroke={colors.get(m.target)} style={{animationDirection:m.source===e.a?'normal':'reverse'}}/>)}
            {e.count!=null&&<text className={'ecount'+rel} textAnchor="middle" x={midX} y={midY+3.5}>{e.count}</text>}
          </Fragment>)}
        </svg>
        <div id="nodes">
          {frames.map(f=><button key={f.id} className={'fl'+cls(f)} data-k={f.id}
            onClick={f.pick} onDoubleClick={f.zoom} title={f.name} style={{left:f.right?f.x+f.w-18:f.x+18,maxWidth:f.w-16,
              translate:f.right?'-100%':undefined,top:f.y,...vars({'--c':f.c})}}>{f.content}</button>)}
          {nodes.map(n=>{
            const Element=n.button?'button':'div'
            return <Element key={n.id} data-k={n.id} data-center={n.center?'':undefined} className={'nd'+cls(n)}
              aria-label={n.name} role={n.button?undefined:'button'} tabIndex={0} onClick={e=>{
                if(!(e.target as HTMLElement).closest('button:not(.nd)'))n.pick()
              }} onDoubleClick={n.zoom} onKeyDown={e=>{if(e.target===e.currentTarget&&e.key==='Enter'&&!n.button)n.pick()}}
              onMouseOver={e=>{
                const node=(e.target as HTMLElement).closest<HTMLElement>('[data-hint]')
                if(!node&&!n.hint){show(undefined);return}
                const rect=(node??e.currentTarget).getBoundingClientRect()
                show({x:rect.x+rect.width/2,y:rect.y,name:node?.dataset.label||n.name,hint:node?.dataset.hint??n.hint})
              }} onMouseLeave={()=>show(undefined)}
              style={{left:n.x,top:n.y,width:n.w,translate:n.center?'-50%':undefined,...vars({'--c':n.c})}}>{n.content}
                {deliveries.filter(m=>m.target===n.id).map(m=><i key={m.seq} aria-hidden="true" className="arrive"/>)}
              </Element>
          })}
        </div>
        <svg id="ports" {...svg}>{curves.map(({i,rel,x,y,u,v})=><Fragment key={i}>
          <rect className={'port'+rel} x={x-3.5} y={y-3.5} width={7} height={7} rx={2}/>
          <rect className={'port'+rel} x={u-3.5} y={v-3.5} width={7} height={7} rx={2}/></Fragment>)}</svg>
      </div>
    </main>
    {hover&&<div id="hov" className="show" style={{left:Math.max(130,hover.x),top:Math.max(75,hover.y)}}>
      <b>{hover.name}</b>{hover.hint&&<small>{hover.hint}</small>}</div>}
  </>
}
