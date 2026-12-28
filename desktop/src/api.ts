import type { ResearchNavigate } from './research-api'
import type { MonitorNavigate } from './monitor-api'

// 工作区只接收宿主提供的投影。时间统一为 Unix 毫秒，空目标标识指总对话。
export type Provider = 'codex' | 'claude'
export type Intent = 'idea' | 'question' | 'work'
export type Role = 'co' | 're' | 'en' | 've' | 'ch'
export interface Grant {
  roots: string[]
  network: boolean
  overage: boolean
}

export interface Goal {
  id: string
  name: string
  status: string
  rev: number
  goal: string
  goal_rev: number
  grant: Grant
  origin?: string
  origin_id?: string
  origin_at?: number
  origin_media?: string
  intent?: Intent
  created_at: number
  updated_at: number
  progress?: string
  waiting_since?: number
  resume_at?: number
  group_count: number
  member_count: number
  build?: string
}

export interface Revision {
  seq?: number
  goal_id: string
  conversation_id?: string
  kind: 'goal' | 'understanding' | 'grant'
  rev: number
  text: string
  grant?: Grant
  created_at: number
  message_id?: string
  member_id?: string
  withdrawn?: boolean
}

export interface Member {
  id: string
  role: Role
  name: string
  status: string
  target?: string
}

export interface Handoff {
  id: string
  task_id: string
  goal_id: string
  sender: string
  recipient: string
  text: string
  created_at: number
}

export interface Task {
  id: string
  goal_id: string
  conversation_id?: string
  message_id: string
  member_id: string
  title: string
  status: string
  rev: number
  progress?: string
  created_at: number
  updated_at: number
  group_id?: string
  resume_at?: number
}

export interface Media {
  id: string
  name: string
  type: string
  size: number
  status?: string
}

export interface Message {
  id: string
  seq: number
  previous_seq?: number
  goal_id: string
  author: 'human' | 'core' | 'host'
  text: string
  created_at: number
  member_id?: string
  task_id?: string
  reply_to?: string
  reference?: string
  references?: string[]
  status?: string
  media?: Media[]
  receipts?: string[]
  receipt_count?: number
  artifact_id?: string
}

export interface Decision {
  id: string
  goal_id: string
  conversation_id?: string
  message_id: string
  kind: 'question' | 'proposal' | 'idea'
  rev: number
  title: string
  text: string
  status: string
  created_at: number
  options?: string[]
  basis?: string
  goal?: string
  grant?: Grant
  approved_goal?: string
  approved_grant?: Grant
  changes?: { label: string; before: string; after: string }[]
  answer?: string
}

export interface Follow {
  id: string
  goal_id: string
  kind: 'reminder' | 'watch' | 'preference'
  text: string
  status: string
  rev: number
  due_at?: number
  repeat?: string
  path?: string
  checked_at?: number
  error?: string
}

export interface Artifact {
  id: string
  goal_id: string
  conversation_id?: string
  task_id: string
  name: string
  status: string
  created_at: number
  hash?: string
  evidence?: string
  message_id?: string
  file?: boolean
  member_id?: string
  supersedes?: string
  trace?: ArtifactEntry[]
}

export interface ArtifactEntry {
  id: string
  kind: 'result.submitted' | 'result.correction' | 'repair.submitted' | 'verification.submitted' | 'verification.unavailable'
  created_at: number
  member_id: string
  attempt_id?: string
  rev?: number
  goal_rev?: number
  text?: string
  evidence?: string
  category?: string
  corrects?: string
  correction?: string
  previous_artifact?: string
  result?: string
  reason?: string
  trigger?: string
  trigger_goal_id?: string
  cause_type?: string
  diagnosis?: string
  failure_case?: string
  regression_case?: string
  method?: string
  expected?: string
  observed?: string
  failure_observed?: string
  regression_observed?: string
  scope?: string
  gaps?: string
  stale?: boolean
  verdict?: string
  receipts?: {
    id: string
    action_id?: string
    kind: 'commandExecution' | 'mcpToolCall' | 'webSearch' | 'fileChange'
    input?: string
    output?: string
    directory?: string
    exit_code?: number
    rejected?: boolean
    failure_case?: boolean
    regression_case?: boolean
  }[]
}

export interface Notice {
  message_id: string
  goal_id: string
  created_at: number
  kind: 'reminder' | 'failure' | 'decision'
  text: string
}

export interface ModelChoice {
  provider: Provider
  model: string
  effort: string
  rev: number
}

export interface Catalogue {
  provider: Provider
  account: string
  available?: boolean
  error?: string | null
  models: {
    id: string
    name: string
    default?: boolean
    efforts: { id: string; label: string; description: string }[]
    default_effort?: string | null
  }[]
}

export interface Config {
  member_id: string
  text: string
  rev: string
  default_text: string
  conflict?: boolean
  draft?: string
  draft_id?: string
  error?: string
}

export interface Version {
  current: string
  retained: string[]
}

// 状态由宿主按 D1 提供中文名称。消息按顺序升序，before 排除自身。
export interface ApprovalSummary {
  id:string; kind:string; reason:string; author:string; digest:string; created_at:number
}
export interface Approval extends ApprovalSummary {
  change:{before:unknown;after:unknown;diff?:string;path?:string;goal_id?:string;decision?:unknown}
  payload:string; public_key:string
}
export interface ApprovalStatus {
  key:{generation:number;public_key:string;retry_at:number}
  pending:ApprovalSummary[]
  policies:{source:{rev:number;value:{directory:string}}}
}
export interface KeyResult { recovery_code?:string; generation?:number; rejected?:boolean; retry_at?:number }

export interface View {
  approval?: ApprovalStatus
  dataset: string
  cursor: number
  goal_id: string
  goals: Goal[]
  revisions: Revision[]
  members: Member[]
  handoffs: Handoff[]
  tasks: Task[]
  messages: Message[]
  has_more: boolean
  decisions: Decision[]
  artifacts: Artifact[]
  notices: Notice[]
  follows: Follow[]
  follows_paused: boolean
  default_grant: Grant
  default_rev: number
  model: ModelChoice
  version?: Version
}

export interface Event {
  seq: number
  kind: string
  task_id?: string
  member_id?: string
  goal_id?: string
  data: { text?: string; delta?: string; status?: string; message_id?: string }
}

export interface Send {
  request_id: string
  text: string
  media: string[]
  goal_id: string
  intent?: Intent
  reply_to?: string
  task_id?: string
  reference?: string
  references?: string[]
}

export type Control = { request_id: string; id: string; rev?: number } & (
  | { action: 'pause'; reason?: string }
  | { action: 'resume' | 'terminate' | 'withdraw' | 'stop' }
  | { action: 'goal'; text: string }
  | { action: 'grant'; grant: Grant }
  | { action: 'approve' | 'reject'; goal?: string; grant?: Grant }
  | { action: 'follow.pause' | 'follow.resume' | 'follow.revoke' }
)

export interface Attachment {
  name: string
  type: string
  bytes: ArrayBuffer
}

export interface Navigate {
  goal_id: string
  message_id?: string
  task_id?: string
  reference?: string
  draft?: string
  references?: string[]
}

export interface WorkspaceAPI {
  openResearch(to?: ResearchNavigate): Promise<void>
  openMonitor(to?: MonitorNavigate): Promise<void>
  read(params: {
    goal_id?: string; before?: number; query?: string; message_id?: string; artifact_id?: string
  }): Promise<View>
  subscribe(listener: (event: Event) => void): () => void
  onNavigate(listener: (to: Navigate) => void): () => void
  stage(file: Attachment): Promise<Media>
  discard(id: string): Promise<void>
  media(id: string): Promise<Attachment>
  download(id: string): Promise<void>
  send(params: Send): Promise<{ message_id: string; task_id: string }>
  control(params: Control): Promise<unknown>
  approval(id:string): Promise<Approval>
  confirm(p:{action:'enroll'|'rotate'|'recover'|'approve';id?:string;digest?:string;recovery_code?:string}):Promise<KeyResult>
  reject(id:string): Promise<unknown>
  propose(p:{kind:string;rev:number;reason:string;value:unknown}):Promise<unknown>
  config(member_id: string): Promise<Config>
  saveConfig(params: Pick<Config, 'member_id' | 'text' | 'rev' | 'draft_id'>): Promise<Config>
  models(provider: Provider): Promise<Catalogue>
  setModel(params: ModelChoice): Promise<unknown>
  chooseDirectory(): Promise<string | null>
  openArtifact(id: string): Promise<void>
}

declare global {
  interface Window {
    e0: WorkspaceAPI
  }
}
