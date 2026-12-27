import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { Decision, Media, Message, Task } from '../api'
import {
  actions, ActionButton, Avatar, currentTasks, day, Empty, explain, Feedback, Id, locate, memberName,
  pending, sameDay, Stop, time, useSubmit, useWorkspace,
} from './common'
import { Chip, Icon } from './icons'
import { Body } from './body'
import { accept, Files, stage } from './media'
import { LinkPicker, linkTargets, ScopeEditor } from './projects'

interface Draft {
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
  afterSend?: EditDraft[]
  notify?: () => void
}
const drafts = new Map<string, Composer>()
function useComposer() {
  const { view, route, refresh, report } = useWorkspace()
  const key = JSON.stringify([view.dataset, view.project_id])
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
  const reply = (message: Message) => {
    const task = view.tasks.find(t => t.id === message.task_id)
    // 回复已交付的工作也保留关联。由宿主按受理时的状态决定续接还是另开一项工作。
    change({ reply_to: message.id, reference: undefined, references: undefined,
      task_id: task?.project_id === view.project_id ? task.id : undefined })
    input.current?.focus()
  }
  function join(task: Task) {
    const original = locate(task)
    change({ task_id: task.id, references: undefined,
      reply_to: original.project_id === view.project_id ? original.message_id : undefined,
      reference: original.project_id === view.project_id ? undefined : original.message_id })
    input.current?.focus()
  }
  useEffect(() => {
    if (route.draft != null || route.references?.length) {
      change(previous => {
        const edit = { text: [previous.text, route.draft].filter(Boolean).join('\n'),
          task_id: undefined, reply_to: undefined }
        if (!route.references?.length) return edit
        // 普通单引用可以来自其他项目。观测讨论的引用由宿主逐项核对所属项目。
        const prior = previous.reference && !linkTargets(view).some(link =>
          link.id === previous.reference && link.project_id !== view.project_id) ? [previous.reference] : []
        return { ...edit, reference: undefined,
          references: [...new Set([...(previous.references ?? prior), ...route.references])] }
      })
      input.current?.focus()
    } else if (route.reference || route.task_id) {
      change({ reference: route.reference, references: undefined, task_id: route.task_id, reply_to: undefined })
      input.current?.focus()
    }
  }, [route])

  function upload(list: FileList) {
    if (!list.length) return
    const files = Array.from(list)
    run(async () => {
      const added = await stage(files, state.draft.media)
      change(previous => ({ media: [...previous.media, ...added] }))
    })
  }
  const ready = draft.text.trim().length > 0 || draft.media.length > 0
  const send = () => ready && run(async () => {
    const outgoing = state.draft
    const edits: EditDraft[] = []
    state.afterSend = edits
    try {
      await window.e0.send({ ...outgoing, project_id: view.project_id, media: outgoing.media.map(f => f.id) })
      if (!edits.length) state.draft = fresh()
    } catch (reason) {
      state.draft = edits.reduce(patchDraft, outgoing)
      throw reason
    } finally { delete state.afterSend }
    sent.current = true
    refresh().catch(report)
    requestAnimationFrame(() => input.current?.focus())
  })
  const field = <div className="cmp">
    <div className={'cmp-box' + (drag ? ' dragging' : '')}>
      {(draft.reply_to || draft.task_id || draft.reference || !!draft.references?.length) && <div className="quote-bar">
        <Icon name={draft.reply_to ? 'back' : 'link'} size={14}/>
        {draft.task_id && <Id>{draft.task_id}</Id>}
        {draft.reply_to && <span className="ellipsis">
          {view.messages.find(m => m.id === draft.reply_to)?.text || '回复原消息'}
        </span>}
        {draft.references?.length ? draft.references.map(id => <Id key={id}>{id}</Id>) :
          draft.reference && <Id>{draft.reference}</Id>}
        <button className="icb" aria-label="移除引用" disabled={busy}
          onClick={() => change({ reply_to: undefined, reference: undefined, references: undefined, task_id: undefined })}>
          <Icon name="x" size={13}/>
        </button>
      </div>}
      {!!draft.media.length && <Files files={draft.media} busy={busy} remove={id => run(async () => {
        await window.e0.discard(id)
        change(previous => ({ media: previous.media.filter(f => f.id !== id) }))
      })}/>}
      <textarea ref={input} aria-label="和核心团队沟通" className="cmp-in"
        placeholder="和核心团队讨论，或说说你的想法…" rows={1}
        value={draft.text} readOnly={!!state.afterSend} onChange={e => change({ text: e.target.value })}
        onPaste={e => {
          if (!e.clipboardData.files.length) return
          e.preventDefault()
          upload(e.clipboardData.files)
        }}
        onKeyDown={e => {
          if (e.key !== 'Enter' || e.shiftKey || e.nativeEvent.isComposing || e.keyCode === 229) return
          e.preventDefault()
          send()
        }}/>
      <Feedback error={error}/>
      <div className="cmp-f">
        <div className="cmp-tl">
          <input ref={fileInput} aria-label="选择媒体" hidden type="file" multiple accept={accept}
            onChange={e => { if (e.target.files) upload(e.target.files); e.target.value = '' }}/>
          <button className="btn sm ghost" disabled={busy} onClick={() => fileInput.current?.click()}>
            <Icon name="clip" size={15}/>附件</button>
          <button className="btn sm ghost" disabled={busy} onClick={() => setPicker(true)}>
            <Icon name="link" size={15}/>引用对象</button>
        </div>
        <button className="btn sm pri" disabled={busy || !ready} onClick={send}>
          <Icon name="send" size={14}/>发送</button>
      </div>
      {picker && <LinkPicker scoped={!!draft.references?.length} close={() => setPicker(false)}
        choose={link => change(previous => previous.references?.length
          ? { references: [...new Set([...previous.references, link.id])] } : { reference: link.id })}/>}
    </div>
  </div>
  return { field, sent, upload, depth, setDrag, join, reply }
}

function Question({ decision: d, reply }: { decision: Decision; reply: () => void }) {
  const { refresh, report } = useWorkspace()
  const [selected, setSelected] = useState('')
  const [request, setRequest] = useState(() => crypto.randomUUID())
  const { busy, run, error } = useSubmit()
  return <div className="ask">
    <div className="ask-q"><Chip state={pending(d.status) ? '理解存疑' : d.status}/>{d.title}</div>
    {pending(d.status) ? <div className="ops">
      {d.options?.map(option => <button key={option} className={'op' + (selected === option ? ' on' : '')}
        aria-pressed={selected === option} disabled={busy} onClick={() => {
          if (option === selected) return
          setSelected(option)
          setRequest(crypto.randomUUID())
        }}>
        {selected === option && <Icon name="check" size={13} weight={2.4}/>}{option}
      </button>)}
      {!!d.options?.length && <button className="op" disabled={busy} onClick={reply}>其他…</button>}
      <button className="btn sm pri" disabled={busy || (!!d.options?.length && !selected)} onClick={() => {
        if (!selected) return reply()
        run(async () => {
          await window.e0.send({ request_id: request, project_id: locate(d).project_id,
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
  const project = view.projects.find(p => p.id === d.project_id)
  const [edit, setEdit] = useState(false)
  const { busy, run, error } = useSubmit()
  const current = project?.grant ?? view.default_grant
  const changes: { label: string; before: string; after: string; approved?: string }[] =
    d.changes?.map(change => ({ ...change })) ?? []
  if (!changes.length) {
    if (d.goal) changes.push({ label: '目标', before: project?.goal || '', after: d.goal })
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
  return <div className="dc">
    <div className="dc-h"><Chip state={d.status}/><b>{d.title}</b><Id>{d.id}</Id></div>
    {d.text && <p>{d.text}</p>}
    {!!changes.length && <table className="diff">
      <thead><tr><th/><th>{pending(d.status) ? '现在' : '原范围'}</th>
        <th>{pending(d.status) ? '批准后' : modified || d.status !== '已批准' ? '提议' : '已批准'}</th>
        {modified && <th>已批准</th>}</tr></thead>
      <tbody>{changes.map((row, i) => <tr key={i}>
        <th>{row.label}</th><td className="was">{row.before}</td>
        <td className={modified ? 'was' : 'now'}><em>{row.before ? '~' : '+'}</em>{row.after}</td>
        {modified && <td className="now">{row.approved ?? row.after}</td>}
      </tr>)}</tbody>
    </table>}
    {d.basis && <div className="dc-basis"><b>依据</b>{d.basis}</div>}
    <Feedback error={error}/>
    <div className="dc-f">
      <button className="lnk" onClick={() => go('goal', d.project_id)}>在目标与授权中查看<Icon name="right" size={12}/></button>
      {pending(d.status) && <div>
        <button className="btn sm" onClick={() => decide('reject')} disabled={busy}>拒绝</button>
        {(d.grant || d.goal) && <button className="btn sm" disabled={busy}
          onClick={() => setEdit(true)}>修改范围</button>}
        <button className="btn sm pri" onClick={() => decide('approve')} disabled={busy}>
          <Icon name="check" size={14}/>批准
        </button>
      </div>}
    </div>
    {edit && <ScopeEditor proposal={d} project={project} close={() => setEdit(false)}/>}
  </div>
}

function Entry({ message: msg, reply, task, decision }: {
  message: Message; reply: () => void; task?: Task; decision?: Decision
}) {
  const { view, go, chat, route } = useWorkspace()
  const human = msg.author === 'human'
  const core = msg.author === 'core'
  const origin = msg.reply_to && view.messages.find(m => m.id === msg.reply_to)
  const status = task?.status ?? msg.status
  const showTask = !!task && actions.has(task.status)
  return <article className={'msg' + (route.message_id === msg.id ? ' located' : '')}
    data-message={msg.id} id={'msg-' + msg.id}>
    {human || core ? <Avatar member={human ? 'human' : undefined}/> :
      <span className="av"><Icon name="inbox" size={15}/></span>}
    <div className="msg-b">
      <div className="msg-h">
        <b>{human ? '你' : core ? '核心群' : '宿主'}</b>
        {!!msg.member_id && <span>{memberName(view.members, msg.member_id)}</span>}
        <time>{time(msg.created_at)}</time>
        <button className="lnk reply" onClick={reply}><Icon name="back" size={13}/>回复</button>
      </div>
      {msg.reply_to && <button className="reply-target" onClick={() =>
        chat({ project_id: view.project_id, message_id: msg.reply_to })}>
        <Icon name="back" size={13}/><span className="ellipsis">{origin && origin.text || '查看原消息'}</span>
      </button>}
      {(!!msg.references?.length || msg.reference) && <div className="msg-ref"><Icon name="link" size={13}/>
        {(msg.references?.length ? msg.references : [msg.reference]).map(id => <Id key={id}>{id}</Id>)}
      </div>}
      {decision?.kind === 'idea' && <Chip state="新想法"/>}
      {msg.text && decision?.kind !== 'proposal' && !(decision?.kind === 'question' && msg.text === decision.title) &&
        <div className="msg-t">{core ? <Body text={msg.text}/> : msg.text}</div>}
      {!!msg.media?.length && <Files files={msg.media}/>}
      {decision?.kind === 'question' && <Question decision={decision} reply={reply}/>}
      {decision?.kind === 'proposal' && <Proposal decision={decision}/>}
      {(!!msg.artifact_id || !!msg.receipts?.length) && <div className="msg-ev">
        {msg.receipts?.map(id => <span className="rc" key={id}><Icon name="receipt" size={12}/>{id}</span>)}
        {msg.receipts && (msg.receipt_count ?? 0) > msg.receipts.length && <small>等 {msg.receipt_count} 条回执</small>}
        {msg.artifact_id && <button className="lnk"
          onClick={() => go('artifacts', view.artifacts.find(a => a.id === msg.artifact_id)?.project_id,
            msg.artifact_id)}>交付成果<Icon name="right" size={12}/></button>}
      </div>}
      {human && <div className="issue-line">
        <span className="accepted"><Icon name="check" size={13}/>已收件</span>
        {status && status !== '已收件' && <Chip state={status} small/>}
        {task?.member_id && <span>{memberName(view.members, task.member_id)} 接手</span>}
        {showTask && task.progress && task.progress !== status && <span>{task.progress}</span>}
        {showTask && <Stop task={task}/>}
      </div>}
    </div>
  </article>
}

function Context({ join }: { join: (task: Task) => void }) {
  const { project: p, view, go, chat } = useWorkspace()
  const tasks = currentTasks(view)
  const decisions = view.decisions.filter(d => d.project_id === view.project_id && pending(d.status))
  const attention = view.decisions.filter(d => d.project_id === view.project_id &&
    (d.kind === 'idea' || (d.kind === 'question' && pending(d.status))))
  const grant = p?.grant ?? view.default_grant
  return <aside className="ctx">
    <section><h4>当前目标{p?.goal && <Id>{'v' + p.goal_rev}</Id>}
      <button className="lnk" onClick={() => go('goal')}>详情<Icon name="right" size={12}/></button>
    </h4>
      <p>{p?.goal || '暂无目标'}</p>
      {!!decisions.length && <div className="chips">{decisions.map(d =>
        <button key={d.id} onClick={() => chat(locate(d))}>
          <Chip state={d.status} label={d.status + ' · ' + d.id}/>
        </button>)}
      </div>}
    </section>
    <section><h4>核心团队正在考虑<span className="cnt">{tasks.length + attention.length}</span></h4>
      <ul className="tc">
        {tasks.map(t => <li key={t.id}>
          <b>{t.title}</b><p>{t.status}{t.progress && t.progress !== t.status && ' · ' + t.progress}</p>
          <div className="topic-actions">
            <button className="lnk" onClick={() => join(t)}>一起处理<Icon name="right" size={12}/></button>
            <Stop task={t}/>
          </div>
        </li>)}
        {attention.map(d => <li key={d.id}><b>{d.title}</b>{d.text && <p>{d.text}</p>}
          <button className="lnk" onClick={() => chat(locate(d))}>
            加入讨论<Icon name="right" size={12}/>
          </button>
        </li>)}
      </ul>
    </section>
    <section><h4>授权<button className="lnk" onClick={() => go('goal')}>
      全部<Icon name="right" size={12}/></button></h4>
      <ul className="au">
        <li><Icon name="check" size={15} weight={2.2}/><span>群工作环境或独立工作树</span></li>
        {grant.roots.slice(0, 3).map(root => <li key={root}>
          <Icon name="check" size={15} weight={2.2}/><span>写入 {root}</span></li>)}
        <li className={grant.network ? '' : 'no'}><Icon name={grant.network ? 'check' : 'x'} size={15}/><span>联网</span></li>
        <li className={grant.overage ? '' : 'no'}><Icon name={grant.overage ? 'check' : 'x'} size={15}/><span>付费超额</span></li>
      </ul>
    </section>
  </aside>
}

export function Chat() {
  const { view, route, go, streams, loadEarlier, search } = useWorkspace()
  const { field, sent, upload, depth, setDrag, join, reply } = useComposer()
  const list = useRef<HTMLDivElement>(null)
  const pinned = useRef(true)
  const previous = useRef<{ id: string; offset: number } | null>(null)
  const located = useRef<typeof route | null>(null)
  const [context, setContext] = useState(false)
  const messages = view.messages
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
  }, [route, messages, streams, sent])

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

  return <div className={'w2' + (context ? ' with-context' : '')}>
    <section className="cv" onDragEnter={e => {
      if (!e.dataTransfer.types.includes('Files')) return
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
      upload(e.dataTransfer.files)
    }}>
      <div className="cv-h">
        <button className="cv-who" onClick={() => go('members')}>
          <Avatar size="lg"/><div><b>核心团队 · 核心群</b>
            <small>{view.project_id || '总对话'} · {view.members.filter(m => m.status !== '已停用').length} 名成员</small></div>
        </button>
        <div className="cv-tools">
          <button className="btn sm ghost ic" aria-label="搜索对话" onClick={search}><Icon name="search"/></button>
          <button className="btn sm" onClick={() => go('goal')}><Icon name="target" size={15}/>目标与授权</button>
          <button className="btn sm ic ctx-toggle" aria-label="对话详情" aria-expanded={context}
            onClick={() => setContext(!context)}><Icon name="list"/></button>
        </div>
      </div>
      <div className="cv-list" ref={list} aria-label="对话记录"
        onScroll={e => {
          const n = e.currentTarget
          pinned.current = n.scrollHeight - n.clientHeight - n.scrollTop < 48
        }}>
        {messages.map((m, i) => <Fragment key={m.id}>
          {(i === 0 ? view.has_more : !!m.previous_seq && messages[i - 1].seq < m.previous_seq) &&
            <ActionButton className="cv-fold" action={() => earlier(m)}>
              <Icon name="up" size={13}/>查看更早的消息
            </ActionButton>}
          {(!i || !sameDay(m.created_at, messages[i - 1].created_at)) && <div className="day">
            {sameDay(m.created_at, Date.now()) && '今天 · '}{day(m.created_at)}
          </div>}
          <Entry message={m} reply={() => reply(m)} task={m.task_id ? tasks.get(m.task_id) : sources.get(m.id)}
            decision={decisions.get(m.id)}/>
        </Fragment>)}
        {inProgress.map(t => {
          const update = streams.get(t.id)!
          return <div className="msg" key={t.id}>
            <Avatar/><div className="msg-b"><div className="msg-h"><b>核心群</b>
              <span>{memberName(view.members, update.member_id || t.member_id)}</span>
              <Chip state={t.status} small/></div>
              <div className="msg-t">{update.text}</div>
            </div>
          </div>
        })}
        {!messages.length && !inProgress.length && <Empty>暂无消息</Empty>}
      </div>
      {field}
    </section>
    <Context join={task => { join(task); setContext(false) }}/>
  </div>
}
