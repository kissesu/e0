import { useEffect, useState } from 'react'
import type { Artifact, ArtifactEntry, Follow, View } from '../api'
import {
  ActionButton, Dialog, Empty, explain, Feedback, Heading, Id, locate, memberName,
  newest, Panel, stamp, useSubmit, useWorkspace,
} from './common'
import { Chip, Icon, type IconName } from './icons'

const labels = { reminder: '到期提醒', failure: '确认失败', decision: '待人类决定' }

export function Notices({ close }: { close: () => void }) {
  const { view, chat } = useWorkspace()
  return <Dialog title="通知" icon="bell" className="picker" onClose={close}>
    <div className="result-list">
      {newest(view.notices).map(note =>
        <button key={note.message_id} className="result-row" onClick={() =>
          chat({ project_id: note.project_id, message_id: note.message_id })}>
          <Chip state={labels[note.kind]} small/>
          <span className="ellipsis">{note.text}</span>
          <time>{stamp(note.created_at)}</time>
        </button>)}
      {!view.notices.length && <Empty>暂无通知</Empty>}
    </div>
  </Dialog>
}

export function Search({ local, close }: { local: boolean; close: () => void }) {
  const { view, chat, go } = useWorkspace()
  const [query, setQuery] = useState('')
  const [remote, setRemote] = useState<View>()
  const [error, setError] = useState('')
  const term = query.trim().toLowerCase()
  async function earlier() {
    if (!remote?.messages.length) return
    const result = await window.e0.read({
      project_id: local ? view.project_id : undefined,
      query: term, before: remote.messages[0].seq,
    })
    setRemote(current => current === remote && result.dataset === remote.dataset
      ? { ...result, messages: [...result.messages, ...current.messages] } : current)
  }
  useEffect(() => {
    setRemote(undefined)
    setError('')
    if (!term) return
    let live = true
    const timer = window.setTimeout(() => {
      window.e0.read({ project_id: local ? view.project_id : undefined, query: term })
        .then(page => { if (live) setRemote(page) })
        .catch(err => { if (live) setError(explain(err)) })
    }, 160)
    return () => { live = false; clearTimeout(timer) }
  }, [term, local, view.project_id])
  const match = (s: string) => s.toLowerCase().includes(term)
  const rows: { label: string; id: string; key: string; text: string; fn: () => void }[] = []
  function add(label: string, id: string, text: string, fn: () => void) {
    if (match(text) || match(id)) rows.push({ label, id, text, fn, key: label + '_' + id })
  }
  if (term && !local) {
    for (const p of view.projects) add('项目', p.id, p.name + ' · ' + p.goal, () => go('goal', p.id))
    for (const m of view.members) add('成员', m.id, memberName(view.members, m.id), () => go('members', view.project_id, m.id))
    for (const t of view.tasks) add('任务', t.id, t.title, () => chat(locate(t)))
    for (const a of view.artifacts) add('成果', a.id, a.name, () => go('artifacts', a.project_id, a.id))
    for (const d of view.decisions) add(d.kind === 'idea' ? '新想法' : '决定', d.id, d.title,
      () => chat(locate(d)))
    for (const f of view.follows) add('跟进', f.id, f.text, () => go('follows', f.project_id, f.id))
  }
  if (term) {
    for (const m of (remote ?? view).messages.toReversed()) {
      if (local && m.project_id !== view.project_id) continue
      const names = m.media?.map(file => file.name) ?? []
      add('消息', m.id, [m.text, ...names, ...m.references?.length ? m.references : [m.reference],
        ...m.receipts ?? []].filter(Boolean).join(' · '),
        () => chat({ project_id: m.project_id, message_id: m.id }))
    }
  }
  return <Dialog title={local ? '搜索对话' : '搜索对象、ID 或消息'} icon="search" className="picker" onClose={close}>
    <input className="input" aria-label="搜索内容" data-focus type="search"
      value={query} onChange={e => setQuery(e.target.value)}/>
    <div className="result-list">
      {rows.map(row =>
        <button className="result-row" key={row.key} onClick={row.fn}>
          <span className="kind">{row.label}</span>{row.label !== '消息' && <Id>{row.id}</Id>}
          <span className="ellipsis">{row.text}</span><Icon name="right" size={14}/>
        </button>)}
      {remote && !rows.length && <Empty>没有匹配的记录</Empty>}
      {remote?.has_more && <ActionButton className="cv-fold" action={earlier}>
        <Icon name="up" size={13}/>查看更早的消息
      </ActionButton>}
    </div>
    <Feedback error={error}/>
  </Dialog>
}

export function Decisions() {
  const { view, chat } = useWorkspace()
  const records = newest(view.decisions.filter(d => d.project_id === view.project_id && d.kind !== 'idea'))
  return <>
    <Heading title="决策记录"/>
    <div className="page-scroll">
      <div className="table-scroll">
        <table className="tbl box-t records">
          <thead><tr><th>提议与问题</th><th>状态</th><th>时间</th><th/></tr></thead>
          <tbody>{records.map(d => <tr key={d.id}>
            <td>
              <div className="caption"><Id>{d.id}</Id><b>{d.title}</b></div>
              {d.answer && <p>{d.answer}</p>}
            </td>
            <td><Chip state={d.status}/></td><td><time>{stamp(d.created_at)}</time></td>
            <td className="r"><button className="lnk" onClick={() =>
              chat(locate(d))}>
              在沟通中查看<Icon name="right" size={12}/></button></td>
          </tr>)}
          {!records.length && <tr><td colSpan={4}><Empty>暂无决策记录</Empty></td></tr>}
          </tbody>
        </table>
      </div>
    </div>
  </>
}

function useFocusItem() {
  const { route } = useWorkspace()
  useEffect(() => {
    if (route.item) document.getElementById('item-' + route.item)?.scrollIntoView({ block: 'center' })
  }, [route])
  return route.item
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
    ['分类', category[e.category ?? '']], ['原结论', e.corrects], ['判断', e.text], ['依据', e.evidence],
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
      <Id>{e.id}</Id>{e.result && <Id>{e.result}</Id>}
      {e.attempt_id && <Id>{e.attempt_id}</Id>}
      {!!e.goal_rev && <span>目标第 {e.goal_rev} 版</span>}
      {!!e.rev && <span>任务第 {e.rev} 版</span>}
      {e.trigger && e.trigger_project_id != null &&
        <button className="lnk" onClick={() => chat({ project_id: e.trigger_project_id!, message_id: e.trigger })}>
          在沟通中查看<Icon name="right" size={12}/>
        </button>}
    </div>
    {fields.map(([key, value]) => value && <div key={key} className="artifact-field">
      <span>{key}</span><p>{value}</p>
    </div>)}
    {e.receipts?.map(receipt => <details key={receipt.id} className="artifact-action">
      <summary>{receiptKinds[receipt.kind]} <Id>{receipt.id}</Id>
        {[receipt.rejected && '确认失败', receipt.failure_case && '原例复测', receipt.regression_case && '回归复测',
          receipt.exit_code != null && '退出码 ' + receipt.exit_code].filter(Boolean).join(' · ')}
      </summary>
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
  const { view, chat } = useWorkspace()
  const [trace, setTrace] = useState<ArtifactEntry[]>()
  const [error, setError] = useState('')
  const open = useSubmit()
  const task = view.tasks.find(t => t.id === a.task_id)
  const previous = trace?.find(e => e.previous_artifact)?.previous_artifact || a.supersedes
  const prior = view.artifacts.find(artifact => artifact.id === previous && artifact.project_id === a.project_id)
  const next = view.artifacts.filter(artifact => artifact.supersedes === a.id && artifact.project_id === a.project_id)
  useEffect(() => {
    let live = true
    window.e0.read({ project_id: a.project_id, artifact_id: a.id }).then(snapshot => {
      if (!live || snapshot.dataset !== view.dataset) return
      setTrace(snapshot.artifacts.find(item => item.id === a.id)?.trace ?? [])
      setError('')
    }).catch(err => { if (live) setError(explain(err)) })
    return () => { live = false }
  }, [a.id, a.project_id, a.status, a.evidence, view.dataset, task?.updated_at])
  return <Dialog title={a.name} icon="box" className="artifact-details" onClose={() => select()}>
    <div className="artifact-line">
      <Id>{a.id}</Id><Chip state={a.status} small/>
      {a.member_id && <span>{memberName(view.members, a.member_id)}</span>}
      {task?.message_id && <button className="lnk" onClick={() => chat(locate(task))}>查看原消息</button>}
      {a.file && <button className="lnk" disabled={open.busy} onClick={() => open.run(() => window.e0.openArtifact(a.id))}>
        打开原件<Icon name="ext" size={12}/></button>}
    </div>
    <Feedback error={open.error}/>
    {a.hash && <div className="artifact-hash mono"><Icon name="hash" size={12}/>{a.hash}</div>}
    {(prior || !!next.length) && <div className="artifact-line">
      {prior && <button className="lnk" onClick={() => select(prior.id)}>上一版 <Id>{prior.id}</Id></button>}
      {next.map(item => <button key={item.id} className="lnk" onClick={() => select(item.id)}>
        下一版 <Id>{item.id}</Id>
      </button>)}
    </div>}
    {trace?.map(entry => <Evidence key={entry.id} entry={entry}/>)}
    {trace && !trace.length && (a.evidence ? <p>{a.evidence}</p> : <Empty>暂无核对记录</Empty>)}
    <Feedback error={error}/>
  </Dialog>
}

export function Artifacts() {
  const { view, chat } = useWorkspace()
  const records = newest(view.artifacts.filter(a => a.project_id === view.project_id))
  const selected = useFocusItem()
  const [detail, setDetail] = useState<string>()
  const artifact = records.find(a => a.id === detail)
  return <>
    <Heading title="交付成果"/>
    <div className="page-scroll">
      <div className="table-scroll">
        <table className="tbl box-t records">
          <thead><tr><th>成果</th><th>状态</th><th>任务</th><th>时间</th><th/></tr></thead>
          <tbody>{records.map(a => {
            const origin = locate(a.message_id ? a : view.tasks.find(t => t.id === a.task_id) ?? a)
            return <tr key={a.id} id={'item-' + a.id} className={a.id === selected ? 'selected' : ''}>
              <td>
                <div className="caption"><Id>{a.id}</Id>
                  <button className="lnk" aria-label={'查看' + a.name + '的证据'} onClick={() => setDetail(a.id)}>
                    <b>{a.name}</b><Icon name="right" size={12}/>
                  </button>
                </div>
                {a.hash && <span className="hash" title={a.hash}><Icon name="hash" size={12}/>
                  {a.hash.length > 13 ? a.hash.slice(0, 6) + '…' + a.hash.slice(-6) : a.hash}
                </span>}
                {a.evidence && <p>{a.evidence}</p>}
              </td>
              <td><Chip state={a.status}/></td>
              <td>{a.task_id && <button disabled={!origin.message_id}
                onClick={() => chat(origin)}>
                <Id>{a.task_id}</Id>
              </button>}</td>
              <td><time>{stamp(a.created_at)}</time></td>
              <td className="r">
                {a.file && <ActionButton className="btn sm" action={() => window.e0.openArtifact(a.id)}>
                  <Icon name="ext" size={13}/>打开</ActionButton>}
              </td>
            </tr>
          })}
          {!records.length && <tr><td colSpan={5}><Empty>暂无交付成果</Empty></td></tr>}
          </tbody>
        </table>
      </div>
    </div>
    {artifact && <ArtifactDetails key={artifact.id} artifact={artifact} select={setDetail}/>}
  </>
}

function FollowRow({ entry, selected }: { entry: Follow; selected: boolean }) {
  const { view, control, go } = useWorkspace()
  const f = entry
  const paused = f.status === '已暂停' || f.status === '确认失败'
  const project = view.projects.find(p => p.id === f.project_id)
  const status = f.kind !== 'preference' && view.follows_paused && f.status === '有效' ? '已暂停' : f.status
  return <div className={'follow-row' + (selected ? ' selected' : '')} id={'item-' + f.id}>
    <div className="row-main">
      <b>{f.text}</b>
      <div className="row-info">
        {project && <button onClick={() => go('chat', project.id)}><Id>{project.id}</Id></button>}
        {f.due_at && <time>{stamp(f.due_at)}</time>}
        {f.repeat && <span>{f.repeat}</span>}
        {f.path && <span>{f.path}</span>}
        {f.checked_at && <span>最近核对 {stamp(f.checked_at)}</span>}
      </div>
      {f.error && <Feedback error={f.error}/>}
    </div>
    <Chip state={status} small/>
    <div className="follow-actions">
      <ActionButton className="btn sm" action={() => control({
        id: f.id, rev: f.rev, action: paused ? 'follow.resume' : 'follow.pause',
      })}><Icon name={paused ? 'play' : 'pause'} size={13}/>
        {paused ? f.status === '确认失败' ? '恢复复核' : '恢复' : '暂停'}
      </ActionButton>
      <ActionButton className="btn sm" action={() =>
        control({ id: f.id, rev: f.rev, action: 'follow.revoke' })}>撤销</ActionButton>
    </div>
  </div>
}

const sections: [Follow['kind'], IconName, string][] = [
  ['reminder', 'clock', '提醒'], ['watch', 'eye', '持续关注'], ['preference', 'note', '偏好'],
]

export function Follows() {
  const { view, control } = useWorkspace()
  const paused = view.follows_paused
  const selected = useFocusItem()
  return <>
    <Heading title="跟进" global meta={paused && <Chip state="已暂停"/>}>
      <ActionButton className="btn" action={() =>
        control({ id: '', action: paused ? 'follow.resume' : 'follow.pause' })}>
        <Icon name={paused ? 'play' : 'pause'} size={15}/>{paused ? '恢复跟进' : '暂停跟进'}
      </ActionButton>
    </Heading>
    <div className="page-scroll">
      <div className="col follow-col">
        {sections.map(([kind, icon, title]) => {
          const list = view.follows.filter(f => f.kind === kind)
          return <Panel key={kind} title={title} icon={icon} extra={<small>{list.length} 项</small>}>
            {list.map(f => <FollowRow key={f.id} entry={f} selected={f.id === selected}/>)}
            {!list.length && <Empty>{'暂无' + title}</Empty>}
          </Panel>
        })}
      </div>
    </div>
  </>
}
