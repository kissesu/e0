import { Fragment, useEffect, useState } from 'react'
import type { Artifact, ArtifactEntry, Follow, View } from '../api'
import { type CardSection, type State, ActionButton, explain, Feedback, Id, locate, memberName, newest, pending, roles, stamp, useSubmit, useWorkspace, when } from './common'
import { Chip, Icon, type IconName } from './icons'
import { jumpColor, color, Grow, Head, List, Row, Section, Sheet, SheetBrand, Tile, Toggle } from './kit'
import {Body,plainLine,plainSummary} from './body'
import { teamLinks } from './observation'
import { Palette, recentLinks, type Destination } from './palette'
import { Story,type Step } from './story'
import { changeTitle } from './activity'
import { goalColor, goalStatus, groupCount, groupLook,roleIcon } from './canvas'
import { kinds } from './approvals'
import { problemName } from './improvement'

const labels = { answer:'答复',reminder:'到期提醒',failure:'确认失败',decision:'待决定' }
export function Notices({close}:{close:()=>void}) {
  const {view,chat}=useWorkspace()
  return <Sheet title="通知" size="mid" close={close}><SheetBrand/><h1>通知</h1>
    <List rows={newest(view.notices)} filter={n=>labels[n.kind]} empty="暂无通知" render={n=>
      <Row key={n.message_id} icon={n.kind==='failure'?'warn':'inbox'} wrap label={plainSummary(n.text)||labels[n.kind]} sub={labels[n.kind]+' · '+stamp(n.created_at)}
        onClick={()=>chat({goal_id:n.goal_id,message_id:n.message_id})}/>}/>
    <div className="sact"><button className="secondary" onClick={close}>关闭</button></div>
  </Sheet>
}

// 查看另一目标时，“授权”等详情入口遵循正在看的卡片，收件对话独立保留。
function targetGoal({route,view}:State){
  if(route.page==='members'||route.page==='member')return ''
  return ['goal','goalGroups','group','task','grant','exchange','artifacts'].includes(route.page)?route.goal_id:view.goal_id
}
const personal=(id:string)=>(w:State)=>w.go('personal','',id)
type Shortcut=[title:string,icon:IconName,enter:(w:State)=>void,hint?:string,keywords?:string]
// 团队只能请求打开这里列出的页面，不能从只读视图传入操作或业务参数。
export const workspaceLinks=(name:string,thread?:string,grantName?:string):Shortcut[]=>[
  ['实时','pulse',w=>w.go('now',''),'在做、刚交付、跟进'],
  ['待决定','inbox',w=>w.go('now','','pending'),'实时','待确认 要回答 要本人确认'],
  ['全部目标','frame',w=>w.go('goals')],
  ['新目标','plus',w=>w.open('establish')],
  ['打开对话','chat',w=>w.talk(true),thread,'总对话 核心群 切换对话'],
  ['搜索对话','search',w=>w.open('conversation'),thread],
  ['个人','user',w=>w.go('personal'),name,'个人卡 我的操作与确认'],
  ['称呼与头像','user',w=>w.open('profile'),name,'修改称呼与头像 修改头像'],
  ['设置','sliders',personal('s-settings'),name],
  ['手机访问','scan',w=>w.open('phone'),'设置','iPhone 扫码 连接手机 管理设备'],
  ['登录时启动宿主','power',personal('s-settings'),'设置','开机启动 自动启动'],
  ['Mac 通知','bell',personal('s-settings'),'设置','通知权限'],
  ['外观','image',personal('appearance'),'设置','主题 背景 深色 浅色 跟随系统 弹层配色'],
  ['模型账号','cpu',personal('s-accounts'),name,'查看账号 重新登录 重新核对 Codex Claude'],
  ['签名密钥','finger',personal('s-key'),name,'本机确认密钥 登记签名密钥 更换密钥 用恢复码登记 Touch ID'],
  ['宿主与版本','power',personal('s-host'),name,'本机 启动宿主 停止宿主 数据目录'],
  ['核心群成员','users',w=>w.go('members','',undefined,'roster'),'核心群'],
  ['分管与进度','route',w=>w.go('members','',undefined,'assign'),'核心群'],
  ['配置','sliders',w=>w.go('members','',undefined,'model'),'核心群','模型设置 客户端与模型'],
  ['规范','doc',w=>w.go('members','',undefined,'config'),'核心群'],
  ['核心群交接','merge',w=>w.go('members','',undefined,'handoffs')],
  ['变更记录','log',w=>w.go('members','',undefined,'changes'),'核心群与各目标'],
  ['规范与配置','doc',w=>w.open('config'),'GROUP.md · AGENT.md'],
  ['客户端、模型与思考深度','sliders',w=>w.open('model'),'核心群'],
  ['目标与授权','lock',w=>w.go('grant',targetGoal(w)),grantName,'调整授权 额外可写目录 运行环境 授权来源与历史'],
  ['跟进与记忆','clock',w=>w.go('follows'),'提醒、持续关注、偏好','全部跟进与记忆 新提案'],
  ['定期体检','scan',w=>w.go('health')],
  ['用量与花费','gauge',w=>w.open('usage'),undefined,'用量表 资源用量 今日花费 按模型'],
  ['决策记录','flag',w=>w.go('decisions')],
  ['交付成果','box',w=>w.go('artifacts',''),undefined,'全部成果'],
  ['问题信号','signal',w=>w.go('signals'),undefined,'问题收集群'],
  ['自我改进','e0',w=>w.go('goal','e0-self',undefined,'runs'),'改进 e0','改进内容 修复任务 已确认的改动 独立复跑'],
  ['源码目录','lock',w=>w.go('grant','e0-self'),'改进 e0','指定源码目录'],
  ['通知','inbox',w=>w.open('notices')],
  ['版本与换版','box',w=>w.go('build'),'换版详情 · 宿主与版本','怎样换版 换版许可 候选版本'],
]

const recentMessages=recentLinks<{goal_id:string;message_id:string}>()
export function Search({local,close}:{local:boolean;close:()=>void}) {
  const workspace=useWorkspace()
  const {view,chat,go,open,profile,refresh,report,desktop,route}=workspace
  const online=!desktop||desktop.status==='active'
  const [query, setQuery] = useState('')
  const [remote, setRemote] = useState<View>()
  const [error, setError] = useState('')
  const term = query.trim().toLowerCase()
  async function earlier() {
    if (!remote?.messages.length) return
    const result = await window.e0.read({
      goal_id: local ? view.goal_id : undefined,
      query: term, before: remote.messages[0].seq,
    })
    setRemote(current => current === remote && result.dataset === remote.dataset
      ? { ...result, message_count:current.message_count, messages: [...result.messages, ...current.messages] } : current)
  }
  useEffect(() => {
    setRemote(undefined)
    setError('')
    if (!term||!online) return
    let live = true
    const timer = window.setTimeout(() => {
      window.e0.read({ goal_id: local ? view.goal_id : undefined, query: term })
        .then(page => { if (live && page.dataset===view.dataset) setRemote(page) })
        .catch(err => { if (live) setError(explain(err)) })
    }, 160)
    return () => { live = false; clearTimeout(timer) }
  }, [term, local, view.goal_id, view.dataset, online])
  const rows:Destination[]=[]
  const request=useSubmit()
  const [key,reset]=useState(()=>crypto.randomUUID())
  const goalName=(id:string)=>view.goals.find(g=>g.id===id)?.name||'总对话'
  if(!local) {
    const scope=(goal:string)=>({goal,groupTitle:goalName(goal)})
    rows.push({section:'群',title:'核心群',id:'core',icon:'hub',run:()=>go('members'),hint:'常驻',keywords:'成员 配置 跟进'})
    for(const g of view.goals)rows.push({section:'目标',title:g.name,id:g.id,goal:g.id,icon:'frame',run:()=>go('goal',g.id),
      hint:goalStatus(g,view)+' · '+groupCount(g),keywords:g.goal})
    const groups=new Map(view.collaboration?.groups.map(g=>[g.id,g]))
    for(const g of groups.values()){
      const [icon,c]=groupLook(g)
      rows.push({section:'群',title:g.name,id:g.id,icon,c,run:()=>go('group',g.goal_id,g.id),
        hint:g.status==='released'?'已释放':g.status==='paused'?'已暂停':g.kind==='service'?'服务群':g.active?'在做':'空闲',
        released:g.status==='released',keywords:g.mission,...scope(g.goal_id)})
    }
    for(const m of view.members)rows.push({section:'成员',title:m.name||roles[m.role],id:m.id,icon:roleIcon[m.role],
      run:()=>go('member',undefined,m.id),hint:m.status,keywords:'核心群 '+roles[m.role]})
    for(const m of view.collaboration?.roster??[]){
      const g=groups.get(m.group_id)
      if(!g)continue
      rows.push({section:'成员',title:m.name||roles[m.role],id:m.id,icon:roleIcon[m.role],
        run:()=>go('group',g.goal_id,g.id),hint:g.name,keywords:roles[m.role]+' '+m.role,released:g.status==='released',...scope(g.goal_id)})
    }
    for(const t of [...view.tasks,...(view.collaboration?.assignments??[])])rows.push({section:'目标',kind:'task',
      title:t.title,id:t.id,icon:'route',run:()=>go('task',t.goal_id,t.id),hint:t.status,keywords:t.progress,...scope(t.goal_id)})
    for(const a of view.artifacts)rows.push({section:'交付',title:a.name,id:a.id,icon:'box',
      run:()=>go('artifacts',a.goal_id,a.id),hint:a.status,keywords:a.hash,...scope(a.goal_id)})
    for(const d of view.decisions)rows.push({section:'问题',kind:'decision',title:d.title,id:d.id,icon:'flag',
      run:()=>chat(locate(d)),hint:pending(d.status)?'待决定':d.status,keywords:d.text,...scope(d.goal_id)})
    for(const f of view.follows)rows.push({section:'目标',kind:'follow',title:f.text,id:f.id,icon:f.kind==='watch'?'eye':'clock',
      run:()=>go('follows',f.goal_id,f.id),hint:f.status,...scope(f.goal_id)})
    for(const p of view.approval?.pending??[])rows.push({section:'问题',kind:'review',title:p.reason,id:p.id,
      icon:'finger',run:()=>open('review',p.id),hint:kinds[p.kind]})
    for(const p of view.improvement?.problems??[])rows.push({section:'问题',title:problemName(p.code),id:p.id,icon:'signal',
      run:()=>go('issue','e0-self',p.id),hint:p.reproduce,keywords:p.code,...scope('e0-self')})
    const visit=(title:string,icon:IconName,run:()=>void,hint?:string,keywords?:string)=>rows.push({section:'前往',title,icon,run,hint,keywords})
    const target=targetGoal(workspace)
    for(const [title,icon,enter,hint,keywords] of workspaceLinks(profile.name,goalName(view.goal_id),goalName(target)))
      visit(title,icon,()=>enter(workspace),hint,keywords)
    for(const [title,icon,,keywords] of teamLinks)
      visit(title,icon,()=>window.e0.openMonitor({entry:title}).catch(report),'团队',keywords)
    visit('版本记录与成果','layers',()=>window.e0.openMonitor({page:'versions'}).catch(report),'团队')
    visit('团队','net',()=>window.e0.openMonitor({page:'network'}).catch(report),'群与成员','成员列表')
    visit('能力','hex',()=>window.e0.openMonitor({page:'abilities'}).catch(report),'团队','能力目录 真实调用记录')
    visit('消息板','board',()=>window.e0.openMonitor({page:'board'}).catch(report),'团队','工作帖 待接手 主帖 回复与更正')
    visit('研究','flask',()=>window.e0.openResearch({}).catch(report),'实验与对照','研究区 领域迁移 全部研究')
    const goal=view.goals.find(g=>g.id===target)??view.goals.find(g=>g.status==='推进中')??view.goals[0]
    if(goal){
      const section=(key:CardSection)=>()=>go('goal',goal.id,undefined,key)
      visit('任务','route',section('tasks'),goal.name,'任务列表 当前任务')
      visit('目标 v'+goal.goal_rev,'target',section('goal'),goal.name,'目标版本 版本记录')
      visit('成果','box',section('outputs'),goal.name)
      visit('来龙去脉','lineage',section('story'),goal.name)
      visit('团队的理解','note',section('understanding'),goal.name)
      visit('目标下的群','users',()=>go('goalGroups',goal.id),goal.name,'工作群 释放记录')
      visit('承诺','clock',section('commitments'),goal.name)
      visit('偏好','flag',section('preferences'),goal.name)
      visit('目标变更','log',section('changes'),goal.name,'变更记录')
    }
    const groupName=(id:string)=>id==='core'?'核心群':groups.get(id)?.name||'群'
    for(const {source,target} of view.collaboration?.links??[]){
      const group=groups.get(source)??groups.get(target)
      if(group)visit('群间交流 · '+groupName(source)+' ⇄ '+groupName(target),'swap',
        ()=>go('exchange',group.goal_id,JSON.stringify([source,target])),goalName(group.goal_id),'群间往来 群间消息')
    }
    for(const group of groups.values()){
      const section=(key:CardSection)=>()=>go('group',group.goal_id,group.id,key)
      const current=route.page==='group'&&route.item===group.id
      if(group.status==='released'){
        visit('释放记录 · '+group.name,'archive',section('release'),goalName(group.goal_id))
        if(!current)continue
      }
      visit('群内交流 · '+group.name,'chat',section('discussion'))
      visit('使命 · '+group.name,'flag',section('mission'))
      if(current){
        visit('群成员','users',section('roster'),group.name)
        visit('群变更','log',section('changes'),group.name)
        if(group.kind!=='service'){
          visit('群配置','sliders',section('model'),group.name)
          visit('群任务','route',section('tasks'),group.name)
        }
      }
    }
    for(const v of view.collaboration?.changes??[])rows.push({section:'对话',kind:'变更',goal:v.goal_id,groupTitle:goalName(v.goal_id),title:changeTitle(v),id:v.id,
      icon:'note',keywords:v.kind,hint:when(v.at),
      run:()=>window.e0.openMonitor({event_id:v.id}).catch(report)})
  }
  const addMessage=recentMessages(rows,view.dataset,!term,chat,local?view.goal_id:undefined)
  for(const m of (remote??view).messages.toReversed()) {
    if(local&&m.goal_id!==view.goal_id)continue
    const text=[m.text,...m.media?.map(f=>f.name)??[],...m.references?.length?m.references:[m.reference],...m.receipts??[]].filter(Boolean).join(' · ')
    addMessage({section:'对话',title:plainLine(m.text)||m.media?.[0]?.name||'对话记录',id:m.id,icon:'chat',
      keywords:text,goal:m.goal_id,groupTitle:goalName(m.goal_id),hint:stamp(m.created_at)},
      {goal_id:m.goal_id,message_id:m.id})
  }
  const remaining=(remote?.message_count??0)-new Set(remote?.messages.map(m=>m.id)).size
  return <Palette dataset={view.dataset} local={local} rows={rows} query={query} search={s=>{setQuery(s);reset(crypto.randomUUID());request.setError('')}} close={close}
    placeholder={local?'搜索对话':'搜索或前往'} error={error||request.error}
    pages={{对话:{remaining,next:remote?.has_more?[{label:'查看更早的消息',disabled:request.busy,load:()=>void request.run(earlier)}]:[]}}}
    empty={local&&!term?<div className="hint">尚无最近打开的消息</div>:term&&online&&!remote&&!error?<div className="hint">正在查找对话</div>:<div className="hint"><div>没有找到</div>
      {term&&online&&<button className="btn" disabled={request.busy} onClick={()=>request.run(async()=>{
        const goal_id=local?view.goal_id:''
        const sent=await window.e0.send({request_id:key,goal_id,text:query,media:[]})
        chat({goal_id,message_id:sent.message_id});refresh().catch(report)
      })}>发给核心群</button>}</div>}/>
}

export function Decisions(){
  const {view,chat}=useWorkspace()
  const rows=newest(view.decisions.filter(d=>d.kind!=='idea'))
  return <>
    <Head icon="flag" title="决策记录" sub={rows.filter(d=>pending(d.status)).length+' 项待决定'}/>
    <Section title="提议与问题" count={rows.length}>
      <List rows={rows} always size={8} filter={d=>pending(d.status)?'待决定':d.status} placeholder="查找问题、依据或回答" render={d=>
        <Row key={d.id} label={plainLine(d.title)||'提议与问题'} wrap sub={[plainSummary(d.text),plainSummary(d.answer||''),stamp(d.created_at)].filter(Boolean).join(' · ')}
          badge={<Chip state={d.status}/>} onClick={()=>chat(locate(d))}/>}/>
    </Section>
  </>
}

const entries = {
  'result.submitted': '提交成果', 'result.correction': '纠正判断',
  'repair.submitted': '提交修复', 'verification.submitted': '独立复核', 'verification.unavailable': '复核未开始',
}
const cause: Record<string, string> = {
  understanding: '理解偏差', plan: '计划不当', implementation: '执行缺陷',
  environment: '环境差异', evaluation: '评价方法有误',
}
const category: Record<string, string> = {
  team_error: '团队误判', clarification: '需求澄清', new_requirement: '新需求',
}
const receiptKinds = {
  commandExecution: '运行命令', fileChange: '文件差异', webSearch: '网络搜索', mcpToolCall: 'MCP 调用',
}

function Evidence({ entry: e }: { entry: ArtifactEntry }) {
  const { view, chat } = useWorkspace()
  const label = e.kind === 'verification.submitted' && e.correction ? '独立复测' : entries[e.kind]
  const status = e.kind === 'verification.unavailable' ? '证据不足'
    : e.stale ? '旧版本' : e.verdict === 'supported' ? '已验证'
    : e.verdict === 'contradicted' ? '需要修正' : e.verdict ? '证据不足' : ''
  const fields = [
    ['分类', category[e.category ?? '']], ['判断', e.text], ['依据', e.evidence],
    ['原因', e.reason || cause[e.cause_type ?? '']], ['定位', e.diagnosis], ['原失败条件', e.failure_case],
    ['回归条件', e.regression_case], ['方法', e.method], ['预期', e.expected], ['实测', e.observed],
    ['原例复测', e.failure_observed], ['回归复测', e.regression_observed], ['范围', e.scope], ['缺口', e.gaps],
  ]
  return <section className="artifact-event">
    <div className="artifact-line">
      <b>{label}</b>{status && <Chip state={status} small/>}
      <span>{memberName(view.members, e.member_id)}</span>
      <time>{stamp(e.created_at)}</time>
    </div>
    <div className="artifact-line">
      {!!e.goal_rev && <span>目标第 {e.goal_rev} 版</span>}
      {!!e.rev && <span>任务第 {e.rev} 版</span>}
      {e.trigger && e.trigger_goal_id != null &&
        <button className="lnk" onClick={() => chat({ goal_id: e.trigger_goal_id!, message_id: e.trigger })}>
          在对话中查看<Icon name="right" size={12}/>
        </button>}
    </div>
    <details className="body-details"><summary>详情</summary>
      <div>记录 <Id>{e.id}</Id></div>
      {e.result&&<div>成果 <Id>{e.result}</Id></div>}
      {e.attempt_id&&<div>尝试 <Id>{e.attempt_id}</Id></div>}
      {e.corrects&&<div>原结论 <Id>{e.corrects}</Id></div>}
    </details>
    {fields.map(([key, value]) => value && <div key={key} className="artifact-field">
      <span>{key}</span><div><Body text={value} lines={3}/></div>
    </div>)}
    {e.receipts?.map(receipt => <details key={receipt.id} className="artifact-action">
      <summary>{receiptKinds[receipt.kind]}{' '}
        {[receipt.rejected && '确认失败', receipt.failure_case && '原例复测', receipt.regression_case && '回归复测',
          receipt.exit_code != null && '退出码 ' + receipt.exit_code].filter(Boolean).join(' · ')}
      </summary>
      <div className="artifact-field"><span>回执</span><Id>{receipt.id}</Id></div>
      {receipt.action_id && <div className="artifact-field"><span>动作</span><p>{receipt.action_id}</p></div>}
      {receipt.directory && <div className="artifact-field"><span>目录</span><p>{receipt.directory}</p></div>}
      {receipt.input && <pre>{receipt.input}</pre>}
      {receipt.output && <pre>{receipt.output}</pre>}
    </details>)}
  </section>
}

function ArtifactDetails({ artifact: a, select }: {
  artifact: Artifact; select: (id?: string) => void
}) {
  const { view, chat,go,report } = useWorkspace()
  const [trace, setTrace] = useState<ArtifactEntry[]>()
  const [error, setError] = useState('')
  const open = useSubmit()
  const task = view.tasks.find(t => t.id === a.task_id)
  const previous = trace?.find(e => e.previous_artifact)?.previous_artifact || a.supersedes
  const prior = view.artifacts.find(artifact => artifact.id === previous && artifact.goal_id === a.goal_id)
  const next = view.artifacts.filter(artifact => artifact.supersedes === a.id && artifact.goal_id === a.goal_id)
  useEffect(() => {
    let live = true
    window.e0.read({ goal_id: a.goal_id, artifact_id: a.id }).then(snapshot => {
      if (!live || snapshot.dataset !== view.dataset) return
      setTrace(snapshot.artifacts.find(item => item.id === a.id)?.trace ?? [])
      setError('')
    }).catch(err => { if (live) setError(explain(err)) })
    return () => { live = false }
  }, [a.id, a.goal_id, a.status, a.evidence, view.dataset, task?.updated_at])
  const goal=view.goals.find(g=>g.id===a.goal_id)
  const goalName=plainLine(goal?.name||'')||'目标'
  const name=plainLine(a.name)||'交付成果'
  const review=trace?.findLast(e=>e.kind==='verification.submitted'&&!e.stale)
  const attempt=trace?.find(e=>e.attempt_id)
  const steps:Step[]=[]
  if(goal)steps.push({icon:'target',label:'目标版本',text:attempt?.goal_rev?'v'+attempt.goal_rev+' · '+goalName:goalName,
    onClick:()=>go('goal',a.goal_id)})
  if(a.task_id)steps.push({icon:'route',c:color.teal,label:'任务',text:plainLine(task?.title||'')||'查看关联任务',onClick:()=>go('task',a.goal_id,a.task_id)})
  if(attempt)steps.push({icon:'loop',c:color.teal,label:'尝试',text:entries[attempt.kind]+' · '+stamp(attempt.created_at),onClick:()=>window.e0.openMonitor({event_id:attempt.id}).catch(report)})
  const receipts=trace?.flatMap(e=>e.receipts??[])
  if(receipts?.length)steps.push({icon:'pulse',c:'#5f84c4',label:'执行记录',text:receipts.length+' 条',
    onClick:()=>window.e0.openMonitor({event_id:receipts[0].id}).catch(report)})
  steps.push({icon:'doc',c:color.green,label:'成果版本',text:name+' · '+a.status})
  if(review)steps.push({icon:'verify',c:color.orange,label:'验证结果',text:plainLine(review.observed||review.evidence||'')||'未上报',
    onClick:()=>window.e0.openMonitor({event_id:review.id}).catch(report)})
  return <>
    <Head title={name} icon="doc" c={color.green} sub={<>{goal&&<button {...jumpColor(goalColor(goal.id))} className="lk" onClick={()=>go('goal',a.goal_id)}>{goalName}</button>}
      {a.member_id&&' · '+memberName(view.members,a.member_id)} · {stamp(a.created_at)}</>}/>
    <Section title="版本">
      <Row icon="doc" label={name} badge={<Chip state={a.status}/>}/>
      {prior&&<Row label={'上一版 · '+(plainLine(prior.name)||'交付成果')} sub={stamp(prior.created_at)} badge={<Chip state={prior.status}/>} onClick={()=>select(prior.id)}/>}
      {next.map(item=><Row key={item.id} label={'下一版 · '+(plainLine(item.name)||'交付成果')} sub={stamp(item.created_at)} badge={<Chip state={item.status}/>} onClick={()=>select(item.id)}/>)}
      <details className="body-details"><summary>详情</summary>
        <div>成果 <Id>{a.id}</Id></div>
        {a.task_id&&<div>任务 <Id>{a.task_id}</Id></div>}
        {a.hash&&<div>摘要 <Id>{a.hash}</Id></div>}
        {prior&&<div>上一版 <Id>{prior.id}</Id></div>}
        {next.map(item=><div key={item.id}>下一版 <Id>{item.id}</Id></div>)}
      </details>
    </Section>
    <Section title="复核依据">
      {review?<div className="kv">{[['方法',review.method],['预期',review.expected],['实测',review.observed],['缺口',review.gaps]].map(([k,v])=>
        <Fragment key={k}><span>{k}</span><div><Body text={v||'未上报'} lines={3}/></div></Fragment>)}</div>:<div className="quote"><Body text={a.evidence||(trace?'暂无核对记录':'正在读取')} lines={3}/></div>}
      <Feedback error={error}/>
    </Section>
    <Section title="证据链" id="s-chain"><Story steps={steps}/></Section>
    <div className="acts">
      {a.file&&<button className="btn" disabled={open.busy} onClick={()=>open.run(()=>window.e0.openArtifact(a.id))}>打开原件</button>}
      <button className="ghost vis" onClick={()=>chat({goal_id:a.goal_id,references:[a.id]})}>在对话里提</button>
      {a.message_id&&a.message_id!==task?.message_id&&<button className="ghost vis" onClick={()=>chat(locate(a))}>查看交付消息</button>}
      {task?.message_id&&<button className="ghost vis" onClick={()=>chat(locate(task))}>查看原消息</button>}
      <button className="ghost vis" onClick={()=>window.e0.openMonitor({goal_id:a.goal_id,task_id:a.task_id}).catch(report)}>追证据 <Icon name="ext" size={12}/></button>
    </div>
    <Feedback error={open.error}/>
    {!!trace?.length&&<Section title="核对记录" count={trace.length}><List rows={trace} filter={e=>entries[e.kind]}
      render={entry=><Evidence key={entry.id} entry={entry}/>}/></Section>}
  </>
}

export function Artifacts(){
  const {view,go,route}=useWorkspace()
  const current=view.artifacts.find(a=>a.id===route.item)
  const records=newest(view.artifacts)
  if(current)return <ArtifactDetails key={current.id} artifact={current} select={id=>go('artifacts',current.goal_id,id)}/>
  const tasks=new Map(view.tasks.map(t=>[t.id,t.title]))
  return <>
    <Head icon="box" title="交付成果" sub="版本、独立复核与原始证据"/>
    <Section title="成果" count={records.length}>
      <List rows={records} always filter={a=>a.status} text={a=>[JSON.stringify(a),tasks.get(a.task_id)].join(' ')} placeholder="查找成果名、任务或摘要" render={a=>
        <Row key={a.id} icon="doc" label={plainLine(a.name)||'交付成果'} sub={[plainLine(a.evidence||''),plainLine(tasks.get(a.task_id)||''),stamp(a.created_at)].filter(Boolean).join(' · ')}
          wrap badge={<Chip state={a.status}/>} onClick={()=>go('artifacts',a.goal_id,a.id)}/>}/>
    </Section>
  </>
}

function FollowRow({entry:f,selected}:{entry:Follow;selected:boolean}){
  const {view,control,go}=useWorkspace()
  const paused=f.status==='已暂停'||f.status==='确认失败'
  const goal=view.goals.find(g=>g.id===f.goal_id)
  const held=f.kind!=='preference'&&view.follows_paused&&f.status==='有效'
  const off=paused||held||f.status==='已撤销'
  const info=[held?'全部暂停中':f.status!=='有效'?f.status:'',f.repeat,
    f.due_at?'下次 '+stamp(f.due_at):'',f.path,f.checked_at?'基线 '+stamp(f.checked_at)+' 已核对':''].filter(Boolean)
  return <div id={'item-'+f.id} className={'row follow-row'+(off?' off':'')+(selected?' on':'')}>
    <Tile icon={f.kind==='reminder'?'clock':f.kind==='watch'?'eye':'note'} size="sm"/>
    <Grow label={plainSummary(f.text)||'跟进'} sub={<>{goal&&<button {...jumpColor(goalColor(goal.id))} className="lk" onClick={()=>go('goal',goal.id)}>{plainLine(goal.name)} · </button>}
      {info.join(' · ')||'长期有效'}{f.error&&<span role="alert" className="feedback">{plainSummary(f.error)}</span>}</>} wrap/>
    {f.status!=='已撤销'&&<>
      <ActionButton className="ghost" action={()=>control({id:f.id,rev:f.rev,action:paused?'follow.resume':'follow.pause'})}>
        {paused?f.status==='确认失败'?'恢复复核':'恢复':'暂停'}</ActionButton>
      <ActionButton className="ghost danger" action={()=>control({id:f.id,rev:f.rev,action:'follow.revoke'})}>撤销</ActionButton></>}
  </div>
}

export function Follows(){
  const {route,profile,view,control}=useWorkspace()
  const {busy,run,error}=useSubmit()
  const paused=view.follows_paused
  const sections=[['reminder','提醒'],['watch','持续关注'],['preference','偏好']]
  useEffect(()=>{if(route.item)document.getElementById('item-'+route.item)?.scrollIntoView({block:'center'})},[route])
  return <>
    <Head icon="clock" title="跟进与记忆" sub="提醒、持续关注和偏好 · 核心群负责"/>
    <Section title="暂停全部跟进">
      <div className="row"><Grow label={paused?'已暂停':'正常跟进'} sub="暂停提醒和持续关注，保留已有记录和偏好" wrap/>
        <Toggle on={paused} label="暂停全部跟进" locked={busy} change={()=>run(()=>control({id:'',action:paused?'follow.resume':'follow.pause'}))}/></div>
      <Feedback error={error}/></Section>
    {sections.map(([kind,title])=>{
      const rows=view.follows.filter(f=>f.kind===kind).sort((a,b)=>Number(b.id===route.item)-Number(a.id===route.item))
      return <Section key={kind} title={title} count={rows.length}>
        <List rows={rows} filter={f=>f.status} placeholder={'查找'+title} empty={'暂无'+title}
          render={f=><FollowRow key={f.id} entry={f} selected={f.id===route.item}/>}/>
        {kind==='watch'&&<p className="hint">内容没变化时不发起模型请求。有变化时带着关注的问题复核，有关联才回信。</p>}
      </Section>
    })}
    <p className="hint">提醒到期、新发现、失败和需要{profile.name}决定的问题，都会回到原来的对话。</p>
  </>
}
