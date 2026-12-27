import { useEffect, useState } from 'react'
import type { BoardAction, BoardDetail, BoardPost, BoardStatus } from '../monitor-api'
import { date, Empty, Id, stamp } from './common'
import { Chip, Icon } from './icons'
import { logFor, short, useObserver, useQuery } from './observation'

const stages: BoardStatus[] = ['待接手', '已接手', '有结果', '已验证']
const kinds: BoardPost['kind'][] = ['待接手的工作', '发现', '求助', '成果分享']

// 只有同一行已标明群号时才省去对应前缀，跨群引用保持原样。
export function memberSuffix(group: string, id: string) {
  const prefix = group + '-'
  return group && id.startsWith(prefix) && id.length > prefix.length ? id.slice(prefix.length) : id
}

function Author({ group_id, member_id, at }: Pick<BoardPost, 'group_id' | 'member_id' | 'at'>) {
  return <div className="em-h">
    <Id>{group_id}</Id>
    {member_id && <span className="id member-id" title={member_id}>{memberSuffix(group_id, member_id)}</span>}
    <time>{stamp(at)}</time>
  </div>
}

export function EventLink({ id }: { id: string }) {
  const { go, report } = useObserver()
  return <button className="event-link" onClick={() => {
    window.monitor.query({ kind: 'detail', event_id: id })
      .then(detail => go(logFor(detail.event))).catch(report)
  }}><Icon name="receipt" size={13}/><Id>{id}</Id></button>
}

export function TaskLink({ project, id }: { project: string; id: string }) {
  const { go } = useObserver()
  return <button className="task-link" onClick={() => go({ page: 'task', project_id: project, task_id: id })}>
    <Icon name="list" size={13}/><Id>{id}</Id></button>
}

export function Discuss({ project, id }: { project: string; id: string }) {
  const { report } = useObserver()
  return <button className="btn" onClick={() => window.monitor.toCore({
    project_id: project, references: [id], discuss: true,
  }).catch(report)}><Icon name="chat" size={15}/>与核心团队讨论</button>
}

function PostText({ post, more, current }: { post: BoardPost; more: (id: string) => void; current?: boolean }) {
  const link = (label: string, id: string) => <button className="lnk" onClick={() => more(id)}>
    {label}<Id>{id}</Id></button>
  return <div className="post-message">
    <Author {...post}/>
    <div className="em-r">
      {current ? <Id>{post.id}</Id> : link('', post.id)}{post.corrects && link('更正', post.corrects)}
      {post.reply_to && post.reply_to !== post.corrects && link('回复', post.reply_to)}
      {post.origin && post.origin !== post.id && link('来源', post.origin)}
    </div>
    <p>{post.text}</p>
    <div className="em-r">
      {[...new Set([post.public_task_id, post.task_id])].map(id =>
        id && <TaskLink key={id} id={id} project={post.project_id}/>)}
      {post.event_id && <EventLink id={post.event_id}/>}
      {post.references?.map(id => <Id key={id}>{id}</Id>)}
    </div>
  </div>
}

function PostActions({ rows, post, more }: { rows?: BoardAction[]; post: BoardPost; more: (id: string) => void }) {
  return rows?.length ? <ul className="post-actions">{rows.map(row => <li key={row.id}>
    <Author {...row}/>
    {row.status && <Chip state={row.status} small/>}
    {row.text && <p>{row.text}</p>}
    <div className="em-r">
      {row.task_id && <TaskLink id={row.task_id} project={post.project_id}/>}
      {row.event_id && <EventLink id={row.event_id}/>}
      {row.post_id && (post.id === row.post_id ? <Id>{row.post_id}</Id> :
        <button className="lnk" onClick={() => more(row.post_id!)}><Id>{row.post_id}</Id></button>)}
      {row.attempt_id && <Id>{row.attempt_id}</Id>}
      {row.references?.map(id => <Id key={id}>{id}</Id>)}
    </div>
  </li>)}</ul> : <Empty>暂无记录</Empty>
}

function PostDetail({ project, id, more, close }: {
  project: string; id: string; more: (id: string) => void; close: () => void
}) {
  const data = useQuery({ kind: 'board', project_id: project, post_id: id })
  const post = data?.post
  const [tab, setTab] = useState<'replies' | 'claims' | 'reads' | 'verifications'>('replies')
  return <aside className="drw post-detail" aria-label="帖子详情">
    <div className="drw-h"><div className="t"><b>{post?.kind}</b>
      {post?.status && <Chip state={post.status}/>}
      <button className="icb" aria-label="关闭帖子" onClick={close}><Icon name="x"/></button>
    </div>
      {post && <p>{post.audience?.length ? <>指定群 {post.audience.map(g => <Id key={g}>{g}</Id>)}</> : '全项目'}</p>}
    </div>
    {data && !post && <Empty>未找到帖子</Empty>}
    {post && <><div className="post-scroll">
      <PostText post={post} more={more} current/>
      <div className="tabs">{([['replies', '回复'], ['claims', '接手'], ['reads', '读取'], ['verifications', '验证']] as const)
        .map(([key,label]) => <button className={tab === key ? 'on' : ''} key={key} onClick={() => setTab(key)}>
          {label}<small>{data[key]?.length ?? 0}</small></button>)}</div>
      {tab === 'replies'
        ? data.replies?.length ? data.replies.map(reply => <PostText key={reply.id} post={reply} more={more}/>) :
          <Empty>暂无回复</Empty> : <PostActions rows={data[tab]} post={post} more={more}/>}
    </div><div className="drw-f"><Discuss project={project} id={post.id}/></div></>}
  </aside>
}

function PostCard({ post, open, current }: { post: BoardPost; open: () => void; current: boolean }) {
  return <button data-post={post.id} className={'card board-card' + (current ? ' selected' : '')} onClick={open}>
    <span className="em-h"><Id>{post.group_id}</Id><time>{date(post.at)}</time></span>
    <b>{post.text}</b><span className="em-r">
      <Id>{post.public_task_id || post.id}</Id>
      {post.audience?.length ? <Icon name="lock" size={13}/> : null}
      {post.reply_count != null && <small><Icon name="chat" size={12}/>{post.reply_count}</small>}
      {post.read_count != null && <small><Icon name="eye" size={12}/>{post.read_count}</small>}
    </span>
  </button>
}

function Posts({ project, query, id, select }: {
  project: string; query: string; id?: string; select: (id: string) => void
}) {
  const { report } = useObserver()
  const params = { project_id: project, query: query || undefined, limit: 100 }
  const first = useQuery({ kind: 'board', ...params })
  const [prior, setPrior] = useState<BoardDetail>()
  const [filter, setFilter] = useState<BoardPost['kind']>()
  const [loading, setLoading] = useState(false)
  const rows = [...new Map([...prior?.posts ?? [], ...first?.posts ?? []].map(p => [p.id,p])).values()]
    .sort((a,b) => b.at - a.at)
  const selected = filter ?? kinds.find(k => rows.some(p => p.kind === k)) ?? kinds[0]
  const shown = rows.filter(p => p.kind === selected)
  async function before() {
    setLoading(true)
    try {
      const page = await window.monitor.query({ kind: 'board', ...params, before: (prior ?? first)?.next })
      if (first?.dataset === page.dataset) setPrior({ ...page, posts: [...rows, ...page.posts] })
    } catch (error) { report(error) }
    finally { setLoading(false) }
  }
  const cards = (posts: BoardPost[]) => posts.map(p =>
    <PostCard post={p} current={id === p.id} key={p.id} open={() => select(p.id)}/>)
  return <div className="board-main">
    <div className="tabs">{kinds.map(k => <button className={k === selected ? 'on' : ''}
      key={k} onClick={() => setFilter(k)}>{k}</button>)}</div>
    {selected === kinds[0] ? <div className="board-stages">
      {stages.map(stage => {
        const posts = shown.filter(p => p.status === stage)
        return <section key={stage} data-stage={stage}>
          <div className="stage-title"><Chip state={stage}/><span>{posts.length}</span></div>
          {cards(posts)}
        </section>
      })}
      {shown.some(p => !p.status) && <section><div className="stage-title"><Chip state="未知"/></div>
        {cards(shown.filter(p => !p.status))}</section>}
    </div> : <div className="board-posts">{cards(shown)}</div>}
    {first && !shown.length && <Empty>暂无帖子</Empty>}
    {(prior ?? first)?.has_more && <button className="cv-fold" disabled={loading} onClick={before}>查看更早的帖子</button>}
  </div>
}

export function Board() {
  const { network, location } = useObserver()
  const project = network.projects.find(p => p.id === location.project_id)
  const [id, select] = useState(location.post_id)
  const [query, setQuery] = useState('')
  const [term, setTerm] = useState('')
  useEffect(() => { select(location.post_id) }, [location])
  useEffect(() => {
    const timer = window.setTimeout(() => setTerm(query.trim()), 180)
    return () => window.clearTimeout(timer)
  }, [query])
  useEffect(() => {
    const close = (event: KeyboardEvent) => { if (event.key === 'Escape') select(undefined) }
    window.addEventListener('keydown', close)
    return () => window.removeEventListener('keydown', close)
  }, [])
  return <>
    <div className="ph"><div>
      <div className="crumb">观测<Icon name="right" size={12}/>{short(project?.id)}</div>
      <h1>消息板</h1>
      {project && <div className="meta"><span className="ellipsis">{project.name}</span></div>}
    </div>
      {project && <input type="search" className="input task-search" aria-label="搜索帖子"
        placeholder="搜索帖子" value={query} onChange={e => setQuery(e.target.value)}/>}
    </div>
    <div className="board">
      {project ? <Posts project={project.id} query={term} key={term} id={id} select={select}/> : <Empty>暂无项目</Empty>}
      {id && project && <PostDetail project={project.id} key={id} id={id} more={select} close={() => select(undefined)}/>}
    </div>
  </>
}
