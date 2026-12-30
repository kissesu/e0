import { useEffect,useState } from 'react'
import { Icon } from './icons'
import { stamp } from './common'
import type {MonitorResult} from '../monitor-api'
import { Palette,recentLinks,type Destination } from './palette'
import { groupCount } from './canvas'
import { eventTitle,teamLinks,isPast,isReleased,logFor,useObserver,useQuery,type Location } from './observation'
import { color } from './kit'
import { iconOf,look,roleOf } from './net-parts'
import { problemName } from './improvement'
import { workspaceLinks } from './records'
import { stageName } from './activity'
import { plainLine } from './body'

// 群间消息、任务与日志各用自己的序号。翻页后保留此前的命中，换查询或换库时丢弃旧页。
function useMatches<K extends 'tasks'|'events'|'lookup',T extends {id:string}>(kind:K,term:string|undefined,
  items:(p:MonitorResult<K>)=>T[],cursor:(p:MonitorResult<K>)=>number|undefined){
  const {head}=useObserver()
  const [loaded,save]=useState<{key:string;rows:T[];before:number;total:number;overlap?:number}>()
  const key=JSON.stringify([head.dataset,term])
  const stored=loaded?.key===key?loaded:undefined
  useEffect(()=>save(undefined),[key])
  const page=useQuery(term!==undefined&&(term||kind==='tasks')?{kind,query:term||undefined,before:stored?.before,limit:term?45:8}:undefined)
  const rows=[...new Map([...stored?.rows??[],...page?items(page):[]].map(row=>[row.id,row])).values()]
  const total=page?.total??stored?.total??rows.length
  const overlap=page&&'overlap' in page?page.overlap:stored?.overlap
  const before=page?.has_more?cursor(page):undefined
  const more=before!=null&&before!==stored?.before?()=>save({key,rows,before,total,overlap}):undefined
  return {rows,more,total,overlap,loading:!page}
}

const recentMatches=recentLinks<Location>()
export function ObserveSearch(){
  const {head,network,profile,survey,go,pick,open,report,location:l,disconnected}=useObserver()
  const [query,search]=useState('')
  const [ready,load]=useState('')
  const term=ready===query.trim()?ready:undefined
  useEffect(()=>{
    const timer=setTimeout(()=>load(query.trim()),120)
    return ()=>clearTimeout(timer)
  },[query])
  const all=useQuery({kind:'network',roster:true})
  const n=all??network
  const tasks=useMatches('tasks',term,p=>p.tasks,p=>p.next)
  const hits=useMatches('lookup',term,p=>p.found,p=>p.found.at(-1)?.seq)
  const events=useMatches('events',term,p=>p.events,p=>p.events.at(-1)?.seq)
  const abilities=useQuery({kind:'abilities'})
  const outputs=useQuery({kind:'outputs'})
  const rows:Destination[]=[]
  const addMatch=recentMatches(rows,head.dataset,!query.trim(),go)
  const jump=(next:Location)=>()=>go(next)
  const goals=new Map(n.goals.map(g=>[g.id,g.name]))
  const scope=(goal:string)=>({goal,groupTitle:goals.get(goal)??(goal==='e0-self'?'改进 e0':goal?'关联目标':'总对话')})
  // 已释放的群排在后面，避免淹没正在工作的群。
  for(const g of [...n.groups].sort((a,b)=>Number(isReleased(a))-Number(isReleased(b)))){
    const [icon,c]=look(g)
    const owner=g.goal_id?scope(g.goal_id):{}
    rows.push({section:'群',title:g.name,released:isReleased(g),...owner,
      hint:isReleased(g)?'已释放':g.kind==='service'?'服务群':g.id==='core'?'常驻':g.status==='paused'?'已暂停':'在场',
      icon,c,id:g.id,keywords:'群 成员 会话 体检 '+g.status,run:jump({page:'groups',goal_id:g.goal_id||undefined,group_id:g.id,label:g.name,far:false})})
    for(const m of g.members??[]){
      const title=m.name&&m.name!==m.id?m.name:roleOf(m.role)
      rows.push({section:'成员',title,icon:iconOf(m.role),id:m.id,hint:g.name,
        keywords:[m.role,roleOf(m.role),m.status,g.id].join(' '),released:isReleased(g),...owner,
        run:jump({page:'member',group_id:g.id,member_id:m.id,goal_id:g.goal_id||undefined,label:title})})
    }
  }
  for(const g of n.goals)rows.push({section:'目标',id:g.id,goal:g.id,title:g.name,hint:g.status+' · '+groupCount(g),icon:'frame',
    keywords:'目标 放大',run:jump({page:'goal',goal_id:g.id,label:g.name,far:isPast(g),zoom:isPast(g)?undefined:g.id})})
  for(const g of n.goals)rows.push({section:'对话',kind:'board',id:'board:'+g.id,goal:g.id,title:'消息板 · '+g.name,icon:'board',c:'#e39a2d',
    keywords:'帖子 接手 读过 调用',run:jump({page:'board',goal_id:g.id})})
  for(const e of hits.rows)addMatch({section:'对话',kind:e.post_id?'帖子':'群间消息',...scope(e.goal_id),title:e.text||(e.post_id?'消息板帖子':'群间消息'),id:e.id,icon:'chat',
    hint:stamp(e.at),keywords:term},
    e.post_id?{page:'board',goal_id:e.goal_id,post_id:e.post_id}:
      e.source&&e.target?{page:'edge',goal_id:e.goal_id,source:e.source,target:e.target,message_id:e.message_id,event_id:e.id}:
      {page:'log',event_id:e.id})
  for(const t of tasks.rows)addMatch({section:'目标',kind:'task',title:t.title,id:t.id,icon:'route',...scope(t.goal_id),
    keywords:['任务 尝试 回合',t.flow_id,t.member_id,t.group_id].join(' ')},
    {page:'task',goal_id:t.goal_id,task_id:t.id,group_id:t.group_id,label:plainLine(t.title)||'任务'})
  for(const a of outputs?.artifacts??[])rows.push({section:'交付',kind:'成果',title:a.name,id:a.id,icon:'box',...scope(a.goal_id),
    hint:a.status,keywords:['成果',a.hash,a.task_id,a.member_id].join(' '),
    run:jump({page:'output',goal_id:a.goal_id,artifact_id:a.id,label:plainLine(a.name)||'交付成果'})})
  for(const a of abilities?.abilities??[])rows.push({section:'交付',kind:'能力',title:a.name,id:a.id,icon:'hex',c:color.violet,...scope(a.goal_id),
    hint:a.status,keywords:'能力 传播 复测 '+a.summary,run:jump({page:'abilities',ability_id:a.id,goal_id:a.goal_id})})
  for(const p of survey?.improvement?.problems??[]){
    const run=survey?.improvement?.runs.find(r=>r.issue===p.id)
    rows.push({section:'问题',title:problemName(p.code),id:p.id,icon:'signal',c:color.orange,...scope('e0-self'),
      hint:plainLine(p.reproduce)||stageName(p.state),keywords:[p.code,p.reproduce,p.first_signal,p.last_signal].join(' '),
      run:jump(run?{page:'versions',goal_id:'e0-self',build:run.id}:{page:'groups',group_id:'problems',label:'问题收集群'})})
  }
  rows.push(
    {section:'前往',title:'群与成员',icon:'net',keywords:'团队',run:()=>pick({page:'network'})},
    {section:'前往',title:'消息板',icon:'board',keywords:'工作帖 待接手',run:jump({page:'board'})},
    {section:'前往',title:'能力',icon:'hex',keywords:'版本 演化 传播 复测',run:jump({page:'abilities'})},
    {section:'前往',title:'版本记录与成果',icon:'layers',keywords:'候选 自我改进 交付 回退',run:jump({page:'versions'})},
    {section:'前往',title:'通知',icon:'bell',run:jump({page:'notices'})},
    {section:'前往',title:'研究',icon:'flask',keywords:'研究区',run:()=>window.monitor.openResearch().catch(report)},
    {section:'前往',title:'回到核心群',icon:'chat',keywords:'工作区',run:()=>window.monitor.toCore({goal_id:l.goal_id??''}).catch(report)},
  )
  for(const [title,icon,target,keywords] of teamLinks)rows.push({section:'前往',title,icon,keywords,run:()=>{
    const to=target(network)
    if(typeof to==='string')open(to)
    else go(to)
  }})
  if(query.trim()&&window.monitor.drawer)for(const [title,icon,,hint,keywords] of workspaceLinks(profile.name)){
    if(title!=='通知')rows.push({section:'前往',title,icon,hint:hint||'工作区',keywords,
      run:()=>window.monitor.drawer({close:true,visit:title}).catch(report)})
  }
  // 同一事件优先保留可直达原帖或群间消息的入口。交集总数也包括尚未加载的页。
  const found=new Set(hits.rows.map(e=>e.id))
  const changes=events.rows.filter(e=>!found.has(e.id))
  for(const e of changes)addMatch({section:'对话',kind:'变更',title:eventTitle(e,profile.name)+' '+(e.summary??''),icon:'chat',id:e.id,
    ...scope(e.goal_id),keywords:term,hint:stamp(e.at)},logFor(e))
  const overlap=Math.max(hits.overlap??0,events.rows.length-changes.length)
  const pending=hits.total+events.total-overlap-found.size-changes.length
  const loading=!disconnected&&(term!==query.trim()||!!term&&(events.loading||tasks.loading||hits.loading))
  return <Palette dataset={head.dataset} rows={rows} query={query} search={search} close={()=>open()}
    pages={!disconnected&&term===query.trim()?{
      目标:{remaining:tasks.total-tasks.rows.length,next:[{label:'继续查找任务',load:tasks.more}]},
      对话:{remaining:pending,next:[{label:'继续查找群间消息和帖子',load:hits.more},{label:'继续查找变更',load:events.more}]},
    }:{}}
    empty={loading?<p className="hint">正在查找</p>:disconnected?<p className="hint">连接断开，只能查找已加载的对象。</p>:
      <><div className="hint">没有找到</div><button className="pi" onClick={()=>{open();window.monitor.toCore({goal_id:l.goal_id??'',references:[],discuss:true,draft:query}).catch(report)}}>
        带着「{query}」和核心群讨论 <Icon name="ext" size={14}/></button></>}/>
}
