import { useState } from 'react'
import type { Decision, Grant, Intent, Goal, View } from '../api'
import { ActionButton, Confirm, Feedback, isPast, locate, pending, roles, stamp, useSubmit, useWorkspace, when } from './common'
import { Icon } from './icons'
import { environments, runtimeNames } from './runtimes'
import { jumpColor, color, Head, List, Row, Section, Sheet, SheetBrand, Tile, Toggle, vars } from './kit'
import { goalColor, goalStatus } from './canvas'
import { ChangeEntry, Changes, stageName } from './activity'
import { Body, plainLine } from './body'
import { CardList, Details, Entry } from './cards'
import { problemName } from './improvement'
import { GoalStory, TaskList, defaultWorkspaces, workFor } from './work'

const kinds: Record<Intent, string> = { idea: '一个想法', question: '一个问题', work: '正在做的事' }

function RuntimeOptions({grant,locked,update}: {grant:Grant;locked:boolean;update:(next:Grant)=>void}) {
  const runtimes=grant.runtimes??{ios_simulator:false,docker:false}
  return <Section title="运行环境" id="s-runtimes">
    {environments.map(({id,name,detail})=>{
      const on=runtimes[id]
      return <Row key={id} label={name} sub={detail} wrap
        badge={<Toggle label={name} on={on} locked={locked}
          change={()=>update({roots:grant.roots,runtimes:{...runtimes,[id]:!on}})}/>}/>
    })}
  </Section>
}

export function ScopeEditor({ goal: selected, proposal, close }: {
  goal?: Goal; proposal?: Decision; close: () => void
}) {
  const { view, control } = useWorkspace()
  const { busy, run, error, setError } = useSubmit()
  const [grant, setGrant] = useState(proposal?.grant ?? selected?.grant ?? view.default_grant)
  const [goal, setGoal] = useState(proposal?.goal)
  const [rev] = useState(proposal?.rev ?? selected?.rev ?? view.default_rev)
  const hasGrant = !proposal || !!proposal.grant
  const submit = () => run(async () => {
    if (proposal) {
      await control({ id: proposal.id, rev, action: 'approve', goal, grant: hasGrant ? grant : undefined })
    } else {
      await control({ id: selected?.id ?? '', rev, action: 'grant', grant })
    }
    close()
  })
  async function choose() {
    try {
      const path = await window.e0.chooseDirectory()
      if (path) setGrant(g => ({ ...g, roots: [...new Set([...g.roots, path])] }))
    } catch (err) { setError((err as Error).message) }
  }
  return <Sheet title={proposal?'修改范围':'调整授权'} close={close} size="mid" lock={busy}>
    <SheetBrand extra={selected?.name||'核心群'}/>
    <h1>{proposal?'修改范围':selected?'调整授权':'总对话的默认授权'}</h1>
    {goal!==undefined&&<label className="fld">目标<textarea className="inp" aria-label="目标" rows={3}
      value={goal} onChange={e=>setGoal(e.target.value)}/></label>}
    {hasGrant&&<>
      <Section title="额外可写目录">
        {grant.roots.map(path=><div key={path} className="dir"><Icon name="folder"/><span className="p" title={path}>{path}</span>
          <button aria-label={'移除 '+path} className="ghost" onClick={()=>setGrant({...grant,roots:grant.roots.filter(r=>r!==path)})}>移除</button></div>)}
        {selected?.id!=='e0-self'&&<button className="btn" onClick={choose}><Icon name="plus" size={14}/>添加目录</button>}</Section>
      {selected&&<RuntimeOptions grant={grant} locked={busy} update={setGrant}/>}
      <p className="hint">收窄立即生效，放宽需要在本机确认。</p>
    </>}
    <Feedback error={error}/>
    <div className="sact"><button className="secondary" onClick={close} disabled={busy}>取消</button>
      <button className={proposal?'primary ok':'primary'} onClick={submit} disabled={busy||goal!==undefined&&!goal.trim()}>{proposal?'批准':'保存'}</button></div>
  </Sheet>
}

export interface LinkTarget {
  id: string
  goal_id: string
  title: string
  kind: string
}

export function linkTargets(view: View, all = false): LinkTarget[] {
  return [
    ...view.goals.map(p => ({ id: p.id, goal_id: p.id, title: p.name, kind: '目标' })),
    ...view.tasks.map(t => ({ ...t, kind: '任务' })),
    ...all ? [] : [
      ...(view.collaboration?.assignments??[]).map(t=>({...t,kind:'任务'})),
      ...(view.collaboration?.groups??[]).map(g=>({id:g.id,goal_id:g.goal_id,title:g.name,kind:'群'})),
      ...view.members.map(m=>({id:m.id,goal_id:view.goal_id,title:roles[m.role],kind:'成员'})),
      ...(view.approval?.pending??[]).map(p=>({id:p.id,goal_id:p.goal_id||'',title:p.reason,kind:'提议'})),
      ...view.artifacts.map(a => ({ ...a, title: a.name, kind: '成果' })),
      ...view.decisions.map(d => ({ ...d, kind: '决定' })),
      ...view.messages.flatMap(m => m.receipts?.map(id => ({
        id, goal_id: m.goal_id, title: m.text, kind: '回执',
      })) ?? []),
    ],
  ]
}

export function LinkPicker({ all, scoped, choose, close }: {
  all?: boolean; scoped?: boolean; choose: (link: LinkTarget) => void; close: () => void
}) {
  const { view } = useWorkspace()
  const archived=all?new Set(view.goals.filter(isPast).map(g=>g.id)):undefined
  const rows=linkTargets(view,all).filter(link=>!archived?.has(link.goal_id)&&(!scoped||link.goal_id===view.goal_id))
  const title=all?'关联目标或任务':'引用对象'
  return <Sheet title={title} close={close} size="mid">
    <SheetBrand/><h1>{title}</h1>
    <List rows={rows} always filter={link=>link.kind} placeholder="搜索对象或 ID" render={link=>
      <div key={link.kind+link.id}><Row icon="link" label={plainLine(link.title)||link.kind} sub={link.kind}
        onClick={()=>{choose(link);close()}}/><Details values={{编号:link.id}}/></div>}/>
    <div className="sact"><button className="secondary" onClick={close}>取消</button></div>
  </Sheet>
}

export function Start({close}:{close:()=>void}) {
  const { view, chat, refresh, report } = useWorkspace()
  const [intent, setIntent] = useState<Intent>('question')
  const [text, setText] = useState('')
  const [target, setTarget] = useState<LinkTarget>()
  const [dialog, setDialog] = useState<'scope' | 'target'>()
  const [request, setRequest] = useState(() => crypto.randomUUID())
  const { run, busy, error } = useSubmit()
  const resetId = () => setRequest(crypto.randomUUID())
  const submit = () => run(async () => {
    const goal_id = target?.goal_id ?? ''
    const result = await window.e0.send({
      request_id: request, goal_id, text, media: [], intent,
      reference: target?.id,
    })
    chat({ goal_id, message_id: result.message_id })
    refresh().catch(report)
  })
  const goal = view.goals.find(p => p.id === target?.goal_id)
  return <Sheet title="开始一件事" close={close} size="mid" lock={busy}>
    <SheetBrand extra="总对话"/><h1>开始一件事</h1>
    <p className="lead">想法、问题或正在做的事都可以直接发给核心群。等工作需要持续推进时，由核心群建立目标。</p>
    <div className="seg l">{(Object.keys(kinds) as Intent[]).map(k=>
      <button key={k} className={k===intent?'on':''} aria-pressed={k===intent} disabled={busy}
        onClick={()=>{setIntent(k);resetId()}}>{kinds[k]}</button>)}</div>
    <textarea className="inp" data-focus aria-label="开始一件事" rows={4} disabled={busy}
      value={text} onChange={e=>{setText(e.target.value);resetId()}}/>
    <div className="acts"><button className="btn" onClick={()=>setDialog('scope')} disabled={busy}>
      <Icon name="lock" size={14}/>{goal?plainLine(goal.name)||'目标':'核心群默认'}授权</button>
      <button className="btn" onClick={()=>setDialog('target')} disabled={busy}><Icon name="link" size={14}/>{target?plainLine(target.title):'关联目标或任务'}</button>
      {isPast(goal)&&<span className="hint">关联的目标已结束，请取消关联。</span>}
      {target&&<button className="ghost vis" onClick={()=>{setTarget(undefined);resetId()}}>取消关联</button>}</div>
    <Feedback error={error}/>
    <div className="sact"><button className="secondary" onClick={close} disabled={busy}>取消</button>
      <button className="primary" onClick={submit} disabled={busy||isPast(goal)||!text.trim()}>交给核心群</button></div>
    {dialog==='scope'&&<ScopeEditor goal={goal} close={()=>setDialog(undefined)}/>}
    {dialog==='target'&&<LinkPicker all choose={link=>{setTarget(link);resetId()}} close={()=>setDialog(undefined)}/>}
  </Sheet>
}

export function Goals() {
  const {view,go,report}=useWorkspace()
  return <>
    <Head title="全部目标" sub={'共 '+view.goals.length+' 个'} icon="frame"/>
    <div className="sec">
      <List incremental remember="goals" rows={view.goals} filter={g=>goalStatus(g,view)} text={g=>[g.name,g.id,g.goal,g.progress].join(' ')}
        always placeholder="查找目标" render={(g,i)=><div className="row goal-option" key={g.id}>
          <Tile icon={g.id==='e0-self'?'e0':'frame'} size="sm" c={goalColor(g.id)}/>
          <div className="grow">
            <button {...jumpColor(goalColor(g.id))} onClick={()=>go('goal',g.id)} title={plainLine(g.name)}><b>{plainLine(g.name)}</b></button>
            <small title={plainLine(g.progress||g.goal||'')}>{plainLine(g.progress||g.goal||'')||when(g.updated_at)}</small>
            <small><button className="lk" title="在观测区查看群与成员" onClick={()=>window.e0.openMonitor({page:'groups',goal_id:g.id}).catch(report)}>
              {g.group_count} 群 · {g.member_count} 人 <Icon name="ext" size={11}/></button></small>
            {g.build&&<details className="body-details"><summary>详情</summary>上次运行 <span className="mono" title={g.build}>{g.build}</span></details>}
          </div>
          <span className={'chip '+tone(goalStatus(g,view))}>{goalStatus(g,view)}</span>
        </div>}/>
    </div>
    {view.version&&<Section title="运行版本" id="versions" right={<button className="r" onClick={()=>go('build')}>换版详情</button>}>
      <Row icon="layers" label="当前运行版本" sub={'保留 '+view.version.retained.length+' 个版本'}
        onClick={()=>window.e0.openMonitor({page:'versions'}).catch(report)}/>
      <details className="body-details"><summary>详情</summary>
        <b>当前 <span title={view.version.current}>{view.version.current}</span></b>
        <div><small>已保留 <span title={view.version.retained.join('、')}>{view.version.retained.join('、')||'无'}</span></small></div>
      </details></Section>}
  </>
}
function tone(state:string) {
  if(state==='已完成')return 'ok'
  if(state==='待决定')return 'ask'
  return /已终止|暂停|未指定|等待/.test(state)?'wait':'acc'
}

export function GrantCard() {
  const {goal,view,control,go,open,chat,profile,refresh,toast}=useWorkspace()
  const {busy,run,error}=useSubmit()
  const current=goal?.grant??view.default_grant
  const preset=goal?.id==='e0-self'
  const id=goal?.id||''
  const revision=goal?.rev??view.default_rev
  const locked=busy||isPast(goal)
  const policy=view.approval?.policies.source
  const directory=policy?.value.directory
  const history=view.revisions.filter(r=>r.goal_id===id&&r.kind==='grant'&&r.grant).sort((a,b)=>b.rev-a.rev)
  const proposals=view.approval?.pending.filter(p=>p.kind==='grant'&&p.goal_id===id||preset&&p.kind==='source')
  const update=(grant:Grant)=>control({action:'grant',id,rev:revision,grant})
  const source=async(narrow=false)=>{
    if(!policy)return
    const value=narrow?'':await window.e0.chooseDirectory()
    if(value==null)return
    const response=await window.e0.propose({kind:'source',rev:policy.rev,value:{directory:value},
      reason:narrow?'撤销 e0 源码目录':'以此仓库的运行版本为来源，在独立副本中修复 e0'}) as {pending?:boolean;id?:string}
    await refresh()
    if(response.pending&&response.id)open('review',response.id)
    else toast(narrow?'源码目录已撤销':'源码目录已更新')
  }
  const choose=(replace?:string)=>run(async()=>{
    const path=await window.e0.chooseDirectory()
    if(!path)return
    if(replace&&!path.startsWith(replace.replace(/\/+$/,'')+'/'))throw new Error('请选择已批准目录内的子目录。')
    await update({...current,roots:[...new Set([...current.roots.filter(r=>r!==replace),path])]})
  })
  const roots=defaultWorkspaces(view)
  function origin(satisfies:(s:Grant)=>boolean) {
    let changed
    for(const entry of history){
      if(!entry.grant||!satisfies(entry.grant))break
      changed=entry
    }
    if(!changed)return null
    const decision=view.decisions.find(d=>d.message_id===changed.message_id)
    const label=changed.message_id&&(decision?decision.status+' · '+plainLine(decision.title):
      (changed.message_id===goal?.origin_id?'核心群默认 · 起点':'来源消息'))
    const src=locate(changed)
    return <span key={changed.rev}>{label?<button className="lk" onClick={()=>chat(src)}>{label}</button>:profile.name} · {stamp(changed.created_at)}</span>
  }
  return <>
    <Head icon="lock" title="目标与授权" sub={<><button {...jumpColor(goal?goalColor(id):color.blue)} className="lk" onClick={()=>goal?go('goal',id):go('members','')}>
      {plainLine(goal?.name||'总对话的默认授权')}</button> · 授权修订 a{history[0]?.rev??revision}</>}/>
    {preset&&<Section title="源码目录" id="s-src">
      {directory?<div className="dir"><Icon name="folder" size={15}/><span className="p" title={directory}><b>e0 源代码</b> <span className="mono">{directory}</span></span>
        <button className="ghost vis" onClick={()=>run(()=>source())} disabled={locked}>改换</button>
        <Confirm className="ghost vis danger" question="撤销源码目录？" accept="撤销" disabled={locked}
          detail="收窄授权后立即生效。尚未采用的修复工作会停止，问题收集群照常收集信号和立项。"
          action={()=>source(true)}>撤销</Confirm></div>:
        <button className="btn" disabled={locked||!policy} onClick={()=>run(()=>source())}><Icon name="folder" size={14}/>指定源码目录</button>}
      <p className="hint">{directory?'只作来源，成员不能写。修复群在按运行版本导出的独立副本里修改，未提交的个人改动不进入副本。':
        '指定前只收集信号和立项。选择含 e0 源代码的 Git 仓库后，需要在本机确认。'}</p>
    </Section>}
    <Section title="可写目录" id="s-dirs">
      {roots.map(g=><div key={g.id} className="dir"><Icon name="folder" size={15}/><span className="p" title={g.workspace}>
        <b>群工作环境</b> <span className="mono">{g.workspace}</span></span><small>默认</small></div>)}
      {!roots.length&&<p className="hint">{preset?'立项后，修复群在自己的工作环境里拿到导出的源码副本。':'群建立后使用各自的工作环境。'}</p>}
      {current.roots.map(path=><div className="dir" key={path}><Icon name="folder" size={15}/>
        <span className="p" title={path}><b>附加目录</b> <span className="mono">{path}</span></span>
        <button className="ghost vis" disabled={locked} onClick={()=>choose(path)}>缩小</button>
        <button className="ghost" disabled={locked} onClick={()=>run(()=>update({...current,roots:current.roots.filter(r=>r!==path)}))}>移除</button></div>)}
      {error&&<div className="err" role="alert"><Icon name="warn" size={13}/><span>{error}</span></div>}
      {!preset&&<div className="acts"><button className="btn" disabled={locked} onClick={()=>choose()}><Icon name="plus" size={14}/>添加目录</button></div>}
    </Section>
    {goal&&<RuntimeOptions grant={current} locked={locked} update={next=>run(()=>update(next))}/>}
    <Section title="不能写入的位置"><p className="quote" style={{fontSize:12.5}}>{preset?'原仓库、已安装的程序、':''}e0 的业务库、配置、其他成员的私有文件、记录和正在运行的构建。经父目录或符号链接绕进这些位置的目录也会被拒绝。</p></Section>
    <p className="hint">收窄立即生效，并中断超出新范围的回合。放宽要先看差异，再用指纹确认。</p>
    {proposals?.map(p=><div key={p.id}><Row icon="finger" label={plainLine(p.reason)} badge={<span className="lk">去确认</span>}
      onClick={()=>open('review',p.id)}/><Details values={{提议:p.id}}/></div>)}
    {!!history.length&&<details className="hint sources"><summary>授权来源与历史</summary>
      {current.roots.map(path=><p className="origin" key={path}>{path} · {origin(s=>s.roots.includes(path))}</p>)}
      {goal&&environments.filter(e=>current.runtimes?.[e.id]).map(e=>
        <p className="origin" key={e.id}>{e.name} · {origin(s=>!!s.runtimes?.[e.id])}</p>)}
      <CardList name="授权记录" rows={history} category={r=>r.grant?.roots.length?'有附加目录':'无附加目录'}
        render={r=><div key={r.seq??r.rev}><p>a{r.rev} · {stamp(r.created_at)}<br/>{r.grant?.roots.join('、')||'无附加目录'}
          {goal&&<><br/>运行环境 · {runtimeNames(r.grant)}</>}</p>
          <Details values={{来源:r.message_id,决定:view.decisions.find(d=>d.message_id===r.message_id)?.id}}/></div>}/>
    </details>}
  </>
}

function Understanding({text}:{text:string}) {
  const segments=text.split(/\n\n(已知事实|假设|待确认问题)\n/)
  const labels:Record<string,[string,string]>={'已知事实':['事实',color.green],'假设':['假设',color.violet],'待确认问题':['待确认',color.orange]}
  return <div className="und">
    {!!segments[0]&&<div><span className="k" style={vars({'--c':color.blue})}>理解</span><div><Body text={segments[0]} lines={3}/></div></div>}
    {segments.map((s,i)=>{
      if(i%2===0)return null
      const [name,c]=labels[s]
      return <div key={i}><span className="k" style={vars({'--c':c})}>{name}</span><div><Body text={segments[i+1]} lines={3}/></div></div>
    })}
  </div>
}

export function GoalSettings(){
  const {view,profile,goal:g,go,route,control,zoom,zoomed,chat}=useWorkspace()
  const [edit,modify]=useState<{text:string;rev:number;rename?:boolean}>()
  const {run,busy,error,setError}=useSubmit()
  if(!g)return <p className="hint">找不到当前目标。</p>
  const self=g.id==='e0-self'
  const paused=g.status==='人工暂停'
  const ended=isPast(g)
  const status=goalStatus(g,view)
  const revisions=view.revisions.filter(r=>r.goal_id===g.id)
  const history=revisions.filter(r=>r.kind==='goal')
  const understanding=revisions.filter(r=>r.kind==='understanding')
  const pendingItems=view.decisions.filter(d=>d.goal_id===g.id&&pending(d.status))
  const decisions=pendingItems.filter(d=>d.kind==='proposal'&&d.goal)
  const questions=pendingItems.filter(d=>d.kind==='question')
  const groups=view.collaboration?.groups.filter(m=>m.goal_id===g.id&&m.kind==='work')??[]
  const active=groups.filter(m=>m.status!=='released')
  const artifacts=view.artifacts.filter(a=>a.goal_id===g.id)
  const permit=view.approval?.pending.find(p=>p.kind==='grant'&&p.goal_id===g.id||self&&p.kind==='source')
  const startEdit=()=>{setError('');modify({text:g.goal,rev:g.rev})}
  const close=()=>modify(undefined)
  const source=view.approval?.policies.source.value.directory
  const {preferences=[],commitments=[]}=view.goal_state??{}
  const runs=view.improvement?.runs??[]
  const confirmed=self?view.approval?.history?.filter(p=>p.state==='applied'&&(p.goal_id===g.id||p.kind==='kernel'||p.kind==='source'))??[]:[]
  const name=plainLine(g.name)||'目标'
  const c=goalColor(g.id)
  const section=route.section
  const summary=[self?'预设目标':'',status,active.length+' 个群','建立于 '+stamp(g.created_at)].filter(Boolean).join(' · ')
  const directories=permit?'待确认':self?(source?'已指定源码目录':'未指定源码目录'):
    g.grant.roots.length?g.grant.roots.length+' 个额外可写目录':'无额外可写目录'
  const access=environments.some(e=>g.grant.runtimes?.[e.id])?directories+' · '+runtimeNames(g.grant):directories
  return <>
    {section?<div className="goal-section">
      <Head icon={self?'e0':'frame'} c={c} title={name} sub={summary}/>
      {section==='goal'&&<>
        <Section id="s-goal" title={<>目标 <span className="v">v{g.goal_rev}</span></>}
          right={!ended&&<button className="r" onClick={startEdit}>修改</button>}>
          <div className="goal wrap"><Body text={g.goal||'尚未形成目标'} lines={3}
            identifiers={{目标:g.id,来源:g.origin_id,建立时间:stamp(g.created_at)}}/></div>
          {!!decisions.length&&<CardList name="目标提议" rows={decisions} category={d=>d.status}
            render={d=><Row key={d.id} label={plainLine(d.goal!)} sub={'核心群提议 · '+when(d.created_at)}
              wrap badge={<span className="chip ask">去决定</span>} onClick={()=>chat(locate(d))}/>}/>}
        </Section>
        {!!history.length&&<Section title="版本记录" count={history.length}>
          <CardList name="目标版本" rows={history} category={r=>r.withdrawn?'已撤回':'未撤回'} render={h=>
            <div className="msgline" key={h.seq??h.rev}>
              <small>v{h.rev} · {stamp(h.created_at)}{h.withdrawn?' · 已撤回':''}</small>
              <Body text={h.text} lines={3}/>
              {h.message_id&&<button className="lk" onClick={()=>chat(locate(h))}>查看来源消息</button>}
            </div>}/>
          {!ended&&history.filter(h=>!h.withdrawn).length>1&&<ActionButton className="btn danger"
            action={()=>control({action:'withdraw',id:g.id,rev:g.rev})}>撤回当前版本</ActionButton>}
        </Section>}
      </>}
      {section==='understanding'&&<Section id="s-und" title="团队的理解">
        {understanding[0]?<Understanding text={understanding[0].text}/>:<Body text={g.progress||'暂无理解记录'} lines={3}/>}
        {!!questions.length&&<CardList name="待确认问题" rows={questions} category={d=>d.status} render={d=>
          <Row key={d.id} label={plainLine(d.title)} badge={<span className="lk">去回答</span>} onClick={()=>chat(locate(d))}/>}/>}
        {understanding.length>1&&<details className="hint"><summary>此前的理解</summary>
          <CardList name="理解记录" rows={understanding.slice(1)} category={u=>u.member_id||'核心群'}
            render={u=><div className="msgline" key={u.seq??u.rev}><small>{stamp(u.created_at)}</small>
              <Body text={u.text} understanding lines={3}/></div>}/></details>}
      </Section>}
      {section==='story'&&<GoalStory goal={g}/>}
      {section==='runs'&&self&&<><Section title="改进内容">
        <Row icon="inbox" label="问题收集群" sub="分类、去重、排序，证据足够时立项" onClick={()=>go('signals')}/>
        <CardList name="修复任务" rows={runs} empty={source?'还没有修复任务。':'未指定源码目录，先收集信号和立项。'}
          category={r=>stageName(r.stage)} render={r=>{
            const issue=view.improvement?.problems.find(p=>p.id===r.issue)
            const subject=issue?[problemName(issue.code),plainLine(issue.reproduce)].filter(Boolean).join(' · '):'修复任务'
            return <div key={r.id}><Row icon="e0" c={color.violet} label={subject} wrap
              sub={[stageName(r.stage),plainLine(r.reason),when(r.updated_at)].filter(Boolean).join(' · ')} onClick={()=>go('run',g.id,r.id)}/>
              <Details values={{问题:r.issue,修复:r.id}}/></div>
          }}/>
      </Section>
      {!!confirmed.length&&<Section title="已确认的改动" count={confirmed.length}>
        <List rows={confirmed} size={5} render={p=><div key={p.id} className="msgline">
          <small>{stamp(p.resolved_at)}</small><Body text={p.reason} lines={3}/></div>}/>
      </Section>}</>}
      {section==='tasks'&&<TaskList/>}
      {section==='outputs'&&<Section title="成果" id="s-out">
        <CardList name="成果" rows={artifacts} empty="尚未交付" category={a=>a.status} render={a=>
          <div key={a.id}><Row icon="doc" c={color.green} label={plainLine(a.name)||'交付成果'} sub={when(a.created_at)}
            badge={<span className={'chip '+tone(a.status)}>{a.status}</span>} onClick={()=>go('artifacts',g.id,a.id)}/>
            {a.evidence&&<Body text={a.evidence} lines={3}/>}</div>}/>
      </Section>}
      {section==='commitments'&&<Section title="承诺" count={commitments.length}>
        <CardList name="承诺" rows={commitments} category={m=>m.task_id?'关联任务':'其他'} render={m=>
          <div className="msgline" key={m.id}><small>{stamp(m.due_at)}</small><Body text={m.text} lines={3}/>
            {m.task_id&&<button className="lk" onClick={()=>go('task',g.id,m.task_id)}>查看任务</button>}</div>}/>
      </Section>}
      {section==='preferences'&&<Section title="偏好">
        <CardList name="偏好" rows={preferences} category={m=>m.goal_id?'此目标':'全部目标'} render={m=>
          <div className="msgline" key={m.id}><Body text={m.text} lines={3}/>
            <button className="lk" onClick={()=>go('follows',m.goal_id,m.id)}>查看偏好</button></div>}/>
      </Section>}
      {section==='changes'&&<Changes type="goal" id={g.id}/>}
    </div>:<div className="card-summary">
      <Head icon={self?'e0':'frame'} c={c} title={<span title={name} className="goal-title">{name}</span>}
        sub={summary} extra={!self&&!ended&&<button className="ghost vis"
          onClick={()=>{setError('');modify({text:g.name,rev:g.rev,rename:true})}}>改名</button>}/>
      {paused&&<div className="cons soft"><Icon name="pause"/><span>已暂停，不再派发新工作，在途工作在安全步骤收束，进度已保存。</span></div>}
      {g.status==='已完成'&&<div className="cons soft"><Icon name="check"/><span>已完成，成果和记录都已保留。</span></div>}
      {g.status==='已终止'&&<div className="cons soft"><Icon name="stop"/><span>已终止，后续调度已结束，资源恢复和重启都不会重开。成果和记录保留。</span></div>}
      {g.status==='等待资源'&&<div className="cons soft"><Icon name="clock"/><span>等待资源
        {g.waiting_since?' · 从 '+stamp(g.waiting_since)+' 起':''}{g.resume_at?' · 预计 '+stamp(g.resume_at)+' 恢复':''}</span></div>}
      <div className="card-menu">
        <Entry id="s-goal" icon="target" label={'目标 v'+g.goal_rev} section="goal"
          value={decisions.length?decisions.length+' 项提议待决定':plainLine(g.goal)||'尚未形成目标'}/>
        <Entry id="s-und" icon="note" label="团队的理解" section="understanding"
          value={questions.length?questions.length+' 项待回答':plainLine(understanding[0]?.text||g.progress||'')||'暂无理解记录'}/>
        <Entry id="s-auth" icon="lock" label="授权" value={access} onClick={()=>go('grant',g.id)}/>
        <Entry id="s-story" icon="lineage" label="来龙去脉" section="story" value={g.coordinator?'分管 '+g.coordinator:'核心群'}/>
        {self&&<Entry id="s-runs" icon="e0" label="自我改进" section="runs" value={runs.length+' 项修复'}/>}
        <Entry id="s-task" icon="route" label="任务" section="tasks" value={workFor(view).length+' 项'}/>
        <Entry id="s-out" icon="box" label="成果" section="outputs" value={artifacts.length+' 份'}/>
        <Entry id="s-groups" icon="users" label="群" value={active.length+' 个在场 · '+(groups.length-active.length)+' 个已释放'}
          onClick={()=>go('goalGroups',g.id)}/>
        {!!commitments.length&&<Entry icon="clock" label="承诺" value={commitments.length+' 项'} section="commitments"/>}
        {!!preferences.length&&<Entry icon="flag" label="偏好" value={preferences.length+' 项'} section="preferences"/>}
        <ChangeEntry type="goal" id={g.id}/>
      </div>
      {!ended&&<div className="acts">
        <button className="ghost vis" onClick={()=>zoom(zoomed?undefined:g.id)}>{zoomed?'回到全部':'放大查看'}</button>
        <button className="ghost vis" onClick={()=>chat({goal_id:g.id,references:[g.id]})}>在对话里提</button>
        {paused?<ActionButton className="btn pri" action={()=>control({id:g.id,rev:g.rev,action:'resume'})}>恢复目标</ActionButton>:
          <Confirm className="ghost vis" question={'暂停「'+name+'」？'} accept="暂停" reason
            detail={'停止派发新工作，在途工作在安全步骤收束，进度保留。之后由'+profile.name+'恢复。'}
            action={reason=>control({id:g.id,rev:g.rev,action:'pause',reason})}>暂停目标</Confirm>}
        <Confirm className="ghost danger" question={'终止「'+name+'」？'} accept="终止" reason
          detail="中断全部在途和下游工作，之后不会重开。已有成果、未决状态和记录保留。"
          action={reason=>control({id:g.id,rev:g.rev,action:'terminate',reason})}>终止</Confirm>
      </div>}
    </div>}
    {!ended&&edit&&<Sheet title={edit.rename?'修改名称':'修改目标'} close={close} lock={busy}>
      <SheetBrand extra={name}/><h1>{edit.rename?'修改名称':'修改目标'}</h1>
      {edit.rename?<input className="inp" aria-label="名称" data-focus value={edit.text} onChange={e=>modify({...edit,text:e.target.value})}/>:
        <textarea className="inp" aria-label="目标" rows={5} data-focus value={edit.text} onChange={e=>modify({...edit,text:e.target.value})}/>}
      <Feedback error={error}/>
      <div className="sact"><button className="secondary" onClick={close}>取消</button>
        <button className="primary" disabled={busy||!edit.text.trim()||edit.text===(edit.rename?g.name:g.goal)} onClick={()=>run(async()=>{
          await control({action:edit.rename?'rename':'goal',id:g.id,rev:edit.rev,text:edit.text});close()
        })}>保存</button></div>
    </Sheet>}
  </>
}
