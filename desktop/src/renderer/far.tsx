import { useLayoutEffect,useMemo,useRef,useState } from 'react'
import type { NetEdge,Network } from '../monitor-api'
import { graphRenderer,home,type Camera } from './graph'
import { isPast,useObserver } from './observation'
import { color, vars } from './kit'
import { goalHue } from './net-parts'
import { available } from './scene'
import { useMesh } from './mesh'
import { pair } from './traffic'

function layout(data:Network,width:number,height:number){
  const services=data.groups.filter(g=>g.kind==='service')
  const groups=data.goals.map(g=>({
    id:g.id,name:g.id==='e0-self'?'改进 e0':g.name,n:g.group_count+(g.released_count??0),a:g.active_count,live:g.group_count,
    c:goalHue(g),past:isPast(g),state:g.status,service:false,
  }))
  for(const g of services)groups.push({id:g.id,name:g.name,n:1,a:g.status==='协作中'?1:0,live:1,c:'#607aa6',past:false,state:g.status,service:true})
  const ordered=groups.map(g=>{
    const cols=Math.max(10,Math.ceil(Math.sqrt(g.n*1.9)))
    return {...g,cols,w:Math.max(132,cols*9+26),h:Math.max(1,Math.ceil(g.n/cols))*9+52,x:0,y:0}
  }).sort((a,b)=>Number(b.a>0)-Number(a.a>0)||Number(a.past)-Number(b.past)||b.n-a.n)
  const rows:typeof ordered[]=[]
  let line:typeof ordered=[],length=0
  const max=Math.max(180,Math.min(980,width-80))
  for(const box of ordered){
    if(line.length&&length+box.w+22>max){rows.push(line);line=[];length=0}
    length+=box.w+(line.length?22:0)
    line.push(box)
  }
  if(line.length)rows.push(line)
  const wide=Math.max(max,...ordered.map(g=>g.w))
  const total=rows.reduce((n,r)=>n+Math.max(...r.map(x=>x.h))+22,74)
  const scale=Math.max(.01,Math.min(1,(height-30)/total,(width-40)/wide))
  let y=80
  const marks:number[]=[]
  for(const row of rows){
    const w=row.reduce((n,g)=>n+g.w+22,-22)
    let x=(wide-w)/2
    for(const box of row){
      box.x=x;box.y=y
      for(let i=0;i<box.n;i++){
        const tone=parseInt((i<box.a?box.c:i<box.live?'#a7b3c6':'#c9d4e4').slice(1),16)
        marks.push(x+16+(i%box.cols)*9,y+43+Math.floor(i/box.cols)*9,3,0,
          (tone>>16)/255,(tone>>8&255)/255,(tone&255)/255,i<box.live?1:.75)
      }
      x+=box.w+22
    }
    y+=Math.max(...row.map(b=>b.h))+22
  }
  return {boxes:ordered,marks:new Float32Array(marks),wide,total,scale,
    left:(width-wide*scale)/2,top:Math.max(0,(height-total*scale)/2)}
}

export function Far(){
  const {all,network,location:l,go,pick,period}=useObserver()
  const el=useRef<HTMLElement>(null),canvas=useRef<HTMLCanvasElement>(null)
  const renderer=useRef<ReturnType<typeof graphRenderer>|null>(null)
  const [size,resize]=useState({width:0,height:0,x:0,y:0,w:0,h:0})
  const [camera,pan]=useState<Camera>(home)
  const [lost,setLost]=useState(false)
  const [version,restore]=useState(0)
  const [hover,show]=useState<string>()
  const dragged=useRef(false)
  const scene=useMemo(()=>layout(all,size.w,size.h),[all,size])
  const {boxes,marks,wide,total,scale,left,top}=scene
  const x=size.x+left+camera.x,y=size.y+top+camera.y,zoom=scale*camera.zoom
  const {width,height}=size
  useLayoutEffect(()=>{
    const c=canvas.current!,stage=el.current!
    const measure=()=>resize({width:stage.clientWidth,height:stage.clientHeight,...available(stage)})
    const init=()=>{
      try{renderer.current=graphRenderer(c);setLost(false);restore(v=>v+1)}catch{setLost(true)}
    }
    const onLost=(e:Event)=>{e.preventDefault();setLost(true);renderer.current=null}
    const ro=new ResizeObserver(measure)
    ro.observe(stage)
    measure();init()
    c.addEventListener('webglcontextlost',onLost)
    c.addEventListener('webglcontextrestored',init)
    let drag:{x:number;y:number}|undefined
    const move=(e:PointerEvent)=>{
      if(!drag)return
      const dx=e.clientX-drag.x,dy=e.clientY-drag.y
      if(!dragged.current&&Math.hypot(dx,dy)<4)return
      dragged.current=true;drag={x:e.clientX,y:e.clientY}
      pan(prev=>({...prev,x:prev.x+dx,y:prev.y+dy}))
    }
    const down=(e:PointerEvent)=>{if(e.button===0){drag={x:e.clientX,y:e.clientY};dragged.current=false}}
    const up=()=>{drag=undefined;window.setTimeout(()=>{dragged.current=false},20)}
    const wheel=(e:WheelEvent)=>{
      e.preventDefault()
      if(e.ctrlKey||e.metaKey){
        if(e.deltaY<0&&stage.dataset.zoom==='1'){pick({page:'network'});return}
        pan(prev=>({...prev,zoom:Math.min(1,Math.max(.35,prev.zoom*Math.exp(-e.deltaY*.01)))}))
      }else pan(prev=>({...prev,x:prev.x-e.deltaX,y:prev.y-e.deltaY}))
    }
    stage.addEventListener('wheel',wheel,{passive:false})
    stage.addEventListener('pointerdown',down)
    window.addEventListener('pointermove',move)
    window.addEventListener('pointerup',up)
    return ()=>{
      c.removeEventListener('webglcontextlost',onLost);c.removeEventListener('webglcontextrestored',init)
      stage.removeEventListener('wheel',wheel);stage.removeEventListener('pointerdown',down)
      window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',up)
      ro.disconnect();renderer.current?.dispose();renderer.current=null
    }
  },[pick])
  useLayoutEffect(()=>{
    if(width&&height&&renderer.current){
      renderer.current.draw(marks,{x,y,zoom},width,height)
      const data=canvas.current!.dataset
      data.ready='true'
      data.revision=String(Number(data.revision||0)+1)
    }
    // 平移和缩放只改变锚点的变换，失去 WebGL 上下文时也要重测连线。
    el.current!.dispatchEvent(new Event('scene-move'))
  },[marks,version,x,y,zoom,width,height])
  const hit=boxes.find(b=>b.id===hover)
  // 缩得很小时名称按反比放大，屏幕上至少约 10 像素，放不下的用省略号，悬停看全文。
  const style={transform:`translate(${x}px,${y}px) scale(${zoom})`,transformOrigin:'0 0','--lz':Math.max(1,10/(11.5*zoom))} as React.CSSProperties
  const visible=boxes.filter(b=>x+(b.x+b.w)*zoom>0&&x+b.x*zoom<width&&y+(b.y+b.h)*zoom>0&&y+b.y*zoom<height)
  const goalByGroup=new Map(network.groups.map(g=>[g.id,g.goal_id||g.id]))
  const latest=new Map<string,NetEdge>()
  for(const edge of network.edges)for(const endpoint of [edge.source,edge.target]){
    const goal=goalByGroup.get(endpoint)
    if(!goal||goal==='core')continue
    if((edge.last_seq??0)>(latest.get(goal)?.last_seq??0))latest.set(goal,edge)
  }
  const select=(b:typeof boxes[number])=>{
    if(dragged.current)return
    show(undefined)
    if(b.service)go({page:'groups',group_id:b.id,far:false})
    else go({page:'goal',goal_id:b.id,label:b.name,far:b.past,zoom:b.past?undefined:b.id})
  }
  const links=visible.map(b=>({id:pair('core',b.id),a:'core',b:b.id,name:b.name,c:latest.get(b.id)?.last_target==='core'?b.c:'#2b64fa',
    stamp:latest.get(b.id)?.last_seq,reverse:latest.get(b.id)?.last_target==='core',
    dim:!!l.goal_id&&l.goal_id!==b.id,pick:()=>select(b)}))
  const mesh=useMesh(el,links,undefined,JSON.stringify([period.from,period.to]),network.cursor)
  return <>
    <main id="stage" ref={el} className="farview" data-zoom={camera.zoom}>
      <canvas className="mesh" ref={mesh} aria-hidden="true"/>
      <svg width={wide} height={total} style={{...style,overflow:'visible'}} aria-hidden="true">
        <rect width="140" height="40" x={wide/2-70} rx="12" fill="var(--far-active,#ffffffee)" stroke="var(--acc)" strokeWidth="1.5"/>
        {visible.map(b=><rect key={b.id} x={b.x} y={b.y} rx={14} width={b.w} height={b.h}
          fill={b.id===hover||l.goal_id===b.id?'var(--far-active,#ffffffde)':'var(--far-card,#ffffff94)'}
          stroke={b.id===hover||l.goal_id===b.id?'var(--acc)':'var(--far-border,#ffffffd8)'} strokeWidth="1.5"/>)}
      </svg>
      <canvas ref={canvas} id="far" data-network="history" data-nodes={marks.length/8} data-edges={boxes.length} data-lost={lost} style={{width,height}} role="img" aria-label="全部历史群图谱"/>
      <div id="farl" style={style}>
        <button className="far-core" data-anchor="core" data-jump="" style={vars({left:wide/2-70,'--target':color.blue})} onClick={()=>go({page:'groups',group_id:'core',far:false})}>核心群</button>
        {visible.map(b=><button key={b.id} className="far-item" data-anchor={b.id} aria-label={b.name}
          data-jump="" style={vars({left:b.x,top:b.y,width:b.w,height:b.h,'--target':b.c})} onMouseEnter={()=>show(b.id)} onMouseLeave={()=>show(undefined)}
          onClick={()=>select(b)}>
          <span className="farlbl" title={b.name}>{b.name}<small> · {b.n}</small></span>
          {lost&&<small className="far-fallback">运行 {b.a} · 已释放 {b.n-b.live}</small>}
        </button>)}
      </div>
      {lost&&<div className="gl-issue" role="status">WebGL 2 暂不可用，仍可查阅目标、群与事件记录。</div>}
    </main>
    {hit&&<div id="hov" className="show" style={{left:Math.min(innerWidth-170,Math.max(170,x+(hit.x+hit.w/2)*zoom)),
      top:Math.max(100,y+hit.y*zoom)}}>
      <b>{hit.name}</b><small>{hit.n} 个群 · {hit.a?hit.a+' 个在运行':hit.state}</small></div>}
  </>
}
