import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { ChangePage, ChangeQuery, Collaboration, Member, WorkGroup } from '../api'
import { actions, type CardFilter, explain, locate, memberSuffix, pending, roles, stamp, useWorkspace, when } from './common'
import { CardList, Controls, Entry, useCardFilter } from './cards'
import { plainLine } from './body'
import { Chip, Icon } from './icons'
import { memberColor, color, Grow, Head, List, Pager, Row, Section, vars } from './kit'
import { Accounts } from './profile'
import { groupLook, groupStatus, roleIcon } from './canvas'
import { kinds } from './approvals'

const named:Record<string,string>={
  'health.checked':'核对答复','health.assigned':'安排抽查','health.inconclusive':'体检未核清','health.reviewed':'完成独立体检',
  'config.saved':'更新配置','goal.created':'建立目标','goal.assigned':'调整分管','goal.pause':'暂停目标','goal.resume':'恢复目标',
  'goal.terminate':'终止目标','goal.rename':'修改目标名称','goal.grant':'调整目标授权','group.created':'建立群','group.released':'释放群','member.added':'增加成员',
  'approval.proposed':'收到提议','approval.key_changed':'登记签名密钥','approval.applied':'已确认',
  'approval.rejected':'已拒绝','approval.recovery_failed':'凭码恢复未通过','model.changed':'更换模型',
  'approval.policy_changed':'调整授权或确认规则','model.selected':'调整模型与思考深度',
  'follow.created':'安排跟进','follow.pause':'暂停跟进','follow.resume':'恢复跟进','follow.revoke':'撤销跟进',
  'goal.sessions_deleted':'清除目标会话','goal.understood':'更新目标理解','goal.withdraw':'撤回目标版本',
  'config.member':'登记成员配置','config.snapshot':'固定配置版本','config.worktree':'更改工作副本配置',
  'group.prepared':'准备群的工作环境','group.cleanup_started':'开始清理','group.closing':'开始收束',
  'group.received':'收到群间消息','group.message':'群间往来','group.materials':'交接材料','group.delivered':'交付',
  'group.retained':'留存交付材料','group.releasing':'开始释放','group.failure':'群任务失败','group.io_failed':'读写失败',
  'member.cleaned':'清理成员资料','member.handoff':'移交工作','member.operation':'成员操作','member.state':'调整成员状态',
  'improvement.checkout':'导出工作副本','improvement.frozen':'冻结修复提交','improvement.handoff':'交给新版本',
  'improvement.adopted':'新版本已启用','improvement.executed':'复跑完成','improvement.compared':'完成复发核对',
  'improvement.regressed':'发现退步','improvement.reverted':'回退版本','improvement.stopped':'停止修复',
  'improvement.verified':'独立复跑通过','improvement.assigned':'安排修复','improvement.rebuilt':'回退版本已构建',
}
export const changeName=(kind:string)=>named[kind]||kind
type Change=Collaboration['changes'][number]
const subjectKinds:Record<string,string>={kernel:'换版',grant:'授权',source:'源码目录',core_config:'核心群配置'}
export function changeTitle(v:Change,goal?:string){
  const subject=v.reason||v.proposal_kind&&kinds[v.proposal_kind]
  if(subject)return changeName(v.kind)+' · '+plainLine(subject)
  const member=v.member_id==='human'||v.member_id==='host'?'':memberSuffix(v.group_id,v.member_id||'')
  return [changeName(v.kind),v.group_name,goal,member].map(s=>plainLine(s||'')).filter(Boolean).join(' · ')
}
type ChangeScope={type:'human'|'all';id?:never}|{type:'group'|'member'|'goal'|'task';id:string}
const categories:Record<string,string>={health:'体检',member:'成员',group:'群',goal:'目标',config:'配置',model:'模型',improvement:'改进',approval:'确认',grant:'授权',follow:'跟进',release:'换版'}
const choices=new Map(Object.entries(categories))
function useChanges({type,id}:ChangeScope,filter?:CardFilter,pageSize=10){
  const {view}=useWorkspace()
  // 主快照只有近期变更。只用最新事件判断是否需要刷新，计数和明细都按当前对象查询。
  const revision=view.collaboration?.changes[0]?.id
  const query=filter?.query.trim()||'',category=filter?.kind
  const key=JSON.stringify([view.dataset,type,id,query,category])
  const [remote,show]=useState<ChangePage & {key:string;revision?:string}>()
  const [error,problem]=useState('')
  const [attempt,retry]=useState(0)
  const current=remote?.key===key?remote:undefined
  const loaded=current?.revision===revision?current:undefined
  const limit=((filter?.page??0)+1)*pageSize
  const needed=!loaded||(loaded.before!=null&&loaded.rows.length<limit)
  useEffect(()=>{
    problem('')
    if(!needed)return
    if(!window.e0.changes){problem('当前版本无法读取变更');return}
    let live=true
    const input:ChangeQuery=type==='all'?{}:type==='human'?{human:true}:{[type+'_id']:id}
    if(!filter)input.count_only=true
    if(category)input.category=category
    if(query){
      input.query=query
      input.matching_kinds=Object.entries({...named,...categories})
        .filter(([,label])=>label.toLowerCase().includes(query.toLowerCase())).map(([kind])=>kind)
    }
    if(loaded?.before!=null)input.before=loaded.before
    window.e0.changes(input).then(page=>{
      if(live)show({...page,key,revision,rows:loaded?[...loaded.rows,...page.rows]:page.rows})
    }).catch(e=>{if(live)problem(explain(e))})
    return ()=>{live=false}
  },[key,revision,needed,loaded,attempt])
  return {data:current,error,loading:needed,refresh:()=>retry(n=>n+1)}
}

export function ChangeEntry(scope:ChangeScope){
  const {data,error}=useChanges(scope)
  return <Entry id="s-changes" icon="log" label="变更" section="changes"
    value={error?'读取失败':data?.total??'读取中'}/>
}

export function Changes(scope:ChangeScope) {
  const {view,report}=useWorkspace()
  const [filter,change]=useCardFilter('变更')
  const [all,expand]=useState(scope.type!=='human'||!!(filter.query||filter.kind||filter.page))
  const dedicated=scope.type==='goal'||scope.type==='group'||scope.type==='all'
  const list=useRef<HTMLDivElement>(null)
  const [pageSize,resize]=useState(10)
  useLayoutEffect(()=>{
    if(!dedicated)return
    // 根据标题、筛选和翻页栏之间的实际余量排版。每行至少 34px，间距 6px。
    const observer=new ResizeObserver(([entry])=>resize(Math.max(1,Math.floor((entry.contentRect.height+6)/40))))
    observer.observe(list.current!)
    return ()=>observer.disconnect()
  },[dedicated])
  // 保存首条记录的位置，缩放后仍显示这条记录所在的页。
  const index=Math.floor(filter.page/pageSize)
  const {data,error,loading,refresh}=useChanges(scope,{...filter,page:index},pageSize)
  const total=data?.total??0
  const pages=Math.ceil(total/pageSize),page=Math.max(0,Math.min(index,pages-1))
  const row=(v:Change)=>{
    const title=changeTitle(v,view.goals.find(g=>g.id===v.goal_id)?.name)
    const category=v.proposal_kind&&subjectKinds[v.proposal_kind]||categories[v.kind.split('.')[0]]||'记录'
    return <button key={v.id} className="cg" title={title} onClick={()=>window.e0.openMonitor({event_id:v.id}).catch(report)}>
      <span className="kd" style={vars({'--c':v.kind.startsWith('approval.')?color.violet:color.blue})}>{category}</span>
      <span className="ct">{title}</span><small>{when(v.at)}</small></button>
  }
  const records=<>
    {data?.rows.slice(all?page*pageSize:0,all?(page+1)*pageSize:4).map(row)}
    {error?<button className="more2" title={error} onClick={refresh}>变更读取失败，重试</button>:
      loading&&!data?.rows[page*pageSize]?<p className="hint">正在读取变更</p>:
      !total&&<p className="hint">{filter.query||filter.kind?'没有找到符合条件的记录':'暂无变更'}</p>}
  </>
  return <Section title={scope.type==='human'?'我的操作与确认':'变更记录'} count={data?.total}>
    {all&&<Controls name="变更" filter={filter} change={change} choices={choices}/>}
    {dedicated?<div className="change-list" ref={list}>{records}</div>:records}
    {all&&<Pager page={page} pages={pages} set={page=>change({page:page*pageSize})}/>}
    {scope.type==='human'&&(all||total>4)&&<button className="more2" onClick={()=>{
      if(all)change({query:'',kind:''})
      expand(!all)
    }}>{all?'收起':'全部 '+total+' 条'}</button>}
  </Section>
}
export function MemberGrid({full=false}:{full?:boolean}) {
  const {view,go}=useWorkspace()
  const members=view.members.filter(m=>m.status!=='已停用')
  const row=(m:Member)=>{
    const job=view.tasks.find(t=>t.member_id===m.id&&actions.has(t.status))
    const now=view.collaboration?.now?.find(n=>n.member_id===m.id)
    return <button key={m.id} data-role={m.role} style={vars({'--person':memberColor(m.role,m.id)})} className={'mc '+(now?.state==='waiting'?'wt':now||m.status==='工作中'?'on':m.status==='已暂停'?'wt':'')}
      onClick={()=>go('member',undefined,m.id)}><Icon name={roleIcon[m.role]}/><span className="t"><b>{roles[m.role]} <span style={{color:'var(--mute)'}}>{m.id}</span></b>
        <small>{plainLine(now?.action||job?.progress||job?.title||m.status)}</small></span></button>
  }
  const grid=(rows:Member[],render:(m:Member)=>React.ReactNode)=><div className="mgrid">{rows.map(render)}</div>
  return full?<CardList name="成员" rows={members} category={m=>roles[m.role]}
    text={m=>[roles[m.role],m.name,m.id,m.status].join(' ')} render={row} group={grid}/>:grid(members,row)
}
export function FollowShort() {
  const {view,go}=useWorkspace()
  const list=view.follows.filter(f=>f.status!=='已撤销'&&f.kind!=='preference')
    .sort((a,b)=>(a.due_at??Infinity)-(b.due_at??Infinity))
  return <Section title="跟进">
    {list.slice(0,3).map(f=><Row key={f.id} icon={f.kind==='watch'?'eye':'clock'}
      label={plainLine(f.text)} sub={[f.due_at&&stamp(f.due_at),f.repeat,f.status].filter(Boolean).join(' · ')} wrap
      onClick={()=>go('follows',f.goal_id,f.id)}/>)}
    <button className="more2" onClick={()=>go('follows')}>全部跟进与记忆</button>
  </Section>
}
export function GroupRow({g,i}:{g:WorkGroup;i:number}) {
  const {go}=useWorkspace()
  const [icon,c]=groupLook(g)
  return <Row targetColor={c} icon={icon} label={plainLine(g.name)} sub={plainLine(g.mission)} c={c} onClick={()=>go('group',g.goal_id,g.id)}
    badge={g.active&&g.total?<span className="pct" title="已完成的任务占比">{Math.round(g.done/g.total*100)}%</span>:
      <Chip state={groupStatus(g)}/>}/>
}
export function Now() {
  const {view,profile,open,go,chat}=useWorkspace()
  const live=view.tasks.filter(t=>actions.has(t.status))
  const active=(view.collaboration?.groups??[]).filter(g=>g.status!=='released')
  const work=active.filter(g=>g.kind==='work')
  const humans=view.decisions.filter(d=>d.kind!=='idea'&&pending(d.status))
  const proposals=view.approval?.pending??[]
  const total=humans.length+proposals.length
  const goals=view.goals.filter(g=>g.id!=='e0-self')
  const members=view.members.filter(m=>m.status!=='已停用')
  const busy=view.collaboration?.now?.filter(m=>m.group_id==='core'&&m.state==='working').length??
    members.filter(m=>m.status==='工作中').length
  const self=view.goals.find(g=>g.id==='e0-self')
  const source=view.approval?.policies.source.value.directory
  const empty=!goals.length&&!work.length&&!total&&!view.tasks.length&&!view.artifacts.length&&!view.follows.length
  if(empty)return <>
    <Head icon="pulse" solid title="此刻" sub={'只有预设目标 · 核心群 '+members.length+' 名成员待命'}/>
    <Section title="从这里开始"><p className="quote">在左下方的对话里告诉核心群想做的事。一次讨论可以只留下对话。产生长期工作时，核心群会建立目标，写明理解、约束和授权。</p>
      <button className="btn pri" onClick={()=>chat({goal_id:''})}>打开对话</button></Section>
    <Section title="预设">
      {self&&<Row label={self.name} icon="e0" c={color.violet} wrap
        sub={source?'预设目标 · '+source:'预设目标 · 指定 e0 的源码目录后，可以在工作副本里修复问题'}
        badge={<span className="lk">{source?'查看目录':'指定目录'}</span>} onClick={()=>go('grant',self.id)}/>}
      {active.map((g,i)=>g.id==='problems'?<Row targetColor={'#5f6f88'} key={g.id} label={g.name} icon="inbox" c="#5f6f88" sub={'预设服务群 · 今日 '+(view.collaboration?.signals.today??'未上报')+' 条信号'}
        onClick={()=>go('group','',g.id)}/>:<GroupRow key={g.id} g={g} i={i}/>)}
    </Section><Section title="核心群"><MemberGrid/></Section><Section title="模型账号"><Accounts/></Section>
  </>
  const n=view.goal_state?.overview.filter(g=>g.state==='active').length
  return <>
    <Head icon="pulse" solid title="此刻" sub={`${n??goals.length} 个目标在推进 · ${active.length} 个群 · 核心群 ${busy} 人在工作`}/>
    {!!total&&<Section title={'待'+profile.name+'处理'} count={total} id="s-pend">
      <List rows={[...humans,...proposals]} filter={x=>x.kind} size={5} render={d=>
        <button key={d.id} className="row" onClick={()=>'digest' in d?open('review',d.id):chat(locate(d))}>
          <i className={'dia'+('digest' in d?' acc':'')}/>{'digest' in d?
            <Grow label={'提议 · '+(kinds[d.kind]||d.kind)} sub={plainLine(d.reason)}/>:<Grow label={plainLine(d.title)} sub={plainLine(d.text)}/>}
          <span className="lk">{'digest' in d?'去确认':'去对话'}</span></button>}/>
    </Section>}
    <Section title="在做">
      {!!work.length&&<List rows={work} filter={groupStatus} size={5} render={(g,i)=><GroupRow key={g.id} g={g} i={i}/>}/>}
      {!!live.length&&<List rows={live} filter={t=>t.status} size={4} render={t=><Row key={t.id} icon="route" label={plainLine(t.title)}
        sub={plainLine(t.progress||t.member_id||'等待接手')} badge={<Chip state={t.status}/>} onClick={()=>go('task',t.goal_id,t.id)}/>}/>}
      {!work.length&&!live.length&&<p className="hint">当前没有在途工作</p>}
    </Section>
    <Section title="刚交付" right={<button className="r" onClick={()=>go('artifacts')}>全部成果</button>}>
      {view.improvement?.runs.slice(0,1).map(r=><Row key={r.id} icon="layers" c={color.violet} label={plainLine(view.improvement?.problems.find(p=>p.id===r.issue)?.reproduce||'自我改进')}
        sub={stageName(r.stage)} onClick={()=>go('run','e0-self',r.id)}/>)}
      {view.artifacts.slice(0,3).map(a=><Row key={a.id} label={plainLine(a.name)} sub={[plainLine(a.member_id||''),when(a.created_at)].filter(Boolean).join(' · ')}
        icon="doc" c={color.green} badge={<Chip state={a.status}/>} onClick={()=>go('artifacts',a.goal_id,a.id)}/>)}
      {!view.artifacts.length&&!view.improvement?.runs.length&&<p className="hint">暂无交付成果</p>}
    </Section>
    <FollowShort/>
    {!!view.notices.length&&<button className="more2" onClick={()=>open('notices')}>通知 · {view.notices.length}</button>}
  </>
}
const phases:Record<string,string>={installing:'正在换版',restoring:'正在回退',verifying:'独立复跑',building:'构建中',collecting:'收集中',open:'已立项',preparing:'准备工作副本',fixing:'修复中',checking:'独立复跑',
  awaiting:'待确认',ready:'等待换版',observing:'换版后观察',rebuilding:'重建旧版',reverted:'已回退',rollback:'等待回退',
  unresolved:'未解决',superseded:'已取代',closing:'正在收束',failed:'未通过',stopped:'已停止',resolved:'已解决',adopted:'已采用'}
export const stageName=(v:string)=>phases[v]??v
