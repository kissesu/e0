import { useState } from 'react'
import type { Decision, Grant, Intent, Project, Revision, View } from '../api'
import {
  ActionButton, Avatar, date, day, Dialog, Empty, Feedback, Heading, Id, locate,
  newest, Panel, pending, stamp, time, useSubmit, useWorkspace, when,
} from './common'
import { Chip, Icon } from './icons'
import { Body } from './body'

const kinds: Record<Intent, string> = { idea: '一个想法', question: '一个问题', work: '正在做的事' }
const choices: [keyof Omit<Grant, 'roots'>, string][] = [
  ['network', '联网'], ['overage', '付费超额'],
]

export function ScopeEditor({ project, proposal, close }: {
  project?: Project; proposal?: Decision; close: () => void
}) {
  const { view, control } = useWorkspace()
  const { busy, run, error, setError } = useSubmit()
  const [grant, setGrant] = useState(proposal?.grant ?? project?.grant ?? view.default_grant)
  const [goal, setGoal] = useState(proposal?.goal)
  const [rev] = useState(proposal?.rev ?? project?.rev ?? view.default_rev)
  const hasGrant = !proposal || !!proposal.grant
  const submit = () => run(async () => {
    if (proposal) {
      await control({ id: proposal.id, rev, action: 'approve', goal, grant: hasGrant ? grant : undefined })
    } else {
      await control({ id: project?.id ?? '', rev, action: 'grant', grant })
    }
    close()
  })
  async function choose() {
    try {
      const path = await window.e0.chooseDirectory()
      if (path) setGrant(g => ({ ...g, roots: [...new Set([...g.roots, path])] }))
    } catch (err) { setError((err as Error).message) }
  }
  return <Dialog title={proposal ? '修改范围' : project ? '调整授权' : '核心群默认授权'}
    icon="key" onClose={close} footer={<>
      <button className="btn" onClick={close}>取消</button>
      <button className="btn pri" disabled={busy || (goal !== undefined && !goal.trim())} onClick={submit}>
        {proposal ? '批准' : '保存'}
      </button>
    </>}>
    {goal !== undefined && <label className="field">目标
      <textarea className="input" aria-label="目标" rows={3} value={goal} onChange={e => setGoal(e.target.value)}/>
    </label>}
    {hasGrant && <>
      <div className="grant-line"><b>额外可写目录</b>
        <button className="btn sm" onClick={choose}><Icon name="plus" size={14}/>添加目录</button>
      </div>
      {grant.roots.map(path => <div className="root-path" key={path}><span>{path}</span>
        <button className="icb" aria-label={'移除 ' + path}
          onClick={() => setGrant({ ...grant, roots: grant.roots.filter(r => r !== path) })}>
          <Icon name="x" size={14}/>
        </button>
      </div>)}
      {choices.map(([field, label]) => <label className="grant-line" key={field}>
        {label}<input type="checkbox" aria-label={label} checked={grant[field]}
          onChange={e => setGrant({ ...grant, [field]: e.target.checked })}/>
      </label>)}
    </>}
    <Feedback error={error}/>
  </Dialog>
}

export interface LinkTarget {
  id: string
  project_id: string
  title: string
  kind: string
}

export function linkTargets(view: View, all = false): LinkTarget[] {
  return [
    ...view.projects.map(p => ({ id: p.id, project_id: p.id, title: p.name, kind: '项目' })),
    ...view.tasks.map(t => ({ ...t, kind: '任务' })),
    ...all ? [] : [
      ...view.artifacts.map(a => ({ ...a, title: a.name, kind: '成果' })),
      ...view.decisions.map(d => ({ ...d, kind: '决定' })),
      ...view.messages.flatMap(m => m.receipts?.map(id => ({
        id, project_id: m.project_id, title: m.text, kind: '回执',
      })) ?? []),
    ],
  ]
}

export function LinkPicker({ all, scoped, choose, close }: {
  all?: boolean; scoped?: boolean; choose: (link: LinkTarget) => void; close: () => void
}) {
  const { view } = useWorkspace()
  const [query, setQuery] = useState('')
  const results = linkTargets(view, all).filter(link => (!scoped || link.project_id === view.project_id) &&
    (link.id + link.title + link.kind).toLowerCase().includes(query.trim().toLowerCase()))
  return <Dialog icon="link" title={all ? '关联项目或任务' : '引用对象'} onClose={close} className="picker">
    <input className="input" data-focus value={query} onChange={e => setQuery(e.target.value)}
      aria-label="搜索对象" placeholder="搜索对象或 ID"/>
    <div className="result-list">
      {results.map(link => <button className="result-row" key={link.kind + '-' + link.id}
        onClick={() => { choose(link); close() }}>
        <span className="kind">{link.kind}</span><Id>{link.id}</Id>
        <span className="ellipsis">{link.title}</span>
      </button>)}
      {!results.length && <Empty>{query ? '没有匹配的对象' : '暂无可选对象'}</Empty>}
    </div>
  </Dialog>
}

function Start() {
  const { view, chat, refresh, report } = useWorkspace()
  const [intent, setIntent] = useState<Intent>('question')
  const [text, setText] = useState('')
  const [target, setTarget] = useState<LinkTarget>()
  const [dialog, setDialog] = useState<'scope' | 'target'>()
  const [request, setRequest] = useState(() => crypto.randomUUID())
  const { run, busy, error } = useSubmit()
  const resetId = () => setRequest(crypto.randomUUID())
  const submit = () => run(async () => {
    const project_id = target?.project_id ?? ''
    const result = await window.e0.send({
      request_id: request, project_id, text, media: [], intent,
      reference: target?.id,
    })
    chat({ project_id, message_id: result.message_id })
    refresh().catch(report)
  })
  const project = view.projects.find(p => p.id === target?.project_id)
  return <section className="intent">
    <div className="in-h">
      <b><Icon name="plus" size={17} weight={2.2}/>开始一件事</b>
      <div className="seg2 st3">{(Object.keys(kinds) as Intent[]).map(k =>
        <button key={k} className={k === intent ? 'on' : ''} aria-pressed={k === intent} disabled={busy}
          onClick={() => { setIntent(k); resetId() }}>{kinds[k]}</button>)}</div>
    </div>
    <textarea className="in-ta" aria-label="开始一件事" rows={2} disabled={busy}
      value={text} onChange={e => { setText(e.target.value); resetId() }}/>
    <Feedback error={error}/>
    <div className="in-f">
      <button className="fsel" onClick={() => setDialog('scope')}>
        <Icon name="key" size={14}/>授权<small>{project ? project.id : '核心群默认'}</small><Icon name="down" size={13}/>
      </button>
      <button className="fsel" onClick={() => setDialog('target')} disabled={busy}>
        <Icon name="link" size={14}/>{target ? target.id : '关联项目或任务'}
      </button>
      {target && <button className="icb" aria-label="取消关联" onClick={() => { setTarget(undefined); resetId() }}>
        <Icon name="x" size={14}/></button>}
      <button className="btn pri" onClick={submit} disabled={busy || !text.trim()}>
        交给核心团队<Icon name="arrow" size={15}/>
      </button>
    </div>
    {dialog === 'scope' && <ScopeEditor project={project} close={() => setDialog(undefined)}/>}
    {dialog === 'target' && <LinkPicker all choose={link => { setTarget(link); resetId() }}
      close={() => setDialog(undefined)}/>}
  </section>
}

function Progress({ project: p }: { project: Project }) {
  if (p.status === '等待资源' && p.waiting_since) {
    const minutes = Math.max(0, Math.floor((Date.now() - p.waiting_since) / 60000))
    return <>已等待 {minutes >= 60 ? Math.floor(minutes / 60) + ' 小时 ' : ''}{minutes % 60} 分
      {p.resume_at && ' · 预计 ' + stamp(p.resume_at) + ' 恢复'}</>
  }
  return <>{p.progress}</>
}

export function Projects() {
  const { view, chat, control, report } = useWorkspace()
  const [filter, setFilter] = useState(0)
  const [query, setQuery] = useState('')
  const all = view.projects
  const version = all.some(p => p.build)
  const { current, retained = [] } = view.version ?? {}
  const finished = (p: Project) => ['已终止', '已完成'].includes(p.status)
  const sets = [all, all.filter(p => !finished(p)), all.filter(finished)]
  const filtered = sets[filter].filter(p => (p.id + p.name + p.goal).toLowerCase().includes(query.trim().toLowerCase()))
  const cards = newest(view.decisions.filter(d => d.kind === 'idea' || pending(d.status)))
  const hour = new Date().getHours()
  const waiting = cards.filter(d => pending(d.status)).length
  return <div className="w1"><div className="w1-in">
    <div className="w1-top"><div>
      <h1>{hour < 6 ? '凌晨好' : hour < 12 ? '上午好' : hour < 18 ? '下午好' : '晚上好'}</h1>
      <p>{day(Date.now())} · {all.length} 个项目{waiting > 0 && ' · ' + waiting + ' 项需要你决定'}</p>
    </div>
      {current && <button className="ver" onClick={() => window.e0.openMonitor({ page:'versions' }).catch(report)}>
        <Icon name="box" size={15}/>当前默认版本 <b className="ellipsis" title={current}>e0 Next {current}</b>
        <span className="dotsep"/>后续任务自动使用
        {!!retained.length && <><span className="dotsep"/>
          <span className="ellipsis" title={retained.join('、')}>{retained.join('、')}</span>保留对照</>}
      </button>}
    </div>
    <Start/>
    <div className="sec-h"><h2>来自核心团队<span className="cnt">{cards.length}</span></h2></div>
    {cards.length ? <div className="dec-grid">
      {cards.map(d => <article key={d.id} className="dcard">
        <div className="dc-t">
          <Chip state={d.kind === 'idea' ? '新想法' : d.status}/>
          {d.project_id && <Id>{d.project_id}</Id>}{d.kind !== 'idea' && <Id>{d.id}</Id>}
          <time>{stamp(d.created_at)}</time>
        </div>
        <b>{d.title}</b>{d.text && <p>{d.text}</p>}
        <div className="dc-a">
          <span><Avatar size="sm"/>核心群</span>
          <button className="btn sm" onClick={() => chat(locate(d))}>
            {d.kind === 'idea' ? '加入讨论' : d.kind === 'question' ? '去回答' : '查看并决定'}
            <Icon name="right" size={13}/>
          </button>
        </div>
      </article>)}
    </div> : <Empty>暂无提议或新想法</Empty>}
    <div className="sec-h">
      <h2>项目</h2>
      <div className="tabs-s">{['全部', '进行中', '已结束'].map((label, i) =>
        <button key={label} onClick={() => setFilter(i)} aria-pressed={filter === i}
          className={filter === i ? 'on' : ''}>{label}<small>{sets[i].length}</small></button>)}</div>
      <div className="r"><label className="fsel">
        <Icon name="search" size={14}/><input value={query} aria-label="筛选项目" placeholder="筛选项目…"
          onChange={e => setQuery(e.target.value)}/>
      </label></div>
    </div>
    <div className="table-scroll"><table className="tbl box-t prj-t">
      <colgroup><col className="name"/><col className="state"/><col className="teams"/><col/>
        {version && <col className="build"/>}<col className="open"/></colgroup>
      <thead><tr><th>项目</th><th>状态</th><th>Agent 群</th><th>最近进展</th>
        {version && <th>运行版本</th>}<th/></tr></thead>
      <tbody>{filtered.map(p =>
        <tr className={p.status === '已终止' ? 'end' : ''} key={p.id} onClick={() => chat({ project_id: p.id })}>
          <td><button className="pn" title={p.goal}>
            <b><Id>{p.id}</Id><span className="ellipsis">{p.name}</span></b><small>{p.goal}</small>
          </button></td>
          <td><Chip state={p.status}/></td>
          <td className="lt"><button className="team-count" onClick={event => {
            event.stopPropagation()
            window.e0.openMonitor({ page: 'groups', project_id: p.id }).catch(report)
          }}>{p.group_count} 群 · {p.member_count} 人</button></td>
          <td className="lt"><div className="ellipsis" title={p.progress}>
            <time>{when(p.updated_at)}</time><Progress project={p}/></div></td>
          {version && <td>{p.build && <Id>{p.build}</Id>}</td>}
          <td className="r faint">{p.status === '人工暂停' ?
            <ActionButton className="btn sm rsm" action={() => control({ action: 'resume', id: p.id, rev: p.rev })}>
              <Icon name="play" size={12}/>恢复</ActionButton> : <Icon name="right" size={15}/>}</td>
        </tr>)}
        {!filtered.length && <tr><td colSpan={version ? 6 : 5}><Empty>{query ? '没有匹配的项目' : '暂无项目'}</Empty></td></tr>}
      </tbody>
    </table></div>
  </div></div>
}

function Pause({ project, close }: { project: Project; close: () => void }) {
  const { control, view } = useWorkspace()
  const [reason, setReason] = useState('')
  const [rev] = useState(project.rev)
  const { busy, error, run } = useSubmit()
  const decision = view.decisions.find(d => d.project_id === project.id && pending(d.status))
  return <Dialog title={'暂停 ' + project.id + '「' + project.name + '」？'}
    hint="核心团队会让各群在合适的节点停下，不再开始新工作。" className="f2m" icon="pause"
    onClose={close} footer={<>
      <button className="btn" onClick={close}>取消</button>
      <button className="btn ink" disabled={busy} onClick={() => run(async () => {
        await control({ id: project.id, rev, action: 'pause', reason })
        close()
      })}><Icon name="pause" size={13}/>暂停项目</button>
    </>}>
    <ul className="f2-ef">
      <li><Icon name="pause" size={14}/><span>各群不再开始新工作，进行中的步骤做完后停下</span></li>
      <li><Icon name="inbox" size={14}/><span>进度与未决事项保留{decision && <>，<Id>{decision.id}</Id> 暂停期间仍可处理</>}</span></li>
      <li><Icon name="play" size={14}/><span>恢复后从已确认的进度继续，已完成的步骤不重做</span></li>
    </ul>
    <label className="f1-l" htmlFor="pause-reason">原因<small>可选 · 会告知核心团队</small></label>
    <textarea className="f1-ta" rows={1} id="pause-reason" value={reason} onChange={e => setReason(e.target.value)}/>
    <Feedback error={error}/>
  </Dialog>
}

function EditGoal({ project, close }: { project: Project; close: () => void }) {
  const { control } = useWorkspace()
  const [goal, setGoal] = useState(project.goal)
  const [rev] = useState(project.rev)
  const { run, busy, error } = useSubmit()
  return <Dialog title="修改目标" icon="target" onClose={close} footer={<>
    <button className="btn" onClick={close}>取消</button>
    <button className="btn pri" disabled={!goal.trim() || busy || goal === project.goal}
      onClick={() => run(async () => {
        await control({ id: project.id, rev, action: 'goal', text: goal })
        close()
      })}>保存</button>
  </>}>
    <textarea className="input" aria-label="目标" data-focus rows={5} value={goal} onChange={e => setGoal(e.target.value)}/>
    <Feedback error={error}/>
  </Dialog>
}

export function Goals() {
  const { view, project: p, control, chat } = useWorkspace()
  const [dialog, setDialog] = useState<'pause' | 'scope' | 'goal'>()
  const close = () => setDialog(undefined)
  const revisions = newest(view.revisions.filter(r => r.project_id === view.project_id))
  const goals = revisions.filter(r => r.kind === 'goal')
  const reasons = revisions.filter(r => r.kind === 'understanding')
  const scopes = revisions.filter(r => r.kind === 'grant')
  const decisions = view.decisions.filter(d => d.project_id === view.project_id && pending(d.status))
  const proposals = decisions.filter(d => d.kind === 'proposal')
  const grant = p?.grant ?? view.default_grant
  const active = p && p.status !== '已终止'
  const toCard = (d: Decision) => chat(locate(d))
  const meta = p && <>
    <Chip state={p.status}/>
    {p.goal && <><span className="sep"/>当前目标 <Id>{'v' + p.goal_rev}</Id></>}
    {!!proposals.length && <><span className="sep"/><Chip state="待人类决定" label={proposals.length + ' 项提议待你决定'}/></>}
  </>
  // 一次保存包含整份授权。未变的项目仍追溯到实际设置它的那次修订。
  function grantSource(matches: (scope: Grant) => boolean) {
    let source: Revision | undefined
    for (const row of scopes) {
      if (!row.grant || !matches(row.grant)) break
      source = row
    }
    if (!source) return null
    const original = locate(source)
    const accepted = original.message_id && view.decisions.find(d => d.message_id === original.message_id)
    const label = accepted ? '已批准 · ' + accepted.id :
      original.message_id === p?.origin_id ? '核心群默认 · 起点' : '来源消息'
    return <small className="src">{original.message_id ?
      <button className="lnk" onClick={() => chat(original)}>{label}<Icon name="right" size={11}/></button> :
      '你'} · {stamp(source.created_at)}</small>
  }
  const grantPanel = <Panel title={p ? '授权范围' : '核心群默认授权'} icon="key"
    extra={(!p || active) && <button className="btn sm" onClick={() => setDialog('scope')}>
      <Icon name="pen" size={13}/>调整授权</button>}>
    <table className="tbl au-t"><tbody>
      <tr><td>写入</td><td>群工作环境或独立工作树</td><td className="r"><Chip state="有效" small/></td></tr>
      {grant.roots.map(root => <tr key={root}><td>写入</td><td>{root}{grantSource(s => s.roots.includes(root))}</td>
        <td className="r"><Chip state="有效" small/></td></tr>)}
      {choices.map(([field, title]) => <tr key={field} className={grant[field] ? '' : 'no'}>
        <td>{title}</td><td>{grantSource(s => s[field] === grant[field])}</td>
        <td className="r"><Chip state={grant[field] ? '有效' : '不允许'} small/></td>
      </tr>)}
      {proposals.filter(d => d.grant).map(d => <tr className="pend" key={d.id}>
        <td>授权</td><td><button onClick={() => toCard(d)}><b>{d.title}</b>
          <small className="src">核心群提议 · {d.id} · {stamp(d.created_at)}</small></button></td>
        <td className="r"><button onClick={() => toCard(d)}><Chip state="待你决定" small/></button></td>
      </tr>)}
    </tbody></table>
  </Panel>

  return <>
    <Heading title="目标与授权" meta={meta}>
      {active && <>
        {p.status === '人工暂停' ?
          <ActionButton className="btn" action={() => control({ id: p.id, rev: p.rev, action: 'resume' })}>
            <Icon name="play" size={15}/>恢复项目</ActionButton> :
          <button className="btn" onClick={() => setDialog('pause')}><Icon name="pause" size={15}/>暂停项目</button>}
        <ActionButton className="btn dng" action={() => control({ id: p.id, rev: p.rev, action: 'terminate' })}>
          <Icon name="stop" size={14}/>终止项目
        </ActionButton>
      </>}
    </Heading>
    {p ? <div className="w3">
      <div className="col">
        <Panel title="目标" icon="target" extra={<small>由你设定和修改</small>}>
          <div className="gl">
            <div className="gl-cur">
              {p.goal && <span className="gv-n cur">v{p.goal_rev}</span>}
              <div className="gl-tx"><b>{p.goal || '暂无目标'}</b>
                {p.goal && goals[0] && <p>你 · {stamp(goals[0].created_at)} · 当前目标</p>}
              </div>
              {active && <div className="gl-a">
                <button className="btn sm" onClick={() => setDialog('goal')}><Icon name="pen" size={13}/>修改</button>
                {p.goal && goals.filter(g => !g.withdrawn).length > 1 && <ActionButton className="btn sm"
                  action={() => control({ action: 'withdraw', id: p.id, rev: p.rev })}>撤回</ActionButton>}
              </div>}
            </div>
            {proposals.filter(d => d.goal).map(d => <div className="gl-p" key={d.id}>
              <div className="gl-tx"><div className="t"><b>{d.goal}</b><Chip state={d.status}/></div>
                <p>核心群提议 · {stamp(d.created_at)}</p></div>
              <button className="lnk" onClick={() => toCard(d)}>在沟通中决定 {d.id}<Icon name="right" size={12}/></button>
            </div>)}
            {p.origin_id && <button className="gl-o"
              onClick={() => chat({ project_id: '', message_id: p.origin_id })}>
              <small>起点 · {p.intent && kinds[p.intent] + ' · '}你{p.origin_at != null && ' · ' + stamp(p.origin_at)}</small>
              {p.origin && <q>{p.origin}</q>}
              {p.origin_media && <span><Icon name="clip" size={14}/>{p.origin_media}</span>}
            </button>}
            {goals.length > 1 && <details className="versions"><summary>目标历史</summary>
              {goals.map(g => <div key={g.rev}><Id>{'v' + g.rev}</Id><span>{g.text}</span>
                {g.withdrawn && <Chip state="已撤回" small/>}
                <time>{stamp(g.created_at)}</time></div>)}
            </details>}
          </div>
        </Panel>
        <Panel title="核心团队当前的理解" icon="users" extra={<small>团队随时更新</small>}>
          <div className="ud">
            {reasons.length ? <div className="ud-c"><Body text={reasons[0].text} understanding/></div> : <Empty>暂无记录</Empty>}
            <ul className="ud-h">
              {decisions.filter(d => d.kind === 'question').map(d => <li key={d.id}>
                <time>{stamp(d.created_at)}</time><div>
                  <Chip state="理解存疑" small/><span>{d.title}</span>
                  <button className="lnk" onClick={() => toCard(d)}>去回答<Icon name="right" size={12}/></button>
                </div>
              </li>)}
              {reasons.slice(1).map((r, i) => <li key={r.seq ?? r.rev}>
                <time>{stamp(r.created_at)}</time>
                <div><span className="kind">{i === reasons.length - 2 ? '形成解释' : '补充'}</span>
                  <Body text={r.text} understanding/></div>
              </li>)}
            </ul>
          </div>
        </Panel>
      </div>
      <div className="col">{grantPanel}</div>
    </div> : <div className="page-scroll single-panel">{grantPanel}</div>}
    {p && dialog === 'pause' && <Pause project={p} close={close}/>}
    {p && dialog === 'goal' && <EditGoal project={p} close={close}/>}
    {dialog === 'scope' && <ScopeEditor project={p} close={close}/>}
  </>
}
