import { useEffect, useState } from 'react'
import type { Collaboration, Config, Handoff } from '../api'
import { actions, explain, Feedback, locate, roles, stamp, useWorkspace } from './common'
import { jumpColor, color, memberColor, Head, Pager, Row, Section } from './kit'
import { Chip, Icon } from './icons'
import { effortLabel, goalColor, goalStatus, roleIcon } from './canvas'
import { ChangeEntry, Changes, MemberGrid } from './activity'
import { ClientMark, ClientTile, clientName } from './marks'
import { parts } from './config'
import { Accounts,Recheck } from './profile'
import { Body, plainLine } from './body'
import { CardList, Controls, Details, Entry, useCardFilter } from './cards'
import { ActivityFeed,CardSettings,GroupActivity,MemberActivityCard,RoleAvatar } from './turn-feed'

function useFile(id:string) {
  const [file,set]=useState<Config>()
  const [error,problem]=useState('')
  const {view}=useWorkspace()
  const revision=view.collaboration?.changes.find(e=>e.kind==='config.saved')?.id
  useEffect(()=>{
    let live=true
    problem('')
    window.e0.config(id).then(c=>{if(live)set(c)}).catch(e=>{if(live)problem(explain(e))})
    return ()=>{live=false}
  },[id,revision])
  return {file,error:error||file?.error}
}

function CurrentWork({id}:{id?:string}){
  const {view,go}=useWorkspace()
  const work=view.tasks.filter(t=>actions.has(t.status)&&(!id||t.member_id===id))
  return work.length?<Section title="当前任务" count={work.length}>
    <CardList name="当前任务" rows={work} category={t=>t.status} render={t=>
      <Row key={t.id} icon="route" label={plainLine(t.title)||'任务'} sub={[t.member_id,plainLine(t.progress||'')].filter(Boolean).join(' · ')}
        badge={<Chip state={t.status} small/>} onClick={()=>go('task',t.goal_id,t.id)}/>}/>
  </Section>:null
}

function Handoffs({id}:{id?:string}){
  const {view,chat}=useWorkspace()
  const [filter,change]=useCardFilter('交接')
  const member=id||filter.kind
  const query=filter.query.trim()
  const goalId=id&&filter.kind?(filter.kind==='@general'?'':filter.kind):undefined
  const choices=id?new Map([['@general','总对话'],...view.goals.map(g=>[g.id,plainLine(g.name)])] as [string,string][]):
    new Map(view.members.map(m=>[m.id,roles[m.role]+' '+m.id]))
  const local=view.handoffs.filter(h=>(!member||h.sender===member||h.recipient===member)&&
    (goalId===undefined||h.goal_id===goalId)&&(!query||h.text.toLowerCase().includes(query.toLowerCase())))
  const [remote,show]=useState<{key:string;rows:Handoff[];before?:number;total:number}>()
  const [error,problem]=useState('')
  const size=8,limit=(filter.page+1)*size
  const key=JSON.stringify([view.cursor,member,goalId,query])
  const loaded=remote?.key===key?remote:undefined
  const needsHost=loaded?loaded.before!=null&&loaded.rows.length<limit:
    (view.handoff_count??0)>view.handoffs.length&&(!!query||!!member||limit>view.handoffs.length)
  useEffect(()=>{
    problem('')
    if(!needsHost)return
    let live=true
    window.e0.handoffs({query,member_id:member||undefined,goal_id:goalId,before:loaded?.before}).then(page=>{
      if(live)show({...page,key,rows:loaded?[...loaded.rows,...page.rows]:page.rows})
    }).catch(e=>{if(live)problem(explain(e))})
    return ()=>{live=false}
  },[key,loaded,needsHost])
  const data=loaded??{rows:local,total:query||member?local.length:view.handoff_count??local.length}
  const pages=Math.ceil(data.total/size),current=Math.max(0,Math.min(filter.page,pages-1))
  return <Section title="交接记录" count={data.total} id="s-handoffs">
    {(!!data.total||!!filter.query||!!filter.kind)&&<Controls name="交接" filter={filter} change={change} choices={choices} label={id?'筛选交接目标':'筛选交接成员'}/>}
    {data.rows.slice(current*size,current*size+size).map(h=>{
      const task=view.tasks.find(t=>t.id===h.task_id)
      const goal=view.goals.find(g=>g.id===h.goal_id)
      return <div className="handoff" key={h.id}>
        <div className="activity-by"><RoleAvatar id={h.sender}/>
          <b>{h.sender} → {h.recipient}</b><small>{stamp(h.created_at)}</small></div>
        <Body text={h.text} lines={3} identifiers={{交接:h.id,任务:h.task_id}}/>
        <button className="lk" onClick={()=>chat(locate(task??h))}>
          <span title={goal&&plainLine(goal.name)}>{goal?plainLine(goal.name):'总对话'}</span> · 查看对话
        </button>
      </div>
    })}
    {needsHost&&!error?<p className="hint">正在读取交接</p>:!data.total&&<p className="hint">{query||filter.kind?'没有找到符合条件的记录':'暂无交接'}</p>}
    <Feedback error={error}/>
    <Pager page={current} pages={pages} set={page=>change({page})}/>
  </Section>
}

type Sample=Collaboration['health'][number]
const dimensions=[['wrong_goal','目标归属'],['missing_followup','遗漏的跟进'],['decision_conflict','与已确认决定的冲突'],['slow_response','响应时间']]
export function Examination({rows}:{rows:Sample[]}) {
  return <div className="facts">{dimensions.map(([code,name])=>{
    const matches=rows.filter(x=>x.anomalies?.split(',').includes(code))
    const ms=rows.map(x=>x.response_ms).filter((v):v is number=>v!=null)
    const slow=Math.round(Math.max(0,...ms)/1000)
    const known=code==='slow_response'?ms.length:code==='wrong_goal'?rows.length:
      rows.filter(x=>x.result==='health.reviewed'||matches.includes(x)).length
    const status=matches.length?'no':known===rows.length&&known?'yes':'unkn'
    const detail=matches.length?matches.length+' 条异常':known?known+' / '+rows.length+' 已核对':'未核清'
    return <div className="fact" key={code}>
      <span className={status}><Icon name={status==='yes'?'check':status==='no'?'x':'dot'} size={14}/></span>
      <span>{name}</span><small>{detail}{code==='slow_response'&&ms.length?' · 最慢 '+(slow>=60?Math.floor(slow/60)+' 分 ':'')+
        slow%60+' 秒':''}</small></div>
  })}</div>
}

function latest(health:Sample[]){
  const sample=health[0]
  return sample?.checker?health.filter(h=>h.review===sample.review):health.slice(0,1)
}

export function Health(){
  const {view,go,chat}=useWorkspace()
  const health=view.collaboration?.health??[]
  const sample=health[0],rows=latest(health)
  const title=(h:Sample)=>[stamp(h.at),h.checker?'检查者 '+h.checker:h.review?'e0 核对':'等待抽查'].join(' · ')
  const goal=(h:Sample)=>plainLine(view.goals.find(g=>g.id===h.goal_id)?.name||'总对话')
  const anomalies=health.flatMap(h=>h.anomalies?.split(',')??[]).filter(c=>dimensions.some(d=>d[0]===c))
  return <>
    <Head icon="pulse" title="定期检查" sub="抽查核心群近期的答复，对照原问题、当时的决定和记录复核"/>
    <Section title="最近一次">
      {sample?<><Row label={title(sample)} icon="scan" sub={'「'+goal(sample)+'」 · 对照记录复核 '+rows.length+' 条答复'} wrap/>
        <Examination rows={rows}/></>:<p className="hint">暂无体检记录。没有新答复时不消耗模型回合。</p>}
      <p className="hint">体检不在对话里答复。异常作为问题信号送进问题收集群，取不到有效结果时记为未核清。</p>
      <button {...jumpColor('#5f6f88')} className="more2" onClick={()=>go('signals')}>问题收集群 · 以上记录中有 {anomalies.length} 条体检信号</button>
    </Section>
    <Section title="近期抽查" count={health.length}>
      <CardList name="目标、答复或检查者" rows={health} category={goal} size={5}
        text={h=>[goal(h),title(h),h.message_id,h.anomalies].join(' ')} render={h=>
        <div className="review-sample" key={h.message_id}><Row label={goal(h)} sub={title(h)}
          badge={<Icon name="chat"/>} onClick={()=>chat({goal_id:h.goal_id,message_id:h.message_id})}/>
          <Examination rows={[h]}/><Details values={{答复:h.message_id,检查:h.review}}/></div>}/>
    </Section>
  </>
}

function Configuration(){
  const {view,open}=useWorkspace()
  const {model,effort,provider}=view.model
  return <>
    <Head icon="sliders" title="客户端与模型" sub="核心群 · 客户端、模型与思考深度"/>
    <Section title="客户端、模型与思考深度" id="s-model">
      <div className="kv"><span>客户端</span><b className="client"><ClientMark id={provider} size={14}/>{clientName(provider)}</b><span>模型</span>
        <button className="lk mono" onClick={()=>open('usage',model?provider+'|'+model:'')}>{model||'自动选型'}</button>
        <span>{effort==='persistent'?'工作方式':'思考深度'}</span><b>{effortLabel(effort)||'默认'}</b></div>
      <div className="acts"><button className="btn" onClick={()=>open('model')}>调整</button></div>
    </Section>
    <Section id="s-accounts" title="模型账号" right={<Recheck/>}>
      <Accounts mode="details"/>
    </Section>
  </>
}

export function Members(){
  const {view,profile,go,open,route}=useWorkspace()
  const {file,error}=useFile('')
  const members=view.members.filter(m=>m.status!=='已停用')
  const goals=view.goals.filter(g=>!['已终止','已完成'].includes(g.status))
  const {model,effort,provider}=view.model
  const roots=view.default_grant.roots
  const rev=file?.rev?'GROUP.md 修订 '+file.rev.slice(0,4):'GROUP.md'
  const follow=view.follows.filter(f=>f.status!=='已撤销'&&f.kind!=='preference')
  const rows=latest(view.collaboration?.health??[])
  const verified=rows.filter(r=>r.result==='health.reviewed'||!r.checker&&r.review).length
  const busy=view.collaboration?.now?.filter(m=>m.group_id==='core'&&m.state==='working')??[]
  switch(route.section){
    case 'roster':return <>
      <Head icon="users" title="核心群成员" sub={members.length+' 名成员 · 由'+profile.name+'设立'}/>
      <Section title="成员" id="s-members"><MemberGrid full/></Section>
      <CurrentWork/>
    </>
    case 'assign':return <>
      <Head icon="route" title="负责的目标" sub={'核心群 · '+goals.length+' 个目标'}/>
      <Section title="负责的目标" id="s-assign">
        <CardList name="分管目标" rows={goals} category={g=>g.coordinator||'未分管'} empty="暂无分管的目标" render={g=>{
          const state=view.goal_state?.overview.find(a=>a.id===g.id)
          const status=goalStatus(g,view)
          return <Row targetColor={goalColor(g.id)} key={g.id} label={plainLine(g.name)} icon={g.id==='e0-self'?'e0':'frame'} c={goalColor(g.id)}
            wrap sub={state?['分管 '+state.coordinator,'在办 '+state.active,'待决 '+state.pending,
              state.next_due&&'最早承诺 '+stamp(state.next_due)].filter(Boolean).join(' · '):g.coordinator}
            badge={<span className={'chip '+(/等|暂|未/.test(status)?'wait':'acc')}>{status}</span>} onClick={()=>go('goal',g.id)}/>
        }}/>
        <p className="hint">负载增大时，为目标增设协调者和配对检查者，分管可以调整。始终只有一个核心群。</p>
      </Section>
    </>
    case 'model':return <Configuration/>
    case 'config':return <>
      <Head icon="doc" title="规范" sub={rev} extra={<button className="ghost vis" onClick={()=>open('config')}>编辑</button>}/>
      <Section title="角色、能力、职责、规范" id="s-config">
        {file&&<Body text={file.text} lines={3} identifiers={{修订:file.rev}}/>}
        <Feedback error={error}/>
      </Section>
    </>
    case 'discussion':return <><Head icon="chat" title="群内交流" sub="核心群"/><ActivityFeed query={{goal_id:'',group_id:'core'}} card="list"/></>
    case 'handoffs':return <><Head icon="merge" title="交接记录" sub="成员间的计划、检查意见与结果"/><Handoffs/></>
    case 'changes':return <><Head icon="log" title="变更记录" sub="核心群与各目标"/><Changes type="all"/></>
  }
  return <div className="card-summary">
    <Head icon="hub" solid title="核心群" extra={<Chip state={busy.length?'工作中':'待命'}/>}
      sub={members.length+' 名成员 · '+busy.length+' 人在做'}/>
    <GroupActivity id="core"/>
    <CardSettings>
      <Entry id="s-members" icon="users" label="成员" value={members.length} section="roster"/>
      <Entry id="s-assign" icon="route" label="负责的目标" value={goals.length+' 个目标'} section="assign"/>
      <Entry id="s-model" icon="sliders" label="客户端与模型" value={[clientName(provider),model||'自动选型',effortLabel(effort)||'默认'].join(' · ')}
        section="model" hint="客户端、模型、思考深度与模型账号"/>
      <Entry id="s-auth" icon="lock" label="授权" value={roots.length?roots.length+' 个额外可写目录':'无额外可写目录'} onClick={()=>go('grant','')}/>
      <Entry id="s-config" icon="doc" label="规范" value={error?'GROUP.md 读取失败':rev} section="config"/>
      <Entry id="s-follows" icon="clock" label="跟进" value={follow.length+' 项'} onClick={()=>go('follows')}/>
      <Entry id="s-health" icon="pulse" label="定期检查" value={rows.length?stamp(rows[0].at)+' · '+verified+'/'+rows.length:'暂无记录'} onClick={()=>go('health')}/>
      <Entry id="s-handoffs" icon="merge" label="交接记录" value={view.handoff_count??view.handoffs.length} section="handoffs"/>
      <ChangeEntry type="all"/>
    </CardSettings>
  </div>
}

export function MemberCard(){
  const {view,route,go}=useWorkspace()
  const group=view.collaboration?.cards?.find(g=>g.members.some(m=>m.id===route.item))
  const member=group?.members.find(m=>m.id===route.item)
  if(!group||!member)return <p className="hint">未找到该成员。</p>
  const core=group.id==='core'
  return <>
    <MemberActivityCard group={group} member={member}/>
    <CardSettings>{core?<CoreMember/>:<><Row label="成员" sub={plainLine(member.name)}/>
      <Entry icon="cpu" label="客户端与模型" value={plainLine(group.name)} onClick={()=>go('group',group.goal_id,group.id,'model')}/></>}</CardSettings>
  </>
}

function CoreMember() {
  const {view,route,go,open,chat}=useWorkspace()
  const id=route.item??''
  const member=view.members.find(m=>m.id===id)
  const {file,error}=useFile(id)
  if(!member)return <p className="hint">未找到该成员。</p>
  const sections=parts(file?.text??'')
  const target=view.members.find(m=>m.id===member.target)
  const last=view.collaboration?.runs.find(r=>r.member_id===id&&r.model)
  const sessions=view.collaboration?.sessions.filter(s=>s.member_id===id)??[]
  return <>
    <Section title="角色">
      <div className="quote"><Body text={sections?.[0].value||member.name} lines={3}/></div>
      <div className="tags">{sections?.slice(1).map(s=><span key={s.title} className="chip" title={plainLine(s.value)}>
        {s.title} {s.value.split('\n').filter(l=>l.trim()).length}</span>)}
        <button className="lk" onClick={()=>open('config',id)}>编辑 AGENT.md</button></div>
      <Feedback error={error}/>
    </Section>
    {target&&<Section title="跟进对象"><Row targetColor={memberColor(target.role,target.id)} c={memberColor(target.role,target.id)} icon={roleIcon[target.role]} label={roles[target.role]+' '+target.id}
      sub="该成员可以按需请求复核计划和完成声明" onClick={()=>go('member',undefined,target.id)}/></Section>}
    <Section title="运行">
      <div className="kv"><span>登记成员</span><b>{id}</b><span>实际运行</span>
        <span>{last?[clientName(last.provider),last.model,last.effort?effortLabel(last.effort):'思考深度未上报'].join(' · '):'还没有运行记录'}</span>
        <span>临时子代理</span><span>未上报</span></div>
      <div className="uh">会话 · 每个目标一个，总对话另用一个</div>
      <CardList name="会话" rows={sessions} category={s=>clientName(s.provider)} empty="还没有会话"
        text={s=>[view.goals.find(g=>g.id===s.goal_id)?.name||'总对话',clientName(s.provider),s.short_id].join(' ')} render={s=>
        <div key={s.provider+':'+s.goal_id}><Row label={plainLine(view.goals.find(g=>g.id===s.goal_id)?.name||'总对话')}
          lead={<ClientTile id={s.provider} size="sm"/>}
          sub={<>{clientName(s.provider)} · 更新于 {stamp(s.updated_at)}</>}
          badge={<span className="pct">{s.compact?'待压缩':s.capacity&&s.tokens!=null?'上下文 '+Math.round(s.tokens/s.capacity*100)+'%':'占用未上报'}</span>}
          onClick={()=>chat({goal_id:s.goal_id||''})}/><Details values={{会话:s.short_id}}/></div>}/>
      <p className="hint">上下文用到 90% 时，会在下次继续前自动压缩，原话和决定仍可查到。</p>
    </Section>
    <CurrentWork id={id}/><Handoffs id={id}/><Changes type="member" id={id}/>
  </>
}
