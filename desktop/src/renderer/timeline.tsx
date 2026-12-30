import { goalColor } from './marks'
import { useLayoutEffect,useMemo,useRef,useState } from 'react'
import type { Artifact } from '../api'
import type { Category,LogType,MonitorEvent,MonitorQuery,MonitorTask,Note,TaskList } from '../monitor-api'
import { Feedback,stamp,time,useSubmit } from './common'
import { jumpColor, color,memberColor,Filter,Grow,Head,List,Row,Section,vars } from './kit'
import { Icon } from './icons'
import { groupHue, Badge,Discuss,EventLink,iconOf,OpenWork,roleOf,TaskLink,TaskRow } from './net-parts'
import { duration } from './resources'
import { Story,type Step } from './story'
import { eventTitle,goalName,groupName,logFor,objectId,short,symbol,types,type Location,useEvents,useObserver,useQuery } from './observation'
import { effortLabel } from './canvas'

type Scope=Omit<MonitorQuery<'events'>,'kind'>
const tone:Record<string,string>={组织:color.blue,计划:color.gray,能力:color.violet,纠错:color.red,成果:color.green,交付:color.green}
const kinds=Object.keys(tone).slice(0,5)
export function Integrity({filter}:{filter:Scope}){
  const [revision,verify]=useState(0)
  const {disconnected}=useObserver()
  const result=useQuery({kind:'verify',...filter},revision)
  const complete=result&&!result.missing&&!result.unverified&&!result.different&&!!result.matched
  return <>
    <button className={'cons'+(complete?'':' soft')} disabled={!!disconnected}
      onClick={()=>verify(v=>v+1)} aria-label="重新核对" title={result?stamp(result.checked_at)+' · 点击重新核对':'正在核对'}>
      <Icon name={complete?'check':'dot'} size={14}/><span>{!result?'正在核对独立副本':complete?
        result.matched+' 条记录的摘要与独立副本一致':result.matched+' 条一致 · '+result.different+' 条差异'}</span>
      <Icon name="refresh" size={12}/></button>
    {result&&!!(result.missing||result.unverified||result.different)&&<div className="gap">
      <Icon name="warn" size={13}/><span>{[result.different&&result.different+' 条与独立副本不一致',
        result.missing&&result.missing+' 条没有留存',result.unverified&&result.unverified+' 条无法核对'].filter(Boolean).join(' · ')}</span></div>}
  </>
}
function AnnotationForm({event:e,refresh,close,full}:{event:MonitorEvent;refresh:()=>void;close?:()=>void;full?:boolean}){
  const [kind,choose]=useState<'note'|'correction'>('note')
  const [text,set]=useState('')
  const {run,busy,error}=useSubmit()
  const {disconnected}=useObserver()
  const request_id=useMemo(()=>crypto.randomUUID(),[text,kind,e.id])
  const save=()=>run(async()=>{
    if(!text.trim()||disconnected)return
    await window.monitor.annotate({event_id:e.id,request_id,kind,text})
    set('');refresh();close?.()
  })
  return <>
    {full&&<div className="cf">{(['note','correction'] as const).map(k=>
      <button className={kind===k?'on':''} disabled={busy} key={k} onClick={()=>choose(k)}>{k==='note'?'追加说明':'更正'}</button>)}</div>}
    <div className={'anbox'+(full?' expanded':'')}>
      <input autoFocus={!full} aria-label="监控标注" placeholder={kind==='note'?'只保存在监控侧':'写下更正和理由'} value={text}
        readOnly={busy} onChange={x=>set(x.target.value)} onKeyDown={x=>{
          if(x.nativeEvent.isComposing)return
          if(x.key==='Escape'){x.preventDefault();close?.();set('')}
          if(x.key==='Enter'){x.preventDefault();void save()}
        }}/>
      <button className="btn pri" disabled={busy||!text.trim()||!!disconnected} onClick={save}>{full?'追加到监控侧':'保存'}</button>
    </div><Feedback error={error}/>
  </>
}
function Notes({rows}:{rows:Note[]}){
  const {profile}=useObserver()
  return rows.map(n=><div className="note" key={n.id}><Icon name="pen" size={13}/><span>{n.text}
    <small>{n.kind==='correction'?'更正':'监控标注'} · {profile.name} · {stamp(n.at)}</small></span></div>)
}

function EventRow({event:e,notes,refresh,compact,restore,selected}:{event:MonitorEvent;notes:Note[];refresh:()=>void;compact?:boolean;restore?:Partial<Location>;selected?:boolean}){
  const node=useRef<HTMLDivElement>(null)
  useLayoutEffect(()=>{
    if(selected)node.current?.scrollIntoView({block:'center'})
  },[selected])
  const [editing,edit]=useState(false)
  const {go,disconnected,profile}=useObserver()
  const category=(e.category||e.source?.replace(/记录|消息|回执/g,'')||'记录').replace('宿主','e0')
  return <>
    <div ref={node} className="cg" aria-current={selected||undefined}>
      <span className="kd" style={vars({'--c':tone[category]||color.gray})}>{category}</span>
      <button className="ct" title={e.id+' · '+e.kind+' · #'+e.seq} onClick={()=>go(logFor(e),restore&&{...restore,anchor:e.seq})}>
        {!compact&&<small>#{e.seq} · {e.member_id==='human'?profile.name:e.member_id||'e0'}<br/></small>}{eventTitle(e,profile.name)}
        {e.summary&&<em> · {e.summary.slice(0,compact?44:140)}</em>}{e.status&&<em> · {e.status}</em>}</button>
      <button className="an" disabled={!!disconnected} onClick={()=>edit(!editing)}>{editing?'收起':'标注'}</button>
      <small title={stamp(e.at)}>{time(e.at)}</small>
    </div>
    {editing&&<AnnotationForm event={e} refresh={refresh} close={()=>edit(false)}/>}
    <Notes rows={notes.filter(r=>r.event_id===e.id)}/>
  </>
}
export function Changes({filter,title='变更'}:{filter:Scope;title?:string}){
  const {go,span}=useObserver()
  const [revision,refresh]=useState(0)
  const params={...span,...filter}
  const page=useEvents({...params,limit:36},revision)
  const scoped:Scope={...params}
  const full=()=>go({page:'log',...scoped,label:title})
  return <Section title={title} count={page.total} id="s-chg">
    <Integrity filter={params}/>
    {page.events.slice(0,4).map(e=><EventRow key={e.id} event={e} compact notes={page.annotations} refresh={()=>refresh(i=>i+1)}/>)}
    <button className="more2" onClick={full}>{page.total>4?'全部 '+page.total+' 条':'查看变更与监控标注'}</button>
  </Section>
}
function Inspector({id}:{id:string}){
  const {go,profile,survey,network}=useObserver()
  const [revision,refresh]=useState(0)
  const result=useQuery({kind:'detail',event_id:id},revision)
  const e=result?.event
  if(!e)return <p className="hint">正在读取这条记录</p>
  const refs=[e.task_id,e.attempt_id,e.action_id].filter(Boolean)
  return <>
    <Head title={eventTitle(e,profile.name)} icon={symbol(e)} sub={'#'+e.seq+' · '+stamp(e.at)+' · '+(e.member_id==='human'?profile.name:e.member_id||'e0')}/>
    <Section title="原始记录">
      <Integrity filter={{event_id:id}}/>
      <div className="kv">
        <span>条目</span><span className="mono">{id}</span><span>事件</span><span className="mono">{e.kind}</span>
        <span>来源</span><span>{[e.source,e.status].filter(Boolean).join(' · ')||'未知'}</span>
        <span>摘要</span><span className="mono">{e.hash||'未留存'}</span>
        <span>独立副本</span><span>{result?.independent_hash?result.independent_hash===e.hash?'摘要一致':'摘要不同':'无法核对'}</span>
        {e.cause&&<><span>直接原因</span><EventLink id={e.cause}/></>}
        {e.corrects&&<><span>更正</span><EventLink id={e.corrects}/></>}
      </div>
      {result?.message&&<p className="quote">{result.message.text}</p>}
      {result?.raw?<details className="raw-block" open><summary>查看原文</summary>
        <pre className="raw">{JSON.stringify(result.raw,null,2)}</pre></details>:
        <p className="hint">没有留存原文</p>}
      <div className="acts">{e.task_id&&<TaskLink id={e.task_id} goal={e.goal_id}>来龙去脉</TaskLink>}
        {e.group_id&&<button {...jumpColor(groupHue(network,e.group_id))} className="lk" onClick={()=>go({page:'groups',group_id:e.group_id,goal_id:e.goal_id})}>所属群</button>}
        {result?.message&&<OpenWork goal={result.message.goal_id} message={result.message.id}>原消息</OpenWork>}</div>
    </Section>
    <Section title="关联日志">
      <div className="cf">{types.map(([key,label])=>objectId(e,key)&&<button key={key}
        onClick={()=>go({...logFor(e,key),event_id:undefined,anchor:e.seq})} title={objectId(e,key)}>{label} · {short(objectId(e,key))}</button>)}</div>
      {result?.related?.map(item=><Row key={item.id} label={eventTitle(item,profile.name)} sub={'#'+item.seq+' · '+stamp(item.at)} icon={symbol(item)}
        onClick={()=>go(logFor(item))}/>)}
    </Section>
    <Section title="监控标注">
      <Notes rows={result?.annotations??[]}/>
      <AnnotationForm event={e} full refresh={()=>refresh(v=>v+1)}/>
      <p className="hint">说明和更正只追加到监控侧，不改动原件。</p>
    </Section>
    <div className="acts"><Discuss goal={e.goal_id} ids={[e.id]}/>{!!refs.length&&<OpenWork goal={e.goal_id}/>}</div>
  </>
}


export function LogPage(){
  const {location:l}=useObserver()
  return l.event_id?<Inspector id={l.event_id}/>:<LogList/>
}
function LogList(){
  const {location:l,go,network,span,head,profile}=useObserver()
  const [query,search]=useState(l.search??'')
  const [category,filter]=useState<Category|undefined>(l.category)
  const [choice,choose]=useState<LogType>()
  const [revision,reload]=useState(0)
  const id=l.object_id
  const scope:Scope={...span,goal_id:l.goal_id,task_id:l.task_id,group_id:l.group_id,member_id:l.member_id,
    object_type:id?l.object_type:undefined,object_id:id,attempt_id:l.attempt_id,category,query:query||undefined,
    event_kind:l.event_kind,group_changes:l.group_changes}
  const anchor=category===l.category&&query===(l.search??'')&&!choice?l.anchor:undefined
  const page=useEvents({...scope,limit:90},revision,anchor)
  const options=new Map<string,MonitorEvent>()
  if(choice)for(const e of page.events){const k=objectId(e,choice);if(k&&!options.has(k))options.set(k,e)}
  const active=types.find(t=>t[0]===l.object_type)
  return <>
    <Head title="变更与监控标注" icon="log" sub={[id?active?.[1]+' '+short(id):goalName(network,l.goal_id),'只追加',page.total+' 条'].join(' · ')}/>
    <Section title="记录的一致性">
      <Integrity filter={scope}/>
      {head.gaps?.map(g=><div className="gap" key={g.from_seq}>监控中断 · {g.from_at?stamp(g.from_at):'#'+g.from_seq} 至 {g.to_at?stamp(g.to_at):'#'+g.to_seq}
        {' · 补齐 '+(g.recovered??0)+' 条 · 未知 '+(g.unknown??'未上报')}</div>)}
    </Section>
    <Section title={choice?'选择日志对象':'查阅记录'}>
      <Filter value={query} set={search} placeholder="搜索记录、成员或对象编号"/>
      {page.newer&&<button className="more2" onClick={page.later}>查看更新的记录</button>}
      <div className="cf">
        <button className={!l.object_type&&!choice?'on':''} onClick={()=>go({page:'log'})}>全部</button>
        {types.map(([key,label])=><button key={key} className={key===(choice||l.object_type)?'on':''}
          onClick={()=>choose(choice===key?undefined:key)}>{label}</button>)}
      </div>
      {choice?<List rows={[...options.entries()]} render={([key,event])=><Row key={key} label={key} sub={eventTitle(event,profile.name)}
        onClick={()=>go({...logFor(event,choice),event_id:undefined})}/>}/>:<>
        <div className="cf">{['',...kinds].map(c=><button key={c} className={c===(category??'')?'on':''}
          onClick={()=>filter(c?c as Category:undefined)}>{c||'全部变更'}</button>)}</div>
        {page.events.map(e=><EventRow event={e} notes={page.annotations} key={e.id}
          selected={page.ready&&anchor===e.seq} restore={{category,search:query}} refresh={()=>reload(r=>r+1)}/>)}
        {!page.events.length&&<p className="hint">{page.ready?'没有匹配的记录':'正在读取'}</p>}
      </>}
      {page.more&&<button className="more2" onClick={page.earlier}>查看更早的记录 · {page.events.length} / {page.total}</button>}
    </Section>
  </>
}
export function TaskPicker(){
  const {location:l,network,span,go}=useObserver()
  const [query,search]=useState(l.search??'')
  const [limits,change]=useState<number[]>([])
  const data=useQuery({kind:'tasks',goal_id:l.goal_id,group_id:l.group_id,member_id:l.member_id,before:limits.at(-1),query:query||undefined,...span,limit:60})
  return <>
    <Head icon="route" title={l.goal_id||l.member_id||l.group_id?'来龙去脉':'所有任务'} sub={[goalName(network,l.goal_id),l.group_id?groupName(network,l.group_id):null,l.member_id,
      data?data.total+' 项任务':'正在读取'].filter(Boolean).join(' · ')}/>
    <Section title="任务" right={(l.goal_id||l.group_id||l.member_id)&&<button className="lk" onClick={()=>go({page:'tasks'})}>全部范围</button>}>
      <Filter value={query} set={q=>{search(q);change([])}} placeholder="搜索任务、成员或群"/>
      {data?.tasks.map(t=><TaskRow key={t.id} task={t}/>)}
      {data&&!data.total&&<p className="hint">没有匹配的任务</p>}
      {data&&(limits.length>0||data.has_more)&&<div className="pager">
        <button disabled={!limits.length} onClick={()=>change(limits.slice(0,-1))}>上一页</button>
        {limits.length+1} / {Math.ceil(data.total/60)}
        <button disabled={!data.has_more||data.next==null} onClick={()=>change([...limits,data.next!])}>下一页</button>
      </div>}
    </Section>
  </>
}

function Route({task:t,data,rows}:{task:MonitorTask;data:TaskList;rows:MonitorEvent[]}){
  const {network,go,report,profile}=useObserver()
  const original=data.original_message??data.source_message
  const origin=()=>original?window.monitor.toCore({goal_id:original.goal_id,message_id:original.id}).catch(report):
    go({page:'log',object_type:'task',object_id:t.id})
  const steps:Step[]=[{icon:'chat',label:'原始意图',text:original?.text||t.title,onClick:origin}]
  const goal=network.goals.find(g=>g.id===t.goal_id)
  if(goal)steps.push({icon:'frame',label:'目标 v'+t.goal_rev,text:goal.name,
    onClick:()=>go({page:'goal',goal_id:goal.id})})
  const visit=(e:MonitorEvent)=>()=>go(logFor(e))
  const plan=rows.find(e=>e.kind==='plan.submitted')
  if(plan)steps.push({icon:'route',c:color.teal,label:'计划 · '+stamp(plan.at),text:plan.summary||plan.title,onClick:visit(plan)})
  steps.push({icon:'users',c:color.violet,label:'负责人',text:[groupName(network,t.group_id),t.member_id||'待接手'].join(' · '),
    onClick:()=>go({page:t.member_id?'member':'groups',group_id:t.group_id,member_id:t.member_id,goal_id:t.goal_id})})
  const receipt=rows.find(e=>e.kind==='receipt'&&e.action_id)
  if(receipt||t.worktree)steps.push({icon:'code',label:'工具与工作副本',text:[receipt?.summary||receipt?.title,
    t.worktree?t.worktree+(t.cleaned?' · 已清理':''):''].filter(Boolean).join(' · '),onClick:receipt&&visit(receipt)})
  const intervene=rows.find(e=>e.kind==='result.correction'||e.member_id==='human'&&e.kind!=='message.received')
  if(intervene)steps.push({icon:'flag',kind:'ask',c:color.orange,label:profile.name+'介入',text:intervene.summary||eventTitle(intervene,profile.name),onClick:visit(intervene)})
  const start=rows.find(e=>e.kind==='task.claimed'||e.kind==='task.reopened')
  const last=rows.find(e=>e.seq>(start?.seq??0)&&(!e.status||e.status===t.status)&&
    ['task.completed','task.failed','task.unknown','task.waiting','task.stopped'].includes(e.kind))
  steps.push({icon:'verify',label:t.status+' · '+stamp(t.updated_at),text:last?.summary||t.progress||last?.title||'尚未观察到结果',
    kind:/失败/.test(t.status)?'err':/待|复核/.test(t.status)?'ask':undefined,c:t.status==='已完成'?color.green:color.blue,onClick:last&&visit(last)})
  return <Story steps={steps}/>
}
function AttemptRow({attempt:a,index}:{attempt:NonNullable<TaskList['attempts']>[number];index:number}){
  const {go}=useObserver()
  const name=({delivered:'已交付',failed:'失败',done:'完成',stopped:'已停止',running:'进行中',started:'已发出',returned:'已返回',
    unknown:'结果未知',interrupted:'已中断',accepted:'已接手',queued:'等待中',abandoned:'已放弃'} as Record<string,string>)[a.state]??a.state
  return <button className="row" title={a.id} onClick={()=>go({page:'log',attempt_id:a.id,label:'尝试 '+(index+1)})}>
    <span className="idf">A{index+1}</span><Grow wrap label={[a.member_id,a.provider,a.model,a.effort&&effortLabel(a.effort)].filter(Boolean).join(' · ')}
      sub={[short(a.id),stamp(a.created_at),a.completed_at?duration(a.completed_at-a.created_at):'',a.build?short(a.build):'',a.rev?'v'+a.rev:''].filter(Boolean).join(' · ')}/>
    <Badge state={name}/>
  </button>
}


export function TaskPage(){
  const {location:l,go,network,head}=useObserver()
  const data=useQuery(l.task_id?{kind:'tasks',task_id:l.task_id}:undefined)
  const t=data?.tasks[0]
  const [tab,set]=useState(l.tab??'')
  const page=useEvents({task_id:l.task_id,limit:90})
  const [revision,reload]=useState(0)
  const filtered=useEvents({task_id:l.task_id,event_kind:'receipt',limit:60},revision,l.anchor)
  const chosen=page.events.find(e=>e.id===l.event_id)??filtered.events.find(e=>e.seq===l.anchor)??filtered.events[0]
  if(!t||!data)return <p className="hint">{data?'未找到这项任务':'正在读取'}</p>
  const original=data.original_message??data.source_message
  const refs=[t.id,chosen?.action_id||chosen?.id||t.goal_id].filter((s):s is string=>!!s)
  const gaps=head.gaps?.filter(g=>(g.from_at??0)<=t.updated_at&&(g.to_at??Infinity)>=t.created_at)
  return <>
    <Head title={t.title} icon="route" sub={<><span className="mono" title={t.id}>{short(t.id)}</span> · <button {...jumpColor(t.goal_id?goalColor(t.goal_id):color.blue)} className="lk"
      onClick={()=>go({page:t.goal_id?'goal':'human',goal_id:t.goal_id})}>{goalName(network,t.goal_id)}</button> · {t.status}</>}/>
    <Section title="来龙去脉" id="s-story"><Route task={t} data={data} rows={page.events}/></Section>
    <Section title="分别计数" id="s-cnt">
      <div className="trio quad">{([['任务',1],['执行',data.attempts?.length],['模型回合',data.turns],['工具动作',data.actions??t.action_count]] as const)
        .map(([title,n])=><div key={title}><small>{title}</small><b>{n??'—'}</b></div>)}</div>
    </Section>
    <Section title="执行"><List rows={data.attempts??[]} filter={r=>r.member_id} empty="还没有执行"
      render={a=><AttemptRow key={a.id} attempt={a} index={data.attempts!.indexOf(a)}/>}/></Section>
    {!!data.artifacts?.length&&<Section title="成果与证据链">
      <List rows={data.artifacts} filter={a=>a.status} render={a=><Row key={a.id} icon="doc" label={a.name} sub={a.hash}
        badge={<Badge state={a.status}/>} onClick={()=>go({page:'output',goal_id:t.goal_id,artifact_id:a.id,label:a.name})}/>}/>
    </Section>}
    <Changes filter={{task_id:t.id}}/>
    <Section title="关联记录">
      <div className="cf">{['执行记录','子任务','关联对象','变更日志'].map(label=>
        <button key={label} className={label===tab?'on':''} onClick={()=>label==='变更日志'?go({page:'log',object_type:'task',object_id:t.id}):
          set(label===tab?'':label)}>{label}</button>)}</div>
      {l.event_id&&<Row icon="receipt" label="定位到引用的条目" sub={l.event_id} onClick={()=>go({page:'log',event_id:l.event_id})}/>}
      {tab==='执行记录'&&<>
        <p className="hint">动作 {t.action_count??'未知'} · 有结果 {t.receipt_count??'未知'} · 结果未知 {t.unknown_count??'未知'}</p>
        {filtered.newer&&<button className="more2" onClick={filtered.later}>查看更新的记录</button>}
        {filtered.events.map(e=><EventRow key={e.id} event={e} restore={{tab}} selected={filtered.ready&&e.seq===chosen?.seq} notes={filtered.annotations} refresh={()=>reload(r=>r+1)}/>)}
        {filtered.more&&<button className="more2" onClick={filtered.earlier}>查看更早的记录</button>}
      </>}
      {tab==='子任务'&&<List rows={data.children??[]} filter={r=>r.status} empty="暂无子任务" render={child=><TaskRow key={child.id} task={child}/>}/>}
      {tab==='关联对象'&&<>
        <div className="kv"><span>任务</span><span>{t.id}</span><span>流程</span><button className="lk"
          onClick={()=>go({page:'log',object_type:'flow',object_id:t.flow_id})}>{t.flow_id}</button>
          <span>实际构建</span><span>{t.build||'未知'}</span><span>同类误判</span><span>{data.recurrences??'未知'}</span>
          <span>模型用量</span><span>{data.usage?.total_tokens!=null?data.usage.total_tokens.toLocaleString('zh-CN')+' Token':'未上报'}
            </span>
          <span>工作副本</span><span>{t.worktree||'未登记'}{t.worktree&&!!t.cleaned?' · 已清理':''}</span></div>
        {t.parent_id&&<Row label="上游任务" sub={t.parent_id} icon="route" onClick={()=>go({page:'task',task_id:t.parent_id})}/>}
        {data.source_message&&data.source_message.id!==data.original_message?.id&&<OpenWork goal={data.source_message.goal_id} message={data.source_message.id}>最新依据</OpenWork>}
        <List rows={data.participants??[]} render={m=><Row targetColor={memberColor(m.role,m.id)} key={m.id} icon={iconOf(m.role)} label={roleOf(m.role)+' · '+m.id}
          sub={m.status} onClick={()=>go({page:'member',group_id:t.group_id,goal_id:t.goal_id,member_id:m.id})}/>}/>
      </>}
      {gaps?.map(g=><div className="gap" key={g.from_seq}>监控记录缺口 #{g.from_seq}–#{g.to_seq} · 已补读 {g.recovered??0} · 未知 {g.unknown??'未上报'}</div>)}
    </Section>
    <div className="acts"><Discuss goal={t.goal_id} ids={refs}/><OpenWork goal={original?.goal_id??t.goal_id} message={original?.id}/></div>
  </>
}

function relatedVersions(all:Artifact[],a:Artifact){
  const ids=new Set([a.id])
  let before=0
  while(before!==ids.size){
    before=ids.size
    for(const r of all)if(r.supersedes&&(ids.has(r.id)||ids.has(r.supersedes))){ids.add(r.id);ids.add(r.supersedes)}
  }
  return all.filter(r=>ids.has(r.id))
}
function Proof({a}:{a:Artifact}){
  const {go,network}=useObserver()
  const data=useQuery({kind:'tasks',task_id:a.task_id})
  const task=data?.tasks[0]
  const trace=a.trace??[]
  const checked=trace.findLast(e=>e.kind==='verification.submitted'&&!e.stale)
  const submitted=trace.findLast(e=>e.kind==='result.submitted'||e.kind==='repair.submitted')
  const attempt=submitted?.attempt_id
  const action=submitted?.receipts?.at(-1)
  const rev=submitted?.goal_rev??checked?.goal_rev
  const mission=useQuery(a.goal_id?{kind:'mission',goal_id:a.goal_id}:undefined)
  const goal=mission?.revisions.find(r=>r.rev===rev)
  const open=(id:string)=>()=>go({page:'log',event_id:id})
  const steps:Step[]=[
    {label:'目标版本',text:(rev!=null?'v'+rev+' · ':'')+(goal?.text||goalName(network,a.goal_id)),icon:'frame',
      onClick:a.goal_id?()=>go({page:'goal',goal_id:a.goal_id}):undefined},
    {label:'任务',text:[short(a.task_id),task?.title].filter(Boolean).join(' '),icon:'route',
      onClick:()=>go({page:'task',task_id:a.task_id,goal_id:a.goal_id})},
    {label:'执行',text:attempt?[submitted?.member_id||'成员','第 1 次执行'].join(' · '):'没有关联的执行',icon:'loop',c:color.violet,
      onClick:attempt?()=>go({page:'log',attempt_id:attempt}):undefined},
    {label:'执行记录',text:action?[short(action.id),action.output?.slice(0,80)||action.input?.slice(0,80)].filter(Boolean).join(' · '):'还没有执行记录',
      icon:'receipt',c:color.teal,onClick:action&&open(action.id)},
    {label:'成果版本',text:a.name+' · '+short(a.id),icon:'doc',c:color.green,onClick:submitted&&open(submitted.id)},
    {label:'验证结果',text:checked?.observed||checked?.method||'还没有独立验证结果',
      icon:!checked?'help':checked.verdict==='supported'?'okc':checked.verdict==='contradicted'?'xc':'clock',
      c:!checked?color.gray:checked.verdict==='supported'?color.green:checked.verdict==='contradicted'?color.red:color.orange,
      kind:checked?.verdict==='supported'?undefined:checked?.verdict==='contradicted'?'err':'ask',
      badge:<Badge state={a.status}/>,onClick:checked&&open(checked.id)},
  ]
  return <Story steps={steps}/>
}


export function Output(){
  const {location:l,go,network,survey}=useObserver()
  const data=useQuery({kind:'outputs',goal_id:l.goal_id,artifact_id:l.artifact_id})
  const rows=data?.artifacts??[]
  const a=rows.find(r=>r.id===l.artifact_id)
  const open=(r:Artifact)=>go({page:'output',goal_id:r.goal_id,artifact_id:r.id,label:r.name})
  if(!a)return <>
    <Head title="成果与证据链" icon="doc" c={color.green} sub={goalName(network,l.goal_id)+' · '+rows.length+' 份'}/>
    <Section title="全部成果"><List rows={rows} empty={data?'暂无成果':'正在读取'} filter={r=>r.status} always
      render={r=><Row key={r.id} icon="doc" label={r.name} sub={stamp(r.created_at)+' · '+short(r.task_id)} badge={<Badge state={r.status}/>}
        onClick={()=>open(r)}/>}/></Section>
  </>
  const versions=relatedVersions(rows,a)
  return <>
    <Head title={a.name} icon="doc" c={color.green} sub={<><button className="lk" onClick={()=>go({page:'task',task_id:a.task_id,
      goal_id:a.goal_id})}>{short(a.task_id)}</button> · {goalName(network,a.goal_id)}</>}/>
    <Section title="版本">
      {versions.map((v,i)=><button key={v.id} className={'row'+(v.id===a.id?' on':'')} title={[v.id,v.hash].join(' · ')}
        onClick={()=>{if(v.id!==a.id)open(v);else go({page:'task',task_id:v.task_id})}}>
        <span className="idf">v{versions.length-i}</span><Grow label={v.name} sub={[stamp(v.created_at),short(v.id)].join(' · ')}/>
        <Badge state={v.status}/></button>)}
    </Section>
    <Section title="证据链" id="s-chain">
      <Proof a={a}/>
      {a.hash&&<details className="raw-block"><summary>成果校验值</summary><code>{a.hash}</code>
        <List rows={a.trace??[]} filter={r=>r.member_id} render={r=><div key={r.id}>
          <Row icon="receipt" wrap label={r.text||r.observed||r.method||r.reason||r.category||short(r.id)}
            sub={[r.member_id,stamp(r.created_at),r.stale?'依据过期':'',r.scope,r.gaps].filter(Boolean).join(' · ')}
            onClick={()=>go({page:'log',event_id:r.id})}/>
          {r.receipts?.map(t=><Row key={t.id} label={t.input||short(t.id)} sub={[t.exit_code==null?'':'退出码 '+t.exit_code,t.output,t.rejected?'未采信':''].filter(Boolean).join(' · ')}
            onClick={()=>go({page:'log',event_id:t.id})}/>)}
        </div>}/></details>}
    </Section>
    <Section title="签收与使用">
      {a.message_id?<Row icon="chat" label="已交付到对话" sub="尚未观察到人工签收"
        badge={<OpenWork goal={a.conversation_id??a.goal_id} message={a.message_id}>查看原消息</OpenWork>}/>:
        <Row icon="doc" label="未观察到交付或签收"/>}
      <List rows={data?.uses??[]} empty="暂无可核对的使用记录" render={e=><Row key={e.id} icon="link"
        label={e.kind==='message.received'?'消息引用':e.kind==='record.read'?'读过':e.kind==='group.retained'?'留存':'相关记录'}
        sub={[stamp(e.at),e.member_id].join(' · ')} onClick={()=>go({page:'log',event_id:e.id})}/>}/>
    </Section>
    <Changes filter={{task_id:a.task_id}}/>
    <div className="acts"><Discuss goal={a.goal_id} ids={[a.id,a.task_id]}/></div>
  </>
}
