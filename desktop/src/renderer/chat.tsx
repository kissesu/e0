import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { kinds } from './approvals'
import { runtimeNames } from './runtimes'
import type { ApprovalSummary, Decision, Media, Message, Task } from '../api'
import {
  actions, ActionButton, currentTasks, day, Empty, roles, sizeText, explain, Feedback, locate, memberName,
  isPast, pending, sameDay, Stop, time, useSubmit, useConversation,
} from './common'
import { Chip, Icon } from './icons'
import { vars, color, jumpColor, Pop } from './kit'
import { goalColor } from './marks'
import { Body, plainLine } from './body'
import { ActivityFeed, Fold, Members, UpdateFold, foldUpdates } from './turn-feed'
import { confirmed } from '../live/diff'
import { foldTurns, stateText, type Row, type Turn } from './turns'
import { TalkResize, useTurnList } from './talk-layout'
import { accept, Files, stage, maximumSize } from './media'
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
function referencesOf(draft:Pick<Draft,'reference'|'references'>) {
  return [...new Set([...(draft.reference?[draft.reference]:[]),...(draft.references??[])])]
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
function useComposer(switching:boolean) {
  const { view, inbox, route:current, refresh, report, talking, talk, goal, open, chat, go, desktop, discuss } = useConversation()
  const route=discuss?.destination??current
  const key = JSON.stringify([view.dataset, view.goal_id])
  const transient=!!discuss
  const state = useMemo<Composer>(() => (!transient&&drafts.get(key)) || { draft: fresh(), busy: false, error: '' }, [key,transient])
  const cleanup=()=>{
    if(transient&&!state.busy&&!state.notify){
      for(const file of state.draft.media)void window.e0.discard(file.id).catch(report)
      state.draft=fresh()
    }
  }
  const { draft, busy, error } = state
  const [, redraw] = useState(0)
  useLayoutEffect(() => {
    state.notify = () => redraw(n => n + 1)
    return () => { delete state.notify;cleanup() }
  }, [state])
  const [picker, setPicker] = useState(false)
  const [drag, setDrag] = useState(false)
  const input = useRef<HTMLTextAreaElement>(null)
  const fileInput = useRef<HTMLInputElement>(null)
  const sent = useMemo(() => ({ current: false }), [state])
  const depth = useRef(0)
  function publish() {
    if(transient){state.notify?.();cleanup();return}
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
  function appendLinks(previous:Draft,added:string[]) {
    // 只有能确认属于当前目标的引用才能进入批量核对；旧的跨目标引用仍用原字段发送。
    const promote=previous.reference&&linkTargets(view).some(link=>link.id===previous.reference&&link.goal_id===view.goal_id)
    const reference=promote?undefined:previous.reference
    const references=[...new Set([...referencesOf(previous),...added])].filter(id=>id!==reference)
    return {reference,references}
  }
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
        return { ...edit, ...appendLinks({...previous,...edit},route.references) }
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
  const send = () => !switching && ready && run(async () => {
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
    if(!edits.length)discuss?.finish()
    refresh().catch(report)
    requestAnimationFrame(() => { if (state.notify) input.current?.focus() })
  })
  const references=referencesOf(draft)
  function mergeDiscussion(){
    const current=drafts.get(key)??{draft:fresh(),busy:false,error:''}
    if(current.busy)throw new Error('工作区正在发送，请稍候')
    const media=[...current.draft.media,...draft.media]
    if(media.length>6||media.reduce((n,f)=>n+f.size,0)>maximumSize)throw new Error('合并后的附件超过每条消息的上限')
    const previous=current.draft
    const refs=appendLinks(previous,references)
    current.draft=patchDraft(previous,{text:[previous.text,draft.text].filter(Boolean).join('\n'),media,
      ...(!previous.task_id&&!previous.reply_to?{reply_to:draft.reply_to,task_id:draft.task_id,intent:draft.intent}:{}),
      ...refs})
    drafts.set(key,current)
    state.draft=fresh()
  }
  const keep=()=>run(async()=>{mergeDiscussion();discuss?.keep()})
  useLayoutEffect(()=>{
    const save=discuss?.preserve
    if(!save)return
    save.current=()=>{
      if(state.busy)throw new Error('讨论正在发送或添加附件，请稍候')
      if(draft.text.trim()||draft.media.length)mergeDiscussion()
    }
    return ()=>{save.current=undefined}
  })
  const tray=Boolean(state.staging?.length||draft.media.length||draft.reply_to||draft.task_id||references.length)
  const {questions,changes,proposals,total}=inbox
  const [anchor,chooseThread]=useState<HTMLElement>()
  const destination=goal?plainLine(goal.name)||'目标':'总对话'
  const closed=ended||desktop?.status==='stopped'||desktop?.status==='stopping'
  const toggle=talking?'收起对话':'展开对话'
  const response=draft.reply_to&&view.messages.find(m=>m.id===draft.reply_to)
  const clear=()=>change({reply_to:undefined,task_id:undefined,intent:undefined})
  const targets=linkTargets(view)
  useEffect(()=>{
    if(talking&&!switching&&!document.querySelector('dialog[open]'))input.current?.focus()
  },[talking,state,switching])
  const field=<>
    <div id="tray" inert={switching}>
      {(draft.reply_to||draft.task_id)&&<div className="att reply" title={draft.task_id||draft.reply_to}><span className="th2"><Icon name="back"/></span>
        <span className="t"><b>{draft.intent==='team_error'?'纠正':'回复'}{response&&response.author==='core'?'核心群':'原消息'}</b>
          <small>{response&&plainLine(response.text)||'关联消息'}</small></span>
        <button className="x" aria-label="取消回复" onClick={clear}><Icon name="x" size={12}/></button></div>}
      {references.map(id=>{
        const link=targets.find(v=>v.id===id)
        return <div className="att ref" key={id} title={id}><span className="th2"><Icon name="link"/></span>
          <span className="t"><b>{link?.kind||'引用'}</b><small>{plainLine(link?.title||discuss?.destination.labels?.[id]||'')||'关联对象'}</small></span>
          <button className="x" aria-label={'移除引用 '+id} onClick={()=>change({reference:draft.reference===id?undefined:draft.reference,
            references:draft.references?.filter(v=>v!==id)})}><Icon name="x" size={12}/></button></div>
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
    <div className="bar2" inert={switching}>
      <button className="tile solid" id="talkTile" disabled={transient&&busy} style={vars({'--c':color.blue})} aria-label={toggle}
        onClick={()=>talk(!talking)}><Icon name="chat" size={17}/></button>
      <button className="clip" id="clip" aria-label="附加文件、图片或录屏" title="附件" disabled={busy||closed}
        onClick={()=>fileInput.current?.click()}><Icon name="clip" size={17}/></button>
      <button id="destination" aria-label={'发送到'+destination} title={destination} disabled={transient}
        aria-haspopup="dialog" aria-expanded={!!anchor} onClick={e=>chooseThread(e.currentTarget)}>
        <span>{destination}</span><Icon name="down" size={12}/></button>
      {anchor&&<Pop id="thread-list" title="切换对话" anchor={anchor} close={()=>chooseThread(undefined)}>
        {[{id:'',name:'总对话'},...view.goals].map(g=>
          <button key={g.id} data-goal={g.id} aria-current={g.id===view.goal_id?'page':undefined}
            onClick={()=>{chooseThread(undefined);chat({goal_id:g.id},false)}}>
            <Icon name={g.id===view.goal_id?'check':'chat'} size={15}/><span>{plainLine(g.name)||'目标'}</span>
            {'status' in g&&isPast(g)&&<small>{g.status}</small>}</button>)}
      </Pop>}
      <textarea id="say" rows={1} autoComplete="off" aria-label="发给核心群" ref={input}
        placeholder={ended?'这个目标'+goal?.status+'，可以查看记录':closed?'宿主已停止，启动后可以继续':!goal&&!view.tasks.length?'告诉核心群想做的事…':'和核心群说点什么…'}
        value={draft.text} readOnly={ended||!!state.afterSend} onChange={e=>change({text:e.target.value})}
        onPaste={e=>{if(e.clipboardData.files.length){e.preventDefault();talk(true);upload(e.clipboardData.files)}}}
        onKeyDown={e=>{
          if(e.nativeEvent.isComposing||e.keyCode===229)return
          if(e.key==='Escape'&&discuss){e.preventDefault();if(!busy)discuss.finish();return}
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
      {!!total&&<button id="askchip" onClick={()=>{
        if(total>1)go('now',undefined,'pending')
        else if(questions.length||changes.length)chat(locate(questions[0]??changes[0]))
        else open('review',proposals[0].id)
      }}><i/><span>待决定 {total}</span></button>}
      <button id="up" aria-label="发送" data-tip={ready?'发送（回车）':'发送'} className={'up'+(ready?' send':'')}
        disabled={switching||!ready||busy||closed} onClick={()=>{talk(true);send()}}><Icon name="send" size={23} weight={2.2}/></button>
    </div>
    <input ref={fileInput} aria-label="选择媒体" hidden type="file" multiple accept={accept}
      onChange={e=>{if(e.target.files?.length){talk(true);upload(e.target.files)} e.target.value=''}}/>
    {error&&<button className="compose-error" role="alert" onClick={()=>change({})}>{error}<Icon name="x"/></button>}
    {!ended&&picker&&<LinkPicker scoped={transient||!!draft.references?.length} close={()=>setPicker(false)}
      choose={link=>change(previous=>{
        if(link.goal_id!==view.goal_id)return {reference:link.id}
        if(!referencesOf(previous).length&&['目标','任务','成果','决定','回执'].includes(link.kind))return {reference:link.id}
        if(link.id===previous.reference)return {}
        return appendLinks(previous,[link.id])
      })}/>}
  </>
  return {field, keep,busy, sent, upload, depth, setDrag, drag, tray, setPicker, reply, chooseThread}
}

function Question({ decision: d, reply }: { decision: Decision; reply: () => void }) {
  const { refresh, report, goal } = useConversation()
  const [selected, setSelected] = useState('')
  const [request, setRequest] = useState(() => crypto.randomUUID())
  const { busy, run, error } = useSubmit()
  return <div className="dec">
    <div className="q"><Chip state={pending(d.status) ? '待决定' : d.status}/><Body text={d.title} lines={12}/></div>
    {pending(d.status)&&!isPast(goal) ? <div className="ops">
      {d.options?.map((option,i) => <button key={option} className={'op'+(selected===option?' on':!i&&!selected?' pri':'')}
        aria-pressed={selected === option} disabled={busy} onClick={() => {
          if (option === selected) return
          setSelected(option)
          setRequest(crypto.randomUUID())
        }}>
        {selected === option && <Icon name="check" size={13} weight={2.4}/>}{option}
      </button>)}
      {!!d.options?.length && <button className="op plain" disabled={busy} onClick={reply}>其他…</button>}
      <button className={d.options?.length&&!selected?'op plain':'op pri'} disabled={busy || (!!d.options?.length && !selected)} onClick={() => {
        if (!selected) return reply()
        run(async () => {
          await window.e0.send({ request_id: request, goal_id: locate(d).goal_id,
            reply_to: d.message_id, text: selected, media: [] })
          refresh().catch(report)
        })
      }}>回复</button>
    </div> : d.answer && <Body text={d.answer} lines={12}/>}
    {d.basis && <div className="ask-f"><Icon name="info" size={13}/><Body text={d.basis} lines={12}/></div>}
    <Feedback error={error}/>
  </div>
}

function Proposal({ decision: d }: { decision: Decision }) {
  const { control, go, view } = useConversation()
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
      if (runtimeNames(current)!==runtimeNames(d.grant)) changes.push({label:'运行环境',before:runtimeNames(current),after:runtimeNames(d.grant)})
      if (before !== after) changes.push({ label: '可写目录', before: before || '无', after: after || '无' })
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
    approved('运行环境',runtimeNames(d.grant),runtimeNames(d.approved_grant))
    approved('可写目录', d.grant.roots.join('、') || '无', d.approved_grant.roots.join('、') || '无')
  }
  const modified = changes.some(c => c.approved != null)
  const decide = (action: 'approve' | 'reject') => run(() => control({ action, id: d.id, rev: d.rev }))
  const waiting=pending(d.status)
  return <div className={'dec'+(waiting?'':d.status==='已批准'?' done':' void')}>
    <div className="q">{waiting&&<Chip state="待决定"/>}<Body text={d.title} lines={12}/><details className="body-details"><summary>详情</summary>{d.id}</details>{!waiting&&<Chip state={d.status}/>}</div>
    <div className="dif">
      {changes.map((row,i)=><div key={i}><span>{row.label}</span>
        <div>{row.before||'无'} → {row.after}{modified&&<b> · 批准后 {row.approved??row.after}</b>}</div></div>)}
      {d.text&&<div><span>影响</span><div><Body text={d.text} lines={12}/></div></div>}
      {d.basis&&<div><span>依据</span><div><Body text={d.basis} lines={12}/></div></div>}
    </div>
    <Feedback error={error}/>
    <div className="ops">
      {waiting&&!isPast(goal)&&<>
        <button className="op ok" onClick={()=>decide('approve')} disabled={busy}><Icon name="check" size={14}/>批准</button>
        <button className="op plain" onClick={()=>decide('reject')} disabled={busy}>拒绝</button>
        {(d.grant||d.goal)&&<button className="op plain" disabled={busy} onClick={()=>setEdit(true)}>修改范围</button>}
      </>}
      <button className="lk" {...jumpColor(d.goal_id&&goalColor(d.goal_id))} onClick={()=>go('grant',d.goal_id)}>在目标与授权中查看</button>
    </div>
    {edit&&!isPast(goal)&&<ScopeEditor proposal={d} goal={goal} close={()=>setEdit(false)}/>}
  </div>
}

function ApprovalLine({item:p}:{item:ApprovalSummary&{state?:string;resolved_at?:number}}){
  const {profile,view,open,refresh,chat}=useConversation()
  const {error,run,busy}=useSubmit()
  const human=p.author==='human'
  const name=human?profile.name:memberName(view.members,p.author)
  const result=p.state==='applied'?p.kind==='kernel'?'已允许换版 · 当前仍运行原版本':'已生效':p.state==='invalidated'?'已作废 · 需要重新提议':human?'已取消':'未采纳'
  return <article className="m" id={'proposal-'+p.id}>
    <div className="mh"><span className="ri"><Icon name="finger"/></span><b>{name}</b> · {time(p.created_at)}
      <span className="mact"><button onClick={()=>chat({goal_id:p.goal_id||'',references:[p.id]})}>引用</button></span></div>
    <div className={'dec '+(!p.state?'prop':p.state==='applied'?'done':'void')}>
      <div className="kind" title={p.id}><Icon name="finger" size={13}/>{p.state==='applied'?confirmed(p)+(p.kind==='kernel'?' · '+result:''):p.state?result:'待决定'}</div>
      <div className="q"><Body text={p.reason} lines={12}/></div>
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

function Entry({message:m,reply,task,decision,process,showReceipt,collapse}:{message:Message;reply:(correction?:boolean)=>void
  task?:Task;decision?:Decision;process?:ReactNode;showReceipt?:boolean;collapse?:()=>void}) {
  const {view,chat,go,profile,route,report,open,goal,control}=useConversation()
  const human=m.author==='human',core=m.author==='core'
  const source=m.reply_to ? view.messages.find(row=>row.id===m.reply_to) : undefined
  const refs=referencesOf(m)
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
    {core&&m.kind==='answer'&&m.reply_to&&!isPast(goal)&&
      <ActionButton disabled={!!task?.work_mode&&task.work_mode!=='question'}
        action={()=>control({action:'require_work',id:m.id})}>{task?.work_mode&&task.work_mode!=='question'?'已安排处理':'要动手处理'}</ActionButton>}
    {task&&<button onClick={()=>go('task',task.goal_id,task.id)}>任务</button>}</span>
  return <article className={'m msg '+(human?'me':core?'':'sysm')+(highlight?' located':'')} data-message={m.id} id={'msg-'+m.id}>
    {!human&&<div className="mh"><span className="ri"><Icon name={core?'hub':'inbox'}/></span>
      <b>{name}</b>{core&&m.member_id} · {time(m.created_at)}
      {core&&(m.overturned_by||m.correction_event)&&<><span className="chip err">已被推翻</span><button className="lk" title={m.overturned_by?'查看纠正消息':'查看纠错记录'}
        onClick={()=>m.overturned_by?chat({goal_id:view.goal_id,message_id:m.overturned_by}):
          window.e0.openMonitor({event_id:m.correction_event}).catch(report)}>查看纠正</button></>}
      {decision?.kind==='idea'&&<span className="kt">新想法</span>}{action}</div>}
    {m.reply_to&&<button className="qt reply-target" onClick={()=>chat({goal_id:view.goal_id,message_id:m.reply_to})}>
      <i/><b>{m.intent==='team_error'?'纠正':source?.author==='human'?profile.name:'回复'}</b><span>{plainLine(source?.text||'')||'查看原消息'}</span></button>}
    {refs.map(id=>{
      const link=linkTargets(view).find(link=>link.id===id)
      const title=plainLine(link?.title||view.messages.find(row=>row.id===id)?.text||'')
      return <button key={id} className="qt msg-ref" onClick={()=>follow(id)}><i/><b>引用</b>
        <span>{title||link?.kind||'关联对象'}</span></button>
    })}
    {!!refs.length&&<details className="body-details ref-details"><summary>详情</summary>
      {refs.map(id=><button className="msg-ref" key={id} onClick={()=>follow(id)}><span>{id}</span></button>)}
    </details>}
    {m.text&&decision?.kind!=='proposal'&&!(decision?.kind==='question'&&m.text===decision.title)&&
      <div className={(human?'bub'+(m.intent==='team_error'?' fix':''):'tx')+highlight}><Body text={m.text} lines={12}/></div>}
    {!!m.media?.length&&<Files files={m.media} at={m.created_at}/>}
    {decision?.kind==='question'&&<Question decision={decision} reply={reply}/>}
    {decision?.kind==='proposal'&&<Proposal decision={decision}/>}
    {(m.artifact_id||!!m.receipts?.length)&&<div className="ev2">
      {m.artifact_id&&<button className="lk" onClick={()=>follow(m.artifact_id!)}><Icon name="doc"/>交付成果</button>}
      {!!m.receipts?.length&&<details className="body-details"><summary>回执详情</summary>
        {m.receipts.map(id=><button key={id} className="lk" onClick={()=>follow(id)}><Icon name="receipt"/>{id}</button>)}
      </details>}
      {!!m.receipts&&(m.receipt_count??0)>m.receipts.length&&(receiptTask?
        <button className="lk" onClick={()=>window.e0.openMonitor({goal_id:receiptGoal,task_id:receiptTask}).catch(report)}>全部 {m.receipt_count} 条记录</button>:
        <span className="chip">共 {m.receipt_count} 条记录</span>)}
    </div>}
    {human&&<><small>{action}<time>{time(m.created_at)}</time>
      {collapse&&<button type="button" className="turn-close" aria-expanded="true" onClick={collapse}>
        <Icon name="up" size={14}/>收起本轮
      </button>}
    </small>{process}
      {showReceipt&&<div className="fold-children"><div className="rc">
      <span><i/>已收到</span><span className="sep">→</span>
      <span><i className={task?.member_id?'':'wait'}/>{task?.member_id?memberName(view.members,task.member_id)+' 接手':status==='已完成'?'e0 已处理':'待接手'}</span>
      <span className="sep">→</span>
      {task?<button onClick={()=>go('task',task.goal_id,task.id)} title={plainLine(task.progress||task.title)}>
        <i className={actions.has(task.status)?'cur':''}/><span className="ellipsis">{actions.has(task.status)&&plainLine(task.progress||'')||task.status}</span>
      </button>:<span><i className={status?'':'wait'}/>{status||'等待处理'}</span>}
      {task&&actions.has(task.status)&&<Stop task={task}/>}</div></div>}</>}
  </article>
}

function TurnState({ turn, short = false }: { turn: Turn; short?: boolean }) {
  const [now, update] = useState(Date.now)
  useEffect(() => {
    if (turn.state !== 'working' || short) return
    const timer = setInterval(() => update(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [turn.state, short])
  return <span className={'turn-state ' + turn.state}>{stateText(turn, short, now)}</span>
}

export function Chat({switching=false}:{switching?:boolean}) {
  const { view, goal, talking, talk, discuss } = useConversation()
  const composer = useComposer(switching)
  const { field, busy, upload, depth, setDrag, drag, tray } = composer
  return <section id="talk" aria-label="与核心群的对话" aria-busy={busy||switching} className={'surface'+(talking?' open':'')+(tray?' tray':'')+(drag?' drag':'')}
    onDragEnter={e => {
      if (switching || isPast(goal) || !e.dataTransfer.types.includes('Files')) return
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
      if (!switching) { talk(true);upload(e.dataTransfer.files) }
    }}>
      {talking && <TalkResize/>}
      <Conversation key={view.goal_id+(discuss?'#discussion':'')} composer={composer} switching={switching}/>
      {field}
    </section>
}

// 切换时只重置本次对话的折叠与滚动状态，保留外框、调整手柄和输入区。
function Conversation({composer,switching}:{composer:ReturnType<typeof useComposer>;switching:boolean}) {
  const { view, go, streams, search, goal, talking, talk, chat, discuss } = useConversation()
  const { keep, busy, sent, setPicker, reply, chooseThread } = composer
  const { turns, lead, recent, tasks, sources, decisions } = useMemo(() => foldTurns(view), [view])
  const list = useTurnList(turns, recent, sent)
  const live = new Map(currentTasks(view).filter(t => streams.has(t.id)).map(t => [t.id, t]))
  const inProgress = (t: Task) => {
    const update = streams.get(t.id)!
    return <div className="m msg" key={t.id}>
      <div className="mh"><Icon name="hub"/><b>核心群</b>
        <span>{memberName(view.members, update.member_id || t.member_id)}</span>
        <Chip state={t.status} small/></div>
      <div className="tx"><Body text={update.text} lines={12}/></div>
    </div>
  }
  function entry(m: Row, process?: ReactNode, showReceipt?: boolean, turn?: Turn) {
    if ('digest' in m) return <ApprovalLine key={m.id} item={m}/>
    const past = turn?.until != null ? turn : undefined
    return <Entry key={m.id} message={m} reply={correction => reply(m, correction)}
      task={past?.task ? {...past.task,member_id:past.members[0],status:past.status,progress:past.status} : tasks.get(m.task_id || '') ?? sources.get(m.id)} decision={decisions.get(m.id)}
      process={process} showReceipt={showReceipt}
      collapse={turn && !recent.has(turn.id) ? () => list.toggle(turn) : undefined}/>
  }
  function renderTurn(turn: Turn, i: number) {
    const { human, task, members, first } = turn
    const expanded = list.expanded(turn), open = list.working(turn)
    const stream = human && task && turn.until == null && live.get(task.id)
    if (stream) live.delete(stream.id)
    const title = human && (plainLine(human.text) || human.media?.[0]?.name || '消息')
    const previous = turns[i - 1]?.first
    return <Fragment key={turn.id}>
      {turn.earlier && <ActionButton className="more2" action={() => list.earlier(first)}>
        <Icon name="up" size={13}/>查看更早的消息
      </ActionButton>}
      {(!previous || !sameDay(first.created_at, previous.created_at)) && <div className="day">
        {sameDay(first.created_at, Date.now()) && '今天 · '}{day(first.created_at)}
      </div>}
      <div className="talk-turn" id={list.turnId(turn.id)}>
        {!expanded ? <Fold open={false} toggle={() => list.toggle(turn)} kind="turn-summary">
          <b className="ellipsis">{title}</b>
          <small>{turn.replies} 条回复 · <TurnState turn={turn} short/></small>
        </Fold> : <>
          {human && entry(human, <Fold open={open} toggle={() => list.toggleProcess(turn)} kind="process">
            <Members ids={members}/>
            <span className="ellipsis">{members[0] || '核心群'}{members.length > 1 && ' 等 ' + members.length + ' 名成员'} · </span>
            <TurnState turn={turn}/>
          </Fold>, open, turn)}
          {open && <div className="fold-children">
            {foldUpdates(turn.process).map(group => group.length === 1 ? entry(group[0]) :
              <UpdateFold key={group[0].id} rows={group} focus={list.focus}>{group.map(m => entry(m))}</UpdateFold>)}
            {task && talking && <ActivityFeed compact since={turn.since} query={{
              goal_id: task.goal_id, group_id: 'core', task_id: task.id,
              ...(turn.until == null ? {} : { before: { at: turn.until, position: 0, id: '' } }),
            }}/>}
            {stream && inProgress(stream)}
          </div>}
          {turn.visible.map(m => entry(m))}
        </>}
      </div>
    </Fragment>
  }

  useEffect(()=>{document.querySelector('#threads .thr.on')?.scrollIntoView({block:'nearest',inline:'nearest'})},[view.goal_id,talking])
  const pages=view.goals.filter(g=>g.id===view.goal_id||!isPast(g))
  const threads=pages.slice(0,3)
  if(goal&&!threads.includes(goal))threads.splice(-1,1,goal)
  return <>
    <div className="th" inert={!talking}>
      {discuss?<><div id="threads"><b className="ellipsis">和核心群讨论 · {goal?plainLine(goal.name)||'目标':'总对话'}</b></div>
        <button className="continue-discussion" disabled={busy} onClick={keep}>在工作区继续</button></>:
      <div id="threads">{[{id:'',name:'总对话'},...threads.map(g=>({id:g.id,name:plainLine(g.name)||'目标'}))].map(t=>{
        const active=view.goal_id===t.id,details=active&&t.id==='e0-self'
        return <button key={t.id} {...jumpColor(t.id&&goalColor(t.id))} data-goal={t.id} aria-current={active?'page':undefined}
          data-tip={details?'查看目标':t.name} className={'thr'+(active?' on':'')}
          onClick={()=>details?go('goal',t.id):chat({goal_id:t.id})}>
          {t.name}{details&&<Icon name="right" size={12}/>}</button>
      })}
        {pages.length>threads.length&&<button className="thr more" aria-haspopup="dialog" onClick={e=>chooseThread(e.currentTarget)}>全部</button>}
      </div>}
      {!!recent.size && <div className="turn-actions">
        <button onClick={() => list.all(true)}>全部展开</button>
        <button onClick={() => list.all(false)}>全部折叠</button>
      </div>}
      <button className="fold" data-tip="引用对象" disabled={switching||isPast(goal)} aria-label="引用对象" onClick={()=>setPicker(true)}><Icon name="link"/></button>
      <button className="fold" title="搜索对话" aria-label="搜索对话" onClick={search}><Icon name="search"/></button>
      <button className="fold" id="fold" aria-label="收起对话" disabled={!!discuss&&busy} onClick={()=>talk(false)}><Icon name="x"/></button>
    </div>
    <div id="msgs" ref={list.list} aria-label="对话记录" inert={!talking||switching} aria-hidden={!talking}
      onScroll={list.onScroll}>
      {lead.map(m => entry(m))}
      {turns.map(renderTurn)}
      {[...live.values()].map(inProgress)}
      {!turns.length && !lead.length && !live.size && <Empty>暂无消息</Empty>}
    </div>
  </>
}
