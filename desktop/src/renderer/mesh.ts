import { useLayoutEffect, useRef, type RefObject } from 'react'
import anime from '../live/anime.umd.min.cjs'
import { pair } from './traffic'

export interface Link {
  id:string;a:string;b:string;c:string;name:string;hint?:string;pick:()=>void
  horizontal?:boolean;dim?:boolean
  count?:number;stamp?:number;reverse?:boolean
}
export interface Delivery {seq:number;source:string;target:string}
interface Wire extends Link {
  p:number[];distances:number[];length:number;start:HTMLElement;end:HTMLElement
}
interface Spark {id:string;target:string;time:number;duration?:number;arrived?:boolean}
const ease=anime.cubicBezier(.45,0,.2,1)
function bez(p:number[],t:number){
  const u=1-t,a=u*u*u,b=3*u*u*t,c=3*u*t*t,d=t*t*t
  return [a*p[0]+b*p[2]+c*p[4]+d*p[6],a*p[1]+b*p[3]+c*p[5]+d*p[7]]
}
// 只在位置变化时采样弧长，用来计算数字位置和消息光的行程。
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
function curve(a:DOMRect,b:DOMRect,horizontal:boolean,index:number,count:number){
  const span=horizontal?a.height:a.width
  const fan=count>1?(index/(count-1)-.5)*span*.7:0
  if(horizontal){
    const right=b.left>a.left
    const x=right?a.right:a.left,y=a.top+a.height/2+fan,u=right?b.left:b.right,v=b.top+b.height/2
    const dx=u-x
    return [x,y,x+dx*.5,y,u-dx*.5,v,u,v]
  }
  const x=a.left+a.width/2+fan,y=a.bottom,u=b.left+b.width/2,v=b.top,dy=v-y
  return [x,y,x,y+dy*.55,u,v-dy*.55,u,v]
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
  const dark=document.documentElement.dataset.theme==='dark'
  g.strokeStyle=dark?'#859fbd':'#a9bbd8'
  g.lineWidth=1.6
  for(const w of wires){
    g.globalAlpha=.75*(w.dim ? .22 : 1)
    trace(g,w.p)
  }
  for(const w of wires){
    if(!w.count)continue
    const [x,y]=labelPoint(w,boxes)
    g.globalAlpha=w.dim ? .22 : 1
    g.font='600 10.5px -apple-system,sans-serif';g.textAlign='center';g.textBaseline='middle'
    g.strokeStyle=dark?'#1d293df0':'#ffffffd9';g.lineWidth=4;g.lineJoin='round'
    g.fillStyle=dark?'#e1ebfa':'#3a4b66'
    g.strokeText(String(w.count),x,y);g.fillText(String(w.count),x,y)
  }
  g.globalAlpha=1
}

// 近景和远景都在视口坐标中测量，缩放不会改变线宽和命中区域。
function renderer(root:HTMLElement,canvas:HTMLCanvasElement){
  const g=canvas.getContext('2d')!
  const base=document.createElement('canvas'),ink=base.getContext('2d')!
  const reduced=matchMedia('(prefers-reduced-motion:reduce)')
  const wires=new Map<string,Wire>()
  let links:Link[]=[]
  let motions:Animation[]=[],bursts:Spark[]=[]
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
  const theme=new MutationObserver(move)
  theme.observe(document.documentElement,{attributes:true,attributeFilter:['data-theme']})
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
      wires.set(e.id,{...e,p,distances,length:distances.at(-1)!,
        start:elements.get(e.a)!,end:elements.get(e.b)!})
      hits[i]?.setAttribute('data-from',e.a)
      hits[i]?.setAttribute('data-to',e.b)
      hits[i]?.setAttribute('d','M'+p[0]+' '+p[1]+'C'+p.slice(2).join(' '))
    })
    ink.setTransform(dpr,0,0,dpr,0,0)
    ink.clearRect(0,0,root.clientWidth,root.clientHeight)
    paint(ink,[...wires.values()],[...boxes.values()])
  }
  function flash(el:HTMLElement,c:string){
    const card=el.querySelector('.vgc')
    if(card){
      card.dispatchEvent(new Event('arrival'))
      if(!reduced.matches)card.querySelector('.vmsg')?.animate([{background:'#dce7ff'},{background:'#f2f5fa'}],{duration:900})
      return
    }
    el.style.setProperty('--arrive',c)
    if(reduced.matches)return
    const before=el.getAnimations({subtree:true}).find(a=>{
      const effect=a.effect as KeyframeEffect
      return effect?.target===el&&effect.pseudoElement==='::after'
    })
    const from=before?Number(getComputedStyle(el,'::after').opacity):0
    before?.cancel()
    const frames=[{opacity:Math.max(from,.15)},{opacity:1,offset:.18},{opacity:0}]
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
    bursts=bursts.filter(s=>{
      const w=wires.get(s.id)
      if(!w||!w.length)return false
      const reverse=s.target===w.a
      const sender=reverse?w.end:w.start
      const color=sender.style.getPropertyValue('--c')||w.c
      s.duration??=900+w.length*3
      const t=Math.max(0,(time-s.time)/s.duration)
      // 减少动态效果时立即交付，只短暂加深这条连线。
      if(!s.arrived&&(t>=1||reduced.matches)){
        flash(reverse?w.start:w.end,color)
        s.arrived=true
      }
      if(t>=1||s.arrived&&time-s.time>=320)return false
      g.save()
      g.globalAlpha=w.dim ? .22 : 1
      g.strokeStyle='#8ea5cc';g.lineWidth=1.6
      trace(g,w.p)
      if(!s.arrived){
        // 和设计稿一样用一段虚线沿原曲线移动。重排只更新路径，消息的开始时间和方向不变。
        const segment=Math.min(30,w.length*.45)
        const progress=ease(t)
        g.setLineDash([segment,w.length+segment])
        g.lineDashOffset=segment-(w.length+segment)*(reverse?1-progress:progress)
        g.strokeStyle=color
        g.globalAlpha*=.16;g.lineWidth=7
        trace(g,w.p)
        g.globalAlpha=w.dim ? .22 : 1;g.lineWidth=2.2
        trace(g,w.p)
      }
      g.restore()
      return true
    })
    if(motions.length||bursts.length)kick()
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
          edge.dim===old.dim
      })&&observed.size&&[...observed].every(el=>el.isConnected))return
    const time=performance.now()
    if(range!==period)bursts=[]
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
    ro.disconnect();theme.disconnect();cancelAnimationFrame(raf)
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
