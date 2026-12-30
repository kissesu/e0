import { useLayoutEffect, useRef, type ReactNode, type RefObject } from 'react'
import { useWorkspace } from './common'
import { Icon } from './icons'
import { Back } from './kit'
import { available } from './scene'
import { packet } from './waterfall'

export interface Box {x:number;y:number;w:number;h:number}
// room 是卡片向下可以长到的高度。内容变多时卡片随之变高，到这里才滚动。
type Spot=Box&{side:'left'|'right'|'top'|'bottom';room:number}
const clamp=(x:number,a:number,b:number)=>Math.max(a,Math.min(x,b))
const overlap=(a:Box,b:Box)=>Math.max(0,Math.min(a.x+a.w,b.x+b.w)-Math.max(a.x,b.x))*
  Math.max(0,Math.min(a.y+a.h,b.y+b.h)-Math.max(a.y,b.y))
const rect=(e:HTMLElement)=>({x:e.offsetLeft,y:e.offsetTop,w:e.offsetWidth,h:e.offsetHeight})

function chooseSpot(stage:HTMLElement,world:HTMLElement,source:HTMLElement,card:HTMLElement,member?:string){
  const free=available(stage),origin=world.getBoundingClientRect(),k=origin.width/world.offsetWidth
  const left=(free.x-origin.x)/k,right=left+free.w/k,top=(free.y-origin.y)/k,bottom=top+free.h/k
  const a=rect(source),gap=56
  const w=Math.min(400,right-left),h=Math.min(card.offsetHeight,bottom-top),reach=Math.min(680,bottom-top)
  const x=clamp(a.x+(a.w-w)/2,left,right-w),y=clamp(a.y-10,top,bottom-reach)
  const candidates:Spot[]=[]
  const wr=Math.min(w,right-a.x-a.w-gap),wl=Math.min(w,a.x-gap-left)
  const hb=Math.min(h,bottom-a.y-a.h-gap),ht=Math.min(h,a.y-gap-top)
  const below=Math.max(top,a.y+a.h+gap)
  if(wr>0)candidates.push({side:'right',x:Math.max(left,a.x+a.w+gap),y,w:wr,h,room:bottom-y})
  if(wl>0)candidates.push({side:'left',x:Math.min(right,a.x-gap)-wl,y,w:wl,h,room:bottom-y})
  if(hb>0)candidates.push({side:'bottom',x,y:below,w,h:hb,room:bottom-below})
  // 在群卡上方时卡底贴着连线，高度固定为打开时的内容高度。
  if(ht>0)candidates.push({side:'top',x,y:Math.min(bottom,a.y-gap)-ht,w,h:ht,room:ht})
  // 手动放到群卡占满窗口时，右侧仍然可随画布一起拖进来。
  if(!candidates.length)candidates.push({side:'right',x:a.x+a.w+gap,y,w,h,room:bottom-y})
  // 本人卡很小，按它自身被遮住的比例计分，避免用整张本人卡换取少压一小块动态。
  const obstacles=[...world.querySelectorAll<HTMLElement>('.nd,.tf:not([hidden])')].filter(e=>e!==source).map(e=>{
    const b=rect(e)
    return {...b,weight:e.matches('.me,.core')?8*w*h/(b.w*b.h):e.matches('.rel,.lit')?4:e.matches('.tf')?.6:1}
  })
  const talk=document.querySelector('#talk.open')?.getBoundingClientRect()
  if(talk)obstacles.push({x:(talk.left-origin.left)/k,y:(talk.top-origin.top)/k,w:talk.width/k,h:talk.height/k,weight:30})
  const score=(p:Spot)=>{
    const vertical=p.side==='top'||p.side==='bottom'
    return obstacles.reduce((sum,b)=>sum+overlap(p,b)*b.weight,0)/(p.w*p.h)+
      (1-p.w*p.h/(w*h))*5+(p.w<300||p.h<Math.min(h,180)?20:0)+(vertical?(member?10:.25):0)
  }
  const best=candidates.sort((a,b)=>score(a)-score(b))[0]
  if(best.w<w){
    card.style.width=best.w+'px'
    best.h=Math.min(card.offsetHeight,bottom-top)
    if(best.side==='left'||best.side==='right'){
      best.y=clamp(a.y-10,top,bottom-reach)
      best.room=bottom-best.y
    }
  }
  return best
}

function branch(source:HTMLElement,b:Spot,rowY?:number){
  const a=rect(source)
  if(b.side==='left'||b.side==='right'){
    const right=b.side==='right'
    const sx=right?a.x+a.w:a.x,tx=right?b.x:b.x+b.w
    const sy=rowY??a.y+Math.min(30,a.h/2)
    const ty=clamp(sy,b.y+18,b.y+b.h-18),mid=(tx+sx)/2
    return {sx,sy,tx,ty,d:'M'+sx+' '+sy+'C'+mid+' '+sy+' '+mid+' '+ty+' '+tx+' '+ty}
  }
  // 从群详情进入成员时保留原来的卡位，即使详情在上下方，连线也要从所选的行出发。
  if(rowY!=null){
    const right=b.x+b.w/2>=a.x+a.w/2
    const sx=right?a.x+a.w:a.x,sy=rowY
    const tx=clamp(sx,b.x+20,b.x+b.w-20),ty=b.side==='bottom'?b.y:b.y+b.h
    return {sx,sy,tx,ty,d:'M'+sx+' '+sy+'C'+(sx+(right?36:-36))+' '+sy+' '+tx+' '+(ty+sy)/2+' '+tx+' '+ty}
  }
  const sx=clamp(b.x+b.w/2,a.x+20,a.x+a.w-20),tx=clamp(sx,b.x+20,b.x+b.w-20)
  const sy=b.side==='bottom'?a.y+a.h:a.y,ty=b.side==='bottom'?b.y:b.y+b.h,mid=(ty+sy)/2
  return {sx,sy,tx,ty,d:'M'+sx+' '+sy+'C'+sx+' '+mid+' '+tx+' '+mid+' '+tx+' '+ty}
}

export function CanvasDetail({anchor,member,rowY,world,stage,children,previous,identity,scroll,close}:{
  anchor:string;member?:string;rowY?:number;world:RefObject<HTMLDivElement|null>;stage:RefObject<HTMLElement|null>
  children:ReactNode;previous?:string;identity?:string;scroll?:number;close:()=>void
}){
  const {back,talk}=useWorkspace()
  const card=useRef<HTMLElement>(null),wire=useRef<SVGPathElement>(null)
  const spot=useRef<Spot|undefined>(undefined)
  const last=useRef(-Infinity)
  useLayoutEffect(()=>{
    const root=world.current!,box=card.current!,path=wire.current!
    const source=root.querySelector<HTMLElement>('[data-anchor="'+CSS.escape(anchor)+'"]')!
    const reduced=matchMedia('(prefers-reduced-motion:reduce)').matches
    const first=!spot.current
    const b=spot.current??=chooseSpot(stage.current!,root,source,box,member)
    const {sx,sy,tx,ty,d}=branch(source,b,rowY)
    path.setAttribute('d',d)
    const [start,end]=path.parentNode!.querySelectorAll('rect')
    for(const [e,x,y] of [[start,sx,sy],[end,tx,ty]] as const){
      e.setAttribute('x',String(x-3.5));e.setAttribute('y',String(y-3.5))
    }
    if(first){
      Object.assign(box.style,{left:b.x+'px',top:b.y+'px',width:b.w+'px'},b.side==='top'?{height:b.h+'px'}:{maxHeight:b.room+'px'})
      const chat=document.querySelector('#talk.open')?.getBoundingClientRect()
      if(chat){
        const r=box.getBoundingClientRect()
        if(r.left<chat.right&&r.right>chat.left&&r.bottom>chat.top&&r.top<chat.bottom)talk(false)
      }
      if(!reduced){
        const length=path.getTotalLength()
        path.animate([{strokeDasharray:length,strokeDashoffset:length},{strokeDasharray:length,strokeDashoffset:0}],
          {duration:320,easing:'cubic-bezier(.2,.8,.2,1)'})
        const from=({left:'14px,0',right:'-14px,0',top:'0,14px',bottom:'0,-14px'})[b.side]
        box.animate([{opacity:0,transform:'translate('+from+') scale(.985)'},{opacity:1,transform:'none'}],
          {duration:340,delay:100,fill:'backwards',easing:'cubic-bezier(.2,.8,.2,1)'})
      }
    }
  },[anchor,member,rowY])
  useLayoutEffect(()=>{
    const inside=card.current!.querySelector<HTMLElement>('.in')!
    inside.scrollTop=scroll??0
    if(matchMedia('(prefers-reduced-motion:reduce)').matches)return
    // 只在可见正文变化时提示，计时器和切换成员不算新内容。
    const changes=new MutationObserver(records=>{
      if(records.every(r=>r.target.parentElement?.closest('[data-clock]')))return
      const now=performance.now()
      if(now-last.current<1600)return
      last.current=now
      packet(wire.current!,'#2b64fa')
    })
    changes.observe(inside,{childList:true,characterData:true,subtree:true})
    return ()=>changes.disconnect()
  },[anchor,member,identity,scroll])
  return <>
    <svg className="branch" width="100%" height="100%" aria-hidden="true">
      <path ref={wire}/><rect width="7" height="7" rx="1.8"/><rect width="7" height="7" rx="1.8"/>
    </svg>
    <section id="card" className="canvas-detail" ref={card} data-source={anchor}>
      <button className="close-card" aria-label="关闭卡片" onClick={close}><Icon name="x"/></button>
      <div className="in" key={identity}>{previous&&<Back title={previous} onClick={back}/>}{children}</div>
    </section>
  </>
}
