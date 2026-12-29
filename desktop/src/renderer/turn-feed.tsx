import { Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import type { ActivityEntry, ActivityPage, ActivityQuery, MemberActivity, Role, View } from '../api'
import { Body, plainLine } from './body'
import { memberSuffix, roles, time, useWorkspace } from './common'
import { roleIcon } from './canvas'
import { Icon } from './icons'
import { Controls, useCardFilter } from './cards'
import { memberColor, vars, Pager, Section } from './kit'
import './turns.css'

// 工具回执和思路可能只带成员标识。群已释放时，名册里也可能不再有这个人。
function speaker(view:View, id:string, group?:string) {
  if(id==='human')return '你'
  if(id==='host')return '宿主'
  if(id&&id!=='core'){
    const team=group||view.collaboration?.roster.find(m=>m.id===id)?.group_id
    const label=memberSuffix(team||'',id)
    return label.match(/(?:^|-)((?:co|en|ve|ch|re)-\d+)$/)?.[1]||plainLine(label)||'成员'
  }
  if(group==='core'||id==='core')return '核心群'
  return group?plainLine(view.collaboration?.groups.find(g=>g.id===group)?.name||'群'):''
}

export function RoleAvatar({ id, size = 16 }: { id: string; size?: number }) {
  const { view } = useWorkspace()
  const teammate = view.collaboration?.roster.find(m => m.id === id)
  const member = teammate ?? view.members.find(m => m.id === id)
  const role = member?.role ?? id.match(/(?:^|-)(co|en|ve|ch|re)-\d+$/)?.[1] as Role | undefined
  const label=speaker(view,id,teammate?.group_id)
  return <span data-role={role} style={role?vars({'--person':memberColor(role,id)}):undefined} className={'turn-role ' + (role || '')} title={role ? roles[role] + ' · ' + label : plainLine(label)} aria-hidden>
    <Icon name={role ? roleIcon[role] : 'hub'} size={size}/>
  </span>
}

export function Doing({rows}:{rows:MemberActivity[]}){
  const [,tick]=useState(0)
  const [page,select]=useState(0)
  const active=rows.length>0
  useEffect(()=>{
    if(!active)return
    const timer=window.setInterval(()=>tick(n=>n+1),1000)
    return ()=>clearInterval(timer)
  },[active])
  const size=7,pages=Math.ceil(rows.length/size),current=Math.max(0,Math.min(page,pages-1))
  return <Section title="此刻" id="s-now" right={<Pager page={current} pages={pages} set={select}/>}>
    {!active&&<p className="hint">都在待命</p>}
    {rows.slice(current*size,current*size+size).map(m=>{
      const seconds=Math.max(0,Math.floor((Date.now()-m.since)/1000))
      const action=plainLine(m.action)||'正在处理任务'
      return <div key={m.member_id} className={'doing '+m.state} title={action}>
        <RoleAvatar id={m.member_id}/><b>{memberSuffix(m.group_id,m.member_id)}</b>
        <span>{action}</span><small>{seconds<60?seconds+' 秒':Math.floor(seconds/60)+' 分'}</small>
      </div>
    })}
  </Section>
}

export function Members({ ids }: { ids: string[] }) {
  return <span className="turn-roles" aria-hidden>
    {ids.slice(0, 3).map(id => <RoleAvatar key={id} id={id} size={13}/>)}
  </span>
}

export function Fold({ children, open, toggle, kind = '' }: {
  children: ReactNode; open: boolean; toggle: () => void; kind?: string
}) {
  return <button type="button" className={'turn-fold ' + kind} aria-expanded={open} onClick={toggle}>
    {children}<Icon name={open ? 'down' : 'right'} size={14}/>
  </button>
}

const updates = new Set(['update', 'progress', 'status', 'receipt', 'tool', 'task.claimed'])
export function isUpdate(row: {kind?: string}) { return updates.has(row.kind ?? '') }

// 单条仍然直接显示，只有相邻更新才合并，避免把中间的答复或检查意见吞掉。
export function foldUpdates<T extends {kind?: string}>(rows: T[]) {
  const groups: T[][] = []
  for (const item of rows) {
    const last = groups.at(-1)
    if (isUpdate(item) && last && isUpdate(last[0])) last.push(item)
    else groups.push([item])
  }
  return groups
}

export function UpdateFold({ rows, children, focus }: {
  rows: { id: string; text: string }[]; children: ReactNode; focus?: string
}) {
  const focused = !!focus && rows.some(r => r.id === focus)
  const [selected, setOpen] = useState(false)
  const open = focused || selected
  useLayoutEffect(() => { if (focused) setOpen(true) }, [focused, focus])
  return <>
    <Fold open={open} toggle={() => setOpen(!open)} kind="updates">
      <b>{rows.length} 条更新</b><span className="ellipsis">· {plainLine(rows.at(-1)!.text) || '查看详情'}</span>
    </Fold>
    {open && <div className="fold-children">{children}</div>}
  </>
}

const activityKinds: Record<string, string> = {
  tool:'工具', delegate:'委派', result:'结果', check:'检查意见', update:'进展', request:'请求',
  plan:'计划', message:'消息', blocked:'受阻', review:'复核', handoff:'交接', reply:'回复',reasoning:'思路',direct:'群间消息',
  correction:'修正',feedback:'反馈',claimed:'接手',progress:'进度',group_retention:'留存',
}

type Note=ActivityEntry & {identifiers?:Record<string,string|undefined>}

function embeddedEvidence(value:unknown){
  if(typeof value==='string'&&/^\s*[\[{]/.test(value)){
    try{return JSON.parse(value) as unknown}catch{return value}
  }
  return value
}

// 跨群委派在交接正文外还封装了一层定位字段。以实际消息为首行，保留材料与证据；
// 内层可能仍是结构化正文，交给同一个 Body 解析，不能直接展示封装对象。
function noteContent(entry:ActivityEntry):Note {
  if(!entry.text.trimStart().startsWith('{')||!entry.text.includes('"from_group"'))return entry
  let packet:Record<string,unknown>
  try{packet=JSON.parse(entry.text)}catch{return entry}
  if(!packet.from_group||!packet.to_group||!packet.message_id||typeof packet.text!=='string')return entry
  const parts=[packet.text]
  const states:Record<string,string>={done:'已完成',failed:'失败',stopped:'已停止',unknown:'未核清',blocked:'受阻'}
  if(typeof packet.state==='string'&&Object.hasOwn(states,packet.state))parts.push('状态　'+states[packet.state])
  for(const [key,title] of [['materials','材料'],['artifacts','成果'],['evidence','证据']]){
    const data=packet[key]
    if(!Array.isArray(data)||!data.length)continue
    parts.push('### '+title,JSON.stringify(data.map(item=>{
      if(!item||typeof item!=='object')return item
      const {name,kind,verdict,evidence,...rest}=item
      return {名称:name,类型:kind==='verification.submitted'?'复核':kind==='result.submitted'?'结果':kind,
        判定:verdict,evidence:embeddedEvidence(evidence),...rest}
    })))
  }
  const identifier=(value:unknown)=>typeof value==='string'?value:undefined
  return {...entry,text:parts.join('\n'),identifiers:{
    消息:identifier(packet.message_id),委派:identifier(packet.delegation),发起群:identifier(packet.from_group),接收群:identifier(packet.to_group),
    发起任务:identifier(packet.source_task),接收任务:identifier(packet.target_task),
    依赖:Array.isArray(packet.dependencies)?packet.dependencies.map(identifier).filter(Boolean).join('、'):undefined,
  }}
}

function ActivityRow({ entry,lines }: { entry: Note; lines:number }) {
  const { view } = useWorkspace()
  const [open, setOpen] = useState(false)
  const sender = speaker(view, entry.sender, entry.source), recipient = speaker(view, entry.recipient, entry.target)
  if (entry.kind === 'reasoning') return <>
    <Fold open={open} toggle={() => setOpen(!open)} kind="thought">
      <RoleAvatar id={entry.sender}/><b>思路</b><span>{sender}</span><small>{time(entry.at)}</small>
    </Fold>
    {open && <div className="fold-children"><Body text={entry.text} lines={lines}/></div>}
  </>
  return <div className="activity-row" data-activity={entry.id}>
    <div className="activity-by">
      <RoleAvatar id={entry.sender || ''}/>
      <b className="ellipsis">{plainLine([sender,recipient].filter(Boolean).join(' → ')) || '团队'}</b>
      <span>{activityKinds[entry.kind] || '交流'}</span><small>{time(entry.at)}</small>
    </div>
    <Body text={entry.text} lines={lines} identifiers={entry.identifiers}/>
  </div>
}

function ActivityRows({ rows,lines=12 }: { rows: ActivityEntry[];lines?:number }) {
  return foldUpdates(rows).map(group => {
    const items = group.map(item => <ActivityRow key={item.id} entry={item} lines={lines}/>)
    return <Fragment key={group[0].id}>{group.length > 1 ? <UpdateFold rows={group}>{items}</UpdateFold> : items}</Fragment>
  })
}

interface FeedProps { query: ActivityQuery; compact?: boolean; since?: number;card?:'list'|'summary' }

function ActivitySummary({rows}:{rows:ActivityEntry[]}) {
  const {go,route,view}=useWorkspace()
  return foldUpdates(rows).slice(-3).map(group=>{
    const note=group.at(-1)!
    const who=speaker(view,note.sender,note.source)
    const line=note.kind==='reasoning'?'思路':plainLine(note.text)||activityKinds[note.kind]||'查看消息'
    return <button className="note-summary" key={note.id} title={line}
      onClick={()=>go(route.page,route.goal_id,route.item,'discussion')}>
      <RoleAvatar id={note.sender}/><b>{who||'团队'}</b>
      {group.length>1&&<small>{group.length} 条更新</small>}
      <span>{line}</span><small>{time(note.at)}</small>
    </button>
  })
}

function ActivityTimeline({ query, compact, since, card }: FeedProps) {
  const { view } = useWorkspace()
  const [page, setPage] = useState<ActivityPage>()
  const [error, setError] = useState(false)
  const [loading, setLoading] = useState(false)
  const [attempt, retry] = useState(0)
  const [filter,change]=useCardFilter('交流')
  const search=filter.query.trim().toLowerCase()
  const searching=card==='list'&&!!(search||filter.kind)
  const [depth,request]=useState(1)
  const first = useRef<HTMLDivElement>(null)
  const anchor = useRef<{ node: HTMLElement; top: number } | null>(null)
  const more=useRef(false)
  // 宿主可用完成回执替换之前任意一页里的工具开始。按现有页数重新读连续窗口，
  // 只采用这次的游标，突增超过一页时中间记录仍能沿着游标补载。
  useEffect(() => {
    if (!window.e0.activity) return
    let live = true
    async function load(){
      const pages:ActivityEntry[][]=[]
      let current=await window.e0.activity(query)
      // 宿主按原始记录分页，再移除没有公开摘要的回执，空页仍可能有上一页。
      if(current.entries.length)pages.push(current.entries)
      while(live&&current.before&&(since==null||current.before.at>=since)&&(pages.length<depth||searching)){
        const before=current.before
        current=await window.e0.activity({...query,before})
        if(current.before&&(current.before.at>before.at||current.before.at===before.at&&
          ((current.before.position??0)>(before.position??0)||current.before.id===before.id)))
          throw new Error('活动游标未前移')
        if(current.entries.length)pages.push(current.entries)
      }
      if(!live)return
      if(more.current&&!card&&first.current){
        const node=first.current.closest<HTMLElement>('#msgs, #card .in')
        if(node)anchor.current={node,top:first.current.getBoundingClientRect().bottom}
      }
      more.current=false
      setPage({entries:pages.reverse().flat().map(noteContent),before:current.before})
      setError(false)
    }
    setLoading(true)
    load().catch(()=>{if(live)setError(true)}).finally(()=>{if(live)setLoading(false)})
    return () => { live = false }
  }, [view.cursor,attempt,depth,searching,since])
  useLayoutEffect(() => {
    if (anchor.current && first.current) {
      anchor.current.node.scrollTop += first.current.getBoundingClientRect().bottom - anchor.current.top
      anchor.current = null
    }
  }, [page])
  if (!window.e0.activity) return null
  const rows=page?.entries??[]
  const filtered=card==='list'?rows.filter(e=>(!filter.kind||filter.kind===e.kind)&&
    (!search||[e.text,e.sender,e.recipient,activityKinds[e.kind]].join(' ').toLowerCase().includes(search))):rows
  const blocks=card==='list'?foldUpdates(filtered):[]
  const pages=Math.ceil(blocks.length/10),index=Math.min(filter.page,Math.max(0,pages-1))
  const end=blocks.length-index*10
  const options=new Map(Object.entries(activityKinds))
  for(const row of rows)if(!options.has(row.kind))options.set(row.kind,'交流')
  return <div className="activity-feed" ref={first}>
    {card==='list'&&<Controls name="交流" label="筛选交流类型" filter={filter} change={change} choices={options}/>}
    {error && <button className="more2" onClick={() => retry(attempt + 1)}>活动读取失败，重试</button>}
    {card!=='summary'&&page?.before&&!searching&&(since == null || page.before.at >= since) &&
      <button className="more2" disabled={loading} onClick={()=>{
        if(card==='list')change({page:pages})
        more.current=true
        request(n=>n+1)
      }}>查看更早的活动</button>}
    {card==='summary'?<ActivitySummary rows={rows}/>:card==='list'?<>
      <ActivityRows rows={blocks.slice(Math.max(0,end-10),end).flat()} lines={3}/>
      <Pager page={index} pages={pages} set={page=>change({page})}/>
    </>:<ActivityRows rows={since == null ? rows : rows.filter(e => e.at >= since)}/>}
    {!compact && !error && !filtered.length && <small>{!page||loading?'正在读取交流':searching?'没有找到符合条件的记录':'暂无交流'}</small>}
  </div>
}

export function ActivityFeed(props: FeedProps) {
  const { view } = useWorkspace()
  return <ActivityTimeline key={JSON.stringify([view.dataset, props.query])} {...props}/>
}
