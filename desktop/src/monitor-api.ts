import type {AppearanceReader} from './appearance-api'
import type { ResearchLink, ResearchNavigate } from './research-api'
import type { Spend, MemberActivity } from './api'

// 观测视图只查询记录、追加监控标注和导航。讨论交给主窗口。
export type LogType = 'flow' | 'task' | 'group' | 'action'
export type Category = '组织' | '计划' | '能力' | '纠错' | '成果'
export interface MonitorNavigate {
  entry?:string
  page?: 'network' | 'groups' | 'board' | 'abilities' | 'versions'
  ability_id?: string
  goal_id?: string
  task_id?: string
  event_id?: string
  group_id?: string
}
export interface CoreNavigate {
  goal_id: string
  card?: boolean
  message_id?: string
  references?: string[]
  discuss?: boolean
  draft?: string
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
export interface NetGoal {
  id: string
  name: string
  status: string
  member_count: number
  group_count: number
  active_count: number
  released_count?: number
  goal_rev?:number
  coordinator?:string
}
export interface NetGroup {
  kind?: 'work' | 'core' | 'service'
  creator?: string
  temporary?:number
  done?:number|null
  id: string
  goal_id: string
  goal_ids?: string[]
  name: string
  status: string
  member_count: number
  task_count: number
  members?: { id: string; role: string; name: string; status: string; target?: string }[]
  roles?: string[]
  merged_into?: string
}
export interface NetEdge { blocked_message?:boolean; source: string; target: string; count: number; last_seq?: number; last_target?: string; latest?: string; busy?: boolean; blocked?: boolean }
export interface BoardStats {goal_id:string;posts:number;replies:number;pending:number;claimed:number;result:number;verified:number}
export interface Observed {
  rejections?:{category:'raw_material'|'invalid_format'|'unverified'|'unknown';total:number}[]
  stats:{provider:import('./api').Provider;model:string;effort:string;session_count:number;
    received:number;clusters:number;opened:number;today:number;rejected:number}
  problems?: import('./api').View['problems']
  problem_signals?: import('./api').View['problem_signals']
  health?:import('./api').Collaboration['health']
}
export interface Network {
  cursor?:number
  now?: MemberActivity[]
  goals: NetGoal[]
  groups: NetGroup[]
  edges: NetEdge[]
  task_count: number
  boards?: BoardStats[]
  activities?: {goal_id:string;group_id:string;count:number}[]
}
export interface MonitorEvent {
  id: string
  seq: number
  at: number
  kind: string
  goal_id: string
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
  goal_id: string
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
  board_read?:number;board_write?:number
  temporary?:number
  created_at?:number
  rev?:number
  status?:string
  model?: { provider:import('./api').Provider;model:string;effort:string;task_id:string;created_at:number }
  sessions?: {member_id:string;provider:string;goal_id:string;updated_at:number;compact:number}[]
  lifecycle?:{stage:string;steward:string;reason:string;updated_at:number}
  phases?:{id:string;kind:string;at:number;verified?:number;bytes?:number;members?:number;remaining?:number;
    directories?:unknown;tools?:unknown}[]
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
  goal_id: string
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
  goal_id: string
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
  root_post?: string
  artifact?:string
  verification?: string
  reply_count?: number
  read_count?: number
  call_count?:number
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
  calls?: BoardAction[]
  counts?:{category:string;n:number}[]
  claims?: BoardAction[]
  reads?: BoardAction[]
  verifications?: BoardAction[]
}
export interface MonitorTask {
  worktree?:string
  progress?:string
  cleaned?:number
  origin?:string
  id: string
  goal_id: string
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
  turns?:number
  actions?:number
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
  artifacts?: { supersedes?:string; member_id?:string; id: string; name: string; hash: string; status: string; message_id?: string }[]
  usage?: { attempts?:number;reported_attempts?:number;input_tokens?: number; output_tokens?: number; total_tokens?: number }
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
  goal_id?: string
  group_id?: string
  member_id?: string
  task_id?: string
  post_id?: string
  status?: string
  version?: string
  autonomous?: boolean
}
export interface Ability {
  family?:string
  id: string
  name: string
  status: string
  summary?: string
  goal_id: string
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
  goals: number
  event_id?: string
  human_calls?: number
}
export interface Gain {
  task_id: string
  goal_id: string
  title: string
  contribution?: 'e0 独立完成' | '共同完成' | '人工接管' | '未知'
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
export interface WeekUsage extends Spend {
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
  daily_subscription?: boolean[]
  minutes_subscription?: boolean[]
  daily_spend?: (Spend | null)[]
  minutes_spend?: (Spend | null)[]
  daily_usd: (number | null)[]
  minutes_usd: (number | null)[]
  earlier: (Spend & { date: string; tokens: number | null })[]
  current: WeekUsage
  history: WeekUsage[]
  daily: (number | null)[]
  minutes: (number | null)[]
  last_at: number | null
}
export interface WorkLedger {
  first_reply_ms: number | null
  completed_ms: number | null
  member_ms: number
  queue_ms: number
  checks_run: number
  checks_reused: number
  packages: number
  unknown: number
  review_rounds: number
}

export interface MonitorViews {
  outputs:{artifacts:import('./api').Artifact[];uses?:{id:string;kind:string;at:number;task_id:string;member_id:string}[]}
  mission:{released?:{id:string;released_at?:number;bytes?:number}[];current:{goal:string;goal_rev:number;coordinator:string;progress:string;created_at:number};revisions:{
    rev:number;text:string;created_at:number;member_id:string;message_id:string;withdrawn:number
  }[]}
  overview: Observed
  resources:{resources:(Partial<Spend> & {id:string;title:string;goal_id:string;group_id:string;elapsed:number;waiting:number;actions:number
    corrections:number;pending:number;answered:number;tokens?:number|null})[]}
  lookup:{found:{id:string;seq:number;at:number;goal_id:string;group_id:string;source:string;target:string;message_id?:string;post_id?:string;text:string}[]
    total:number;overlap:number;has_more:boolean}
  meter: import('./api').Meter
  weekly: { as_of: number; accounts: WeekAccount[] }
  work_week: {
    from: number
    to: number
    as_of: number
    totals: WorkLedger & { answered: number; completed: number }
    items: (WorkLedger & { task_id: string; goal_id: string; title: string; mode: string; started_at: number
      state: string; peer_ms: number | null; over_twice: boolean })[]
  }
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
export type QueryKind = keyof MonitorViews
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
  group_changes?: boolean
  communication?: boolean
  source?: string
  target?: string
  post_id?: string
  visible_goals?: string[]
  roster?:boolean
  boards?:boolean
  member_id?:string
  artifact_id?:string
  event_kind?:string
  board_status?:string
  post_type?:string
  include_replies?:boolean
}
export type MonitorResult<K extends QueryKind = QueryKind> = MonitorHead & MonitorViews[K]
export interface MonitorAPI extends AppearanceReader {
  drawer(request:{close:true;visit?:string}|{label?:string;page:'network'|'board'|'abilities'|'versions'}):Promise<void>
  openResearch(to?: ResearchNavigate): Promise<void>
  context(): Promise<{ profile: import('./renderer/common').Profile; cpu?:number; memory?:number }>
  researchLinks(): Promise<ResearchLink[]>
  query(params: { kind: 'business' }): Promise<boolean>
  query<K extends QueryKind>(params: MonitorQuery<K>): Promise<MonitorResult<K>>
  subscribe(cursor: MonitorCursor, listener: (event: MonitorUpdate) => void): () => void
  annotate(params: Annotation): Promise<Note>
  toCore(to: CoreNavigate): Promise<void>
  onNavigate(listener: (to: MonitorNavigate) => void): () => void
}
declare global {
  interface Window {
    monitor: MonitorAPI
  }
}
