import { useState } from 'react'
import type { Decision, Grant, Intent, Goal, View } from '../api'
import { ActionButton, Confirm, Feedback, isPast, locate, pending, roles, stamp, useSubmit, useWorkspace, when } from './common'
import { Icon } from './icons'
import { Check, color, Grow, Head, List, Row, Section, Sheet, SheetBrand, Tile, Toggle, vars } from './kit'
import { goalColor, goalStatus } from './canvas'
import { Changes, GroupRow, stageName } from './activity'
import { Body } from './body'
import { GoalStory, TaskList, defaultWorkspaces } from './work'

const kinds: Record<Intent, string> = { idea: '一个想法', question: '一个问题', work: '正在做的事' }
const choices: [keyof Omit<Grant, 'roots'>, string][] = [
  ['network', '联网'], ['overage', '付费超额'],
]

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
          <button aria-label={'移除 '+path} className="ghost vis" onClick={()=>setGrant({...grant,roots:grant.roots.filter(r=>r!==path)})}>移除</button></div>)}
        {selected?.id!=='e0-self'&&<button className="btn" onClick={choose}><Icon name="plus" size={14}/>添加目录</button>}</Section>
      {choices.map(([field,label])=><div className="row" key={field}><Grow label={label}/>
        <Toggle label={label} on={grant[field]} change={()=>setGrant({...grant,[field]:!grant[field]})}/></div>)}
      <p className="hint">收窄立即生效，放宽需要在本机确认。</p>
    </>}
    <Feedback error={error}/>
    <div className="sact"><button className="secondary" onClick={close} disabled={busy}>取消</button>
      <button className="primary" onClick={submit} disabled={busy||goal!==undefined&&!goal.trim()}>{proposal?'批准':'保存'}</button></div>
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
      <Row key={link.kind+link.id} icon="link" label={link.title} sub={link.kind+' · '+link.id}
        onClick={()=>{choose(link);close()}}/>}/>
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
      <Icon name="lock" size={14}/>{goal?goal.name:'核心群默认'}授权</button>
      <button className="btn" onClick={()=>setDialog('target')} disabled={busy}><Icon name="link" size={14}/>{target?target.title:'关联目标或任务'}</button>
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
  const {view,go,open,report}=useWorkspace()
  return <>
    <Head title="全部目标" sub={'共 '+view.goals.length+' 个 · 含预设目标'} icon="frame"
      extra={<button className="ghost vis" aria-label="开始一件事" onClick={()=>open('newGoal')}><Icon name="plus" size={18}/></button>}/>
    <div className="sec">
      <List incremental rows={view.goals} filter={g=>goalStatus(g,view)} text={g=>[g.name,g.id,g.goal,g.progress].join(' ')}
        always placeholder="查找目标" render={(g,i)=><div className="row goal-option" key={g.id}>
          <Tile icon={g.id==='e0-self'?'refresh':'frame'} size="sm" c={goalColor(g.id,i)}/>
          <div className="grow">
            <button onClick={()=>go('goal',g.id)} title={g.name}><b>{g.name}</b></button>
            <small title={g.progress||g.goal}>{g.progress||g.goal||when(g.updated_at)}</small>
            <small><button className="lk" onClick={()=>window.e0.openMonitor({page:'groups',goal_id:g.id}).catch(report)}>
              {g.group_count} 群 · {g.member_count} 人</button>
              {g.build&&<> · 上次 <span className="mono" title={g.build}>{g.build}</span></>}</small>
          </div>
          <button title={g.id} className={'chip '+tone(goalStatus(g,view))} onClick={()=>go('goal',g.id)}>{goalStatus(g,view)}</button>
        </div>}/>
    </div>
    {view.version&&<Section title="运行版本" id="versions" right={<button className="r" onClick={()=>go('build')}>换版详情</button>}>
      <Row icon="layers" label={<span title={view.version.current}>{view.version.current}</span>}
        sub={<span title={view.version.retained.join('、')}>保留 {view.version.retained.length} 个版本 · {view.version.retained.join('、')}</span>}
        onClick={()=>window.e0.openMonitor({page:'versions'}).catch(report)}/></Section>}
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
    const label=changed.message_id&&(decision?decision.status+' · '+decision.id:
      (changed.message_id===goal?.origin_id?'核心群默认 · 起点':'来源消息'))
    const src=locate(changed)
    return <span key={changed.rev}>{label?<button className="lk" onClick={()=>chat(src)}>{label}</button>:profile.name} · {stamp(changed.created_at)}</span>
  }
  return <>
    <Head icon="lock" title="目标与授权" sub={<><button className="lk" onClick={()=>goal?go('goal',id):go('members','')}>
      {goal?.name||'总对话的默认授权'}</button> · 授权修订 a{history[0]?.rev??revision}</>}/>
    {preset&&<Section title="源码目录" id="s-src">
      {directory?<div className="dir"><Icon name="folder" size={15}/><span className="p" title={directory}><b>e0 源代码</b> <span className="mono">{directory}</span></span>
        <button className="ghost vis" onClick={()=>run(()=>source())} disabled={locked}>改换</button>
        <Confirm className="ghost vis" question="撤销源码目录？" accept="撤销" disabled={locked}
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
        <button className="ghost vis" disabled={locked} onClick={()=>run(()=>update({...current,roots:current.roots.filter(r=>r!==path)}))}>移除</button></div>)}
      {error&&<div className="err" role="alert"><Icon name="warn" size={13}/><span>{error}</span></div>}
      {!preset&&<div className="acts"><button className="btn" disabled={locked} onClick={()=>choose()}><Icon name="plus" size={14}/>添加目录</button></div>}
    </Section>
    {choices.map(([key,label])=><Section title={label} key={key}>
      <div className="row"><Grow label={key==='network'?current.network?'已开启'+(goal?' · 只对本目标':''):'关闭':
        current.overage?'允许'+(goal?' · 只对本目标':''):'不允许'}
        sub={key==='network'?current.network?'关闭立即生效，超出范围的回合会被中断':'开启属于放宽授权，需要在本机用指纹确认':
          current.overage?'关闭立即生效，额度不足时改为等待恢复':'额度不足时等待恢复，不自动切换计费身份'} wrap/>
        <Toggle label={label} on={current[key]} locked={locked} change={()=>run(()=>update({...current,[key]:!current[key]}))}/></div>
    </Section>)}
    <Section title="不能写入的位置"><p className="quote" style={{fontSize:12.5}}>{preset?'原仓库、已安装的程序、':''}e0 的业务库、配置、其他成员的私有文件、记录和正在运行的构建。经父目录或符号链接绕进这些位置的目录也会被拒绝。</p></Section>
    <p className="hint">收窄立即生效，并中断超出新范围的回合。放宽要先看差异，再用指纹确认。</p>
    {proposals?.map(p=><Row key={p.id} icon="finger" label={p.reason} sub={p.id} badge={<span className="lk">去确认</span>}
      onClick={()=>open('review',p.id)}/>)}
    {!!history.length&&<details className="hint sources"><summary>授权来源与历史</summary>
      {current.roots.map(path=><p className="origin" key={path}>{path} · {origin(s=>s.roots.includes(path))}</p>)}
      {choices.map(([field,label])=><p className="origin" key={field}>{label} · {origin(s=>s[field]===current[field])}</p>)}
      <List rows={history} render={r=><p key={r.seq}>a{r.rev} · {stamp(r.created_at)}<br/>{r.grant?.roots.join('、')||'无附加目录'} · {r.grant?.network?'可联网':'不联网'} · {r.grant?.overage?'允许':'不允许'}付费超额</p>}/>
    </details>}
  </>
}

function Understanding({text}:{text:string}) {
  const segments=text.split(/\n\n(已知事实|假设|待确认问题)\n/)
  const labels:Record<string,[string,string]>={'已知事实':['事实',color.green],'假设':['假设',color.violet],'待确认问题':['待确认',color.orange]}
  return <div className="und">
    {!!segments[0]&&<div><span className="k" style={vars({'--c':color.blue})}>理解</span><span>{segments[0]}</span></div>}
    {segments.map((s,i)=>{
      if(i%2===0)return null
      const [name,c]=labels[s]
      return segments[i+1].split('\n').filter(Boolean).map((line,j)=>
        <div key={i+'-'+j}><span className="k" style={vars({'--c':c})}>{name}</span><span>{line}</span></div>)
    })}
  </div>
}

export function GoalSettings() {
  const {view,profile,goal:g,go,control,zoom,zoomed,chat,open,report}=useWorkspace()
  const [edit,modify]=useState<{text:string;rev:number}>()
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
  const decisions=pendingItems.filter(d=>d.kind==='proposal')
  const groups=view.collaboration?.groups.filter(m=>m.goal_id===g.id)??[]
  const artifacts=view.artifacts.filter(a=>a.goal_id===g.id)
  const workspaces=defaultWorkspaces(view)
  const permit=view.approval?.pending.find(p=>p.kind==='grant'&&p.goal_id===g.id||self&&p.kind==='source')
  const startEdit=()=>{setError('');modify({text:g.goal,rev:g.rev})}
  const close=()=>modify(undefined)
  const source=view.approval?.policies.source.value.directory
  const current=view.goal_state
  const c=goalColor(g.id,view.goals.indexOf(g))
  return <>
    <Head icon={self?'refresh':'frame'} c={c} title={<span title={g.id} className="goal-title">{g.name}</span>} sub={<> {self?'预设目标 · ':''}{status} · {groups.length} 个群 · 建立于 {stamp(g.created_at)}</>}/>
    {paused&&<div className="cons soft"><Icon name="pause"/><span>已暂停，不再派发新工作，在途工作在安全步骤收束，进度已保存。</span></div>}
    {g.status==='已完成'&&<div className="cons soft"><Icon name="check"/><span>已完成，成果和记录保留，目标只读。</span></div>}
    {g.status==='已终止'&&<div className="cons soft"><Icon name="stop"/><span>已终止，后续调度已结束，资源恢复和重启都不会重开。成果和记录保留。</span></div>}
    {g.status==='等待资源'&&<div className="cons soft"><Icon name="clock"/><span>等待资源
      {g.waiting_since?' · 从 '+stamp(g.waiting_since)+' 起':''}{g.resume_at?' · 预计 '+stamp(g.resume_at)+' 恢复':''}</span></div>}
    <Section id="s-goal" title={<>目标 <span className="v">v{g.goal_rev}</span></>}
      right={!ended&&<button className="r" onClick={startEdit}>修改</button>}>
      <p className="goal wrap">{g.goal||'尚未形成目标'}</p>
      {history.length>1&&<details className="hint history">
        <summary>v{history[1].rev} · {history[1].text} · {stamp(history[0].created_at)} 改为 v{history[0].rev}</summary>
        <List rows={history} render={h=><Row key={h.seq} label={h.text} wrap sub={'v'+h.rev+' · '+stamp(h.created_at)+(h.withdrawn?' · 已撤回':'')}
          onClick={h.message_id?()=>chat(locate(h)):undefined}/>}/>
        {!ended&&history.filter(h=>!h.withdrawn).length>1&&<ActionButton className="btn"
          action={()=>control({action:'withdraw',id:g.id,rev:g.rev})}>撤回当前版本</ActionButton>}
      </details>}
      {decisions.filter(d=>d.goal).map(d=><Row key={d.id} label={d.goal} sub={'核心群提议 · '+when(d.created_at)}
        wrap badge={<span className="chip ask">去决定</span>} onClick={()=>chat(locate(d))}/>)}
    </Section>
    <Section id="s-und" title="团队的理解">
      {understanding[0]?<Understanding text={understanding[0].text}/>:<p className="hint">{g.progress||'暂无理解记录'}</p>}
      {pendingItems.filter(d=>d.kind==='question').map(d=><Row key={d.id} label={d.title}
        badge={<span className="lk">去回答</span>} onClick={()=>chat(locate(d))}/>)}
      {understanding.length>1&&<details className="hint"><summary>此前的理解</summary>
        <List rows={understanding.slice(1)} render={u=><div key={u.seq}><small>{stamp(u.created_at)}</small><Body text={u.text} understanding/></div>}/></details>}
    </Section>
    <Section title="授权" id="s-auth" right={<button className="r" onClick={()=>go('grant',g.id)}>{ended?'查看':'调整'}</button>}>
      {self&&<Check ok={!!source}><b>源码目录</b><small className="mono">{source?source+' · 只作来源':'未指定'}</small></Check>}
      {workspaces.map(m=><Check key={m.id} ok><b>群工作环境</b><small title={m.workspace} className="mono">{m.workspace}</small></Check>)}
      {g.grant.roots.map(path=><Check key={path} ok><b>附加目录</b><small className="mono" title={path}>{path}</small></Check>)}
      {choices.map(([field,label])=>{
        const d=decisions.find(d=>d.grant&&d.grant[field]!==g.grant[field])
        return <Check key={field} ok={g.grant[field]}>{label}{d&&<button className="chip ask" style={{float:'right'}}
          onClick={()=>chat(locate(d))}>待决定</button>}</Check>
      })}
      {permit&&<Row label={permit.reason} icon="finger" badge={<span className="lk">去确认</span>} onClick={()=>open('review',permit.id)}/>}
    </Section>
    <GoalStory goal={g}/>
    {self&&<Section title="自我改进">
      <Row icon="inbox" label="问题收集群" sub="分类、去重、排序，证据足够时立项" onClick={()=>go('signals')}/>
      <List rows={view.improvement?.runs??[]} empty={source?'还没有修复任务。':'未指定源码目录，先收集信号和立项。'}
        filter={r=>stageName(r.stage)} render={r=><Row key={r.id} icon="refresh" c={color.violet} label={r.issue}
          sub={stageName(r.stage)+' · '+when(r.updated_at)} onClick={()=>go('run',g.id,r.id)}/>}/>
    </Section>}
    <TaskList/>
    <Section title="成果" id="s-out">
      <List rows={artifacts} size={4} empty="尚未交付" filter={a=>a.status} render={a=><Row key={a.id} icon="doc" c={color.green}
        label={a.name} sub={a.evidence||when(a.created_at)} badge={<span className={'chip '+tone(a.status)}>{a.status}</span>}
        onClick={()=>go('artifacts',g.id,a.id)}/>}/>
    </Section>
    <Section title="群" id="s-groups">
      <List rows={groups} filter={m=>m.status==='released'?'已释放':'当前'} empty="由核心群直接推进" render={(m,i)=><GroupRow key={m.id} g={m} i={i}/>}/>
      <button className="more2" onClick={()=>window.e0.openMonitor({goal_id:g.id}).catch(report)}>在协作网络里查看 <Icon name="ext" size={12}/></button>
    </Section>
    {!!current?.commitments.length&&<Section title="承诺" count={current.commitments.length}>
      <List rows={current.commitments} render={m=><Row key={m.id} icon="clock" wrap label={m.text} sub={stamp(m.due_at)}
        onClick={m.task_id?()=>go('task',g.id,m.task_id):undefined}/>}/></Section>}
    {!!current?.preferences.length&&<Section title="偏好"><List rows={current.preferences} render={m=>
      <Row key={m.id} icon="note" label={m.text} onClick={()=>go('follows',m.goal_id,m.id)}/>}/></Section>}
    <Changes type="goal" id={g.id}/>
    {!ended&&<div className="acts">
      <button className="ghost vis" onClick={()=>zoom(zoomed?undefined:g.id)}>{zoomed?'回到全部':'放大查看'}</button>
      <button className="ghost vis" onClick={()=>chat({goal_id:g.id,references:[g.id]})}>在对话里提</button>
      {paused?<ActionButton className="btn solid" action={()=>control({id:g.id,rev:g.rev,action:'resume'})}>恢复目标</ActionButton>:
        <Confirm className="ghost vis" question={'暂停「'+g.name+'」？'} accept="暂停" reason
          detail={'停止派发新工作，在途工作在安全步骤收束，进度保留。之后由'+profile.name+'恢复。'}
          action={reason=>control({id:g.id,rev:g.rev,action:'pause',reason})}>暂停目标</Confirm>}
      <Confirm className="ghost vis" question={'终止「'+g.name+'」？'} accept="终止" reason
        detail="中断全部在途和下游工作，之后不会重开。已有成果、未决状态和记录保留。"
        action={reason=>control({id:g.id,rev:g.rev,action:'terminate',reason})}>终止</Confirm>
    </div>}
    {!ended&&edit&&<Sheet title="修改目标" close={close} lock={busy}>
      <SheetBrand extra={g.name}/><h1>修改目标</h1>
      <textarea className="inp" aria-label="目标" rows={5} data-focus value={edit.text} onChange={e=>modify({...edit,text:e.target.value})}/>
      <Feedback error={error}/>
      <div className="sact"><button className="secondary" onClick={close}>取消</button>
        <button className="primary" disabled={busy||!edit.text.trim()||edit.text===g.goal} onClick={()=>run(async()=>{
          await control({action:'goal',id:g.id,rev:edit.rev,text:edit.text});close()
        })}>保存</button></div>
    </Sheet>}
  </>
}
