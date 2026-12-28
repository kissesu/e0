import { useEffect, useState } from 'react'
import type { Collaboration, Config } from '../api'
import { actions, explain, Feedback, locate, memberName, newest, roles, stamp, useWorkspace, when } from './common'
import { Check, color, Grow, Head, List, Row, Section, Tile } from './kit'
import { Chip, Icon } from './icons'
import { effortLabel, goalColor, goalStatus, roleIcon } from './canvas'
import { Changes, FollowShort, MemberGrid } from './activity'
import { ClientMark, ClientTile, clientName } from './marks'
import { parts } from './config'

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

function Work({id}:{id?:string}) {
  const {view,go,chat}=useWorkspace()
  const work=view.tasks.filter(t=>actions.has(t.status)&&(!id||t.member_id===id))
  const handoffs=newest(view.handoffs.filter(h=>!id||h.sender===id||h.recipient===id))
  return <>
    {!!work.length&&<Section title="当前任务" count={work.length}><List rows={work} filter={t=>t.status} render={t=>
      <Row key={t.id} icon="route" label={t.title} sub={[t.member_id,t.progress].filter(Boolean).join(' · ')}
        badge={<Chip state={t.status} small/>} onClick={()=>go('task',t.goal_id,t.id)}/>}/></Section>}
    {!!handoffs.length&&<Section title="近期交接"><List rows={handoffs} filter={h=>h.sender} render={h=>
      <Row key={h.id} icon="merge" label={h.text} sub={memberName(view.members,h.sender)+' → '+memberName(view.members,h.recipient)+' · '+when(h.created_at)}
        onClick={()=>chat(locate(view.tasks.find(t=>t.id===h.task_id)??h))} wrap/>}/></Section>}
  </>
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

export function Health({short=false}:{short?:boolean}) {
  const {view,go,chat}=useWorkspace()
  const health=view.collaboration?.health??[]
  const sample=health[0]
  const rows=sample?.checker?health.filter(h=>h.review===sample.review):health.slice(0,1)
  const title=(h:Sample)=>[stamp(h.at),h.checker?'检查者 '+h.checker:h.review?'e0 核对':'等待抽查'].join(' · ')
  const goal=(h:Sample)=>view.goals.find(g=>g.id===h.goal_id)?.name||'总对话'
  const anomalies=health.flatMap(h=>h.anomalies?.split(',')??[]).filter(c=>dimensions.some(d=>d[0]===c))
  return <>
    {!short&&<Head icon="pulse" title="定期体检" sub="抽查核心群近期的答复，对照原问题、当时的决定和记录复核"/>}
    <Section title={short?'定期体检':'最近一次'} right={short&&sample&&<button className="r" onClick={()=>go('health')}>查看全部</button>}>
      {sample?<><Row label={title(sample)} icon="scan" sub={'「'+goal(sample)+'」 · 对照记录复核 '+rows.length+' 条答复'} wrap/>
        <Examination rows={rows}/></>:<p className="hint">暂无体检记录。没有新答复时不消耗模型回合。</p>}
      <p className="hint">体检不在对话里答复。异常作为问题信号送进问题收集群，取不到有效结果时记为未核清。</p>
      <button className="more2" onClick={()=>go('signals')}>问题收集群 · 以上记录中有 {anomalies.length} 条体检信号</button>
    </Section>
    {!short&&<Section title="近期抽查" count={health.length}><List rows={health} filter={goal} placeholder="查找目标、答复或检查者"
      text={h=>[goal(h),title(h),h.message_id,h.anomalies].join(' ')} render={h=>
        <div className="review-sample" key={h.message_id}><Row label={goal(h)} sub={title(h)}
          badge={<Icon name="chat"/>} onClick={()=>chat({goal_id:h.goal_id,message_id:h.message_id})}/>
          <Examination rows={[h]}/></div>}/></Section>}
  </>
}

export function Members() {
  const {view,profile,go,open}=useWorkspace()
  const {file,error}=useFile('')
  const members=view.members.filter(m=>m.status!=='已停用')
  const {model,effort,provider}=view.model
  const grant=view.default_grant
  const goals=view.goals.filter(g=>!['已终止','已完成'].includes(g.status))
  return <>
    <Head icon="hub" solid title="核心群" sub={members.length+' 名成员 · '+members.filter(m=>m.status==='工作中').length+' 人在工作 · 由'+profile.name+'设立'}/>
    <Section title="成员" id="s-members"><MemberGrid/></Section>
    <Section title="分管与进度" id="s-assign">
      <List rows={goals} filter={g=>g.coordinator||'未分管'} empty="暂无分管的目标" render={(g,i)=>{
        const state=view.goal_state?.overview.find(a=>a.id===g.id)
        const status=goalStatus(g,view)
        return <Row key={g.id} label={g.name} icon={g.id==='e0-self'?'e0':'frame'} c={goalColor(g.id)}
          wrap sub={state?['分管 '+state.coordinator,'在办 '+state.active,'待决 '+state.pending,
            state.next_due&&'最早承诺 '+stamp(state.next_due)].filter(Boolean).join(' · '):g.coordinator}
          badge={<span className={'chip '+(/等|暂|未/.test(status)?'wait':'acc')}>{status}</span>} onClick={()=>go('goal',g.id)}/>
      }}/>
      <p className="hint">负载增大时，为目标增设协调者和配对检查者，分管可以调整。始终只有一个核心群。</p>
    </Section>
    <Section title="客户端、模型与思考深度" id="s-model">
      <div className="kv"><span>客户端</span><b className="client"><ClientMark id={provider} size={14}/>{clientName(provider)}</b><span>模型</span>
        <button className="lk mono" onClick={()=>open('usage',model?provider+'|'+model:'')}>{model||'自动选型'}</button>
        <span>{effort==='persistent'?'工作方式':'思考深度'}</span><b>{effortLabel(effort)||'默认'} <span className="idf">{effort}</span></b></div>
      <div className="acts"><button className="btn" onClick={()=>open('model')}>调整</button>
        <small>群内成员共用，从下一项工作开始生效；已经开始的工作不受影响</small></div></Section>
    <Section title="总对话的默认授权" right={<button className="r" onClick={()=>go('grant','')}>调整</button>}>
      <Check ok={grant.network}>联网</Check><Check ok={!!grant.roots.length}>额外可写目录 · {grant.roots.join('、')||'无'}</Check>
      <Check ok={grant.overage}>付费超额</Check></Section>
    <Section title="群配置" id="s-config"><div className="row"><Tile icon="doc" size="sm"/>
      <Grow label={'GROUP.md'+(file?.rev?' · 修订 '+file.rev.slice(0,8):'')} sub="角色、能力、职责、规范"/>
      <button className="ghost vis" onClick={()=>open('config')}>编辑</button></div><Feedback error={error}/></Section>
    <FollowShort/><Health short/><Work/><Changes type="all"/>
  </>
}

export function MemberCard() {
  const {view,route,go,open,chat}=useWorkspace()
  const id=route.item??''
  const member=view.members.find(m=>m.id===id)
  const {file,error}=useFile(id)
  if(!member)return <p className="hint">未找到该成员。</p>
  const sections=parts(file?.text??'')
  const target=view.members.find(m=>m.id===member.target)
  const last=view.collaboration?.runs.find(r=>r.member_id===id&&r.model)
  const sessions=view.collaboration?.sessions.filter(s=>s.member_id===id)??[]
  const current=view.tasks.find(t=>t.member_id===id&&actions.has(t.status))
  return <>
    <Head c={member.role==='ch'?color.orange:color.blue} icon={roleIcon[member.role]} title={<>{roles[member.role]} <span className="idf">{id}</span></>}
      sub={<><button className="lk" onClick={()=>go('members')}>核心群</button> · {current?.progress||member.status}</>}/>
    <Section title="角色">
      <p className="quote">{sections?.[0].value||member.name}</p>
      <div className="tags">{sections?.slice(1).map(s=><span key={s.title} className="chip" title={s.value}>
        {s.title} {s.value.split('\n').filter(l=>l.trim()).length}</span>)}
        <button className="chip acc" onClick={()=>open('config',id)}>编辑 AGENT.md</button></div>
      <Feedback error={error}/>
    </Section>
    {target&&<Section title="跟进对象"><Row icon={roleIcon[target.role]} label={roles[target.role]+' '+target.id}
      sub="计划和完成声明会自动送到这里" onClick={()=>go('member',undefined,target.id)}/></Section>}
    <Section title="运行">
      <div className="kv"><span>登记成员</span><b>{id}</b><span>实际运行</span>
        <span>{last?[clientName(last.provider),last.model,last.effort?effortLabel(last.effort):'思考深度未上报'].join(' · '):'还没有运行记录'}</span>
        <span>临时子代理</span><span>未上报</span></div>
      <div className="uh">会话 · 每个目标一个，总对话另用一个</div>
      <List rows={sessions} filter={s=>clientName(s.provider)} empty="还没有会话" render={s=>
        <Row key={s.provider+':'+s.goal_id} label={view.goals.find(g=>g.id===s.goal_id)?.name||'总对话'}
          lead={<ClientTile id={s.provider} size="sm"/>} title={s.short_id}
          sub={<>{clientName(s.provider)} · 更新于 {stamp(s.updated_at)}</>}
          badge={<span className="pct">{s.compact?'待压缩':s.capacity&&s.tokens!=null?'上下文 '+Math.round(s.tokens/s.capacity*100)+'%':'占用未上报'}</span>}
          onClick={()=>chat({goal_id:s.goal_id||''})}/>}/>
      <p className="hint">上下文用到 90% 时，会在下次继续前自动压缩，原话和决定仍可查到。</p>
    </Section>
    <Work id={id}/><Changes type="member" id={id}/>
  </>
}
