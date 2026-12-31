import type { ApprovalSummary, Decision, Message, Task, View } from '../api'
import { actions, pending } from './common'

const updates = new Set(['update', 'progress', 'status', 'receipt', 'tool', 'task.claimed'])
export function isUpdate(row: {kind?: string}) { return updates.has(row.kind ?? '') }

export type Row = Message | (ApprovalSummary & { state?: string; resolved_at?:number })
type Conversation = Pick<View,'goal_id'|'tasks'|'decisions'|'messages'|'has_more'> & {
  handoffs?:View['handoffs']
  approval?:Pick<NonNullable<View['approval']>,'pending'|'history'>
  collaboration?:Partial<Pick<NonNullable<View['collaboration']>,'runs'|'cards'>>
}
export interface Turn {
  id: string
  first: Message
  earlier: boolean
  human?: Message
  task?: Task
  process: Message[]
  visible: Row[]
  members: string[]
  replies: number
  state: 'done' | 'working' | 'failed' | 'stopped' | 'waiting' | 'supplemented'
  status: string
  following?: boolean
  end: number
  since?: number
  until?: number
}
const statusRows = new Set(['delegate', 'plan', 'check', 'handoff'])
function foldTurn(first: Message, earlier: boolean, rows: Row[], task: Task | undefined,
  decisions: Map<string, Decision>): Turn {
  const human = first.author === 'human' ? first : undefined
  const messages = rows.filter((row): row is Message => 'seq' in row && row !== human)
  const answer = messages.find(m => m.author === 'core' && (!m.kind || m.kind === 'answer' || m.kind === 'result')
    && !decisions.has(m.id) && !!(m.text.trim() || m.media?.length || m.artifact_id))
  const process: Message[] = [], visible: Row[] = []
  for (const row of rows) {
    if (row === human) continue
    if (human && 'seq' in row && row !== answer && !decisions.has(row.id)
      && (isUpdate(row) || statusRows.has(row.kind ?? '')))
      process.push(row)
    else visible.push(row)
  }
  const members = new Set<string>()
  if (answer?.member_id) members.add(answer.member_id)
  for (const m of messages) if (m.member_id) members.add(m.member_id)

  const status = task?.status || human?.status || ''
  const failed = messages.findLast(m => m.kind === 'failure')
  const question = messages.some(m => pending(decisions.get(m.id)?.status ?? ''))
  const end = answer?.created_at ?? Math.max(first.created_at, task?.updated_at ?? 0, failed?.created_at ?? 0)
  const state = answer ? 'done' : /中断|取消|停止|终止/.test(status) ? 'stopped'
    : /失败/.test(status) || failed && !actions.has(status) ? 'failed'
    : question ? 'waiting' : actions.has(status) ? 'working'
    : 'waiting'
  return { id: first.id, first, earlier, human, task, process, visible: visible.reverse(), following: !!answer && actions.has(status), members: [...members],
    replies: messages.length, state, status: question ? '待决定' : status === '已完成' ? '待回复' : status || '待接手', end }
}

// 消息序号是会话的权威顺序。搜索定位带回的页面可能与尾页不相邻，缺口两边不能拼成一轮。
export function foldTurns(view: Conversation) {
  const changes: Row[] = [...(view.approval?.pending ?? []), ...(view.approval?.history ?? [])]
    .filter(p => (p.goal_id || '') === view.goal_id).sort((a, b) => a.created_at - b.created_at)
  const tasks = new Map(view.tasks.map(t => [t.id, t]))
  const sources = new Map(view.tasks.filter(t => t.message_id).map(t => [t.message_id, t]))
  const decisions = new Map(view.decisions.map(d => [d.message_id, d]))
  const workers = new Map<string, {id:string;at:number}[]>()
  function add(task: string, id: string, at:number) {
    if (!id || id === 'human' || id === 'host' || id === 'core') return
    if (!workers.has(task)) workers.set(task, [])
    workers.get(task)!.push({id,at})
  }
  for (const row of view.handoffs ?? []) { add(row.task_id, row.sender, row.created_at); add(row.task_id, row.recipient, row.created_at) }
  for (const row of view.collaboration?.runs ?? []) add(row.task_id, row.member_id, row.created_at)
  const turns: Turn[] = [], lead: Row[] = []
  const lastByTask = new Map<string, Turn>()
  // 回复号优先，其次按任务归轮。带有关联但原话尚未加载的回复单列，不能借用相邻的问题。
  type Batch = {first: Message; earlier: boolean; rows: Row[]}
  const batches: Batch[] = []
  const byMessage = new Map<string, Batch>(), byTask = new Map<string, Batch>()
  let change = 0, current: Batch | undefined
  for (const [index, m] of view.messages.entries()) {
    if (m.kind === 'reasoning') continue
    while (change < changes.length && changes[change].created_at < m.created_at)
      (current?.rows ?? lead).push(changes[change++])
    const gap = index === 0 ? view.has_more : (m.previous_seq ?? 0) > view.messages[index - 1].seq
    const taskId = m.task_id || sources.get(m.id)?.id
    const linked = m.reply_to ? byMessage.get(m.reply_to) : taskId ? byTask.get(taskId) : gap ? undefined : current
    let batch = m.author === 'human' ? undefined : linked
    if (!batch) {
      batch = { first: m, earlier: !!gap, rows: [] }
      batches.push(batch)
      current = batch
    }
    batch.rows.push(m)
    byMessage.set(m.id, batch)
    if (taskId && (m.author === 'human' || !byTask.has(taskId))) byTask.set(taskId, batch)
  }
  (current?.rows ?? lead).push(...changes.slice(change))
  for (const { first, earlier, rows } of batches) {
    const task = tasks.get(first.task_id ?? '') ?? sources.get(first.id)
    const turn = foldTurn(first, earlier, rows, task, decisions)
    // 在途补充可能沿用原任务，工具与交接按补充时间分段。实时流只属于最后一次补充。
    if (task && turn.human) {
      const previous = lastByTask.get(task.id)
      if (previous) {
        previous.until = first.created_at
        const answer = previous.visible.findLast(row => 'seq' in row && row.author === 'core'
          && (!row.kind || row.kind === 'answer' || row.kind === 'result') && !decisions.has(row.id))
        previous.end = answer?.created_at ?? first.created_at
        previous.state = answer ? 'done' : 'supplemented'
        previous.status = answer ? '已回复' : '已补充'
        previous.following = false
      }
      if (previous || task.message_id && task.message_id !== first.id) turn.since = first.created_at
      lastByTask.set(task.id, turn)
    }
    turns.push(turn)
  }
  for (const turn of turns) {
    if (!turn.task) continue
    const members=new Set<string>()
    if (turn.until==null && turn.task.member_id) members.add(turn.task.member_id)
    for (const {id,at} of (workers.get(turn.task.id)??[]).slice().sort((a,b)=>a.at-b.at)) {
      if (turn.since!=null && at<turn.since || turn.until!=null && at>=turn.until) continue
      members.add(id)
    }
    for(const id of turn.members)members.add(id)
    turn.members=[...members]
  }
  const recent = new Set(turns.filter(t => t.human).slice(-3).map(t => t.id))
  return { turns, lead, recent, tasks, sources, decisions }
}

export function elapsed(ms: number) {
  const s = Math.max(0, Math.floor(ms / 1000))
  if (s < 1) return '不到 1 秒'
  if (s < 60) return s + ' 秒'
  if (s < 3600) return Math.floor(s / 60) + ' 分'
  const minutes = Math.floor(s / 60) % 60
  return Math.floor(s / 3600) + ' 小时' + (minutes ? ' ' + minutes + ' 分' : '')
}

export function stateText(turn: Turn, short: boolean, now: number) {
  const took = elapsed((turn.state === 'working' ? now : turn.end) - turn.first.created_at)
  switch (turn.state) {
    case 'done': return (short ? '' : '用时 ' + took + ' · ') + '已回复' + (turn.following ? ' · 还在跟进' : '')
    case 'working': return short ? '在做' : '在做 · 已 ' + took
    case 'failed': return short ? '失败' : took + '后失败'
    case 'stopped': return short ? '中断' : took + '后中断'
    case 'supplemented': return short ? turn.status : '工作了 ' + took + ' · ' + turn.status
    case 'waiting': return turn.status
  }
}
