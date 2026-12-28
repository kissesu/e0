import {Fragment,useEffect,useRef,useState,type ReactNode} from 'react'
import {Icon,type IconName} from './icons'
import {Pop,Tile} from './kit'
import {plainLine} from './body'
import './palette.css'

const sections=['目标','群','成员','对话','交付','问题','前往'] as const
export type SectionName=typeof sections[number]
export type Destination={section:SectionName;title:string;icon:IconName;id?:string;hint?:string;keywords?:string;
  goal?:string;groupTitle?:string;released?:boolean;external?:boolean;c?:string;kind?:string;run:()=>void}
type Item=Destination&{series?:Destination[];fold?:string;child?:boolean}
type Group={name:SectionName|'最近';total:number;entries:Item[]}
type Pages=Partial<Record<SectionName,{remaining:number;next:{label:string;load?:()=>void;disabled?:boolean}[]}>>
const recentKey=(data:string)=>'e0.recent.'+data
const identity=(type:string,id:string)=>JSON.stringify([type,id])
function recent(data:string):string[]{
  try{
    const ids=JSON.parse(localStorage.getItem(recentKey(data))||'[]')
    if(Array.isArray(ids))return ids.filter(id=>typeof id==='string').slice(0,6)
  }catch{/* 无效的旧缓存不参与检索。 */}
  return []
}
// 只存当前库的对象定位，不将对话或查询词写入历史。
export function remember(data:string|undefined,section:SectionName,id?:string){
  if(!data||!id||section==='前往')return
  const key=identity(section,id)
  try{localStorage.setItem(recentKey(data),JSON.stringify([key,...recent(data).filter(x=>x!==key)].slice(0,6)))}
  catch{/* 隐私模式或空间不足时仍能打开对象。 */}
}

// 非当前页的帖子、任务和对话只在本次窗口保留六个入口。重新打开时使用当前导航栈。
export function recentLinks<T>() {
  type Link=Omit<Destination,'run'>
  let owner=''
  const links=new Map<string,{row:Link;target:T}>()
  return (rows:Destination[],dataset:string,empty:boolean,open:(target:T)=>void,goal?:string)=>{
    const add=(row:Link,target:T)=>{
      rows.push({...row,run:()=>{
        if(dataset!==owner){links.clear();owner=dataset}
        if(row.id){
          const key=identity(row.section,row.id)
          links.delete(key)
          links.set(key,{row:{...row,keywords:undefined,title:plainLine(row.title).slice(0,160)},target})
          if(links.size>6)links.delete(links.keys().next().value!)
        }
        open(target)
      }})
    }
    if(empty&&dataset===owner){
      for(const {row,target} of links.values())if(goal===undefined||goal===row.goal)add(row,target)
    }
    return add
  }
}

function group(rows:Destination[],name:Group['name'],remaining=0):Group{
  const buckets=new Map<string,Destination[]>()
  const scopes=new Map<string,number>()
  const seen=new Set<string>()
  for(const r of rows){
    const id=identity(r.section,r.id??r.title)
    if(seen.has(id))continue
    seen.add(id)
    const title=(r.title!==r.id&&plainLine(r.title))||({群:'工作群',问题:'待核对的问题',对话:'对话记录',目标:'目标',交付:'交付成果',成员:'群成员',前往:'前往'})[r.section]
    const key=JSON.stringify([r.section,r.goal,title])
    const bucket=buckets.get(key)??[]
    bucket.push({...r,title})
    buckets.set(key,bucket)
    if(!scopes.has(r.goal??''))scopes.set(r.goal??'',scopes.size)
  }
  const entries:Item[]=[]
  for(const [fold,series] of buckets){
    const item=series[0]
    entries.push(series.length===1?item:{...item,fold,series,hint:undefined})
  }
  // 先排使用中的对象，再按所属目标归拢，时间顺序在每个小组内保留。
  if(name!=='最近')entries.sort((a,b)=>Number(!!a.released)-Number(!!b.released)||
    scopes.get(a.goal??'')!-scopes.get(b.goal??'')!)
  return {name,entries,total:seen.size+Math.max(0,remaining)}
}

function resultsFor(rows:Destination[],term:string,data:string,local:boolean,pages:Pages){
  if(!term){
    const objects=new Map(rows.filter(r=>!r.released&&r.id).map(r=>[identity(r.section,r.id!),r]))
    const latest=recent(data).flatMap(id=>objects.get(id)??[])
    if(local)return [group(latest,'最近')]
    const destinations=rows.filter(row=>row.section==='前往')
    const common=['新目标','开始一件事','全部目标','个人','协作网络','消息板','能力','版本与换版','研究','用量与花费']
    const top=common.flatMap(title=>destinations.filter(r=>r.title===title))
    const rest=destinations.filter(r=>!top.includes(r))
    return [group(latest,'最近'),group([...top,...rest].slice(0,10),'前往')]
  }
  const matches=rows.filter(r=>{
    const name=plainLine(r.title).toLowerCase()
    if(r.released)return name.includes(term)||term.includes('已释放')
    return [name,r.title,r.id,r.keywords,r.hint,r.section,r.groupTitle].join(' ').toLowerCase().includes(term)
  }).sort((a,b)=>Number(!!a.released)-Number(!!b.released)||
    Number(b.title.toLowerCase()===term)-Number(a.title.toLowerCase()===term))
  return sections.map(section=>group(matches.filter(r=>r.section===section),section,pages[section]?.remaining))
}

export function Palette({rows,query,search,close,placeholder='搜索或前往',pages={},empty,error,dataset,local=false}:{
  rows:Destination[];query:string;search:(q:string)=>void;close:()=>void;placeholder?:string
  pages?:Pages;empty?:ReactNode;error?:string;dataset:string;local?:boolean
}){
  const list=useRef<HTMLDivElement>(null)
  const [position,setPosition]=useState<number>()
  const [limits,expand]=useState<Record<string,number>>({})
  const [opened,open]=useState<string>()
  const term=query.trim().toLowerCase()
  const matches=resultsFor(rows,term,dataset,local,pages).filter(g=>g.entries.length)
  const results:Item[]=[]
  const visible=matches.map(g=>{
    const from=results.length
    const limit=!term?Infinity:limits[g.name]??5
    const sources=g.name==='最近'?[]:pages[g.name]?.next.filter(p=>p.load)??[]
    for(const item of g.entries.slice(0,limit)){
      results.push(item)
      if(item.series&&item.fold===opened)item.series.forEach((row,i)=>results.push({...row,child:true,
        title:row.title+' · '+(row.kind&&item.series!.some(x=>x.kind!==row.kind)?row.kind+' · ':'')+'第 '+(i+1)+' 项'}))
    }
    return {...g,from,limit,sources,items:results.slice(from)}
  })
  const exact=term?results.findIndex(r=>r.title.toLowerCase()===term):-1
  const index=Math.max(0,Math.min(position??Math.max(0,exact),results.length-1))
  const select=(r:Item)=>{
    if(r.series){open(opened===r.fold?undefined:r.fold);return}
    if(!r.released)remember(dataset,r.section,r.id)
    close();r.run()
  }
  useEffect(()=>{
    setPosition(undefined);expand({});open(undefined)
    if(list.current)list.current.scrollTop=0
  },[query,dataset])
  useEffect(()=>{list.current?.querySelector('.pi.on')?.scrollIntoView({block:'nearest'})},[index])
  return <Pop id="palette" title={placeholder} close={close}>
    <div className="q"><Icon name="search" size={19}/>
      <input id="pq" data-focus aria-label="搜索内容" value={query} placeholder={placeholder} autoComplete="off"
        onChange={e=>search(e.target.value)} onKeyDown={e=>{
          if(e.nativeEvent.isComposing||!results.length)return
          if(e.key==='ArrowDown'||e.key==='ArrowUp'){
            e.preventDefault()
            setPosition((index+(e.key==='ArrowDown'?1:-1)+results.length)%results.length)
          }
          if(e.key==='Enter'){e.preventDefault();select(results[index])}
        }}/><button aria-label="关闭搜索" onClick={close}><kbd>esc</kbd></button>
    </div>
    <div id="pl" ref={list}>{visible.map(g=><section key={g.name} data-section={g.name}>
      <div className="pg">{g.name}{term&&<small>{g.total}</small>}</div>
      {g.items.map((r,j)=>{
        const i=g.from+j
        return <Fragment key={r.fold??r.section+':'+(r.id||r.title)}>
          {!r.child&&r.groupTitle&&(!g.items[j-1]?.groupTitle||r.goal!==g.items[j-1]?.goal)&&<div className="pg-goal">{plainLine(r.groupTitle)}</div>}
          <button className={'pi'+(index===i?' on':'')+(r.child?' duplicate':'')} title={r.title}
            aria-expanded={r.series?opened===r.fold:undefined}
            onMouseMove={()=>setPosition(i)} onFocus={()=>setPosition(i)} onClick={()=>select(r)}>
            <Tile icon={r.icon} size="sm" c={r.c}/><span>{r.title}</span>
            {r.hint&&<small>{plainLine(r.hint)}</small>}
            {r.series&&<small className="times">×{r.series.length} <Icon name={opened===r.fold?'up':'down'} size={13}/></small>}
            {r.external&&<span className="external" title="在新窗口打开"><Icon name="ext" size={14}/></span>}</button>
        </Fragment>
      })}
      {g.limit===5&&g.total>5&&(g.entries.length>5||g.sources.length>0)?
        <button className="more2" onClick={()=>{
          expand(prev=>({...prev,[g.name]:20}))
          if(g.entries.length<=5&&g.sources.length===1)g.sources[0].load?.()
        }}>查看全部 {g.total} 条 ›</button>:
      g.limit<g.entries.length?
        <button className="more2" onClick={()=>expand(prev=>({...prev,[g.name]:g.limit+20}))}>
          再显示 {Math.min(20,g.entries.length-g.limit)} 条 ›</button>:
      term&&g.sources.map(source=>
        <button key={source.label} className="more2" disabled={source.disabled} onClick={()=>{
          if(g.limit===5)expand(prev=>({...prev,[g.name]:20}))
          source.load?.()
        }}>{source.label}</button>)}
    </section>)}
      {!matches.length&&!error&&empty}
      {error&&<div className="feedback" role="alert">{error}</div>}
    </div>
  </Pop>
}
