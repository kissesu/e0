import { useEffect, useState } from 'react'
import type { Catalogue, Config, ModelChoice, Provider } from '../api'
import {
  Avatar, Dialog, Empty, explain, Feedback, Heading, Id, locate, memberName,
  newest, Panel, roles, stamp, TaskLine, useSubmit, useWorkspace, actions,
} from './common'
import { Chip, Icon } from './icons'

const providers: Record<string, string> = { codex: 'Codex' }

function ModelSettings({ initial, close }: { initial: ModelChoice; close: () => void }) {
  const { refresh, report } = useWorkspace()
  const [choice, setChoice] = useState(initial)
  const [catalogue, setCatalogue] = useState<Catalogue>()
  const [fetchId, setFetchId] = useState(0)
  const [issue, setIssue] = useState('')
  const { busy, run, error } = useSubmit()
  useEffect(() => {
    let live = true
    setCatalogue(undefined)
    setIssue('')
    window.e0.models(choice.provider)
      .then(c => { if (live) { setCatalogue(c); setIssue(c.error || '') } })
      .catch(err => { if (live) setIssue(explain(err)) })
    return () => { live = false }
  }, [choice.provider, fetchId])

  const source = catalogue?.provider === choice.provider ? catalogue : undefined
  const model = source?.models.find(m => m.id === choice.model)
  const effort = model?.efforts.find(level => level.id === choice.effort)
  const modelLabel = (id: string, name?: string) =>
    !id ? '自动选型' : !name || id === name ? id : name + ' · ' + id
  const mismatch = source && !issue && (!model || !effort)
    ? model ? '当前模型不再支持已选思考选项' : '已选模型当前不可用' : ''
  const setModel = (value: string) => {
    const next = source?.models.find(m => m.id === value)
    if (!next) return
    const kept = next.efforts.some(level => level.id === choice.effort)
    setChoice({ ...choice, model: value, effort: kept ? choice.effort :
      next.default_effort ?? next.efforts[0]?.id ?? '' })
  }
  const save = () => run(async () => {
    await window.e0.setModel(choice)
    close()
    refresh().catch(report)
  })
  const available = Object.keys(providers) as Provider[]
  return <Dialog title="模型与思考深度" icon="layers" className="model-settings" onClose={close}
    hint="核心群成员共用此设置，下一项工作生效。"
    footer={<>
      {source?.models.some(m => !m.id && m.efforts.some(e => e.id === 'low')) &&
        <button className="lnk left" onClick={() => setChoice({ ...choice, model: '', effort: 'low' })}>恢复默认</button>}
      <button className="btn" onClick={close}>取消</button>
      <button className="btn pri" disabled={busy || !model || !effort} onClick={save}>保存</button>
    </>}>
    <div className="provider">
      <div className="seg2">{available.map(provider =>
        <button key={provider} className={choice.provider === provider ? 'on' : ''}
          onClick={() => {
            if (choice.provider === provider) return
            setChoice(provider === initial.provider ? initial : { ...choice, provider, model: '', effort: 'low' })
          }}>{providers[provider]}</button>)}
      </div>
      <span>{source?.account}</span>
      <button className="icb" aria-label="刷新模型目录" onClick={() => setFetchId(fetchId + 1)}>
        <Icon name="refresh" size={15}/></button>
    </div>
    <label className="field">模型
      <select className="input" aria-label="模型" value={choice.model} onChange={e => setModel(e.target.value)}
        disabled={!source?.models.length}>
        {!model && <option value={choice.model} disabled>{modelLabel(choice.model)}</option>}
        {source?.models.map(m => <option key={m.id} value={m.id}>{modelLabel(m.id, m.name)}</option>)}
      </select>
    </label>
    <label className="field">思考深度
      <select className="input" aria-label="思考深度" value={choice.effort} disabled={!model?.efforts.length}
        onChange={e => setChoice({ ...choice, effort: e.target.value })}>
        {!effort && <option value={choice.effort} disabled>{choice.effort}</option>}
        {model?.efforts.map(e => <option key={e.id} value={e.id}>{e.label} · {e.id}</option>)}
      </select>
    </label>
    {effort?.description && <p className="effort-desc">{effort.description}</p>}
    <Feedback error={issue || mismatch || error}/>
  </Dialog>
}

interface Edit {
  base: Config
  text: string
  conflict?: Config
}

function Editor({ id, name, edits, update }: {
  id: string; name: string; edits: Map<string, Edit>; update: (next: Edit) => void
}) {
  const edit = edits.get(id)
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState('')
  const { busy, run, error, setError } = useSubmit()

  useEffect(() => {
    let live = true
    window.e0.config(id).then(current => {
      if (!live) return
      const saved = edits.get(id)
      if (saved && (saved.text !== saved.base.text || saved.conflict)) {
        if (saved.base.rev !== current.rev) update({ ...saved, conflict: current })
      } else {
        update({ base: current, text: current.draft ?? current.text, conflict: current.draft != null ? current : undefined })
      }
    }).catch(err => { if (live) setLoadError(explain(err)) })
      .finally(() => { if (live) setLoading(false) })
    return () => { live = false }
  }, [id])

  function save(text: string) {
    if (!edit) return
    const rev = (edit.conflict || edit.base).rev
    run(async () => {
      let next: Config
      try {
        next = await window.e0.saveConfig({ member_id: id, text, rev, draft_id: edit.conflict?.draft_id })
      } catch (err) {
        const current = await window.e0.config(id).catch(() => null)
        if (current && current.rev !== rev) update({ ...edit, conflict: current })
        throw err
      }
      if (next.conflict || next.error) {
        if (next.conflict) update({ ...edit, conflict: next })
        else setError(next.error ?? '')
        return
      }
      update({ base: next, text: next.text })
    })
  }
  const current = edit?.conflict ?? edit?.base
  const changed = edit?.text !== current?.text || !!edit?.conflict?.draft_id
  return <Panel title={name} icon="book" cls="editor" extra={<small>下一项工作生效</small>}>
    <div className="card-b">
      {edit && current && <>
        <div className="editor-line">
          <span className="mono">{id ? 'members/' + id + '/AGENT.md' : 'GROUP.md'}</span>
          {current.rev && <Id>{current.rev.slice(0, 10)}</Id>}
        </div>
        {edit.conflict && <div className="conflict" role="alert">
          <b>配置已变更，已保留草稿。</b>
          <details><summary>当前内容</summary><pre>{current.text}</pre></details>
          {edit.base.rev !== current.rev &&
            <details><summary>编辑前的内容</summary><pre>{edit.base.text}</pre></details>}
        </div>}
        <textarea className="input mono" spellCheck={false} aria-label="配置内容" readOnly={busy || loading}
          onChange={e => update({ ...edit, text: e.target.value })} value={edit.text}/>
        <Feedback error={error || (edit.conflict ? '' : current.error)}/>
        <div className="editor-buttons">
          <button className="lnk" disabled={busy || loading} onClick={() =>
            update({ ...edit, text: current.default_text })}>恢复默认</button>
          <button className="btn sm" disabled={busy || loading || !changed} onClick={() => {
            setError('')
            if (edit.conflict?.draft_id) return save(current.text)
            update({ base: current, text: current.text })
          }}>取消</button>
          <button className="btn sm pri" disabled={busy || loading || !changed || !edit.text.trim()}
            onClick={() => save(edit.text)}>保存</button>
        </div>
      </>}
      <Feedback error={loadError}/>
    </div>
  </Panel>
}

export function Members() {
  const { view, route, chat } = useWorkspace()
  const [id, setId] = useState(route.item ?? '')
  const [settings, setSettings] = useState(false)
  const [edits, setEdits] = useState(new Map<string, Edit>())
  const member = view.members.find(m => m.id === id)
  const work = view.tasks.filter(t => actions.has(t.status) && (!id || t.member_id === id))
  const handoffs = newest(view.handoffs.filter(h => !id || h.sender === id || h.recipient === id))
  useEffect(() => { if (route.item !== undefined) setId(route.item) }, [route])
  const update = (edit: Edit) => setEdits(current => new Map(current).set(id, edit))
  const assigned = view.members.filter(m => m.status === '工作中')
  return <>
    <Heading title="成员与配置" global meta={<>
      核心群<span className="sep"/>{view.members.filter(m => m.status !== '已停用').length} 名成员
      <span className="sep"/>{assigned.length} 名工作中
    </>}>
      <button className="btn" onClick={() => setSettings(true)} title="模型与思考深度">
        <Icon name="layers" size={15}/><span>{providers[view.model.provider]} · {view.model.model || '自动选型'} · {view.model.effort}</span>
        <Icon name="down" size={13}/>
      </button>
    </Heading>
    <div className="page-scroll member-grid">
      <div className="col">
        <Panel title="核心群" icon="users" extra={<button className="lnk" onClick={() => setSettings(true)}>
          模型与思考深度<Icon name="right" size={12}/></button>}>
          <div className="member-list">
            <button className={'member' + (!id ? ' selected' : '')} onClick={() => setId('')} aria-pressed={!id}>
              <Avatar/><span>群配置</span><Icon name="right" size={14}/>
            </button>
            {view.members.map(m => <button key={m.id} aria-pressed={id === m.id} onClick={() => setId(m.id)}
              className={'member' + (m.id === id ? ' selected' : '')}>
              <Avatar member={m}/>
              <span>{m.name || roles[m.role]} <small className="mono">{m.id}</small>
                {m.target && <small>跟进 {memberName(view.members, m.target)}</small>}
              </span>
              <Chip state={m.status} small/>
            </button>)}
          </div>
        </Panel>
      </div>
      <div className="col">
        <Editor key={id} id={id} name={member ? memberName(view.members, member.id) : '群配置'}
          edits={edits} update={update}/>
        <Panel title="当前任务" icon="list" extra={<small>{work.length} 项</small>}>
          {work.map(t => <TaskLine key={t.id} task={t} stop/>)}
          {!work.length && <Empty>暂无任务</Empty>}
        </Panel>
        <Panel title="近期交接" icon="merge">
          {handoffs.map(h => <button className="handoff" key={h.id}
            onClick={() => chat(locate(view.tasks.find(t => t.id === h.task_id) ?? h))}>
            <span><Id>{h.task_id}</Id>{memberName(view.members, h.sender)}
              <Icon name="arrow" size={14}/>{memberName(view.members, h.recipient)}<time>{stamp(h.created_at)}</time>
            </span>
            {h.text}
          </button>)}
          {!handoffs.length && <Empty>暂无交接</Empty>}
        </Panel>
      </div>
    </div>
    {settings && <ModelSettings initial={view.model} close={() => setSettings(false)}/>}
  </>
}
