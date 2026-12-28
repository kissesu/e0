import { useEffect,useState } from 'react'
import { Icon } from './icons'
import { stamp } from './common'
import type {MonitorResult} from '../monitor-api'
import { Palette,type Destination } from './palette'
import { eventTitle,goalName,groupName,isPast,isReleased,logFor,short,symbol,useObserver,useQuery,type Location } from './observation'
import { color } from './kit'
import { look } from './net-parts'

// 群间消息、任务与日志各用自己的序号。翻页后保留此前的命中，换查询或换库时丢弃旧页。
function useMatches<K extends 'tasks'|'events'|'lookup',T>(kind:K,term:string,
  items:(p:MonitorResult<K>)=>T[],cursor:(p:MonitorResult<K>)=>number|undefined){
  const {head}=useObserver()
  const [loaded,save]=useState<{key:string;rows:T[];before:number}>()
  const key=JSON.stringify([head.dataset,term])
  const stored=loaded?.key===key?loaded:undefined
  const page=useQuery(term||kind==='tasks'?{kind,query:term||undefined,before:stored?.before,limit:term?45:8}:undefined)
  const rows=[...stored?.rows??[],...page?items(page):[]]
  const before=page?.has_more?cursor(page):undefined
  const more=before!=null&&before!==stored?.before?()=>save({key,rows,before}):undefined
  return {rows,more,loading:!page}
}

export function ObserveSearch(){
  const {network,profile,go,pick,open,report,location:l,disconnected}=useObserver()
  const [query,search]=useState('')
  const [term,load]=useState('')
  useEffect(()=>{
    const timer=setTimeout(()=>load(query.trim()),120)
    return ()=>clearTimeout(timer)
  },[query])
  const all=useQuery(term?{kind:'network'}:undefined)
  const n=all??network
  const tasks=useMatches('tasks',term,p=>p.tasks,p=>p.next)
  const hits=useMatches('lookup',term,p=>p.found,p=>p.found.at(-1)?.seq)
  const events=useMatches('events',term,p=>p.events,p=>p.events.at(-1)?.seq)
  const abilities=useQuery({kind:'abilities'})
  const rows:Destination[]=[]
  const jump=(next:Location)=>()=>go(next)
  // 已释放的群排在后面，避免淹没正在工作的群。
  for(const g of [...n.groups].sort((a,b)=>Number(isReleased(a))-Number(isReleased(b)))){
    const [icon,c]=look(g)
    rows.push({section:'对象',title:g.name,hint:(isReleased(g)?'已释放 · ':'')+(g.kind==='service'?'服务群':g.id==='core'?'成员与会话':goalName(n,g.goal_id)),
      icon,c,id:g.id,keywords:'群 成员 会话 体检 '+g.status,run:jump({page:'groups',goal_id:g.goal_id||undefined,group_id:g.id,label:g.name,far:false})})
  }
  for(const g of n.goals)rows.push({section:'对象',id:g.id,title:g.name,hint:'目标 · '+g.status,icon:g.id==='e0-self'?'e0':'frame',
    keywords:'目标 放大',run:jump({page:'goal',goal_id:g.id,label:g.name,far:isPast(g),zoom:isPast(g)?undefined:g.id})})
  for(const g of n.goals)rows.push({section:'消息板',id:g.id,title:'消息板 · '+g.name,icon:'board',c:'#e39a2d',
    keywords:'帖子 接手 读过 调用',run:jump({page:'board',goal_id:g.id,panel:true})})
  for(const e of hits.rows)rows.push({section:e.post_id?'帖子':'群间消息',title:e.text||e.id,id:e.id,icon:e.post_id?'board':'swap',
    hint:groupName(n,e.group_id)+' · '+stamp(e.at),keywords:term,
    run:jump(e.post_id?{page:'board',goal_id:e.goal_id,post_id:e.post_id,panel:true}:
      e.source&&e.target?{page:'edge',goal_id:e.goal_id,source:e.source,target:e.target,message_id:e.message_id,event_id:e.id}:
      {page:'log',event_id:e.id})})
  for(const t of tasks.rows)rows.push({section:'来龙去脉',title:t.title,id:t.id,icon:'route',hint:goalName(n,t.goal_id),
    keywords:['任务 尝试 回合',t.flow_id,t.member_id,t.group_id].join(' '),
    run:jump({page:'task',goal_id:t.goal_id,task_id:t.id,group_id:t.group_id,label:short(t.id)})})
  for(const a of abilities?.abilities??[])rows.push({section:'成果与能力',title:a.name,id:a.id,icon:'hex',c:color.violet,
    hint:a.status,keywords:'能力 传播 复测 '+a.summary,run:jump({page:'abilities',ability_id:a.id,goal_id:a.goal_id})})
  rows.push(
    {section:'前往',title:'协作网络',icon:'net',run:()=>pick({page:'network'})},
    {section:'前往',title:'全部历史',icon:'layers',keywords:'远景 历史 已释放 结束 终止',run:jump({page:'network',far:true})},
    {section:'前往',title:'群与连线',icon:'users',keywords:'组织 交接 角色',run:jump({page:'groups'})},
    {section:'前往',title:'所有任务',icon:'list',hint:'来龙去脉',run:jump({page:'tasks'})},
    {section:'前往',title:'成果与证据链',icon:'doc',run:jump({page:'output'})},
    {section:'前往',title:'能力',icon:'hex',keywords:'版本 演化 传播 复测',run:jump({page:'abilities'})},
    {section:'前往',title:'版本与成果',icon:'layers',keywords:'候选 升级 换版 自我改进 交付 回退',run:jump({page:'versions'})},
    {section:'前往',title:'资源',icon:'chart',hint:'按原任务汇总',keywords:'用量 花费 等待 耗时 未上报',run:()=>open('resources')},
    {section:'前往',title:'订阅用量',icon:'gauge',keywords:'Token 每日 每周 每月 历史 额度',run:()=>open('weekly')},
    {section:'前往',title:'变更与监控标注',icon:'log',keywords:'日志 原文 纠错 核对 事件',run:jump({page:'log'})},
    {section:'前往',title:'通知',icon:'bell',run:jump({page:'notices'})},
    {section:'前往',title:'研究区',external:true,icon:'flask',run:()=>window.monitor.openResearch().catch(report)},
    {section:'前往',title:'回到核心群',external:true,icon:'chat',keywords:'工作区',run:()=>window.monitor.toCore({goal_id:l.goal_id??''}).catch(report)},
  )
  for(const e of events.rows)rows.push({section:'变更',title:eventTitle(e,profile.name)+' '+(e.summary??''),icon:symbol(e),id:e.id,
    keywords:term,hint:stamp(e.at),run:jump(logFor(e))})
  const loading=!disconnected&&(term!==query.trim()||!!term&&(events.loading||tasks.loading||hits.loading))
  const more=events.more||tasks.more||hits.more
  return <Palette rows={rows} query={query} search={search} close={()=>open()}
    more={term&&more&&!disconnected?<button className="more2" disabled={loading} onClick={()=>{
      events.more?.();tasks.more?.();hits.more?.()
    }}>继续查找</button>:null}
    empty={loading?<p className="hint">正在查找</p>:disconnected?<p className="hint">连接断开，只能查找已加载的对象。</p>:
      <button className="pi" onClick={()=>{open();window.monitor.toCore({goal_id:l.goal_id??'',references:[],discuss:true,draft:query}).catch(report)}}>
        带着「{query}」和核心群讨论 <Icon name="ext" size={14}/></button>}/>
}
