import { Fragment, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import type { IconName } from './icons'
import { Tile } from './kit'

export interface Step {
  label:ReactNode; text:ReactNode; icon:IconName; c?:string; kind?:'ask'|'err'|'unk'
  badge?:ReactNode; onClick?:()=>void; disconnected?:boolean; stage?:string
}

interface Edge {x:number;y:number;u:number;v:number}

// 使用实际排版后的端口。换行、窗口变化、字体载入和钻取替换都会改变连线端点。
export function Connectors({replies=false,version}:{replies?:boolean;version:number|string}) {
  const ref=useRef<SVGSVGElement>(null)
  const [lines,update]=useState<Edge[]>([])
  useLayoutEffect(()=>{
    const host=ref.current!.parentElement!
    const measure=()=>{
      const nodes=Array.from(host.querySelectorAll<HTMLElement>(replies?':scope>.post':':scope>.sn'))
      update(nodes.slice(1).flatMap((b,i)=>{
        if(b.hasAttribute('data-unlinked'))return []
        const a=nodes[replies?0:i]
        const right=b.offsetLeft>a.offsetLeft
        const x=a.offsetLeft+(replies?14:right?26:a.offsetWidth-26)
        const y=a.offsetTop+a.offsetHeight
        const u=b.offsetLeft+(replies||right?0:b.offsetWidth)
        const v=b.offsetTop+(replies?22:b.offsetHeight/2)
        return {x,y,u,v}
      }))
    }
    const resize=new ResizeObserver(measure)
    for(const child of host.children)if(child!==ref.current)resize.observe(child)
    resize.observe(host)
    measure()
    return ()=>resize.disconnect()
  },[version,replies])
  return <svg className="sv" aria-hidden="true" ref={ref}>
    {lines.map(({x,y,u,v},i)=>{
      const d=`M${x} ${y}C${x} ${v} ${x} ${v} ${u} ${v}`
      return <Fragment key={i}><path className="slink" d={d}/><path className="spulse" d={d} style={{animationDelay:i*.5+'s'}}/>
        <rect className="sport" x={x-3} y={y-3} width="6" height="6" rx="1.5"/>
        <rect className="sport" x={u-3} y={v-3} width="6" height="6" rx="1.5"/></Fragment>
    })}
  </svg>
}

export function Story({steps}:{steps:Step[]}) {
  return <div className="story"><Connectors version={steps.map(s=>s.disconnected?'0':'1').join('')}/>
    {steps.map((s,i)=>{
      const El=s.onClick?'button':'div'
      return <El key={i} data-stage={s.stage} data-unlinked={s.disconnected?'':undefined} className={'sn '+(i%2?'r ':'')+(s.kind||'')} onClick={s.onClick}>
        <Tile icon={s.icon} c={s.c} size="sm"/><span className="tt"><small>{s.label}</small><b>{s.text}</b></span>{s.badge}
      </El>
    })}</div>
}
