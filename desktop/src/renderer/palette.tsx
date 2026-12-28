import {Fragment,useEffect,useRef,useState,type ReactNode} from 'react'
import {Icon,type IconName} from './icons'
import {Pop,Tile} from './kit'

export type Destination={section:string;title:string;icon:IconName;id?:string;hint?:string;keywords?:string;external?:boolean;c?:string;run:()=>void}
export function Palette({rows,query,search,close,placeholder='搜索或前往',more,empty,error}:{
  rows:Destination[];query:string;search:(q:string)=>void;close:()=>void;placeholder?:string
  more?:ReactNode;empty?:ReactNode;error?:string
}){
  const list=useRef<HTMLDivElement>(null)
  const [position,setPosition]=useState(0)
  const [limit,expand]=useState(60)
  const term=query.trim().toLowerCase()
  const matches=term?rows.filter(r=>[r.title,r.id,r.keywords,r.hint,r.section].join(' ').toLowerCase().includes(term)):rows
  const results=matches.slice(0,limit)
  const index=Math.max(0,Math.min(position,results.length-1))
  const select=(r:Destination)=>{close();r.run()}
  useEffect(()=>{
    setPosition(0);expand(60)
    if(list.current)list.current.scrollTop=0
  },[query])
  const step=(n:number)=>{
    if(n===results.length&&results.length<matches.length){expand(limit+60);setPosition(n);return}
    const next=(n+results.length)%results.length
    setPosition(next)
  }
  // 新一批结果渲染后再定位，跨过第 60 条时选中项也留在视口里。
  useEffect(()=>{list.current?.querySelector('.pi.on')?.scrollIntoView({block:'nearest'})},[index,results.length])
  return <Pop id="palette" title={placeholder} close={close}>
    <div className="q"><Icon name="search" size={19}/>
      <input id="pq" data-focus aria-label="搜索内容" value={query} placeholder={placeholder} autoComplete="off"
        onChange={e=>search(e.target.value)} onKeyDown={e=>{
          if(e.nativeEvent.isComposing||!results.length)return
          if(e.key==='ArrowDown'||e.key==='ArrowUp'){e.preventDefault();step(index+(e.key==='ArrowDown'?1:-1))}
          if(e.key==='Enter'){e.preventDefault();select(results[index])}
        }}/><button aria-label="关闭搜索" onClick={close}><kbd>esc</kbd></button>
    </div>
    <div id="pl" ref={list}>{results.map((r,i)=><Fragment key={r.section+':'+(r.id||r.title)+':'+i}>
      {r.section!==results[i-1]?.section&&<div className="pg">{r.section}</div>}
      <button className={'pi'+(index===i?' on':'')} title={[r.title,r.hint,r.id].filter(Boolean).join(' · ')}
        onMouseMove={()=>setPosition(i)} onFocus={()=>setPosition(i)} onClick={()=>select(r)}>
        <Tile icon={r.icon} size="sm" c={r.c}/><span>{r.title}</span>{r.hint&&<small>{r.hint}</small>}
        {r.external&&<span className="external" title="在新窗口打开"><Icon name="ext" size={14}/></span>}</button>
    </Fragment>)}
      {matches.length>results.length&&<button className="more2" onClick={()=>expand(limit+60)}>再显示 {Math.min(60,matches.length-limit)} 条 · 共 {matches.length} 条</button>}
      {!matches.length&&!error&&empty}{matches.length<=results.length&&more}
      {error&&<div className="feedback" role="alert">{error}</div>}
    </div>
  </Pop>
}
