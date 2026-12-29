import { useLayoutEffect, useRef, type RefObject } from 'react'
import { pair } from './traffic'

export interface Link {
  id:string;a:string;b:string;c:string;name:string;hint?:string;pick:()=>void
  horizontal?:boolean;busy?:boolean;blocked?:boolean;dim?:boolean
  count?:number;stamp?:number;reverse?:boolean
}
export interface Delivery {seq:number;source:string;target:string}
interface Wire extends Link {
  p:number[];distances:number[];length:number;start:HTMLElement;end:HTMLElement
}
interface Spark {id:string;target:string;time:number}
const FLOW_PX=70, FLOW_GAP=64
const rgba=(hex:string,alpha:number)=>{
  const n=parseInt(hex.slice(1),16)
  return 'rgba('+(n>>16&255)+','+(n>>8&255)+','+(n&255)+','+alpha+')'
}
function bez(p:number[],t:number){
  const u=1-t,a=u*u*u,b=3*u*u*t,c=3*u*t*t,d=t*t*t
  return [a*p[0]+b*p[2]+c*p[4]+d*p[6],a*p[1]+b*p[3]+c*p[5]+d*p[7]]
}
// 只在重测时采样弧长。按实际像素推进，长短曲线上的光点速度、间隔一致。
function arc(p:number[]){
  const distances=[0]
  let [x,y]=p
  for(let i=1;i<=32;i++){
    const [u,v]=bez(p,i/32)
    distances.push(distances[i-1]+Math.hypot(u-x,v-y))
    x=u;y=v
  }
  return distances
}
function at({p,distances,length}:Wire,t:number){
  const d=Math.min(1,Math.max(0,t))*length
  let lo=0,hi=distances.length-1
  while(hi-lo>1){
    const mid=(lo+hi)>>1
    if(distances[mid]<d)lo=mid
    else hi=mid
  }
  return bez(p,(lo+(d-distances[lo])/(distances[hi]-distances[lo]||1))/(distances.length-1))
}
function trace(g:CanvasRenderingContext2D,p:number[]){
  g.beginPath();g.moveTo(p[0],p[1]);g.bezierCurveTo(p[2],p[3],p[4],p[5],p[6],p[7]);g.stroke()
}
const endOf=(p:number[],reverse=false)=>reverse?[p[0],p[1]]:[p[6],p[7]]
function dot(g:CanvasRenderingContext2D,[x,y]:number[],r:number,c:string){
  g.fillStyle=c;g.beginPath();g.arc(x,y,r,0,Math.PI*2);g.fill()
}

function curve(a:DOMRect,b:DOMRect,horizontal:boolean,index:number,count:number){
  const span=horizontal?a.height:a.width
  const fan=(index-(count-1)/2)*Math.min(8,Math.max(0,span-12)/Math.max(1,count-1))
  if(horizontal){
    const right=b.left>a.left
    const x=right?a.right:a.left,y=a.top+a.height/2+fan,u=right?b.left:b.right,v=b.top+b.height/2
    const dx=u-x
    return [x,y,x+dx*.5,y,u-dx*.38,v,u,v]
  }
  const x=a.left+a.width/2+fan,y=a.bottom,u=b.left+b.width/2,v=b.top,dy=v-y
  return [x,y,x,y+dy*.5,u,v-dy*.38,u,v]
}

// 只沿既有曲线挑选数字落点，不改形状、端点或命中范围。
function labelPoint(w:Wire,boxes:DOMRect[]){
  const pad=String(w.count).length*3.5+2
  const steps=Math.max(1,Math.ceil(w.length/3))
  const center=at(w,.5)
  let fallback:number[]|undefined
  for(let i=0;i<steps;i++){
    const t=.5+(i%2?1:-1)*Math.ceil(i/2)/steps
    const [x,y]=at(w,t)
    if(!boxes.some(b=>x>b.left-pad&&x<b.right+pad&&y>b.top-7&&y<b.bottom+7))return [x,y]
    if(!fallback&&!boxes.some(b=>x>b.left&&x<b.right&&y>b.top&&y<b.bottom))fallback=[x,y]
  }
  return fallback??center
}

function paint(g:CanvasRenderingContext2D,wires:Wire[],boxes:DOMRect[]){
  g.lineCap='round'
  for(const w of wires){
    const lit=w.busy||w.blocked,dim=w.dim ? .22 : 1
    const alpha=lit ? .64 : .23
    g.strokeStyle=rgba(w.c,alpha*dim);g.lineWidth=lit?1.25:.95
    trace(g,w.p)
    dot(g,endOf(w.p),1.6,rgba(w.c,Math.min(1,alpha*2.4)*dim))
  }
  for(const w of wires){
    if(!w.count)continue
    const [x,y]=labelPoint(w,boxes)
    g.globalAlpha=w.dim ? .22 : 1
    g.font='600 10.5px -apple-system,sans-serif';g.textAlign='center';g.textBaseline='middle'
    g.strokeStyle='#ffffffd9';g.lineWidth=4;g.lineJoin='round';g.fillStyle='#3a4b66'
    g.strokeText(String(w.count),x,y);g.fillText(String(w.count),x,y)
  }
  g.globalAlpha=1
}

// 近景和远景都在视口坐标中测量，缩放不会改变线宽、光点速度和命中区域。
function renderer(root:HTMLElement,canvas:HTMLCanvasElement){
  const g=canvas.getContext('2d')!
  const base=document.createElement('canvas'),ink=base.getContext('2d')!
  const reduced=matchMedia('(prefers-reduced-motion:reduce)')
  const wires=new Map<string,Wire>()
  let links:Link[]=[]
  let motions:Animation[]=[],bursts:Spark[]=[],glows:Spark[]=[]
  let raf=0,dirty=true,dpr=1
  let lastSeq=-1,range:string|undefined,cursor:number|undefined
  let observed=new Set<Element>()
  const kick=()=>{if(!raf&&!document.hidden)raf=requestAnimationFrame(frame)}
  const move=()=>{dirty=true;kick()}
  const watch=()=>{
    motions=root.getAnimations({subtree:true}).filter(a=>a.playState==='running'&&
      a.effect?.getComputedTiming().endTime!==Infinity&&!(a.effect as KeyframeEffect)?.pseudoElement)
    move()
  }
  const ro=new ResizeObserver(move)
  function measure(){
    dirty=false
    dpr=Math.min(2,devicePixelRatio||1)
    const width=Math.round(root.clientWidth*dpr),height=Math.round(root.clientHeight*dpr)
    if(!width||!height)return
    if(canvas.width!==width||canvas.height!==height){
      canvas.width=base.width=width;canvas.height=base.height=height
    }
    const elements=new Map<string,HTMLElement>(),boxes=new Map<string,DOMRect>()
    root.querySelectorAll<HTMLElement>('[data-anchor]').forEach(el=>{
      const id=el.dataset.anchor!
      elements.set(id,el);boxes.set(id,el.getBoundingClientRect())
    })
    const hits=root.querySelectorAll<SVGPathElement>('#edges .ehit')
    // 观测区的端点按识别码排序返回。还原原图的视觉方向，消息仍按真实收发方打开。
    const paths=links.map(e=>{
      const a=boxes.get(e.a),b=boxes.get(e.b)
      if(!a||!b||e.horizontal!==undefined)return e
      if(a.top<b.bottom&&b.top<a.bottom)return {...e,horizontal:true}
      return a.top>b.top?{...e,a:e.b,b:e.a}:e
    })
    const fans=new Map<string,Link[]>()
    const key=(e:Link)=>(e.horizontal?'h:':'v:')+e.a
    for(const e of paths){
      if(!boxes.has(e.a)||!boxes.has(e.b))continue
      const k=key(e)
      if(!fans.has(k))fans.set(k,[])
      fans.get(k)!.push(e)
    }
    for(const list of fans.values())list.sort((e,f)=>{
      const a=boxes.get(e.b)!,b=boxes.get(f.b)!
      return e.horizontal?a.top-b.top:a.left+a.width/2-b.left-b.width/2
    })
    wires.clear()
    paths.forEach((e,i)=>{
      const a=boxes.get(e.a),b=boxes.get(e.b)
      if(!a||!b){hits[i]?.removeAttribute('d');return}
      const siblings=fans.get(key(e))!
      const p=curve(a,b,!!e.horizontal,siblings.indexOf(e),siblings.length)
      const distances=arc(p)
      wires.set(e.id,{...e,c:e.blocked?'#c8463d':e.c,p,distances,length:distances.at(-1)!,
        start:elements.get(e.a)!,end:elements.get(e.b)!})
      hits[i]?.setAttribute('data-from',e.a)
      hits[i]?.setAttribute('data-to',e.b)
      hits[i]?.setAttribute('d','M'+p[0]+' '+p[1]+'C'+p.slice(2).join(' '))
    })
    ink.setTransform(dpr,0,0,dpr,0,0)
    ink.clearRect(0,0,root.clientWidth,root.clientHeight)
    paint(ink,[...wires.values()].sort((a,b)=>Number(!!a.busy)-Number(!!b.busy)),[...boxes.values()])
  }
  function flash(el:HTMLElement,c:string){
    const card=el.querySelector('.vgc')
    if(card){
      card.dispatchEvent(new Event('arrival'))
      if(!reduced.matches)card.querySelector('.vmsg')?.animate([{background:'#dce7ff'},{background:'#f2f5fa'}],{duration:900})
      return
    }
    const before=el.getAnimations({subtree:true}).find(a=>{
      const effect=a.effect as KeyframeEffect
      return effect?.target===el&&effect.pseudoElement==='::after'
    })
    const from=before?Number(getComputedStyle(el,'::after').opacity):0
    before?.cancel()
    el.style.setProperty('--arrive',c)
    const frames=reduced.matches?[{opacity:from},{opacity:.85}]:[{opacity:Math.max(from,.15)},{opacity:1,offset:.18},{opacity:0}]
    el.animate(frames,{duration:700,easing:'cubic-bezier(.23,1,.32,1)',pseudoElement:'::after'})
  }
  function frame(time:number){
    raf=0
    if(document.hidden)return
    if(dirty||motions.length){
      measure()
      motions=motions.filter(a=>a.playState==='running')
    }
    g.setTransform(1,0,0,1,0,0)
    g.clearRect(0,0,canvas.width,canvas.height);g.drawImage(base,0,0)
    g.setTransform(dpr,0,0,dpr,0,0)
    let flowing=false
    if(!reduced.matches)for(const w of wires.values()){
      if(!w.busy||w.dim||w.blocked||!w.length)continue
      flowing=true
      for(let d=(time/1000*FLOW_PX+w.id.length*7)%FLOW_GAP;d<w.length;d+=FLOW_GAP){
        const t=d/w.length
        dot(g,at(w,t),1.6,rgba(w.c,.92*Math.min(1,t*6,(1-t)*6)))
      }
    }
    bursts=bursts.filter(s=>{
      const w=wires.get(s.id)
      if(!w)return false
      const t=Math.max(0,(time-s.time)/690)
      if(t>=1||reduced.matches){
        flash(s.target===w.a?w.start:w.end,w.c)
        if(!reduced.matches)glows.push({...s,time})
        return false
      }
      // 每帧用重新测量的路径绘亮线，飞行进度由消息开始时间决定。
      g.strokeStyle=rgba(w.c,.73);g.lineWidth=2;trace(g,w.p)
      const e=1-(1-t)**3
      for(let i=0;i<10;i++){
        const u=Math.max(0,e-i*.022)
        dot(g,at(w,s.target===w.a?1-u:u),i?2.3-i*.17:3,rgba(w.c,(1-i/10)*.85))
      }
      return true
    })
    glows=glows.filter(s=>{
      const w=wires.get(s.id),t=(time-s.time)/650
      if(!w||w.dim||t>=1||reduced.matches)return false
      const [x,y]=endOf(w.p,s.target===w.a),e=1-(1-t)**3
      g.strokeStyle=rgba(w.c,.75*(1-t));g.lineWidth=1.5
      g.beginPath();g.arc(x,y,3+13*e,0,Math.PI*2);g.stroke()
      dot(g,[x,y],3.2,rgba(w.c,.5*(1-e)))
      return true
    })
    if(flowing||motions.length||bursts.length||glows.length)kick()
  }
  function update(next:Link[],deliveries:Delivery[]=[],period?:string,revision?:number){
    const previous=cursor
    cursor=revision
    // 流式文本等无关刷新会重建 React 的点击回调。读数与视觉状态相同时沿用底图。
    if(range===period&&next.length===links.length&&(!deliveries.length||deliveries.at(-1)!.seq<=lastSeq)
      &&next.every((edge,i)=>{
        const old=links[i]
        return edge.id===old.id&&edge.a===old.a&&edge.b===old.b&&edge.c===old.c&&edge.count===old.count&&
          edge.stamp===old.stamp&&edge.horizontal===old.horizontal&&edge.reverse===old.reverse&&
          edge.busy===old.busy&&edge.blocked===old.blocked&&edge.dim===old.dim
      })&&observed.size&&[...observed].every(el=>el.isConnected))return
    const time=performance.now()
    if(range!==period){bursts=[];glows=[]}
    if(!document.hidden&&range===period&&links.length){
      const prior=new Map(links.map(e=>[e.id,e]))
      for(const e of next){
        const old=prior.get(e.id)
        // 结构连线可能先于消息投影出现，补回旧记录时以上次游标为界。
        const received=old?(e.stamp?e.stamp>(old.stamp??previous??0):(e.count??0)>(old.count??0))
          :previous!==undefined&&e.stamp!==undefined&&e.stamp>previous
        if(received)bursts.push({id:e.id,target:e.reverse?e.a:e.b,time})
      }
    }
    for(const {seq,source,target} of deliveries){
      if(seq<=lastSeq)continue
      lastSeq=seq
      const id=pair(source,target)
      if(next.some(e=>e.id===id))bursts.push({id,target,time})
      else{
        const card=[...root.querySelectorAll<HTMLElement>('[data-anchor]')].find(n=>n.dataset.anchor===target)
        if(card)flash(card,getComputedStyle(card).getPropertyValue('--c'))
      }
    }
    range=period;links=next
    const elements=new Set<Element>([root,...root.querySelectorAll('[data-anchor],#world,.fr')])
    for(const el of observed)if(!elements.has(el))ro.unobserve(el)
    for(const el of elements)if(!observed.has(el))ro.observe(el)
    observed=elements
    watch()
    cancelAnimationFrame(raf);frame(time)
  }
  root.addEventListener('scene-move',move)
  root.addEventListener('scroll',move,true)
  root.addEventListener('transitionrun',watch)
  root.addEventListener('animationstart',watch)
  window.addEventListener('resize',move)
  reduced.addEventListener('change',move)
  document.addEventListener('visibilitychange',move)
  return {update,dispose(){
    ro.disconnect();cancelAnimationFrame(raf)
    root.removeEventListener('scene-move',move)
    root.removeEventListener('scroll',move,true)
    root.removeEventListener('transitionrun',watch)
    root.removeEventListener('animationstart',watch)
    window.removeEventListener('resize',move)
    reduced.removeEventListener('change',move)
    document.removeEventListener('visibilitychange',move)
  }}
}

export function useMesh(root:RefObject<HTMLElement|null>,links:Link[],deliveries?:Delivery[],period?:string,cursor?:number){
  const canvas=useRef<HTMLCanvasElement>(null)
  const mesh=useRef<ReturnType<typeof renderer>|null>(null)
  useLayoutEffect(()=>{
    const draw=renderer(root.current!,canvas.current!)
    mesh.current=draw
    return ()=>{draw.dispose();mesh.current=null}
  },[])
  useLayoutEffect(()=>mesh.current?.update(links,deliveries,period,cursor),[links,deliveries,period,cursor])
  return canvas
}
