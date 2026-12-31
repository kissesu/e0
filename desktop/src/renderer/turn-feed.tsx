import { Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import type { ActivityEntry, ActivityPage, ActivityQuery, LiveGroup, LiveMember, Role, View } from '../api'
import { Body, plainLine } from './body'
import { decisionsForUser, memberSuffix, roles, time, useWorkspace } from './common'
import { clockText, memberState, roleIcon } from './canvas'
import { Chip, Icon } from './icons'
import { Controls, useCardFilter } from './cards'
import { Head, memberColor, vars, Pager, Row, Section, Tile } from './kit'
import { isUpdate } from './turns'
import './turns.css'

function feedSteps(view:View,groups:LiveGroup[]){
  const {questions,changes,proposals}=decisionsForUser(view)
  const steps=[...view.collaboration?.feed??[]]
  for(const d of [...questions,...changes,...proposals]){
    const author='author' in d?d.author:d.member_id
    const from=groups.find(g=>g.members.some(m=>m.id===author))
    steps.push({id:d.id,group_id:from?.id??'core',member_id:author??'',tone:'ask',at:d.created_at,
      text:'reason' in d?d.reason:[d.title,d.text].filter(Boolean).join('\n')})
  }
  return steps.sort((a,b)=>Number(b.tone==='ask')-Number(a.tone==='ask')||b.at-a.at)
}

// 工具回执可能只带成员标识。群已释放时，名册里也可能不再有这个人。
function speaker(view:View, id:string, group?:string) {
  if(id==='human')return view.human_name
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

export function CardSettings({children}:{children:ReactNode}){
  return <details className="card-settings"><summary><Icon name="right" size={13}/>设置</summary>
    <div className="card-menu">{children}</div></details>
}

function useClock(active:boolean){
  const [now,tick]=useState(Date.now)
  useEffect(()=>{
    if(!active)return
    const timer=window.setInterval(()=>tick(Date.now()),1000)
    return ()=>clearInterval(timer)
  },[active])
  return now
}

export function GroupActivity({id}:{id:string}){
  const {view,go,route}=useWorkspace()
  const all=view.collaboration?.cards??[]
  const group=all.find(g=>g.id===id)!
  const steps=feedSteps(view,all)
  const asks=steps.filter(s=>s.group_id===id&&s.tone==='ask')
  const members=group.members.map(m=>({m,...memberState(m,group,steps)}))
  const busy=members.filter(p=>p.since!=null)
  const now=useClock(!!busy.length)
  const usage=[group.tools?'工具 '+group.tools+' 次':'',group.tokens?group.tokens.toLocaleString()+' Token':'',
    group.usd?'$'+group.usd.toFixed(2):''].filter(Boolean)
  return <>
    {!!asks.length&&<Section title="待决定" count={asks.length}>{asks.map(s=>
      <Row key={s.id} label={plainLine(s.text)} icon="flag" badge="去回答" onClick={()=>go('now','','pending')}/>)}</Section>}
    <Section title="在做" count={busy.length} id="s-now">
      {busy.map(({m,label,since,action})=>
        <button key={m.id} className="doing" title={action} onClick={()=>go('member',group.goal_id,m.id)}>
          <Tile icon={roleIcon[m.role]} c="#8a9bb5" size="xs"/><b>{memberSuffix(id,m.id)}</b>
          <span>{plainLine(action||label)}</span><small data-clock>{clockText(since!,now)}</small></button>)}
      {['待命','暂停'].map(label=>{
        const rest=members.filter(p=>p.label===label)
        return !!rest.length&&<p className="standby" key={label}>{rest.length} 人{label}　{rest.map(p=>memberSuffix(id,p.m.id)).join('、')}</p>
      })}
      {!members.length&&<p className="hint">目前没有成员</p>}
      {group.quota&&<p className="hint">{group.quota.step} · {time(group.quota.resume_at)} 恢复</p>}
    </Section>
    <Section title="群里刚说的" id="s-discussion" right={<button className="r" onClick={()=>go(route.page,route.goal_id,route.item,'discussion')}>
      查看全部 <Icon name="right" size={12}/></button>}>
      <ActivityFeed query={{goal_id:group.goal_id,group_id:id}} card="summary"/>
    </Section>
    {!!usage.length&&<Section title="今天用量"><p className="daily-use">{usage.join('　·　')}</p></Section>}
  </>
}

export function MemberActivityCard({group,member}:{group:LiveGroup;member:LiveMember}){
  const {view}=useWorkspace()
  const id=member.id
  const steps=feedSteps(view,view.collaboration?.cards??[])
  const {action,label,since}=memberState(member,group,steps)
  const now=useClock(since!=null)
  const running=steps.find(s=>s.member_id===id&&s.finished_at==null&&s.tone!=='ask')
  const output=running?.output??member.activity?.output
  return <>
    <Head icon={roleIcon[member.role]} c="#8a9bb5" title={memberSuffix(group.id,id)}
      sub={plainLine(group.name)+' · '+roles[member.role]} extra={<Chip state={label==='在做'?'工作中':label} label={label}/>}/>
    {action&&<Section title={label} right={since!=null&&<small data-clock>{clockText(since,now)}</small>}>
      <p className="member-action">{action}</p>
      {running?.command&&<pre className="member-output">$ {running.command}</pre>}</Section>}
    {output&&<Section title="命令输出"><pre className="member-output">{output}</pre></Section>}
    <ActivityFeed query={{goal_id:group.goal_id,group_id:group.id}} card="member" member={member}/>
  </>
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
  plan:'计划', message:'消息', blocked:'受阻', review:'复核', handoff:'交接', reply:'回复',direct:'群间消息',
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
  const sender = speaker(view, entry.sender, entry.source), recipient = speaker(view, entry.recipient, entry.target)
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

interface FeedProps { query: ActivityQuery; compact?: boolean; since?: number;card?:'list'|'summary'|'member'; member?:LiveMember }

function ActivitySummary({rows,group,member}:{rows:ActivityEntry[];group:string;member?:LiveMember}){
  const {go,view}=useWorkspace()
  const recent=view.collaboration?.feed?.filter(s=>s.tone==='say'&&(s.group_id===group||s.target===group))??[]
  const messages=[...recent.map(s=>({id:s.id,text:s.text,at:s.at,sender:s.member_id,recipient:s.recipient||'',target:s.target,source:s.group_id})),
    ...rows.filter(r=>r.kind!=='tool')].sort((a,b)=>b.at-a.at)
  const latest=view.collaboration?.cards?.find(g=>g.id===group)?.latest
  if(latest&&!messages.some(m=>m.at===latest.at))messages.push({...latest,id:'latest'})
  const seen=new Set<string>()
  const notes=messages.filter(m=>{
    if(member&&![m.sender,m.recipient].includes(member.id))return false
    const key=m.text.trim()
    if(seen.has(key))return false
    seen.add(key)
    return true
  }).slice(0,3)
  const done=member?rows.filter(r=>r.sender===member.id&&r.kind==='tool'&&!r.text.startsWith('正在')).reverse():[]
  const steps:{text:string;count:number}[]=[]
  for(const line of (done.length?done.slice(0,6).map(r=>r.text):member?.steps??[])){
    const last=steps.at(-1)
    if(last?.text===line)last.count++
    else steps.push({text:line,count:1})
  }
  const open=(source?:string,target?:string)=>{
    const other=source===group?target:source
    const g=view.collaboration?.groups.find(g=>g.id===(group==='core'?other:group))
    const pair=other&&other!==group&&view.collaboration?.links?.find(l=>
      l.source===source&&l.target===target||l.source===target&&l.target===source)
    if(pair&&g)go('exchange',g.goal_id,JSON.stringify([pair.source,pair.target]))
    else if(group==='core')go('members','',undefined,'discussion')
    else go('group',g?.goal_id,group,'discussion')
  }
  const entries=notes.map(note=>{
    const recipient=note.recipient?speaker(view,note.recipient,note.target):
      view.collaboration?.cards?.find(g=>g.id===note.target)?.name
    return <button className="note-summary" key={note.id} title={note.text} onClick={()=>open(note.source,note.target)}>
      <b>{speaker(view,note.sender,note.source)||'团队'}</b>{recipient&&<small>→ {recipient}</small>}
      <span>{plainLine(note.text)}</span><small>{time(note.at)}</small></button>
  })
  return member?<>{!!steps.length&&<Section title="刚做完">{steps.map((s,i)=>
    <div key={i} className="recent-step"><Icon name="check" size={13}/><span>{s.text}</span>{s.count>1&&<small>{s.count} 次</small>}</div>)}</Section>}
    {!!entries.length&&<Section title="相关的消息">{entries}</Section>}</>:<>{entries.length?entries:<small>暂无交流</small>}</>
}

function ActivityTimeline({ query, compact, since, card, member }: FeedProps) {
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
      const addPage=(page:ActivityPage)=>{
        const entries=page.entries.filter(row=>row.kind!=='reasoning'&&row.kind!=='thinking')
        if(entries.length)pages.push(entries)
      }
      let current=await window.e0.activity(query)
      // 宿主按原始记录分页，再移除没有公开摘要的回执，空页仍可能有上一页。
      addPage(current)
      while(live&&current.before&&(since==null||current.before.at>=since)&&(pages.length<depth||searching)){
        const before=current.before
        current=await window.e0.activity({...query,before})
        if(current.before&&(current.before.at>before.at||current.before.at===before.at&&
          ((current.before.position??0)>(before.position??0)||current.before.id===before.id)))
          throw new Error('活动游标未前移')
        addPage(current)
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
  if (!window.e0.activity&&!card) return null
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
    {card!=='summary'&&!member&&page?.before&&!searching&&(since == null || page.before.at >= since) &&
      <button className="more2" disabled={loading} onClick={()=>{
        if(card==='list')change({page:pages})
        more.current=true
        request(n=>n+1)
      }}>查看更早的活动</button>}
    {card==='summary'||member?<ActivitySummary rows={rows} group={query.group_id!} member={member}/>:card==='list'?<>
      <ActivityRows rows={blocks.slice(Math.max(0,end-10),end).flat()} lines={3}/>
      <Pager page={index} pages={pages} set={page=>change({page})}/>
    </>:<ActivityRows rows={since == null ? rows : rows.filter(e => e.at >= since)}/>}
    {!compact && !member && card!=='summary' && !error && !filtered.length && <small>{!page||loading?'正在读取交流':searching?'没有找到符合条件的记录':'暂无交流'}</small>}
  </div>
}

export function ActivityFeed(props: FeedProps) {
  const { view } = useWorkspace()
  return <ActivityTimeline key={JSON.stringify([view.dataset, props.query])} {...props}/>
}
