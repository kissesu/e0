import { useEffect,useState } from 'react'
import type { Ability, AbilityStep, Claim } from '../monitor-api'
import type { ResearchLink } from '../research-api'
import { memberSuffix,stamp,time } from './common'
import { Icon } from './icons'
import { jumpColor, Head,List,Row,Section,color } from './kit'
import { groupHue, Badge,Discuss,EventLink,GoalScope,TaskLink } from './net-parts'
import { goalName,groupName as titleOf,short,useObserver,useQuery } from './observation'
import { Story } from './story'
import { Changes } from './timeline'

const groupName = (id: string) => id === 'core' ? '核心群' : short(id)
type EvidenceClaim = Claim & { group_id?: string; link?: ResearchLink }

export function useResearchLinks() {
  const { head, disconnected, report } = useObserver()
  const [results, setResults] = useState<ResearchLink[]>()
  useEffect(() => {
    if (typeof window.monitor.researchLinks !== 'function') { setResults([]); return }
    if (disconnected) return
    let ticket = 0
    const read = async () => {
      const id = ++ticket
      try {
        const links = await window.monitor.researchLinks()
        if (ticket === id) setResults(links)
      } catch (reason) {
        if (ticket === id) { setResults(undefined); report(reason) }
      }
    }
    void read()
    window.addEventListener('focus', read)
    return () => { ticket++; window.removeEventListener('focus', read) }
  }, [head.dataset, disconnected, report])
  return results
}

function visit({ study_id, experiment_id, page }: ResearchLink) {
  return window.monitor.openResearch({ study_id, experiment_id, page })
}

const labels: Record<AbilityStep['kind'], string> = {
  gap:'缺口', proposal:'登记', build:'构建', verify:'原例验证', adopt:'接入', share:'分享',
  read:'读取', call:'调用', disable:'禁用', retire:'弃用', restore:'恢复', effect:'对照实验',
}

type UsageGroup = { group: string; events: AbilityStep[]; calls: AbilityStep[] }
function usageGroups(events: AbilityStep[]) {
  const groups = new Map<string,UsageGroup>()
  for (const e of events) {
    if (!['call','read'].includes(e.kind)) continue
    const group = e.group_id ?? ''
    const item = groups.get(group) ?? { group, events:[], calls:[] }
    item.events.push(e)
    if (e.kind === 'call') item.calls.push(e)
    groups.set(group,item)
  }
  return [...groups.values()].sort((a,b) => Number(!a.calls.length) - Number(!b.calls.length))
}

function evidence(ability: Ability, groups: UsageGroup[], effects: AbilityStep[], links?: ResearchLink[]): EvidenceClaim[] {
  const rows: EvidenceClaim[] = [...ability.claims ?? []]
  for (const group of groups) {
    if (!group.group) continue
    const call = group.calls[0]
    rows.push({ group_id:group.group, title:groupName(group.group) + ' 使用过 ' + short(ability.id),
      status:call ? '有据' : '未知', event_id:(call ?? group.events[0]).event_id,
      text:call ? '已调用' + (call.version ? ' · 经 ' + call.version : '') : '只读过，还没有调用' })
  }
  if (links) rows.push(...links.map(link => ({ ...link, link })))
  if (!effects.length && links && !links.length) rows.push({ title:'改善了新问题上的表现', status:'未知', text:'暂无对照实验' })
  return rows
}


export function Claims({rows,empty}:{rows:EvidenceClaim[];empty:string}){
  const {report,go}=useObserver()
  return <List rows={rows} empty={empty} filter={r=>r.status} render={(r,i)=><Row key={i} wrap
    label={r.link?(r.link.page==='rounds'?'跨轮评价':'三版对照')+' · '+r.title:r.title}
    icon={r.link?'flask':'verify'} sub={r.text} title={r.link?.experiment_id||r.event_id}
    badge={<Badge state={r.status}/>} onClick={r.link?()=>visit(r.link!).catch(report):r.event_id?()=>go({page:'log',event_id:r.event_id}):undefined}/>}/>
}
function Series({a,versions}:{a:Ability;versions:Ability[]}){
  const {network,go,report}=useObserver()
  const events=a.events.toSorted((x,y)=>x.at-y.at)
  const links=useResearchLinks()?.filter(r=>r.ability_id===a.id)
  const groups=usageGroups(events)
  const calls=events.filter(r=>r.kind==='call')
  const effects=events.filter(r=>r.kind==='effect')
  const registration=events.find(r=>r.kind==='proposal')
  const gap=events.find(r=>r.kind==='gap')
  const source=events.find(r=>r.kind==='build')??registration
  const summary=[calls.length+' 次',calls.every(e=>e.group_id)&&groups.filter(g=>g.calls.length).length+' 个群',
    calls.every(e=>e.goal_id!=null)&&new Set(calls.map(e=>e.goal_id).filter(Boolean)).size+' 个目标'].filter(Boolean).join(' · ')
  const joined=events.find(r=>r.kind==='adopt')
  const independent=calls.find(r=>r.autonomous===true)
  const proved=effects.find(r=>['有据','获益有据'].includes(r.status??''))
  // 按证据连接，登记得晚不能成为此前构建的来源。读过帖子也不能证明沿着该帖子调用。
  const share=events.find(e=>e.kind==='share')
  const firstCall=calls[0]
  const adoption=events.filter(e=>e.kind==='adopt'||e.kind==='restore')
    .findLast(e=>!!firstCall&&e.at<=firstCall.at&&!!e.version&&e.version===firstCall.version)
  const via=firstCall?.post_id?events.find(e=>e.kind==='share'&&e.post_id===firstCall.post_id):adoption
  const verified=events.find(e=>e.kind==='verify')
  const story=Array.from(new Set([source,share,via,firstCall,verified,effects[0]].filter((e):e is AbilityStep=>!!e)))
    .sort((x,y)=>x.at-y.at)
  const connects=(prior:AbilityStep,next:AbilityStep)=>{
    if(prior.event_id===next.event_id||prior.at>next.at)return false
    if(next.kind==='call')return prior===via
    if(next.kind==='share')return ['build','adopt','restore'].includes(prior.kind)
    if(next.kind==='verify')return prior.kind==='build'
    if(next.kind==='adopt')return prior.kind==='verify'||prior.kind==='build'
    return false
  }
  const past=['已暂停','已弃用','保留对照'].includes(a.status)
  const show=(e:AbilityStep)=>go(e.post_id&&e.goal_id?{page:'board',post_id:e.post_id,goal_id:e.goal_id,panel:true}:
    {page:'log',event_id:e.event_id})
  return <>
    <Head icon="hex" c="#7b5cff" title={<>{a.name} <span className="idf" title={a.id}>{short(a.id)}</span></>}
      sub={<>{source?.group_id&&<button {...jumpColor(groupHue(network,source.group_id))} className="lk" onClick={()=>go({page:'groups',group_id:source.group_id,goal_id:source.goal_id})}>
        {titleOf(network,source.group_id)}</button>}{source?.kind==='build'?' 创建 · ':registration?' 登记 · ':''}{a.task_id?<TaskLink goal={a.goal_id} id={a.task_id}>来自 {short(a.task_id)}</TaskLink>:<span>{a.status}</span>}</>} extra={past&&a.task_id?<Badge state={a.status}/>:undefined}/>
    <Section title="四种状态"><div className="steps4">
      {([['已接入',joined,joined?(past?'曾为默认 · ':'能力目录 · ')+time(joined.at):'未知'],['已调用',calls[0],calls.length?calls.length+' 次':'还没有'],
        ['自主复用',independent,independent?time(independent.at):'未知'],['效果有据',proved,proved?proved.status:'未知']] as const).map(([title,e,value])=>
        <div key={title} className={e?'on':'unk'}><b>{title}</b>{e?<button onClick={()=>show(e)}>{value}</button>:value}</div>)}
    </div>{(!!a.human_calls||!independent)&&<div className="cons soft"><Icon name="dot" size={12}/>
      <span>{a.human_calls?('指定使用 '+a.human_calls+' 次。'):''}{!independent?'没有证据表明成员自主选用。':''}</span></div>}</Section>
    <Section title="版本"><List rows={versions} filter={v=>v.status} render={v=>
      <Row key={v.id} label={v.name} title={v.id} sub={short(v.id)+' · '+(v.summary||v.status)} badge={<Badge state={v.status}/>}
        onClick={v===a?undefined:()=>go({page:'abilities',ability_id:v.id,goal_id:v.goal_id})}/>}/></Section>
    <Section title="跨群传播">
      {story.length?<Story steps={story.map((e,i)=>({stage:e.kind,disconnected:i>0&&!connects(story[i-1],e),
        label:[e.kind==='build'?'来源':labels[e.kind],e.group_id&&titleOf(network,e.group_id),e.member_id&&memberSuffix(e.group_id??'',e.member_id)].filter(Boolean).join(' · '),
        icon:e.kind==='share'?'board':e.kind==='read'?'eye':e.kind==='verify'?'verify':'hex',
        c:e.kind==='share'?color.orange:e.kind==='call'?color.violet:color.teal,text:e.text,onClick:()=>show(e)}))}/>:
        <p className="hint">没有可核对的传播记录。</p>}
    </Section>
    <Changes filter={a.task_id?{task_id:a.task_id}:{goal_id:a.goal_id,category:'能力'}}/>
    <div className="acts">
      {!!links?.length&&<button className="btn" onClick={()=>visit(links[0]).catch(report)}>看对照实验 <Icon name="ext" size={13}/></button>}
      <Discuss goal={a.goal_id} ids={a.task_id?[a.task_id]:[]}/>
    </div>
    <Section title="来源与调用" id="lineage">
      {registration&&<p>登记成员 {registration.member_id?memberSuffix(registration.group_id??'',registration.member_id):'未记录'} · <EventLink id={registration.event_id}>{stamp(registration.at)}</EventLink></p>}
      {gap&&<p className="hint">缺口 · {gap.text} · {gap.event_id===registration?.event_id?'登记时记载':
        <EventLink id={gap.event_id}>{stamp(gap.at)}</EventLink>}</p>}
      <p>调用 {summary}</p>
      <List rows={groups} empty="暂无使用记录" render={g=><Row key={g.group} icon={g.calls.length?'code':'eye'} label={titleOf(network,g.group)}
        title={g.group} sub={g.calls.length?'调用 '+g.calls.length+' 次':'只读过'}
        onClick={()=>go({page:'log',event_id:(g.calls[0]??g.events[0]).event_id})}/>}/>
    </Section>
    <Section title="全部记录" count={events.length} id="ability-events">
      <List rows={events} filter={e=>labels[e.kind]} render={(e,i)=><div key={e.event_id+i} data-stage={e.kind}>
        <Row wrap label={labels[e.kind]+' · '+e.text} sub={[stamp(e.at),e.group_id,e.member_id,e.version,e.kind==='adopt'&&past?'曾为默认':e.status].filter(Boolean).join(' · ')}
          onClick={()=>show(e)}/>
        <div className="links"><EventLink id={e.event_id}/><TaskLink id={e.task_id} goal={e.goal_id}/>
          {e.post_id&&e.goal_id&&<button className="lk" onClick={()=>show(e)}>帖子 {short(e.post_id)}</button>}</div>
      </div>}/>
    </Section>
    <Section title="证据核对" id="claims"><Claims rows={evidence(a,groups,effects,links)} empty="暂无证据"/></Section>
  </>
}
export function Abilities(){
  const {location:l,network,go}=useObserver()
  const data=useQuery({kind:'abilities',goal_id:l.goal_id})
  const rows=data?.abilities??[]
  const a=l.ability_id?rows.find(r=>r.id===l.ability_id):rows[0]
  return <>
    {a?<Series a={a} versions={a.family?rows.filter(v=>v.family===a.family):[a]}/>:<Head icon="hex" title="能力" sub={data?'未找到能力记录':'正在读取'}/>}
    <GoalScope page="abilities"/>
    <Section title="能力目录" count={rows.length} id="catalog"><List rows={rows} always={rows.length>5} filter={r=>r.status} empty="暂无能力记录"
      render={r=><Row key={r.id} icon="hex" label={r.name} sub={short(r.id)+' · '+goalName(network,r.goal_id)} badge={<Badge state={r.status}/>}
        onClick={()=>go({page:'abilities',goal_id:l.goal_id,ability_id:r.id,label:r.name})}/>}/></Section>
  </>
}
