import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { kinds } from './approvals'
import type { ApprovalSummary, Decision, Media, Message, Task } from '../api'
import {
  actions, ActionButton, currentTasks, day, Empty, roles, sizeText, explain, Feedback, locate, memberName,
  isPast, pending, sameDay, Stop, time, useSubmit, useWorkspace,
} from './common'
import { Chip, Icon } from './icons'
import { vars, color } from './kit'
import { Body } from './body'
import { accept, Files, stage } from './media'
import { LinkPicker, linkTargets, ScopeEditor } from './goals'

interface Draft {
  intent?: 'team_error'
  text: string
  request_id: string
  media: Media[]
  reply_to?: string
  reference?: string
  references?: string[]
  task_id?: string
}
const fresh = (): Draft => ({ text: '', media: [], request_id: crypto.randomUUID() })
type EditDraft = Partial<Draft> | ((previous: Draft) => Partial<Draft>)
function patchDraft(previous: Draft, edit: EditDraft): Draft {
  const patch = typeof edit === 'function' ? edit(previous) : edit
  return { ...previous, ...patch, request_id: crypto.randomUUID() }
}
// 在途操作和输入都归当前对话。切页只更换接收更新的组件。
interface Composer {
  draft: Draft
  busy: boolean
  error: string
  staging?:File[]
  afterSend?: EditDraft[]
  notify?: () => void
}
const drafts = new Map<string, Composer>()
function useComposer() {
  const { view, route, refresh, report, talking, talk, goal, open, chat, go, desktop } = useWorkspace()
  const key = JSON.stringify([view.dataset, view.goal_id])
  const state = useMemo<Composer>(() => drafts.get(key) ?? { draft: fresh(), busy: false, error: '' }, [key])
  const { draft, busy, error } = state
  const [, redraw] = useState(0)
  useLayoutEffect(() => {
    state.notify = () => redraw(n => n + 1)
    return () => { delete state.notify }
  }, [state])
  const [picker, setPicker] = useState(false)
  const [drag, setDrag] = useState(false)
  const input = useRef<HTMLTextAreaElement>(null)
  const fileInput = useRef<HTMLInputElement>(null)
  const sent = useRef(false)
  const depth = useRef(0)
  function publish() {
    const d = state.draft
    if (state.busy || state.error || d.text || d.media.length || d.reply_to || d.task_id || d.reference || d.references?.length)
      drafts.set(key, state)
    else drafts.delete(key)
    state.notify?.()
  }
  async function run(action: () => Promise<void>) {
    if (state.busy) return
    state.busy = true
    state.error = ''
    publish()
    try { await action() }
    catch (reason) { state.error = explain(reason) }
    finally { state.busy = false; publish() }
  }
  function change(edit: EditDraft) {
    if (state.afterSend) {
      // 收件前到达的回复、引用和讨论属于下一条消息。失败时在原稿上重新应用。
      if (!state.afterSend.length) state.draft = fresh()
      state.afterSend.push(edit)
    }
    state.draft = patchDraft(state.draft, edit)
    state.error = ''
    publish()
  }
  const ended=isPast(goal)
  const reply = (message: Message, correction=false) => {
    if(ended)return
    const task = view.tasks.find(t => t.id === message.task_id)
    // 回复已交付的工作也保留关联。由宿主按受理时的状态决定续接还是另开一项工作。
    change({ reply_to: message.id, intent:correction?'team_error':undefined, reference: undefined, references: undefined,
      task_id: task?.goal_id === view.goal_id ? task.id : undefined })
    input.current?.focus()
  }
  function join(task: Task) {
    const original = locate(task)
    change({ task_id: task.id, intent:undefined, references: undefined,
      reply_to: original.goal_id === view.goal_id ? original.message_id : undefined,
      reference: original.goal_id === view.goal_id ? undefined : original.message_id })
    input.current?.focus()
  }
  useEffect(() => {
    if (ended) return
    if (route.draft != null || route.references?.length) {
      change(previous => {
        const edit = { text: [previous.text, route.draft].filter(Boolean).join('\n'),
          ...(route.draft==null?{}:{task_id:undefined,reply_to:undefined,intent:undefined}),
          ...(route.reference?{reference:route.reference,references:undefined}:{}) }
        if (!route.references?.length) return edit
        // 普通单引用可以来自其他目标。观测讨论的引用由宿主逐项核对所属目标。
        const prior = previous.reference && !linkTargets(view).some(link =>
          link.id === previous.reference && link.goal_id !== view.goal_id) ? [previous.reference] : []
        return { ...edit, reference: undefined,
          references: [...new Set([...(previous.references ?? prior), ...route.references])] }
      })
      input.current?.focus()
    } else if (route.reference || route.task_id) {
      const task=route.task_id&&!route.reference&&view.tasks.find(t=>t.id===route.task_id&&t.goal_id===view.goal_id)
      if(task)return join(task)
      change({ reference: route.reference, references: undefined, task_id: route.task_id, reply_to: undefined, intent: undefined })
      input.current?.focus()
    }
  }, [route])

  function upload(list: FileList) {
    if (ended || !list.length) return
    const files = Array.from(list)
    run(async () => {
      const skipped:string[]=[]
      for(const file of files){
        state.staging=[file]
        publish()
        try{
          const added=await stage(file,state.draft.media)
          change(previous=>({media:[...previous.media,added]}))
        }catch(reason){skipped.push(file.name+' · '+explain(reason))}
        finally{delete state.staging}
      }
      if(skipped.length)state.error='未添加 '+skipped.join('，')
    })
  }
  const ready = !ended && (draft.text.trim().length > 0 || draft.media.length > 0)
  const send = () => ready && run(async () => {
    const outgoing = state.draft
    const edits: EditDraft[] = []
    state.afterSend = edits
    try {
      await window.e0.send({ ...outgoing, goal_id: view.goal_id, media: outgoing.media.map(f => f.id) })
      if (!edits.length) state.draft = fresh()
    } catch (reason) {
      state.draft = edits.reduce(patchDraft, outgoing)
      throw reason
    } finally { delete state.afterSend }
    sent.current = true
    refresh().catch(report)
    requestAnimationFrame(() => input.current?.focus())
  })
  const references=draft.references??(draft.reference?[draft.reference]:[])
  const tray=Boolean(state.staging?.length||draft.media.length||draft.reply_to||draft.task_id||references.length)
  const asks=view.decisions.filter(d=>d.kind!=='idea'&&pending(d.status))
  const keys=view.approval?.pending??[]
  const count=asks.length+keys.length
  const closed=ended||desktop?.status==='stopped'||desktop?.status==='stopping'
  const toggle=talking?'收起对话':'展开对话'
  const response=draft.reply_to&&view.messages.find(m=>m.id===draft.reply_to)
  const clear=()=>change({reply_to:undefined,task_id:undefined,intent:undefined})
  const targets=linkTargets(view)
  useEffect(()=>{
    if(talking&&!document.querySelector('dialog[open]'))input.current?.focus()
  },[talking,view.goal_id])
  const field=<>
    <div id="tray">
      {(draft.reply_to||draft.task_id)&&<div className="att reply" title={draft.task_id||draft.reply_to}><span className="th2"><Icon name="back"/></span>
        <span className="t"><b>{draft.intent==='team_error'?'纠正':'回复'}{response&&response.author==='core'?'核心群':'原消息'}</b>
          <small>{response&&response.text||draft.task_id||draft.reply_to}</small></span>
        <button className="x" aria-label="取消回复" onClick={clear}><Icon name="x" size={12}/></button></div>}
      {references.map(id=>{
        const link=targets.find(v=>v.id===id)
        return <div className="att ref" key={id} title={id}><span className="th2"><Icon name="link"/></span>
          <span className="t"><b>{link?.kind||'引用'}</b><small>{link?.title||id}</small></span>
          <button className="x" aria-label={'移除引用 '+id} onClick={()=>change({reference:undefined,
            references:references.filter(v=>v!==id)})}><Icon name="x" size={12}/></button></div>
      })}
      {state.staging?.map((f,i)=><div className="att" key={i}><span className="th2"><Icon name="upload"/></span>
        <span className="t"><b>{f.name}</b><small>{sizeText(f.size)} · 暂存中</small></span><span className="pr"><i/></span></div>)}
      {!!draft.media.length&&<>
        <Files files={draft.media} busy={busy} remove={id=>run(async()=>{
          await window.e0.discard(id);change(prev=>({media:prev.media.filter(f=>f.id!==id)}))
        })}/>
        <span className="trayn">{draft.media.length} / 6 件 · {sizeText(draft.media.reduce((n,f)=>n+f.size,0))} / 32 MiB</span>
      </>}
    </div>
    <div id="drop"><div>松开即可附加<small>每条消息最多 6 件，合计 32 MiB 以内</small></div></div>
    <div className="bar2">
      <button className="tile solid" id="talkTile" style={vars({'--c':color.blue})} aria-label={toggle}
        onClick={()=>talk(!talking)}><Icon name="chat" size={17}/></button>
      <button className="clip" id="clip" aria-label="附加文件、图片或录屏" title="附件" disabled={busy||closed}
        onClick={()=>fileInput.current?.click()}><Icon name="clip" size={17}/></button>
      <textarea id="say" rows={1} autoComplete="off" aria-label="发给核心群" ref={input}
        placeholder={ended?'这个目标'+goal?.status+'，可以查看记录':closed?'后台已停止，启动后可以继续':!goal&&!view.tasks.length?'告诉核心群想做的事…':'和核心群说点什么…'}
        value={draft.text} readOnly={ended||!!state.afterSend} onChange={e=>change({text:e.target.value})}
        onPaste={e=>{if(e.clipboardData.files.length){e.preventDefault();talk(true);upload(e.clipboardData.files)}}}
        onKeyDown={e=>{
          if(e.nativeEvent.isComposing||e.keyCode===229)return
          if(e.key==='Escape'&&!draft.text&&tray){
            e.preventDefault()
            run(async()=>{
              for(const f of draft.media)await window.e0.discard(f.id)
              change({reply_to:undefined,intent:undefined,reference:undefined,references:undefined,task_id:undefined,media:[]})
            })
          }
          if(e.key==='Enter'&&!e.shiftKey){
            e.preventDefault()
            if(!busy&&!closed){talk(true);send()}
          }
        }}/>
      {!!count&&<button id="askchip" onClick={()=>{
        if(asks.length)chat(locate(asks[0]))
        else if(keys.length===1)open('review',keys[0].id)
        else go('personal')
      }}><i/><span>待决定 {count}</span></button>}
      <button id="up" aria-label="发送" title={ready?'发送（回车）':'先输入内容'} className={'up'+(ready?' send':'')}
        disabled={!ready||busy||closed} onClick={()=>{talk(true);send()}}><Icon name="send" size={17}/></button>
    </div>
    <input ref={fileInput} aria-label="选择媒体" hidden type="file" multiple accept={accept}
      onChange={e=>{if(e.target.files?.length){talk(true);upload(e.target.files)} e.target.value=''}}/>
    {error&&<button className="compose-error" role="alert" onClick={()=>change({})}>{error}<Icon name="x"/></button>}
    {!ended&&picker&&<LinkPicker scoped={!!draft.references?.length} close={()=>setPicker(false)}
      choose={link=>change(previous=>{
        const list=previous.references??(previous.reference?[previous.reference]:[])
        if(link.goal_id!==view.goal_id)return {reference:link.id,references:undefined}
        const single=!list.length&&['目标','任务','成果','决定','回执'].includes(link.kind)
        return single?{reference:link.id}:{reference:undefined,references:[...new Set([...list,link.id])]}
      })}/>}
  </>
  return {field, sent, upload, depth, setDrag, drag, tray, setPicker, reply}
}

function Question({ decision: d, reply }: { decision: Decision; reply: () => void }) {
  const { refresh, report, goal } = useWorkspace()
  const [selected, setSelected] = useState('')
  const [request, setRequest] = useState(() => crypto.randomUUID())
  const { busy, run, error } = useSubmit()
  return <div className="dec">
    <div className="q"><Chip state={pending(d.status) ? '理解存疑' : d.status}/>{d.title}</div>
    {pending(d.status)&&!isPast(goal) ? <div className="ops">
      {d.options?.map(option => <button key={option} className={'op' + (selected === option ? ' on' : '')}
        aria-pressed={selected === option} disabled={busy} onClick={() => {
          if (option === selected) return
          setSelected(option)
          setRequest(crypto.randomUUID())
        }}>
        {selected === option && <Icon name="check" size={13} weight={2.4}/>}{option}
      </button>)}
      {!!d.options?.length && <button className="op" disabled={busy} onClick={reply}>其他…</button>}
      <button className="op pri" disabled={busy || (!!d.options?.length && !selected)} onClick={() => {
        if (!selected) return reply()
        run(async () => {
          await window.e0.send({ request_id: request, goal_id: locate(d).goal_id,
            reply_to: d.message_id, text: selected, media: [] })
          refresh().catch(report)
        })
      }}>回复</button>
    </div> : d.answer && <p>{d.answer}</p>}
    {d.basis && <div className="ask-f"><small><Icon name="info" size={13}/>{d.basis}</small></div>}
    <Feedback error={error}/>
  </div>
}

function Proposal({ decision: d }: { decision: Decision }) {
  const { control, go, view } = useWorkspace()
  const goal = view.goals.find(p => p.id === d.goal_id)
  const [edit, setEdit] = useState(false)
  const { busy, run, error } = useSubmit()
  const current = goal?.grant ?? view.default_grant
  const changes: { label: string; before: string; after: string; approved?: string }[] =
    d.changes?.map(change => ({ ...change })) ?? []
  if (!changes.length) {
    if (d.goal) changes.push({ label: '目标', before: goal?.goal || '', after: d.goal })
    if (d.grant) {
      const before = current.roots.join('、')
      const after = d.grant.roots.join('、')
      if (before !== after) changes.push({ label: '可写目录', before: before || '无', after: after || '无' })
      for (const key of ['network', 'overage'] as const) {
        if (d.grant[key] !== current[key]) changes.push({
          label: key === 'network' ? '联网' : '付费超额',
          before: current[key] ? '允许' : '不允许', after: d.grant[key] ? '允许' : '不允许',
        })
      }
    }
  }
  function approved(label: string, requested: string, applied: string) {
    if (requested === applied) return
    const existing = changes.find(c => c.label === label)
    if (existing) existing.approved = applied
    else changes.push({ label, before: requested, after: requested, approved: applied })
  }
  if (d.goal && d.approved_goal) approved('目标', d.goal, d.approved_goal)
  if (d.grant && d.approved_grant) {
    approved('可写目录', d.grant.roots.join('、') || '无', d.approved_grant.roots.join('、') || '无')
    for (const key of ['network', 'overage'] as const) {
      approved(key === 'network' ? '联网' : '付费超额',
        d.grant[key] ? '允许' : '不允许', d.approved_grant[key] ? '允许' : '不允许')
    }
  }
  const modified = changes.some(c => c.approved != null)
  const decide = (action: 'approve' | 'reject') => run(() => control({ action, id: d.id, rev: d.rev }))
  const waiting=pending(d.status)
  return <div className={'dec'+(waiting?'':d.status==='已批准'?' done':' void')}>
    <div className="q">{d.title} <span className="idf">{d.id}</span>{!waiting&&<Chip state={d.status}/>}</div>
    <div className="dif">
      {changes.map((row,i)=><div key={i}><span>{row.label}</span>
        <div>{row.before||'无'} → {row.after}{modified&&<b> · 批准后 {row.approved??row.after}</b>}</div></div>)}
      {d.text&&<div><span>影响</span><div>{d.text}</div></div>}
      {d.basis&&<div><span>依据</span><div>{d.basis}</div></div>}
    </div>
    <Feedback error={error}/>
    <div className="ops">
      {waiting&&!isPast(goal)&&<>
        <button className="op pri" onClick={()=>decide('approve')} disabled={busy}><Icon name="check" size={14}/>批准</button>
        <button className="op" onClick={()=>decide('reject')} disabled={busy}>拒绝</button>
        {(d.grant||d.goal)&&<button className="op" disabled={busy} onClick={()=>setEdit(true)}>修改范围</button>}
      </>}
      <button className="lk" onClick={()=>go('grant',d.goal_id)}>在目标与授权中查看</button>
    </div>
    {edit&&!isPast(goal)&&<ScopeEditor proposal={d} goal={goal} close={()=>setEdit(false)}/>}
  </div>
}

function ApprovalLine({item:p}:{item:ApprovalSummary&{state?:string}}){
  const {profile,view,open,refresh,chat}=useWorkspace()
  const {error,run,busy}=useSubmit()
  const human=p.author==='human'
  const name=human?profile.name:memberName(view.members,p.author)
  const result=p.state==='applied'?p.kind==='kernel'?'已允许换版 · 当前仍运行原版本':'已生效':p.state==='invalidated'?'已作废 · 需要重新提议':human?'已取消':'未采纳'
  return <article className="m" id={'proposal-'+p.id}>
    <div className="mh"><span className="ri"><Icon name="finger"/></span><b>{name}</b> · {time(p.created_at)}
      <span className="mact"><button onClick={()=>chat({goal_id:p.goal_id||'',references:[p.id]})}>引用</button></span></div>
    <div className={'dec '+(!p.state?'prop':p.state==='applied'?'done':'void')}>
      <div className="kind" title={p.id}><Icon name="finger" size={13}/>{p.state?result:'等待确认'}</div>
      <div className="q">{p.reason}</div>
      {!p.state&&<>
        <div className="dif"><div><span>改动对象</span><div>{kinds[p.kind]||p.kind}</div></div>
          <div><span>提议人</span><div>{name}</div></div>
          <div><span>确认前</span><div>团队照常工作，改动不生效</div></div></div>
        <div className="ops"><button className="op pri" onClick={()=>open('review',p.id)}>查看差异并确认</button>
          <button className="op plain" disabled={busy} onClick={()=>run(async()=>{await window.e0.reject(p.id);await refresh()})}>
            {human?'取消提议':'不采纳'}</button></div>
        <Feedback error={error}/>
      </>}
    </div>
  </article>
}

function Entry({message:m,reply,task,decision}:{message:Message;reply:(correction?:boolean)=>void;task?:Task;decision?:Decision}) {
  const {view,chat,go,profile,route,report,open,goal}=useWorkspace()
  const human=m.author==='human',core=m.author==='core'
  const source=view.messages.find(row=>row.id===m.reply_to)
  const refs=m.references?.length?m.references:m.reference?[m.reference]:[]
  const highlight=route.message_id===m.id?' hl':''
  const member=view.members.find(x=>x.id===m.member_id)
  const name=human?profile.name:core?member?roles[member.role]:'核心群':'e0'
  const status=task?.status??m.status
  const product=m.artifact_id&&view.artifacts.find(a=>a.id===m.artifact_id)
  const receiptTask=task?.id||product&&product.task_id
  const receiptGoal=task?.goal_id??(product?product.goal_id:m.goal_id)
  function follow(id:string) {
    const g=view.goals.find(g=>g.id===id)
    if(g)return go('goal',g.id)
    const t=view.tasks.find(t=>t.id===id)??view.collaboration?.assignments.find(t=>t.id===id)
    if(t)return go('task',t.goal_id,t.id)
    const a=view.artifacts.find(a=>a.id===id)
    if(a)return go('artifacts',a.goal_id,a.id)
    const d=view.decisions.find(d=>d.id===id)
    if(d)return chat(locate(d))
    if(view.members.some(m=>m.id===id))return go('member',undefined,id)
    if(id==='core')return go('members')
    const group=view.collaboration?.groups.find(g=>g.id===id)
    if(group)return go('group',group.goal_id,id)
    if(view.messages.some(v=>v.id===id))return chat({goal_id:view.goal_id,message_id:id})
    if(view.approval?.pending.some(p=>p.id===id))return open('review',id)
    window.e0.openMonitor({event_id:id}).catch(report)
  }
  const action=<span className="mact">{!isPast(goal)&&<button className="reply" onClick={()=>reply()}>回复</button>}
    {core&&!isPast(goal)&&<button onClick={()=>reply(true)}>纠正</button>}
    {task&&<button onClick={()=>go('task',task.goal_id,task.id)}>任务</button>}</span>
  return <article className={'m msg '+(human?'me':core?'':'sysm')+(highlight?' located':'')} data-message={m.id} id={'msg-'+m.id}>
    {!human&&<div className="mh"><span className="ri"><Icon name={core?'hub':'inbox'}/></span>
      <b>{name}</b>{core&&m.member_id} · {time(m.created_at)}
      {core&&(m.overturned_by||m.correction_event)&&<button className="chip err" title={m.overturned_by?'查看纠正消息':'查看纠错记录'}
        onClick={()=>m.overturned_by?chat({goal_id:view.goal_id,message_id:m.overturned_by}):
          window.e0.openMonitor({event_id:m.correction_event}).catch(report)}>已被推翻</button>}
      {decision?.kind==='idea'&&<span className="kt">新想法</span>}{action}</div>}
    {m.reply_to&&<button className="qt reply-target" onClick={()=>chat({goal_id:view.goal_id,message_id:m.reply_to})}>
      <i/><b>{m.intent==='team_error'?'纠正':source?.author==='human'?profile.name:'回复'}</b><span>{source?.text||'查看原消息'}</span></button>}
    {refs.map(id=><button key={id} className="qt msg-ref" onClick={()=>follow(id)}><i/><b>引用</b><span>{id}</span></button>)}
    {m.text&&decision?.kind!=='proposal'&&!(decision?.kind==='question'&&m.text===decision.title)&&
      <div className={(human?'bub'+(m.intent==='team_error'?' fix':''):'tx')+highlight}>{core?<Body text={m.text}/>:m.text}</div>}
    {!!m.media?.length&&<Files files={m.media} at={m.created_at}/>}
    {decision?.kind==='question'&&<Question decision={decision} reply={reply}/>}
    {decision?.kind==='proposal'&&<Proposal decision={decision}/>}
    {(m.artifact_id||!!m.receipts?.length)&&<div className="ev2">
      {m.artifact_id&&<button className="chip acc" onClick={()=>follow(m.artifact_id!)}><Icon name="doc"/>交付成果</button>}
      {m.receipts?.map(id=><button key={id} className="chip" onClick={()=>follow(id)}><Icon name="receipt"/>{id}</button>)}
      {!!m.receipts&&(m.receipt_count??0)>m.receipts.length&&(receiptTask?
        <button className="chip" onClick={()=>window.e0.openMonitor({goal_id:receiptGoal,task_id:receiptTask}).catch(report)}>全部 {m.receipt_count} 条记录</button>:
        <span className="chip">共 {m.receipt_count} 条记录</span>)}
    </div>}
    {human&&<><small>{action}{time(m.created_at)}</small><div className={'rc'+((task?task.status:status)==='已完成'?' done':'')}>
      <span><i/>已收到</span><span className="sep">→</span>
      <span><i className={task?.member_id?'':'wait'}/>{task?.member_id?memberName(view.members,task.member_id)+' 接手':status==='已完成'?'e0 已处理':'待接手'}</span>
      <span className="sep">→</span>
      {task?<button onClick={()=>go('task',task.goal_id,task.id)} title={task.progress||task.title}>
        <i className={actions.has(task.status)?'cur':''}/><span className="ellipsis">{actions.has(task.status)&&task.progress||task.status}</span>
      </button>:<span><i className={status?'':'wait'}/>{status||'等待处理'}</span>}
      {task&&actions.has(task.status)&&<Stop task={task}/>}</div></>}
  </article>
}

export function Chat() {
  const { view, route, go, streams, loadEarlier, search, goal, talking, talk, chat } = useWorkspace()
  const { field, sent, upload, depth, setDrag, drag, tray, setPicker, reply } = useComposer()
  const list = useRef<HTMLDivElement>(null)
  const pinned = useRef(true)
  const previous = useRef<{ id: string; offset: number } | null>(null)
  const located = useRef<typeof route | null>(null)

  const messages = view.messages
  const changes=[...(view.approval?.pending??[]),...(view.approval?.history??[])]
    .filter(p=>(p.goal_id||'')===view.goal_id).sort((a,b)=>a.created_at-b.created_at)
  const conversation=[...messages,...changes].sort((a,b)=>a.created_at-b.created_at)
  const index=new Map(messages.map((m,i)=>[m.id,i]))
  const tasks = new Map(view.tasks.map(t => [t.id, t]))
  const sources = new Map(view.tasks.filter(t => t.message_id).map(t => [t.message_id, t]))
  const decisions = new Map(view.decisions.map(d => [d.message_id, d]))
  const inProgress = currentTasks(view).filter(t => streams.has(t.id))

  useLayoutEffect(() => {
    const node = list.current
    if (!node) return
    const requested = route.message_id && located.current !== route
      ? document.getElementById('msg-' + route.message_id) : null
    if (requested) {
      requested.scrollIntoView({ block: 'center' })
      located.current = route
      pinned.current = node.scrollHeight - node.scrollTop - node.clientHeight < 48
    } else if (previous.current) {
      const start = document.getElementById('msg-' + previous.current.id)
      if (start) node.scrollTop += start.offsetTop - previous.current.offset
      previous.current = null
    } else if (sent.current || pinned.current) {
      node.scrollTop = node.scrollHeight
      pinned.current = true
      sent.current = false
    }
  }, [route, messages, streams, sent, talking])

  useEffect(() => {
    const node = list.current!
    const resize = new ResizeObserver(() => { if (pinned.current) node.scrollTop = node.scrollHeight })
    resize.observe(node)
    return () => resize.disconnect()
  }, [])

  async function earlier(first: Message) {
    const top = document.getElementById('msg-' + first.id)
    if (top) previous.current = { id: first.id, offset: top.offsetTop }
    try { await loadEarlier(first.seq) }
    catch (reason) { previous.current = null; throw reason }
  }

  useEffect(()=>{document.querySelector('#threads .thr.on')?.scrollIntoView({block:'nearest',inline:'nearest'})},[view.goal_id,talking])
  const pages=view.goals.filter(g=>g.id===view.goal_id||!isPast(g))
  const threads=pages.slice(0,3)
  if(goal&&!threads.includes(goal))threads.splice(-1,1,goal)
  return <section id="talk" aria-label="与核心群的对话" className={(talking?'open':'')+(tray?' tray':'')+(drag?' drag':'')}
    onDragEnter={e => {
      if (isPast(goal) || !e.dataTransfer.types.includes('Files')) return
      e.preventDefault()
      depth.current++
      setDrag(true)
    }} onDragLeave={() => {
      depth.current = Math.max(0, depth.current - 1)
      if (!depth.current) setDrag(false)
    }} onDragOver={e => e.preventDefault()} onDrop={e => {
      e.preventDefault()
      depth.current = 0
      setDrag(false)
      talk(true);upload(e.dataTransfer.files)
    }}>
      <div className="th" inert={!talking}>
        <div id="threads">{[{id:'',name:'总对话'},...threads].map(t=>
          <button key={t.id} title={t.name} data-goal={t.id} aria-current={view.goal_id===t.id?'page':undefined} className={'thr'+(view.goal_id===t.id?' on':'')} onClick={()=>chat({goal_id:t.id})}>{t.name}</button>)}
          {pages.length>threads.length&&<button className="thr more" onClick={()=>go('goals')}>全部</button>}
        </div>
        <button className="fold" title="引用对象" disabled={isPast(goal)} aria-label="引用对象" onClick={()=>setPicker(true)}><Icon name="link"/></button>
        <button className="fold" title="搜索对话" aria-label="搜索对话" onClick={search}><Icon name="search"/></button>
        <button className="fold" id="fold" aria-label="收起对话" onClick={()=>talk(false)}><Icon name="down"/></button>
      </div>
      <div id="msgs" ref={list} aria-label="对话记录" inert={!talking} aria-hidden={!talking}
        onScroll={e => {
          const n = e.currentTarget
          pinned.current = n.scrollHeight - n.clientHeight - n.scrollTop < 48
        }}>
        {conversation.map(m=>{
          if('digest' in m)return <ApprovalLine key={m.id} item={m}/>
          const i=index.get(m.id)!
          return <Fragment key={m.id}>
          {(i === 0 ? view.has_more : !!m.previous_seq && messages[i - 1].seq < m.previous_seq) &&
            <ActionButton className="more2" action={() => earlier(m)}>
              <Icon name="up" size={13}/>查看更早的消息
            </ActionButton>}
          {(!i || !sameDay(m.created_at, messages[i - 1].created_at)) && <div className="day">
            {sameDay(m.created_at, Date.now()) && '今天 · '}{day(m.created_at)}
          </div>}
          <Entry message={m} reply={correction => reply(m,correction)} task={m.task_id ? tasks.get(m.task_id) : sources.get(m.id)}
            decision={decisions.get(m.id)}/>
        </Fragment>})}
        {inProgress.map(t => {
          const update = streams.get(t.id)!
          return <div className="m msg" key={t.id}>
            <div><div className="mh"><Icon name="hub"/><b>核心群</b>
              <span>{memberName(view.members, update.member_id || t.member_id)}</span>
              <Chip state={t.status} small/></div>
              <div className="tx">{update.text}</div>
            </div>
          </div>
        })}
        {!conversation.length && !inProgress.length && <Empty>暂无消息</Empty>}
      </div>
      {field}
    </section>
}
