import { useState } from 'react'
import type { NetGroup,NetGoal } from '../monitor-api'
import { Icon } from './icons'
import { memberSuffix,stamp } from './common'
import { memberColor, color,Filter,Head,List,Row,Section,Tile,vars } from './kit'
import { Face } from './profile'
import { clientName } from './marks'
import { effortLabel, groupCount } from './canvas'
import { goalName,historyOf,isPast,isReleased,short,useObserver,useQuery,type Location } from './observation'
import { board,boardCount,boardId,BoardRow,columns,edgeId,goalHue,iconOf,LinkRow,look,roleOf,stateOf,TaskRow } from './net-parts'
import { LiveLine,memberTone,NodeHeader,Scene,type Frame,type Link,type NodeCard } from './scene'
import { Far } from './far'
import { Integrity } from './timeline'
import { Outcomes } from './versions'

import { messageHint } from './traffic'

function Core({group}:{group:NetGroup}){
  const {go,survey,network,profile}=useObserver()
  const roster=(group.members??[]).filter(m=>m.status!=='已停用')
  const rows=network.now?.filter(m=>m.group_id==='core')
  const active=roster.filter(m=>memberTone(rows,m.id,m.status)==='on').length
  const owners=roster.filter(m=>m.role==='co')
  const model=survey?.stats
  return <>
    <NodeHeader icon="hub" solid title="核心群" hint={group.task_count+' 项任务'}
      sub={'唯一与'+profile.name+'直接沟通 · '+group.member_count+' 名成员'+(model?' · '+model.session_count+' 个会话':'')}
      badge={<span className={'st '+(group.status==='未知'?'wait':'live')}>{group.status==='未知'?'未知':active?active+' 人在工作':'待命'}</span>}/>
    <LiveLine rows={rows}/>
    <div className="roster">{roster.slice(0,12).map(m=><button key={m.id} data-role={m.role} style={vars({'--person':memberColor(m.role,m.id)})} className={'mt '+(group.status==='未知'?'wt':memberTone(rows,m.id,m.status))}
      data-hint={group.status==='未知'?'所选时段的状态未知':rows?.find(r=>r.member_id===m.id)?.action??m.status} data-label={roleOf(m.role)+' '+m.id}
      onClick={()=>go({page:'member',member_id:m.id,group_id:'core',label:m.name||m.id})}><Icon name={iconOf(m.role)} size={13}/>
      {roleOf(m.role).slice(0,2)}{m.role==='ch'||m.role==='co'&&owners.length>1?' '+m.id.split('-').at(-1):''}</button>)}
      {roster.length>12&&<span className="mt">+{roster.length-12}</span>}</div>
    <div className="cline"><Icon name="route" size={13}/>
      <span>{owners.length===1?'协调者 '+owners[0].id:owners.length+' 名协调者'} 分管 {network.goals.filter(g=>!isPast(g)).length} 个目标</span>
      {model&&<><span>·</span><span>{clientName(model.provider)} · {model.model||'自动选型'} · {effortLabel(model.effort)}</span></>}
    </div>
  </>
}
function WorkNode({group:g}:{group:NetGroup}){
  const {go,survey,network}=useObserver()
  const [icon,c]=look(g)
  const rows=network.now?.filter(m=>m.group_id===g.id)
  const pct=g.task_count&&g.done!=null?Math.round(g.done*100/g.task_count):null
  const active=g.status==='协作中',service=g.kind==='service',past=isReleased(g)
  const sub=service?'汇总各处的问题，不读取目标资料':g.task_count?'已完成 '+(g.done??'未知')+' / '+g.task_count+' 项任务':'暂无任务'
  return <>
    <NodeHeader icon={icon} c={c} title={g.name} sub={sub}
      badge={<span className={'st'+(active?'':' wait')}>{service?'服务群':active&&pct!=null?pct+'%':stateOf(g)}</span>}/>
    <LiveLine rows={rows}/>
    {service?<div className="nf">{survey?<><span>今日 {survey.stats.today} 条信号</span><span>·</span>
      <span>立项 {survey.stats.opened}</span><span>·</span><span>拒收 {survey.stats.rejected}</span></>:'正在读取'}</div>:
      past?<div className="nf">交付 → 留存 → 释放 → 核对</div>:<>
        <div className={'pb'+(active?' run':'')} title="已完成任务占比"><i style={{width:(pct??0)+'%'}}/></div>
        <div className="nf"><span>{g.member_count} 名成员</span><span>·</span><span>{g.temporary?'临时':'长期'}</span>
          <span className="sp"/><span>{active?'协作中':''}</span></div>
        <div className="more"><div><div className="mrow one">{g.members?.map(m=>
          <button data-role={m.role} style={vars({'--person':memberColor(m.role,m.id)})} className={'tag '+memberTone(rows,m.id,m.status)} key={m.id} data-label={roleOf(m.role)+' '+m.id}
            data-hint={g.status==='未知'?'所选时段的状态未知':rows?.find(r=>r.member_id===m.id)?.action??m.status}
            onClick={()=>go({page:'member',group_id:g.id,member_id:m.id,goal_id:g.goal_id,label:m.name||short(m.id)})}>
            <Icon name={iconOf(m.role)} size={12}/>{m.id.startsWith(g.id+'-')?m.id.slice(g.id.length+1):short(m.id)}</button>)}</div></div></div>
      </>}
  </>
}
function BoardNode({goal:g}:{goal:NetGoal}){
  const {network}=useObserver()
  const s=board(network,g.id)
  return <>
    <NodeHeader icon="board" c="#e39a2d" title="消息板" sub={boardCount(s)} badge={<span className="st">待接手 {s.pending}</span>}/>
    {!!s.posts&&<div className="bk4">{columns.map(([k,t,c])=><span key={k} style={vars({'--c':c})}><b>{s[k]}</b>{t}</span>)}</div>}
  </>
}
// 历史按目标索引，释放记录按群索引。换行只更新右侧详情，保留左侧筛选和滚动位置。
// 默认按群浏览成员和手头工作，查看连线时才绘制关系图。
export function Team(){
  const {location:l,network:n,go,profile}=useObserver()
  const groups=n.groups.filter(g=>!isReleased(g))
  const released=n.goals.filter(g=>g.released_count&&!isPast(g))
  const [query,search]=useState('')
  const term=query.trim().toLowerCase()
  const matches=(...text:string[])=>text.join(' ').toLowerCase().includes(term)
  const rows=groups.map(g=>{
    const group=matches(g.name,g.id,goalName(n,g.goal_id))
    const members=(g.members??[]).filter(m=>m.status!=='已停用'&&(group||matches(m.name,m.id,roleOf(m.role))))
    return {g,members,group}
  }).filter(row=>row.group||row.members.length)
  const archive=released.filter(g=>matches(g.name,'已释放的群'))
  return <section className="surface team-directory roster-list" aria-label="团队成员">
    <header><Filter value={query} set={search} placeholder="查找群或成员"/>
      <button className="btn" onClick={()=>go({...l,diagram:true})}><Icon name="net" size={15}/>关系图</button></header>
    <div className="directory-scroll">
      {rows.map(({g,members})=>{
        const [icon,c]=look(g)
        const info=[g.goal_id&&goalName(n,g.goal_id),g.member_count+' 名成员',g.task_count+' 项任务'].filter(Boolean).join(' · ')
        return <section key={g.id} className="team-group">
          <Row icon={icon} c={c} targetColor={c} label={g.name} sub={info} selected={l.page==='groups'&&l.group_id===g.id}
            badge={<Icon name="right" size={14}/>} onClick={()=>go({page:'groups',goal_id:g.goal_id||undefined,group_id:g.id,label:g.name})}/>
          {!!members.length&&<div className="team-people">{members.map(m=>{
            const work=n.now?.find(job=>job.group_id===g.id&&job.member_id===m.id)
            const who=memberSuffix(g.id,m.id)
            const name=(m.name||roleOf(m.role))+' '+who
            const action=work?.action||m.status
            return <Row key={m.id} icon={iconOf(m.role)} c={memberColor(m.role,m.id)} label={name} sub={action}
              title={name+' · '+action} selected={l.page==='member'&&l.member_id===m.id}
              onClick={()=>go({page:'member',member_id:m.id,group_id:g.id,goal_id:g.goal_id||undefined,label:name})}/>
          })}</div>}
        </section>
      })}
      {!rows.length&&!archive.length&&<div className="hint">没有找到群或成员</div>}
      {archive.map(g=><Row key={g.id} icon="layers" c={color.gray} label={g.name+' · 已释放 '+g.released_count+' 个群'}
        badge={<Icon name="right" size={14}/>} onClick={()=>go({page:'goal',goal_id:g.id,directory:'released',label:g.name})}/>)}
      {!term&&<Row icon="user" c={color.ink} label={profile.name+'与核心群的往来'} onClick={()=>go({page:'edge',source:'human',target:'core'})}/>}
    </div>
  </section>
}

function Directory(){
  const {all,network:n,location:l,go}=useObserver()
  const history=l.directory==='history'
  const released=l.directory==='released'
  const mission=useQuery(!history&&l.goal_id?{kind:'mission',goal_id:l.goal_id}:undefined)
  const when=new Map(mission?.released?.map(row=>[row.id,row.released_at]))
  const groups=n.groups.filter(g=>g.goal_id===l.goal_id&&(!released||isReleased(g)))
  const title=history?'目标历史':released?'已释放的群':'目标下的群'
  return <section className="surface team-directory" aria-label={title}>
    <header><Icon name={history?'frame':'layers'} size={19}/><h2>{title}</h2>
      <span>{history?all.goals.length:groups.length}</span>
      {!history&&<small>{goalName(n,l.goal_id)}</small>}</header>
    <div className="directory-scroll">
      {history?<List always incremental size={30} rows={all.goals} placeholder="查找目标" text={g=>g.name+' '+g.id}
        filter={g=>g.status} render={g=><Row key={g.id} targetColor={goalHue(g)} icon={g.id==='e0-self'?'e0':'frame'} c={goalHue(g)} label={g.name}
          selected={g.id===l.goal_id} sub={g.status+' · '+groupCount(g)+' · 已释放 '+(g.released_count??0)}
          onClick={()=>go({page:'goal',goal_id:g.id,label:g.name,directory:'history'})}/>}/>:
        <List always incremental size={30} rows={groups} placeholder="查找群" text={g=>g.name+' '+g.id+' '+g.roles?.join(' ')}
          filter={released?undefined:stateOf} render={g=><Row key={g.id} targetColor={look(g)[1]} icon={look(g)[0]} c={look(g)[1]} label={g.name}
            selected={g.id===l.group_id} sub={[!released&&stateOf(g),g.member_count>0&&g.member_count+' 名成员',
              g.done!=null&&g.task_count>0?'完成 '+g.done+' / '+g.task_count+' 项':g.task_count+' 项任务',
              when.get(g.id)&&stamp(when.get(g.id)!)+' 释放'].filter(Boolean).join(' · ')}
            badge={<Icon name="right" size={14}/>}
            onClick={()=>go({page:'groups',goal_id:g.goal_id,group_id:g.id,directory:l.directory,label:g.name})}/>}/>}
    </div>
  </section>
}

export function NetworkPage(){
  const {network:n,location:l,go,pick,period,profile}=useObserver()
  if(l.directory)return <Directory/>
  if(l.far)return <Far/>
  const goals=n.goals.filter(g=>!isPast(g)||g.id===l.goal_id||g.id===l.zoom)
  const visible=goals.slice(0,12)
  const focus=goals.find(g=>g.id===(l.zoom||l.goal_id))
  if(focus&&!visible.includes(focus))visible.splice(-1,1,focus)
  const tasks=(g:NetGoal)=>n.groups.filter(t=>t.goal_id===g.id)
  const services=n.groups.filter(g=>g.kind==='service')
  const core=n.groups.find(g=>g.id==='core')
  const side=visible.length>=3?visible.filter(g=>g.id!=='e0-self'&&tasks(g).length<=1)
    .sort((a,b)=>board(n,a.id).posts-board(n,b.id).posts||Number(isReleased(tasks(a)[0]))-Number(isReleased(tasks(b)[0])))[0]:undefined
  const frames:Frame[]=[],nodes:NodeCard[]=[],links:Link[]=[]
  const selected=l.page==='human'?'human':l.page==='edge'?edgeId(l.source??'',l.target??''):l.page==='board'?boardId(l.goal_id??''):
    l.page==='groups'||l.page==='member'?l.group_id:l.page==='network'?undefined:l.group_id??l.goal_id
  const related=new Set<string>(selected?[selected]:[])
  const reset=()=>pick({page:'network',diagram:true})
  const far=()=>go({page:'network',far:true})
  const groupCard=(g:NetGroup):NodeCard=>({
    id:g.id,cls:'grp'+(isReleased(g)?' past':'')+(g.kind==='service'?' service':''),c:look(g)[1],name:g.name,hint:stateOf(g),
    pick:()=>go({page:'groups',group_id:g.id,goal_id:g.goal_id||undefined,label:g.name}),
    zoom:g.goal_id?()=>go({page:'groups',group_id:g.id,goal_id:g.goal_id,zoom:g.goal_id}):undefined,
    content:<WorkNode group={g}/>})
  nodes.push({id:'human',cls:'me',button:true,c:color.ink,name:profile.name,
    pick:()=>go({page:'human',label:profile.name}),content:<><Face profile={profile} size="lg"/><b>{profile.name}</b></>})
  if(core)nodes.push({id:'core',cls:'core',c:color.blue,name:'核心群',
    pick:()=>go({page:'groups',group_id:'core',label:'核心群'}),content:<Core group={core}/>})
  services.forEach(g=>nodes.push(groupCard(g)))
  for(const g of visible.sort((a,b)=>Number(a.id==='e0-self')-Number(b.id==='e0-self'))){
    const items=tasks(g),current=items.filter(g=>!isReleased(g)),past=items.filter(isReleased),small=g===side
    const show=()=>go({page:'goal',goal_id:g.id,label:g.name})
    const zoom=()=>go({page:'goal',goal_id:g.id,zoom:g.id,label:g.name,far:false})
    const c=goalHue(g)
    const chosen=current.slice(0,8)
    if(past.length===1&&(!small||!current.length))chosen.push(past[0])
    const focused=items.filter(t=>t.id===l.group_id||t.id===l.source||t.id===l.target)
    for(const group of focused)if(!chosen.includes(group)){
      if(chosen.length>=(small?1:8))chosen.splice(chosen.findLastIndex(g=>!focused.includes(g)),1)
      chosen.push(group)
    }
    const overflow=items.filter(k=>!chosen.includes(k))
    const cols=small||!chosen.length?1:2
    const cards=chosen.map(groupCard)
    const preset=g.id==='e0-self',name=preset?'改进 e0':g.name
    const full=cols===2&&chosen.length%cols===0
    cards.push({id:boardId(g.id),cls:'board'+(full?' wide':''),name:name+'消息板',c:'#e39a2d',
      pick:()=>go({page:'board',goal_id:g.id}),zoom:()=>go({page:'board',goal_id:g.id}),content:<BoardNode goal={g}/>})
    if(overflow.length){
      const key=overflow.some(t=>!isReleased(t))?'其他群':'已释放的群'
      const first=overflow[0],released=key==='已释放的群'
      cards.push({id:'more:'+g.id,cls:'grp past slim wide',c:color.gray,name:key,
        pick:()=>go({page:'groups',goal_id:g.id,group_id:first.id,label:first.name,directory:released?'released':'goal'}),
        content:<NodeHeader icon="layers" c="#5b72a3" title={key+' · '+overflow.length+' 个'}
          sub={released?'查看交付与释放记录':'查看群和任务'} badge={<Icon name="right" size={15}/>}/>})
    }
    frames.push({id:g.id,c,cls:preset?'preset':'',name,pick:show,zoom,cards,columns:cols,
      content:<><Tile size="sm" icon={preset?'e0':'frame'} c={c}/><b className="frame-name" title={name}>{name}</b>
        <small>{preset?'预设目标 · ':''}{g.status}{g.goal_rev?' · v'+g.goal_rev:''}</small>
        {preset&&<span className="frame-sub">用日常使用中发现的问题修复 e0</span>}</>})
    if(selected===g.id){related.add('core');related.add(boardId(g.id));chosen.forEach(t=>related.add(t.id))}
    if(selected===boardId(g.id)||chosen.some(t=>selected===t.id))related.add(g.id)
    if(selected===boardId(g.id))chosen.forEach(t=>related.add(t.id))
  }
  const byId=new Map([...nodes,...frames.flatMap(f=>f.cards)].map(t=>[t.id,t]))
  const groups=new Map(n.groups.map(g=>[g.id,g]))
  const seen=new Set<string>()
  function link(a:string,b:string,edge?:typeof n.edges[number],boardGoal?:string){
    const id=edgeId(a,b),u=byId.get(a),v=byId.get(b)
    if(seen.has(id)||!u||!v)return
    seen.add(id)
    const left=groups.get(a),right=groups.get(b)
    const goal=boardGoal||left?.goal_id||right?.goal_id||undefined
    const title=boardGoal?u.name+' · 消息板':u.name+' ⇄ '+v.name
    const detail:Location=boardGoal?{page:'board',group_id:a,goal_id:goal,label:title}:
      {page:'edge',goal_id:goal,source:a,target:b,label:title}
    const count=edge?.count||undefined
    const dim=!!selected&&selected!==id&&selected!==a&&selected!==b&&selected!==goal
    links.push({a,b,id,name:title,count,c:v.c,dim,stamp:edge?.last_seq,reverse:edge?.last_target===a,
      horizontal:left?.kind==='service'||right?.kind==='service'?true:undefined,
      hint:boardGoal?(count??0)+' 次发帖与接手 · '+period.label:messageHint(edge,period.label),pick:()=>go(detail)})
    if(selected===id||selected===a||selected===b){related.add(a);related.add(b)}
  }
  n.edges.forEach(e=>link(e.source,e.target,e))
  link('human','core')
  for(const g of n.groups){
    if(g.id==='core'||!byId.has(g.id))continue
    if(!isReleased(g))link(byId.has(g.creator??'')?g.creator!:'core',g.id)
    if(g.goal_id){
      const hits=n.activities?.find(x=>x.group_id===g.id&&x.goal_id===g.goal_id)
      const target=boardId(g.goal_id)
      if(hits||!isReleased(g))link(g.id,target,hits&&{source:g.id,target,count:hits.count},g.goal_id)
    }
  }
  if(l.page==='edge'){if(l.source)related.add(l.source);if(l.target)related.add(l.target)}
  return <Scene cursor={n.cursor} nodes={nodes} frames={frames} links={links} zoom={l.zoom} selected={selected} related={related}
    period={JSON.stringify([period.from,period.to])} clear={reset} far={()=>l.page==='edge'?go({...l,far:true}):far()}/>
}

export function Overview(){
  const {network,period,span,go,open,report,head,client,all,location:l}=useObserver()
  const tasks=useQuery({kind:'tasks',...span,limit:3})
  const hot=network.edges.filter(e=>e.source!=='human'&&e.count>0).sort((a,b)=>(b.last_seq??0)-(a.last_seq??0))
  const active=network.goals.filter(g=>!isPast(g))
  const count=all.goals.reduce((n,g)=>n+g.group_count+(l.far?g.released_count??0:0),all.groups.filter(g=>!g.goal_id).length)
  const links=hot.reduce((n,e)=>n+e.count,0)
  return <>
    <Head icon="net" solid title="群与成员" sub={period.label+' · '+active.length+' 个目标在推进 · '+count.toLocaleString('zh-CN')+
      ' 个群'+(l.far?' · 全部历史':' · '+links+' 条群间消息')}/>
    <div className="team-actions">
      <button onClick={()=>open('search')} data-tip="搜索团队（⌘K）"><Icon name="search"/>搜索团队</button>
      <button onClick={()=>go({page:'groups'})}><Icon name="users"/>全部群</button>
      {!!all.goals.length&&<button onClick={()=>go(historyOf(all))}><Icon name="layers"/>目标历史</button>}
    </div>
    <Section title="群间消息">
      <List rows={hot} size={4} empty={l.far?'选择目标查看群与连线':'当前范围内还没有群间消息'}
        render={e=><LinkRow key={edgeId(e.source,e.target)} edge={e}/>}/>
    </Section>
    <Section title="消息板"><List rows={l.far?network.goals:active} size={5} empty="还没有目标" filter={g=>g.status}
      render={g=><BoardRow key={g.id} goal={g}/>}/></Section>
    <Section title="来龙去脉" right={<button className="lk" onClick={()=>go({page:'tasks'})}>全部 {tasks?.total}</button>}>
      {tasks?.tasks.map(t=><TaskRow key={t.id} task={t}/>)}
      {!tasks?.tasks.length&&<small>{tasks?'当前范围内暂无任务':'正在读取'}</small>}
    </Section>
    <Section title="成果与能力"><Outcomes/></Section>
    <Section title="资源与研究">
      <Row icon="chart" label="按原任务汇总" sub={tasks?tasks.total+' 项任务':undefined} onClick={()=>open('resources')}/>
      <Row icon="flask" c="#5f6f88" label="研究区" sub="查看已公布的研究"
        onClick={()=>window.monitor.openResearch().catch(report)}/>
    </Section>
    <Section title="记录的一致性" right={<button className="lk" onClick={()=>go({page:'log'})}>变更与监控标注</button>}>
      <Integrity filter={span}/><p className="hint">摘要一致只说明所核对的记录一致。</p>
    </Section>
    <Section title="监控本身">
      <div className="kv"><span>读取</span><span>观测不会打扰团队工作</span>
        <span>窗口开销</span><span>CPU {client?.cpu!=null?client.cpu.toFixed(1)+'%':'未上报'} · 内存 {client?.memory!=null?Math.round(client.memory/1024)+' MB':'未上报'}</span>
        <span>标注</span><span>{head.note_cursor??0} 条 · 只保存在监控侧</span></div>
      <Row icon="bell" label="通知" sub="到期提醒、确认失败、待决定" onClick={()=>go({page:'notices'})}/>
    </Section>
  </>
}
