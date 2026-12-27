import type { ResearchLink, ResearchNavigate } from './research-api'

// 监控窗口只查询记录、追加监控标注和导航。F1 是单独的工作区视图。
export type LogType = 'flow' | 'task' | 'group' | 'action'
export type Category = '组织' | '计划' | '能力' | '纠错' | '成果'
export interface MonitorNavigate {
  page?: 'groups' | 'board' | 'abilities' | 'versions'
  ability_id?: string
  project_id?: string
  task_id?: string
  event_id?: string
  group_id?: string
}
export interface CoreNavigate {
  project_id: string
  message_id?: string
  references?: string[]
  discuss?: boolean
}
export interface MonitorCursor {
  dataset: string
  cursor: number
  note_cursor?: number
  disconnected_since?: number
}
export interface Gap {
  from_seq: number
  to_seq: number
  from_at?: number
  to_at?: number
  recovered?: number
  unknown?: number
}
export interface MonitorHead extends MonitorCursor {
  synced_at: number
  backlog: number
  gaps: Gap[]
}
export type MonitorUpdate = MonitorHead | { disconnected_since: number; error?: string }
export interface Annotation {
  request_id: string
  event_id: string
  kind: 'note' | 'correction'
  text: string
}
export interface Note extends Omit<Annotation, 'request_id'> {
  id: string
  at: number
  author: string
}
export interface NetProject {
  id: string
  name: string
  status: string
  member_count: number
  group_count: number
  active_count: number
}
export interface NetGroup {
  id: string
  project_id: string
  project_ids?: string[]
  name: string
  status: string
  member_count: number
  task_count: number
  members?: { id: string; role: string; name: string; status: string; target?: string }[]
  roles?: string[]
  merged_into?: string
}
export interface NetEdge { source: string; target: string; count: number }
export interface Network {
  projects: NetProject[]
  groups: NetGroup[]
  edges: NetEdge[]
  task_count: number
}
export interface MonitorEvent {
  id: string
  seq: number
  at: number
  kind: string
  project_id: string
  flow_id: string
  task_id: string
  group_id: string
  member_id: string
  action_id: string
  attempt_id: string
  hash: string
  cause: string
  corrects: string
  title: string
  summary?: string
  category?: Category
  source?: string
  status?: string
}
export interface MonitorMessage {
  id: string
  text: string
  role: string
  at: number
  project_id: string
}
export interface EventDetail {
  event: MonitorEvent
  raw: unknown
  independent_hash?: string
  annotations?: Note[]
  related?: MonitorEvent[]
  message?: MonitorMessage
}
export interface GroupDetail {
  group?: NetGroup
  workspace?: string
  mission?: string
  creator?: string
  condition?: string
  events: MonitorEvent[]
  has_more?: boolean
}
export interface EdgeMessage {
  id: string
  seq: number
  at: number
  project_id: string
  source: string
  target: string
  kind: string
  text: string
  task_id?: string
  event_id?: string
  reply_to?: string
  post_id?: string
  references?: string[]
}
export interface EdgeDetail {
  messages: EdgeMessage[]
  total: number
  has_more: boolean
}
export type BoardStatus = '待接手' | '已接手' | '有结果' | '已验证'
export interface BoardPost {
  id: string
  project_id: string
  group_id: string
  member_id: string
  at: number
  kind: '发现' | '求助' | '待接手的工作' | '成果分享'
  text: string
  status?: BoardStatus
  audience?: string[]
  task_id?: string
  public_task_id?: string
  event_id?: string
  reply_to?: string
  corrects?: string
  origin?: string
  references?: string[]
  reply_count?: number
  read_count?: number
}
export interface BoardAction {
  id: string
  at: number
  group_id: string
  member_id: string
  event_id?: string
  task_id?: string
  attempt_id?: string
  post_id?: string
  status?: string
  text?: string
  references?: string[]
}
export interface BoardDetail {
  posts: BoardPost[]
  total: number
  has_more: boolean
  next?: number
  post?: BoardPost
  replies?: BoardPost[]
  claims?: BoardAction[]
  reads?: BoardAction[]
  verifications?: BoardAction[]
}
export interface MonitorTask {
  id: string
  project_id: string
  title: string
  group_id: string
  member_id: string
  parent_id: string
  flow_id: string
  status: string
  created_at: number
  updated_at: number
  rev: number
  goal_rev: number
  source: string
  build?: string
  action_count?: number
  receipt_count?: number
  unknown_count?: number
}
export interface EventList {
  events: MonitorEvent[]
  total: number
  has_more: boolean
  annotations?: Note[]
}
export interface TaskList {
  tasks: MonitorTask[]
  total: number
  has_more: boolean
  next?: number
  participants?: { id: string; role: string; name: string; status: string }[]
  source_message?: MonitorMessage
  original_message?: MonitorMessage
  children?: MonitorTask[]
  attempts?: { id: string; member_id: string; created_at: number; completed_at?: number; state: string; build?: string;
    provider?: string; model?: string; effort?: string; rev?: number }[]
  recurrences?: number
  artifacts?: { id: string; name: string; hash: string; status: string; message_id?: string }[]
  usage?: { input_tokens?: number; output_tokens?: number; total_tokens?: number }
}
export interface Verification {
  checked_at: number
  matched: number
  different: number
  missing: number
  unverified: number
}
export interface Claim {
  title: string
  status: string
  text: string
  event_id?: string
}
export interface AbilityStep {
  kind: 'gap' | 'proposal' | 'build' | 'verify' | 'adopt' | 'share' | 'read' | 'call'
    | 'disable' | 'retire' | 'restore' | 'effect'
  at: number
  event_id: string
  text: string
  project_id?: string
  group_id?: string
  member_id?: string
  task_id?: string
  post_id?: string
  status?: string
  version?: string
  autonomous?: boolean
}
export interface Ability {
  id: string
  name: string
  status: string
  summary?: string
  project_id: string
  task_id?: string
  events: AbilityStep[]
  claims?: Claim[]
  human_calls?: number
}
export interface Build {
  id: string
  status: string
  text: string
  group_id?: string
  source?: string
  verification?: string
  event_id?: string
  from?: number
  to?: number
  build?: string
}
export interface Call {
  id: string
  kind: 'ability' | 'version'
  count: number
  groups: number
  projects: number
  event_id?: string
  human_calls?: number
}
export interface Gain {
  task_id: string
  project_id: string
  title: string
  contribution?: 'e0 独立完成' | '与人类共同完成' | '人工接管' | '未知'
}
export interface Delivery {
  kind: string
  id: string
  name: string
  text: string
  ability_id?: string
  event_id?: string
}
export interface Usage {
  at: number
  tokens?: number | null
  reported?: number
  missing?: number
}
export interface Versions {
  version?: import('./api').Version
  versions: Build[]
  calls: Call[]
  gains: Gain[]
  deliveries: Delivery[]
  usage: Usage[]
  waits?: number
  comparisons?: Claim[]
}
export interface WeekUsage {
  usd: number | null
  start: number
  reset: number | null
  sample_at: number | null
  used: number | null
  samples: number
  points: number | null
  tokens: number | null
  cached: number | null
  per_point: number | null
  capacity: number | null
  remaining: number | null
  unreliable: boolean
}
export interface WeekAccount {
  provider: 'codex' | 'claude'
  account: string
  daily_usd: (number | null)[]
  minutes_usd: (number | null)[]
  earlier: { date: string; tokens: number; usd: number | null }[]
  current: WeekUsage
  history: WeekUsage[]
  daily: (number | null)[]
  minutes: (number | null)[]
  last_at: number | null
}
export interface Projections {
  weekly: { as_of: number; accounts: WeekAccount[] }
  network: Network
  group: GroupDetail
  edge: EdgeDetail
  board: BoardDetail
  abilities: { abilities: Ability[] }
  versions: Versions
  notices: { notices: import('./api').Notice[] }
  tasks: TaskList
  events: EventList
  detail: EventDetail
  verify: Verification
}
export type QueryKind = keyof Projections
export interface MonitorQuery<K extends QueryKind = QueryKind> extends MonitorNavigate {
  kind: K
  object_type?: LogType
  object_id?: string
  attempt_id?: string
  category?: Category
  from?: number
  to?: number
  after?: number
  before?: number
  limit?: number
  query?: string
  recent?: boolean
  communication?: boolean
  source?: string
  target?: string
  post_id?: string
  visible_projects?: string[]
}
export type MonitorResult<K extends QueryKind = QueryKind> = MonitorHead & Projections[K]
export interface MonitorAPI {
  openResearch(to?: ResearchNavigate): Promise<void>
  researchLinks(): Promise<ResearchLink[]>
  query(params: { kind: 'business' }): Promise<boolean>
  query<K extends QueryKind>(params: MonitorQuery<K>): Promise<MonitorResult<K>>
  subscribe(cursor: MonitorCursor, listener: (event: MonitorUpdate) => void): () => void
  annotate(params: Annotation): Promise<Note>
  toCore(to: CoreNavigate): Promise<void>
  onNavigate(listener: (to: MonitorNavigate) => void): () => void
}
export interface DiscussionDraft { text: string; references: string[] }
export interface DiscussionAPI {
  init(): Promise<{ project_id: string; references: string[] }>
  send(params: DiscussionDraft & { request_id: string }): Promise<{ message_id: string; task_id: string }>
  continue(params: DiscussionDraft): Promise<void>
  close(): Promise<void>
}
declare global {
  interface Window {
    monitor: MonitorAPI
    discussion: DiscussionAPI
  }
}
