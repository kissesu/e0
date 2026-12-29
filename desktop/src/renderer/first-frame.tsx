import {useEffect,useState,type ReactNode} from 'react'
import {Tile} from './kit'
import {Icon} from './icons'
import {fittedViewport} from './scene'

// 缓存的只是上次全景布局，不落盘消息、账号、成员名或目标内容。
const key='e0.workspace.layout'
type Rect=[number,number,number,number,number]
function readLayout():Rect[] {
  try{
    const s=JSON.parse(localStorage.getItem(key)??'null')
    if(!(s?.width>0&&s?.height>0)||!Array.isArray(s.boxes))return []
    // macOS 可能在首个布局之后才将窗口收进当前显示器。按实际视口还原，兼容切换屏幕。
    return s.boxes.filter((r:unknown)=>Array.isArray(r)&&r.length===5&&r[4]!==2&&r.every(Number.isFinite))
      .map(([x,y,w,h,k]:Rect)=>[x*100/s.width,y*100/s.height,w*100/s.width,h*100/s.height,k])
  }catch{return []}
}
export function useLayoutSnapshot(enabled:boolean){
  useEffect(()=>{
    if(!enabled)return
    const world=document.querySelector<HTMLElement>('#world')
    const stage=document.getElementById('stage')
    if(!world||!stage)return
    const save=()=>{
      if(!world.isConnected||!world.offsetWidth||!world.offsetHeight)return
      const fit=fittedViewport(stage,world)
      const origin=world.getBoundingClientRect()
      const ratio=fit.k/new DOMMatrixReadOnly(getComputedStyle(world).transform).a
      const boxes=[...world.querySelectorAll('.fr,.nd')].map(el=>{
        const {x,y,width,height}=el.getBoundingClientRect()
        return [fit.x+(x-origin.x)*ratio,fit.y+(y-origin.y)*ratio,width*ratio,height*ratio,el.matches('.fr')?1:0]
      }).filter(([x,y,w,h])=>w&&h&&x+w>0&&y+h>0&&x<innerWidth&&y<innerHeight)
      if(!boxes.length)return
      try{localStorage.setItem(key,JSON.stringify({width:innerWidth,height:innerHeight,boxes}))}
      catch{/* 没有缓存时用初始布局。 */}
    }
    let timer:number
    const queue=()=>{clearTimeout(timer);timer=window.setTimeout(save,710)}
    const observer=new ResizeObserver(queue)
    observer.observe(world)
    window.addEventListener('resize',queue)
    window.addEventListener('pagehide',save)
    queue()
    return ()=>{
      clearTimeout(timer)
      observer.disconnect()
      window.removeEventListener('resize',queue)
      window.removeEventListener('pagehide',save)
    }
  },[enabled])
}

function Lines(){
  return <div className="loading-lines"><i/><span><i/><i/></span></div>
}
export function FirstFrame({children}:{children:ReactNode}){
  const [layout]=useState(readLayout)
  return <div className="skeleton" data-cached={!!layout.length}>
    {children}
    <main id="stage" aria-busy="true" aria-label="工作区">
      {layout.length?layout.map(([left,top,width,height,kind],i)=><div key={i}
        className={'placeholder box'+kind} style={{left:left+'%',top:top+'%',width:width+'%',height:height+'%'}}>{!kind&&<Lines/>}</div>):
        <div className="initial-layout">{[0,1,2,3].map(n=><div className="placeholder" key={n}><Lines/></div>)}</div>}
    </main>
    <section id="talk" className="surface" aria-busy="true">
      <div className="bar2"><Tile icon="chat" c="#2b64fa" solid/><Icon name="clip"/><span>告诉核心群想做的事…</span></div>
    </section>
  </div>
}
