import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { DrawerCommand, Navigate } from '../api'

const key='e0.drawer.height'
const grip=20
const maximum=()=>innerHeight-60
const clamp=(h:number)=>Math.round(Math.max(.4*innerHeight,Math.min(maximum(),h)))
function initial(){
  const saved=Number(localStorage.getItem(key))
  return clamp((saved>=.4&&saved<=1?saved:.78)*innerHeight)
}
type Discussion=Extract<DrawerCommand,{kind:'discuss'}>

export function useDrawer(chat:(to:Navigate)=>void,talk:(open:boolean)=>void,report:(err:unknown)=>void){
  const [shown,show]=useState(false)
  const [title,setTitle]=useState('团队')
  const [discussion,setDiscussion]=useState<Discussion>()
  const sequence=useRef(0)
  const active=useRef(false)
  const visit=useRef<((title:string|{goal_id:string})=>void)|undefined>(undefined)
  const preserve=useRef<(()=>void)|undefined>(undefined)
  const hide=useCallback(()=>{sequence.current++;active.current=false;show(false);setDiscussion(undefined)},[])
  // 来自独立窗口或回执的导航不能当成主动取消讨论。
  const leave=useCallback((reopen=false)=>{
    try{preserve.current?.()}catch(err){report(err);return false}
    sequence.current++
    active.current=reopen
    setDiscussion(undefined)
    show(reopen)
    return true
  },[report])
  const finish=useCallback(()=>{
    setDiscussion(undefined)
    talk(false)
  },[talk])
  useEffect(()=>window.e0.onDrawer?.(command=>{
    if(command.kind==='page'){
      localStorage.setItem('e0.drawer.page',command.page)
    }else if(command.kind==='show'){
      setTitle(command.mode==='research'?'研究':'团队')
      leave(true)
    }else if(command.kind==='hide'){
      if(leave()&&command.visit)visit.current?.(command.visit)
    }else if(command.kind==='discuss'&&active.current){
      const ticket=++sequence.current
      const image=new Image()
      image.src=command.image
      image.decode().then(()=>{
        if(ticket!==sequence.current)return
        setDiscussion(command)
        chat({goal_id:command.destination.goal_id})
      }).catch(report)
    }
  }),[chat,leave,report])
  const discuss=discussion&&{destination:discussion.destination,finish,preserve,keep:()=>{hide();talk(true)}}
  return {title,shown,hide,leave,visit,discuss,preview:discussion?.image}
}

// 伸缩由工作区驱动。顶边与独立视图共享同一帧的坐标，滑入滑出时视图保持最终高度。
export function Drawer({title,shown,hide,preview,report}:{
  title:string;shown:boolean;hide:()=>void;preview?:string;report:(err:unknown)=>void
}){
  const [mounted,mount]=useState(false)
  const [height,setHeight]=useState(initial)
  const [settled,settle]=useState(false)
  const shell=useRef<HTMLElement>(null)
  const shade=useRef<HTMLDivElement>(null)
  const offset=useRef(1)
  const drag=useRef<{y:number;height:number;moved:boolean}|null>(null)
  const last=useRef('')
  const paint=useCallback((progress:number)=>{
    if(!shell.current)return
    offset.current=progress
    const distance=Math.round(progress*height)
    const top=Math.max(60,innerHeight-height+distance)
    // 回弹时只向上扩展，始终覆盖到窗口底部。下滑时保持原高度，避免子视图反复重排。
    const full=Math.max(height,innerHeight-top)
    shell.current.style.height=full+'px'
    shell.current.style.transform='translateY('+(top-innerHeight+full)+'px)'
    if(shade.current)shade.current.style.opacity=String(Math.max(0,Math.min(1,1-progress)))
    const frame=preview||progress>=1?{visible:false as const}:{visible:true as const,y:top+grip,height:full-grip}
    const id=JSON.stringify(frame)
    if(id===last.current)return
    last.current=id
    void window.e0.drawerFrame?.(frame).catch(report)
  },[height,preview,report])
  useLayoutEffect(()=>{
    if(shown&&!mounted)mount(true)
    if(mounted)paint(offset.current)
  },[shown,mounted,paint])
  const current=useRef(paint)
  current.current=paint
  useLayoutEffect(()=>{
    if(!mounted)return
    settle(false)
    const start=performance.now()
    const distance=offset.current
    const reduce=matchMedia('(prefers-reduced-motion:reduce)').matches
    const duration=reduce?0:shown?280:220
    let frame=0
    const move=(now:number)=>{
      const t=duration?Math.min(1,Math.max(0,(now-start)/duration)):1
      // 小幅回弹贴近原有弹层的运动，最高档不越过主窗口顶栏。
      const y=shown?distance*(1-t)**3*(1-2.6*t):distance+(1-distance)*t*t*(2-t)
      current.current(t<1?y:shown?0:1)
      if(t<1)frame=requestAnimationFrame(move)
      else if(shown)settle(true)
      else mount(false)
    }
    frame=requestAnimationFrame(move)
    return ()=>cancelAnimationFrame(frame)
  },[mounted,shown])
  useEffect(()=>{
    const resize=()=>{setHeight(initial());requestAnimationFrame(()=>current.current(offset.current))}
    window.addEventListener('resize',resize)
    return ()=>window.removeEventListener('resize',resize)
  },[])
  function commit(next:number){
    const h=clamp(next)
    const stops=[innerHeight*.5,innerHeight*.78,maximum()]
    const snapped=clamp(stops.find(n=>Math.abs(n-h)<=20)??h)
    localStorage.setItem(key,String(snapped===maximum()?1:snapped/innerHeight))
    setHeight(snapped)
  }
  if(!mounted)return null
  return <>
    <div id="drawer-shade" ref={shade} onClick={hide}/>
    <section id="drawer" className="surface" aria-label={title} ref={shell} data-open={settled&&shown}
      style={{height}} inert={!!preview}>
      <button id="drawer-grip" aria-label={'收起'+title} title="点击收起，拖动调整高度" aria-expanded={shown}
        onPointerDown={e=>{
          if(e.button!==0)return
          e.currentTarget.setPointerCapture(e.pointerId)
          drag.current={y:e.clientY,height,moved:false}
        }}
        onPointerMove={e=>{
          const start=drag.current
          if(!start)return
          if(Math.abs(e.clientY-start.y)>3)start.moved=true
          if(start.moved)setHeight(clamp(start.height+start.y-e.clientY))
        }}
        onPointerUp={e=>{
          const start=drag.current
          if(!start)return
          drag.current=null
          if(start.moved)commit(start.height+start.y-e.clientY)
          else hide()
        }}
        onLostPointerCapture={()=>{if(drag.current){commit(height);drag.current=null}}}
        onClick={e=>{if(!e.detail)hide()}}
        onKeyDown={e=>{
          if(!['ArrowUp','ArrowDown','Home','End'].includes(e.key))return
          e.preventDefault()
          commit(e.key==='Home'?maximum():e.key==='End'?.4*innerHeight:height+(e.key==='ArrowUp'?32:-32))
        }}><span/></button>
      {preview&&<img className="drawer-preview" alt="" src={preview}/>}
    </section>
    {preview&&<div className="discuss-shade"/>}
  </>
}
