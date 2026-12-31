import {
  useEffect, useLayoutEffect, useRef, useState,
  type ReactNode, type CSSProperties, type RefObject,
} from 'react'
import { Icon, Logo, type IconName } from './icons'

export const color = { blue:'#2b64fa', violet:'#6a4ce2', green:'#1d9a62', orange:'#c97a12',
  gray:'#6c809e', red:'#c8463d', teal:'#0e9b95', ink:'#15243e', service:'#607aa6' }
export function memberColor(role:string,id:string){
  if(role==='ch')return ['#b65614','#ad4479','#017d98'][(Number(id.split('-').at(-1)) - 1)%3]??'#b65614'
  return ({co:'#265ccd',re:'#7145cf',en:'#007f79',ve:'#29833e'} as Record<string,string>)[role]??color.gray
}
export const vars = (values: Record<string,string | number>) => values as CSSProperties
// 只在按钮确实指向带标识色的对象时提供颜色。图标颜色与跳转目的地可以不同。
export const jumpColor=(c?:string)=>c?{'data-jump':'',style:vars({'--target':c})}:{}
export function Tile({ icon, c = color.blue, solid, size = '' }: {
  icon: IconName; c?: string; solid?: boolean; size?: 'lg' | 'xl' | 'sm' | 'xs' | ''
}) {
  return <span className={'tile ' + size + (solid ? ' solid' : '')} style={vars({'--c':c})}>
    <Icon name={icon} size={({lg:19, xl:24, sm:13, xs:11, '':16})[size]}/>
  </span>
}

export function Grow({ label, sub, wrap }: { label:ReactNode; sub?: ReactNode; wrap?:boolean }) {
  return <span className={'grow' + (wrap ? ' wr' : '')}><b>{label}</b>{sub != null && <small>{sub}</small>}</span>
}
export function Row({ label, sub, icon, lead, c, badge, onClick, wrap, title, selected, targetColor }: {
  label: ReactNode; sub?: ReactNode; icon?: IconName; lead?: ReactNode; c?: string; badge?: ReactNode
  onClick?: () => void; wrap?: boolean; title?: string; selected?: boolean; targetColor?:string
}) {
  const content = <>{lead ?? (icon && <Tile icon={icon} c={c} size="sm"/>)}
    <Grow label={label} sub={sub} wrap={wrap}/>{badge}</>
  const hint=title ?? (typeof label === 'string' ? label : undefined)
  return onClick ? <button className={'row'+(selected?' on':'')} {...jumpColor(targetColor)} onClick={onClick} title={hint}>{content}</button>
    : <div className="row" title={hint}>{content}</div>
}
export function Head({ icon,c,solid,title,sub,extra }: {
  icon: IconName; c?:string; solid?:boolean; title: ReactNode; sub: ReactNode; extra?:ReactNode
}) {
  return <div className="ch"><Tile icon={icon} c={c} solid={solid} size="lg"/>
    <div><h2>{title}</h2><p>{sub}</p></div>{extra}</div>
}
export function Section({title, count, right, children, id}: {
  title:ReactNode; count?:number; right?:ReactNode; children:ReactNode; id?:string
}) {
  return <div className="sec" id={id}><h3>{title}{count!=null && <small>{count}</small>}{right}</h3>{children}</div>
}
export function Check({ok,children}:{ok?:boolean;children:ReactNode}) {
  return <div className="row"><span className={ok===undefined?'unkn':ok?'yes':'no'}>
    <Icon name={ok===undefined?'dot':ok?'check':'minus'} size={ok?15:13}/></span><span className="grow">{children}</span></div>
}
export function Toggle({on,change,label,locked}:{on:boolean;change:()=>void;label:string;locked?:boolean}) {
  return <button className={'tog'+(on?' on':'')} role="switch" aria-checked={on} aria-label={label}
    onClick={change} disabled={locked}/>
}
export function Back({title,onClick}: {title:string;onClick:()=>void}) {
  return <button className="back" onClick={onClick} aria-label={'返回'+title}><Icon name="left" size={14}/>{title==='画布'?'返回':title}</button>
}
export function Brand({name,children,tools}:{name:string;children?:ReactNode;tools?:ReactNode}) {
  useLayoutEffect(()=>{document.title='e0 · '+name},[name])
  const title=<header id="brand"><b aria-label="e0"><Logo size={34}/></b>
    <span className="wn">{name}</span><nav id="crumb" aria-label="当前范围">{children}</nav></header>
  return <><div id="frame" className="glass"/><div id="drag" aria-hidden="true"/>
    {tools?<div className="workspace-bar">{title}{tools}</div>:title}</>
}
export function Command({open,label='搜索或前往'}:{open?:()=>void;label?:string}) {
  return <button id="cmd" className="pill" disabled={!open} onClick={open} aria-label={label}>
    <Icon name={open?'search':'refresh'}/><span>{label}</span>{open&&<kbd>⌘K</kbd>}</button>
}
export function Card({children,identity,previous,back,reverse,scroll,anchor,close}: {
  children: ReactNode; identity:string; previous?:string; back?:()=>void;reverse?:boolean;scroll?:number;anchor?:string;close?:()=>void
}) {
  const ref=useRef<HTMLDivElement>(null)
  useLayoutEffect(()=>{
    const box=ref.current
    if(!box)return
    box.scrollTop=scroll??0
    if(anchor&&scroll==null)document.getElementById(anchor)?.scrollIntoView({block:'start'})
  },[identity,anchor,scroll])
  return <aside id="card" className={'surface swap '+(reverse?'bk':previous?'fwd':'')} aria-live="polite">
    {close&&<button className="close-card" aria-label="关闭卡片" onClick={close}><Icon name="x"/></button>}
    <div ref={ref} key={identity} className="in">{previous && back && <Back title={previous} onClick={back}/>}
      {children}</div></aside>
}

// 原生对话框提供焦点圈定和关闭后的焦点恢复，系统签名框始终由 macOS 创建。
export function useModal(ref: RefObject<HTMLDialogElement|null>) {
  useLayoutEffect(()=>{
    const el=ref.current!
    el.showModal()
    el.querySelector<HTMLElement>('[data-focus]')?.focus()
    return ()=>el.close()
  },[ref])
}
export function Sheet({title,children,close,size='',light,lock}: {
  title:string;children:ReactNode;close:()=>void;size?:'mid'|'wide'|'';light?:boolean;lock?:boolean
}) {
  const ref=useRef<HTMLDialogElement>(null)
  useModal(ref)
  return <dialog ref={ref} id="sheet" className={'show'+(light?' light':'')} aria-label={title}
    onCancel={e=>{e.preventDefault();if(!lock)close()}}
    onClick={e=>{if(!lock && e.target===ref.current)close()}}>
    <div className={'surface sbox '+size+(lock?' lock':'')}>{children}</div>
  </dialog>
}
export function SheetBrand({step,extra}:{step?:number;extra?:ReactNode}) {
  return <div className="sbrand" aria-label="e0"><Logo size={31}/>
    {step && <span className="stepn">{[1,2,3].map(i=><i key={i} className={i<=step?'on':''}/>)}<span>{step} / 3</span></span>}
    {extra && <span className="stepn">{extra}</span>}</div>
}
export function Pop({id,title,children,close,style,cls='',anchor}:{
  id:string;title:string;children:ReactNode;close:()=>void;style?:CSSProperties;cls?:string;anchor?:HTMLElement
}) {
  const ref=useRef<HTMLDialogElement>(null)
  useModal(ref)
  useLayoutEffect(()=>{
    if(!anchor)return
    const box=ref.current!.firstElementChild as HTMLElement
    const position=()=>{
      const r=anchor.getBoundingClientRect(),w=box.offsetWidth,h=box.offsetHeight
      const y=r.bottom+h+24<=innerHeight?r.bottom+8:r.top-h-8
      box.style.left=Math.max(16,Math.min(innerWidth-w-16,r.right-w))+'px'
      box.style.top=Math.max(16,Math.min(innerHeight-h-16,y))+'px'
    }
    position()
    const observer=new ResizeObserver(position)
    observer.observe(box)
    observer.observe(anchor)
    window.addEventListener('resize',position)
    return ()=>{observer.disconnect();window.removeEventListener('resize',position)}
  },[anchor])
  return <dialog ref={ref} className="layer" aria-label={title}
    onCancel={e=>{e.preventDefault();close()}} onClick={e=>{if(e.target===ref.current)close()}}>
    <div id={id} style={style} className={'surface pop show '+cls}>{children}</div></dialog>
}
export function useKeys(back:()=>void,search?:()=>void,escape?:()=>void,settings?:()=>void) {
  const next=useRef({back,search,escape,settings})
  useLayoutEffect(()=>{next.current={back,search,escape,settings}})
  useEffect(()=>{
    const returnOne=()=>{
      const dialog=Array.from(document.querySelectorAll<HTMLDialogElement>('dialog[open]')).at(-1)
      if(dialog)dialog.requestClose()
      else next.current.back()
    }
    const key=(e:KeyboardEvent)=>{
      if(e.isComposing || e.defaultPrevented)return
      const mod=e.metaKey||e.ctrlKey
      if(mod && e.key==='['){e.preventDefault();returnOne();return}
      if(document.querySelector('dialog[open]'))return
      if(e.metaKey&&e.key===','&&next.current.settings){e.preventDefault();next.current.settings();return}
      if(mod && e.key.toLowerCase()==='k' && next.current.search){e.preventDefault(); next.current.search()}
      if(e.key==='Escape'){
        if(next.current.escape){e.preventDefault();next.current.escape();return}
        const el=e.target
        if((el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) && el.value){
          Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el),'value')?.set?.call(el,'')
          el.dispatchEvent(new Event('input',{bubbles:true}))
        }else next.current.back()
        e.preventDefault()
      }
    }
    const mouse=(e:MouseEvent)=>{if(e.button===3){e.preventDefault();returnOne()}}
    window.addEventListener('keydown',key)
    window.addEventListener('mouseup',mouse)
    return ()=>{window.removeEventListener('keydown',key);window.removeEventListener('mouseup',mouse)}
  },[])
}

export function Filter({value,set,placeholder}:{value:string;set:(s:string)=>void;placeholder:string}) {
  return <div className="cq"><Icon name="search" size={14}/><input aria-label={placeholder} placeholder={placeholder}
    value={value} onChange={e=>set(e.target.value)}/>{value && <button aria-label="清除" onClick={()=>set('')}><Icon name="x" size={13}/></button>}</div>
}
export function Pager({page,pages,set,more}:{page:number;pages:number;more?:boolean;set:(p:number)=>void}) {
  if(pages<2)return null
  return <div className="pager"><button disabled={page<=0} onClick={()=>set(page-1)}>上一页</button>
    <span>{more?'第 '+(page+1)+' 页':page+1+' / '+pages}</span><button disabled={page>=pages-1} onClick={()=>set(page+1)}>下一页</button></div>
}
// remember 给定时，查找词、分类和展开量在离开后保留，从详情返回时原样恢复。
const remembered=new Map<string,{query:string;kind:string;page:number}>()
export function List<T>({rows,render,text,filter,size=8,placeholder='查找',empty='暂无记录',always,focus,incremental,remember}:{
  rows: T[];render:(t:T,i:number)=>ReactNode;text?:(t:T)=>string;filter?:(t:T)=>string
  size?:number;placeholder?:string;empty?:string;always?:boolean;focus?:number;incremental?:boolean;remember?:string
}) {
  const kept=remember?remembered.get(remember):undefined
  const [query,search]=useState(kept?.query??'')
  const [kind,select]=useState(kept?.kind??'')
  const [page,setPage]=useState(kept?.page??Math.floor((focus??0)/30))
  useEffect(()=>{if(remember)remembered.set(remember,{query,kind,page})},[remember,query,kind,page])
  const matches=query.trim().toLowerCase()
  const list=matches?rows.filter(x=>(text?text(x):JSON.stringify(x)).toLowerCase().includes(matches)):rows
  const categories=filter?[...new Set(list.map(filter).filter(Boolean))]:[]
  const filtered=filter&&kind?list.filter(x=>filter(x)===kind):list
  const [expanded,expand]=useState((focus??0)>=size)
  const cap=incremental?size+page*30:expanded?30:size
  const pages=Math.ceil(filtered.length/cap)
  const current=incremental?0:Math.min(page,Math.max(0,pages-1))
  const visible=always||rows.length>size||!!kind||!!query
  return <>
    {visible && <Filter value={query} set={s=>{search(s);select('');setPage(0)}} placeholder={placeholder}/>}
    {visible && filter && (categories.length>1||kind) && <div className="cf">
      {['',...categories].map(c=><button key={c} className={c===kind?'on':''}
        onClick={()=>{select(c);setPage(0)}}>{c||'全部'}<small>{c?list.filter(x=>filter(x)===c).length:list.length}</small></button>)}</div>}
    {filtered.slice(current*cap,(current+1)*cap).map(render)}
    {!filtered.length && <div className="hint">{matches||kind?'没有找到符合条件的记录':empty}</div>}
    {incremental?<>{filtered.length>cap&&<button className="more2" onClick={()=>setPage(page+1)}>
      再显示 {Math.min(30,filtered.length-cap)} 条 · 共 {filtered.length.toLocaleString('en-US')} 条</button>}
      {page>0&&filtered.length<=cap&&<button className="more2" onClick={()=>setPage(0)}>收起</button>}</>:
      !expanded&&filtered.length>size?<button className="more2" onClick={()=>{setPage(0);expand(true)}}>
      再显示 {Math.min(30,filtered.length)-size} 条 · 共 {filtered.length} 条</button>:expanded&&<>
      <Pager page={current} pages={pages} set={setPage}/>
      <button className="more2" onClick={()=>{setPage(0);expand(false)}}>收起 · 共 {filtered.length} 条</button>
    </>}
  </>
}
