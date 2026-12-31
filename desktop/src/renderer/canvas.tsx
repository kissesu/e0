import {useEffect, useState} from 'react'
import type {Goal, LiveGroup, LiveMember, LiveStep, View, WorkCanvas, WorkFlow, WorkGroup, WorkItem} from '../api'
import {elapsed} from '../duration'
import {explain, memberSuffix, pending, roles, stamp, useWorkspace} from './common'
import {roleIcon} from '../live/activity'
import {plainLine} from './body'
import {Face} from './profile'
import {groupLook as look} from './marks'
import {Icon} from './icons'
import {batchFor, Checklist, ChecklistMini, flowResults} from './checklist'
import './canvas.css'

export { roleIcon }
export const effortLabel=(v:string)=>({none:'不启用',minimal:'极低',low:'低',medium:'中',high:'高',xhigh:'极高',max:'最大推理',ultra:'超强推理',persistent:'持续工作',auto:'自动',default:'原生默认'} as Record<string,string>)[v]??v
export { goalColor } from './marks'
export const groupLook=(g:WorkGroup)=>look(g,g.status==='released')
export function goalStatus(g:Goal,view:View) {
  if(g.status==='人工暂停')return '已暂停'
  if(g.status==='已终止'||g.status==='已完成')return g.status
  if(g.id==='e0-self'&&!view.approval?.policies.source.value.directory)return '未指定目录'
  if(view.decisions.some(d=>d.goal_id===g.id&&d.kind!=='idea'&&pending(d.status))||
    view.approval?.pending.some(p=>p.goal_id===g.id))return '待决定'
  return g.status
}
export const taskProgress=(progress:string)=>/^(已完成|已取消|确认失败|已暂停|已接手|待接手|已收件|复核中|排队中|执行中|等待资源|待决定|核对成果|推进中|进行中|结果未知)$/.test(progress)?'上次任务'+progress:progress
export const groupCount=(g:Pick<Goal,'group_count'>)=>g.group_count+' 个工作群 + 核心群'
export function groupStatus(g:WorkGroup) {
  if(g.status==='released')return '已释放'
  if(g.status==='paused')return '已暂停'
  return g.active?'协作中':g.waiting?'等待资源':g.total&&g.total===g.done?'已完成':'待命'
}

export function clockText(since:number,now:number){
  return elapsed(now-since)
}
export function memberState(m:LiveMember,group:LiveGroup,steps:LiveStep[]){
  const current=steps.find(a=>a.member_id===m.id&&a.group_id===group.id&&a.finished_at==null)
  if(current?.tone==='ask')return {label:'待决定',since:current.at,action:current.text}
  if(m.activity)return {label:m.activity.state==='waiting'?'在等':'在做',since:current?.at??m.activity.since,
    action:current?.text??m.activity.action}
  return {label:m.status==='paused'||group.status==='paused'?'暂停':'待命'}
}

const steps=['收件','接手','产出','环境','验证','回复','合并','生效','清理','结束']
const stepLabel=(f:WorkFlow,n:number)=>f.origin==='improvement'&&n===1?'宿主立项':steps[n-1]
const stateName={done:'做完',now:'正在做',stuck:'卡住',todo:'还没到',skip:'不经过'}
const questionSkips=[3,4,5,7,8,9]
const skipped=(f:WorkFlow,n:number)=>f.mode==='question'?questionSkips.includes(n):
  f.origin==='improvement'&&n===6||f.mode==='material'&&(n===7||n===8)
const running=(p:WorkFlow['people'][number])=>p.state==='running'||p.state==='claimed'
const first=(f:WorkFlow,kind:string)=>f.items.find(i=>i.kind===kind)
const lastEnd=(items:WorkItem[])=>items.length&&items.every(i=>i.completed_at!=null)?Math.max(...items.map(i=>i.completed_at!)):undefined
const clock=(stamp:number)=>new Date(stamp).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',hourCycle:'h23'})

// 宿主立项时已建清单。工程师接手看首次领取，回退由宿主直接生成候选。
function path(f:WorkFlow,now:number,name:string){
  const work=f.items.filter(i=>i.section==='do'),checks=f.items.filter(i=>i.section==='check'&&i.kind!=='full')
  const automatic=f.origin==='improvement',rollback=automatic&&f.mode==='code'
  const planning=f.mode==='question'||f.mode==='planning'
  const issued=automatic?f.started_at:f.taken_at
  const accepted=rollback?f.started_at:automatic?f.taken_at:f.assigned_at
  const ready=lastEnd(work),verified=lastEnd(checks)
  const environment=first(f,'environment')?.completed_at
  const reply=first(f,'reply')?.completed_at,live=first(f,'rollout')
  const merge=automatic?f.pushed_at:first(f,'merge')?.completed_at
  const clean=lastEnd(f.items.filter(i=>i.section==='clean'))
  const end=lastEnd(f.items)
  const current=!issued?1:f.blocked?4:planning||!accepted?2:!ready?3:!environment?4:
    !verified?5:!automatic&&!reply&&!f.merge?6:f.mode!=='material'&&!merge?7:live&&!live.completed_at?8:!end?9:10
  const start=[f.started_at,issued,accepted,f.candidate_at??ready,environment??ready,verified,f.queued_at,
    merge,live?.completed_at??merge??reply,end]
  const finish=[issued,accepted,ready,environment,verified,reply,merge,live?.completed_at,clean,end]
  const tips=[automatic?'宿主为问题建立清单':name+' 交代的事到了核心群',
    rollback?'宿主接手回退':automatic?'修复群工程师领取工作':'协调者拆出清单再分派',
    rollback?'宿主交回撤销提交':'成员交回工作和候选','宿主检查环境，阻塞时恢复后接续',
    '宿主跑相关检查，验证者独立核对',automatic?'自我改进无需正式回复':'正式回复发给 '+name,'同批候选只跑一次全量测试',
    automatic?'换版后核对实际运行版本':'换版需 '+name+' 按 Touch ID','收回工作树、分支、会话和临时目录','清单四组都打勾才算结束']
  const cells=steps.map((_,i)=>{
    const n=i+1,label=stepLabel(f,n)
    const skip=skipped(f,n)||!automatic&&!planning&&n===8&&!live
    const state=skip?'skip':n===current&&(f.blocked||f.state==='failed')?'stuck':n===current&&n!==10&&!flowResults[f.state]?'now':
      (n<current||n===10)&&finish[i]!=null?'done':'todo'
    const since=start[i]
    let text=''
    if(state==='stuck'&&f.blocked_at)text='卡住 '+elapsed(now-f.blocked_at)
    if(state==='now'&&since!=null)text=elapsed(now-since)
    if(state==='done')text=n===6?clock(reply!):since==null?'—':elapsed(Math.max(0,finish[i]!-since))
    return {n,label,state,text,tip:'第 '+n+' 步'+label+'，'+stateName[state]+'。'+tips[i]}
  })
  return {current,cells,label:cells[current-1].label,automatic}
}
type Path=ReturnType<typeof path>
function Strip({model,detail=false}:{model:Path;detail?:boolean}){
  return <div className={detail?'tiles':'flow'} aria-label={'第 '+model.current+' 步，'+model.label}>
    {model.cells.map(({n,label,state,text,tip})=>detail?
      <div key={n} className={'step-tile '+state} title={tip}><span className="tn"><i>{n}</i><b>{label}</b></span>
        <small>{text||(n===8&&state==='todo'&&!model.automatic?'Touch ID':'')}</small></div>:
      <span key={n} className={'fs '+state} title={tip}><b><i>{n}</i>{label}</b><span>{text}</span></span>)}
  </div>
}
const blockReason=(code?:string)=>code==='temporary'?'临时目录不可写':code==='dependencies'?'项目依赖与候选不一致':
  code==='repository'?'主线无法同步':'窗口程序无法启动'
const personId=(p:WorkFlow['people'][number])=>memberSuffix(p.group_id,p.id)
function status(f:WorkFlow,current:number,name:string,canvas?:WorkCanvas){
  const active=f.people.filter(running)
  const who=active.slice(0,3).map(personId).join('、')
  const automatic=f.origin==='improvement'
  const touch=f.rollout==='awaiting'
  const result=flowResults[f.state]
  if(result)return {action:result,next:f.state==='done'?'清单四组均已完成':f.progress}
  if(f.decision_at)return {action:'等待 '+name+' 决定',next:'打开实时，查看待决定的事',ask:true}
  if(f.goal_state==='paused')return {action:'目标已暂停',next:'继续目标后恢复工作'}
  if(f.blocked)return {action:blockReason(f.blocked)+'，宿主在复查',next:'环境恢复后自动接着办'}
  switch(current){
    case 1:return {action:'核心群已收件',next:'等待协调者接手'}
    case 2:return automatic?{action:'宿主已派给修复群',next:'等待工程师接手'}:
      {action:(who||'协调者')+(f.mode==='question'?' 在核对原话':' 在拆清单'),next:f.mode==='question'?'问答直接回复，需要动手再拆清单':'清单齐了再分派'}
    case 3:{
      const pending=f.items.filter(i=>i.kind==='work'&&i.owner&&!i.completed_at)
      const job=pending.length===1?'「'+pending[0].title+'」':'清单上的工作'
      return {action:who?who+' 正在做'+job:'等待交回清单项',next:'交回候选后，宿主接着查环境'}
    }
    case 4:return {action:'宿主在查环境',next:'环境就绪后验证'}
    case 5:{
      const verifier=active.find(p=>p.kind==='verify')
      const action=verifier?(verifier.group_id==='core'?'核心群 ':'')+personId(verifier)+' 在做'+(first(f,'independent')?.title??'独立验证'):
        f.items.some(i=>i.kind==='host'&&!i.completed_at)?'宿主在核对相关用例':automatic?'等待独立验证':(who||'协调者')+' 在核对候选'
      return {action,next:automatic?'验证通过后进入合并队列':'验证通过后回复 '+name}
    }
    case 6:return {action:'验证已通过',next:'正在交付给 '+name}
    case 7:{
      const batch=batchFor(f,canvas?.batch)
      const action=f.merge==='sending'?'全量测试通过，正在推送':batch?'第 '+batch.number+' 批'+
        (batch.step?'正在跑全量测试 · '+batch.phase+' '+batch.step+'/'+batch.total:'正在核对候选'):
        f.merge?'候选已进入合并队列':'等待候选入队'
      return {action,next:automatic?'推送到 main 后换版':!first(f,'reply')?.completed_at?'全量测试通过后回复 '+name:
        first(f,'rollout')?'合并后换版，需要 '+name+' 按 Touch ID':'合并后收回工作树和分支'}
    }
    case 8:return {action:touch?'等待 '+name+' 确认换版':f.rollout==='installing'?'正在换版':f.rollout==='ready'?'等待换版':'宿主在准备新版',
      next:touch?'按 Touch ID 后换版':'新版运行后核对版本',ask:touch}
    case 9:return {action:'宿主在收回资源',next:'清单四组都打勾后结束'}
    default:return {action:'已结束',next:'可在今天已结束中查阅'}
  }
}

function meta(f:WorkFlow,now:number){
  if(f.completed_ms!=null)return '共 '+elapsed(f.completed_ms)
  if(flowResults[f.state])return '立项于 '+stamp(f.started_at)
  return f.first_reply_ms!=null?'从收件到回复 '+elapsed(f.first_reply_ms):'已过 '+elapsed(now-f.started_at)
}
function useTeam(id:string){
  const {view}=useWorkspace()
  const card=view.collaboration?.cards?.find(g=>g.id===id)
  const group=view.collaboration?.groups.find(g=>g.id===id)
  const members=card?.members??(view.collaboration?.roster??[]).filter(m=>m.group_id===id) as LiveMember[]
  return {name:plainLine(card?.name??group?.name??'核心群'),goal:card?.goal_id??group?.goal_id??'',members,group}
}

type Board={now:number;lit?:string;selected?:string}
function Reference({flow,text,board}:{flow:WorkFlow;text:string;board:Board}){
  const {pick}=useWorkspace()
  return <button className={'ref'+(board.lit===flow.task_id?' hl':'')+(board.selected===flow.task_id?' sel':'')}
    data-item={flow.task_id} title={flow.title} onClick={()=>pick('flow',flow.goal_id,flow.task_id)}>{text}</button>
}
function Person(){
  const {profile,view,pick,inbox}=useWorkspace()
  const active=view.canvas?.active??[],blocked=active.filter(f=>f.blocked).length
  const signatures=inbox.proposals.length
  const attention=signatures&&signatures===inbox.total?signatures+' 件要确认签名':
    inbox.total?inbox.total+' 件待决定'+(signatures?'，含 '+signatures+' 件签名':''):''
  return <section className="me flow-panel">
    <div className="top">
      <button className="face" id="profile-entry" onClick={()=>pick('personal')} aria-label={profile.name+' 的个人卡'}><Face profile={profile}/></button>
      <label htmlFor="profile-entry"><b>{profile.name}</b></label>
      {attention?<button className="attention" onClick={()=>pick('now')}>{attention}<Icon name="right" size={12}/></button>:<p>现在没有要出手的事</p>}
    </div>
    <p className="sum">{active.length} 件在办{!!blocked&&<>，<span className="e">{blocked} 件卡住</span>，宿主在复查</>}</p>
    <button className="go" onClick={()=>pick('finished')}>今天已结束<span className="t">{view.canvas?.finished.length??0} 件</span><Icon name="right" size={13}/></button>
  </section>
}

function Resident({id,flows,board}:{id:string;flows:WorkFlow[];board:Board}){
  const {profile,view,pick}=useWorkspace()
  const team=useTeam(id)
  const members=team.members.map(m=>{
    const flow=view.canvas?.active.find(f=>f.people.some(p=>p.id===m.id&&running(p)))
    const job=flow?.people.find(p=>p.id===m.id)
    return {m,flow,job}
  })
  const workers=members.filter(({job,m})=>job||m.activity)
  const idle=members.filter(m=>!workers.includes(m))
  return <section className="core flow-panel" data-k={id}>
    <div className="phead"><button className="group-entry" onClick={()=>id==='core'?pick('members',''):pick('group',team.goal,id)}>
      <span className="gt"><Icon name="hub"/></span><b>{team.name}</b></button>
      <span className="tag" title={id==='core'?'直接和 '+profile.name+' 对话的群':'长期保留的群'}>常驻</span>
      <span className="cnt">{members.length} 人 · {workers.length} 人在做</span>
    </div>
    {!!workers.length&&<div className="mrows">{workers.map(({m,flow,job})=>{
      const duration=board.now-(job?.since??m.activity!.since)
      const action=m.activity?.action|| (job?.kind==='verify'?'验证候选':job?.kind==='human'?'核对原话':'处理清单')
      const short=flow?.title.split(/[；，。？\n]/)[0]||flow?.title
      return <div className="mrow on" key={m.id}>
        <span className="rt"><Icon name={roleIcon[m.role]} size={14}/></span>
        <div><button className="nm" data-member={m.id} onClick={()=>pick('member',team.goal,m.id)}><b>{memberSuffix(id,m.id)}</b><small>{roles[m.role]}</small></button>
          <p>{flow&&<><span>在给</span><Reference flow={flow} text={short!} board={board}/></>}{action}<span className="t">{elapsed(duration)}</span></p></div>
      </div>
    })}</div>}
    {!!idle.length&&<div className="idle"><span>待命</span>{idle.map(({m})=><button className="standby" data-member={m.id} key={m.id}
      title={m.name+' · '+roles[m.role]} onClick={()=>pick('member',team.goal,m.id)}>{memberSuffix(id,m.id)}</button>)}</div>}
    {!!flows.length&&<div className="sect"><h4>正在接手 {flows.length} 件</h4>{flows.map(f=>{
      const model=path(f,board.now,profile.name)
      const info=status(f,model.current,profile.name,view.canvas)
      return <button key={f.task_id} className={'icard'+(board.lit===f.task_id?' hl':'')+(board.selected===f.task_id?' sel':'')} data-item={f.task_id} onClick={()=>pick('flow',f.goal_id,f.task_id)}>
        <span className="gtitle">{f.title}</span><Strip model={model}/>
        <span className={'status'+(f.blocked?' err':info.ask?' ask':'')}>{info.action}</span>
      </button>
    })}</div>}
  </section>
}

function Temporary({id,flow:f,board}:{id:string;flow?:WorkFlow;board:Board}){
  const {pick,profile,view}=useWorkspace()
  const {name,goal,members,group}=useTeam(id)
  const active=(m:LiveMember)=>m.activity||f?.people.some(p=>p.id===m.id&&running(p))
  const list=members.toSorted((a,b)=>Number(!!active(b))-Number(!!active(a)))
  const model=f&&path(f,board.now,profile.name)
  const info=f&&model&&status(f,model.current,profile.name,view.canvas)
  const open=()=>f?pick('flow',f.goal_id,f.origin==='improvement'?f.task_id:id):pick('group',goal,id)
  return <div role="button" tabIndex={0} className={'flow-panel gcard'+(f&&board.lit===f.task_id?' hl':'')}
    data-k={id} data-item={f?.task_id} onClick={open} onKeyDown={e=>{if(e.key==='Enter'||e.key===' '){e.preventDefault();open()}}}>
    <div className="ghead"><span className="gt"><Icon name="hub"/></span><span className="gname">{name}</span>
      <span className="tag" title={model?.automatic?'宿主立项时建群，做完回收':'核心群为每件要动手的事建一个，做完回收'}>临时</span>
      <span className="mch">{list.slice(0,2).map(m=><span className={'mchip'+(active(m)?' on':'')} key={m.id}
        title={roles[m.role]+' · '+(m.activity?.action??(active(m)?'在做':'待命'))}>
        <Icon name={roleIcon[m.role]} size={13}/>{memberSuffix(id,m.id)}</span>)}
        {list.length>2&&<span className="mchip" title={list.slice(2).map(m=>memberSuffix(id,m.id)+' '+roles[m.role]).join('、')}>另 {list.length-2} 人</span>}
      </span>
    </div>
    <p className="gtitle">{f?.title||group?.mission}</p>
    {f&&info&&model?<><p className="gmeta">{f.goal&&plainLine(f.goal)+' · '}{meta(f,board.now)}</p>
      <Strip model={model}/>
      <p className={'status'+(f.blocked?' err':info.ask?' ask':'')}>{info.action}
        <span className="next">{(model.automatic?f.rollout==='awaiting':first(f,'rollout')&&model.current===7)&&<Icon name="finger" size={13}/>}{info.next}</span></p>
      <ChecklistMini flow={f}/></>:
      <p className="status">{group&&groupStatus(group)}<span className="next">查看群成员、任务与交流</span></p>}
  </div>
}

function Host({board}:{board:Board}){
  const {view}=useWorkspace()
  const active=view.canvas?.active??[],batch=view.canvas?.batch
  const blocked=active.filter(f=>f.blocked)
  const queued=active.filter(f=>!f.blocked&&(f.merge==='queued'||f.merge==='sending')).toSorted((a,b)=>a.queued_at!-b.queued_at!)
  const testing=queued.filter(f=>batchFor(f,batch))
  const label=(f:WorkFlow)=>view.collaboration?.groups.find(g=>f.group_ids.includes(g.id)&&g.temporary)?.name??f.title
  const links=(items:WorkFlow[])=>items.map(f=><Reference key={f.task_id} flow={f} board={board} text={label(f)}/>)
  return <section className="flow-panel hostbar">
    <div><div className="phead"><span className="gt"><Icon name="cpu"/></span><b>宿主</b><span className="tag">后台程序</span></div>
      <p className="psub">查环境、跑检查、合并、换版、清理</p></div>
    <div className="hrow"><span className={'hk '+(blocked.length?'err':'')}>{blocked.length?'复查':'环境'}</span>
      <div>{blocked.length?blocked.map(f=><div key={f.task_id} title={f.reason}>{links([f])}的{blockReason(f.blocked)}
        <small>{f.blocked_at?'已 '+elapsed(board.now-f.blocked_at)+'，':''}恢复后自动接续</small></div>):'没有环境阻塞'}</div>
    </div>
    <div className="hrow"><span className="hk acc">合并</span><div>
      {!!testing.length&&batch&&<>第 {batch.number} 批{links(testing)}
        {testing[0].merge==='sending'?<small>全量测试通过，正在推送</small>:batch.total&&batch.step?
          <div className="hbar"><span className="meter"><i style={{width:100*(batch.step-1)/batch.total+'%'}}/></span>
            <small>全量测试 · {batch.phase} {batch.step}/{batch.total} · {elapsed(board.now-batch.at)}</small></div>:<small>正在核对同批候选</small>}</>}
      {!!queued.length&&queued.length!==testing.length&&<div>排队中{links(queued.filter(f=>!testing.includes(f)))}</div>}
      {!queued.length&&'没有待合并的候选'}
    </div></div>
  </section>
}
function Return(){
  const {back}=useWorkspace()
  return <button className="btn" onClick={back}><Icon name="left" size={14}/>返回</button>
}
function Finished(){
  const {view}=useWorkspace()
  const [query,set]=useState('')
  const items=view.canvas?.finished??[]
  const matching=items.filter(f=>[f.title,f.goal,...(view.collaboration?.groups.filter(g=>f.group_ids.includes(g.id)).map(g=>g.name)??[])]
    .some(text=>text?.toLowerCase().includes(query.trim().toLowerCase())))
  return <section className="flow-panel fin">
    <div className="nav"><Return/><h1>已结束的事</h1><input className="find" placeholder="搜索已结束的事" value={query} onChange={e=>set(e.target.value)}/></div>
    <p className="dmeta">已回收的临时群也在这里。问答只走收件、接手、回复、结束四步，斜纹表示不经过。</p>
    <div className="fgrp"><h3>今天<span>{matching.length} 件</span></h3>
      {matching.map(f=><div className="frow" key={f.task_id}>
        <span className="tx">{f.title}{f.mode==='question'&&<span className="why">问答</span>}</span>
        <span className="path">{steps.map((_,i)=>{
          const label=stepLabel(f,i+1),skip=skipped(f,i+1)
          return <i key={label} className={skip?'skip':''} title={label+(skip?'不经过':'已完成')}/>
        })}</span>
        <span className="cm">{[f.first_reply_ms!=null&&'回复 '+elapsed(f.first_reply_ms),f.mode!=='question'&&'共 '+elapsed(f.finished_at!-f.started_at)].filter(Boolean).join(' · ')}</span>
      </div>)}
      {!matching.length&&<p className="empty">{query?'没有找到':'今天还没有已结束的事'}</p>}
    </div>
  </section>
}

function Detail({flow:f,groupId,board}:{flow:WorkFlow;groupId:string;board:Board}){
  const {go,view,profile,pick}=useWorkspace()
  const team=useTeam(groupId)
  const model=path(f,board.now,profile.name),info=status(f,model.current,profile.name,view.canvas)
  const helpers=view.collaboration?.cards?.find(g=>g.id==='core')?.members.filter(m=>f.people.some(p=>p.id===m.id))??[]
  const person=(m:LiveMember)=>{
    const job=f.people.find(p=>p.id===m.id)
    const busy=job&&running(job)
    const label=busy?(m.activity?.action||'正在办理')+' '+elapsed(board.now-job.since):job?.state==='done'?'已交回':job?.state==='queued'?'待接手':'待命'
    return <button key={m.id} className={'prow'+(busy?' on':'')} onClick={()=>go('member',m.group_id==='core'?'':f.goal_id,m.id)}>
      <span className="rt"><Icon name={roleIcon[m.role]} size={14}/></span><span className="nm"><b>{memberSuffix(m.group_id,m.id)}</b>
        <small>{roles[m.role]}</small></span><span className="ps">{label}</span>
    </button>
  }
  return <div className="detail">
    <section className="flow-panel dl">
      <div className="nav"><Return/><span className="tag">{flowResults[f.state]?'清单记录':(team.group?.temporary?'临时群':'常驻群')+' · '+team.members.length+' 人'}</span></div>
      {(team.group||groupId==='core')&&<div className="phead"><button className="group-entry" onClick={()=>groupId==='core'?go('members',''):go('group',f.goal_id,groupId)}>
        <span className="gt"><Icon name="hub"/></span><b>{team.name}</b><Icon name="right" size={13}/></button></div>}
      <h1 className="dtitle">{f.title}</h1>
      <p className="dmeta">{f.goal&&<>目标 <button className="ref" onClick={()=>go('goal',f.goal_id)}>{plainLine(f.goal)}</button> · </>}
        {meta(f,board.now)} · 成员用时 {elapsed(f.member_ms)}</p>
      <div className="dsec"><h3>流程<span>第 {model.current} 步 · {model.label}</span></h3><Strip model={model} detail/></div>
      <div className="dsec"><h3>{flowResults[f.state]?'结果':'现在'}</h3><p className={'nowp'+(f.blocked?' err':info.ask?' ask':'')}>{info.action}</p>
        <p className="nextp">{info.next}</p>{info.ask&&<button className="btn" onClick={()=>pick('now')}>查看待决定</button>}</div>
      {!!team.members.length&&<div className="dsec"><h3>成员</h3>{team.members.map(person)}
        {groupId!=='core'&&!!helpers.length&&<><p className="subh">核心群来帮忙</p>{helpers.map(person)}</>}</div>}
    </section>
    <Checklist key={f.task_id} flow={f} now={board.now}/>
  </div>
}

function Archived({task,board}:{task:string;board:Board}){
  const [flow,show]=useState<WorkFlow>()
  const [error,fail]=useState('')
  useEffect(()=>{
    let live=true
    window.e0.flow(task).then(f=>{if(live)show(f)}).catch(e=>{if(live)fail(explain(e))})
    return ()=>{live=false}
  },[task])
  return flow?<Detail flow={flow} groupId={flow.group_ids[0]??''} board={board}/>:
    <section className="flow-panel fin"><Return/><p className="empty">{error||'正在读取清单'}</p></section>
}

export function WorkspaceScene(){
  const {view,route,go,open}=useWorkspace()
  const [now,tick]=useState(Date.now)
  const [lit,light]=useState<string>()
  const active=view.canvas?.active??[]
  const groups=view.collaboration?.groups??[]
  const temporary=groups.filter(g=>g.temporary&&(g.status!=='released'||active.some(f=>f.group_ids.includes(g.id))))
    .toSorted((a,b)=>a.created_at-b.created_at)
  const permanent=['core',...groups.filter(g=>!g.temporary&&g.status!=='released'&&g.id!=='core').map(g=>g.id)]
  const groupOf=(f:WorkFlow)=>temporary.find(g=>f.group_ids.includes(g.id))?.id??permanent.find(id=>f.group_ids.includes(id))??'core'
  const selected=route.page==='flow'&&active.find(f=>f.task_id===route.item||f.group_ids.includes(route.item??''))
  const board={now,lit,selected:selected?selected.task_id:undefined}
  useEffect(()=>{
    const timer=setInterval(()=>tick(Date.now()),1000)
    return ()=>clearInterval(timer)
  },[])
  const source=view.goals.some(g=>g.id==='e0-self')&&!view.approval?.policies.source.value.directory
  return <main id="stage" className="workflow" aria-label="工作区"
    onMouseOver={e=>light((e.target as HTMLElement).closest<HTMLElement>('[data-item]')?.dataset.item)}
    onMouseLeave={()=>light(undefined)}>
    <aside className="home flow-ui"><Person/>
      {permanent.map(id=><Resident key={id} id={id} board={board} flows={active.filter(f=>groupOf(f)===id)}/>)}
      {source&&<button className="source-entry" onClick={()=>go('grant','e0-self')}>改进 e0 · 未指定目录<Icon name="right"/></button>}
    </aside>
    <section className="stage flow-ui" key={route.page==='flow'?route.item:route.page==='finished'?'finished':'grid'}>
      {route.page==='finished'?<Finished/>:selected?
        <Detail flow={selected} groupId={selected.group_ids.includes(route.item!)?route.item!:groupOf(selected)} board={board}/>:
        route.page==='flow'&&view.canvas?.issue_lists.some(l=>l.task_id===route.item)?<Archived task={route.item!} board={board}/>:
        route.page==='flow'?<section className="flow-panel fin"><Return/><p className="empty">这件事已离开在办清单。</p></section>:
        <><div className="grid">{temporary.map(g=><Temporary key={g.id} id={g.id} flow={active.find(f=>f.group_ids.includes(g.id))} board={board}/>)}</div>
          {!temporary.length&&<div className="flow-panel no-groups"><Icon name="hub" size={26}/><b>当前没有临时群</b>
            <p>需要动手的事由核心群拆出清单，分派后在这里查看进度。</p>
            <button className="btn pri" onClick={()=>open('establish')}><Icon name="plus" size={13}/>建立新目标</button></div>}
          <Host board={board}/></>}
    </section>
  </main>
}
