import type {AppearanceReader} from './appearance-api'
import type { ResearchNavigate } from './research-api'
import type { MonitorNavigate } from './monitor-api'

// 工作区只接收宿主提供的投影。时间统一为 Unix 毫秒，空目标标识指总对话。
export type Provider = 'codex' | 'claude'
export type Intent = 'idea' | 'question' | 'work'
export type Role = 'co' | 're' | 'en' | 've' | 'ch'
// 授权整份替换。运行环境仅按目标开启，省略整组表示全部关闭。
export interface Grant {
  roots: string[]
  runtimes?: { ios_simulator: boolean; docker: boolean }
}

export interface Goal {
  coordinator?: string
  id: string
  name: string
  status: string
  rev: number
  goal: string
  goal_rev: number
  grant: Grant
  origin?: string
  origin_conversation_id?:string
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
  work_mode?: string
  work_remaining?: number
  can_require_work?: number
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
  public?: number
  goal_rev?: number
  provider?: Provider
  model?: string
  effort?: string
  resume_at?: number
}

export interface Media {
  analysis_by?:string
  analysis_at?:number
  analysis_receipt?:string
  hash?:string
  id: string
  name: string
  type: string
  size: number
  status?: string
}

export interface Message {
  question?: Message
  kind?:string
  intent?: 'team_error'
  overturned_by?: string
  correction_event?: string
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
  member_id?: string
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
  kind: 'reminder' | 'failure' | 'decision' | 'answer'
  text: string
}

export interface ModelChoice {
  provider: Provider
  model: string
  effort: string
  rev: number
}

export interface Catalogue {
  checking?:boolean
  paused?:boolean
  checked_at?:number
  limits?:Partial<Record<'primary'|'secondary',{usedPercent:number;resetsAt?:number;windowDurationMins?:number}>>|null
  logged_in?: boolean
  account_tag?: string
  quota_updated_at?:number
  quota_known?: boolean
  quota_failed?: boolean
  missing?: boolean
  provider: Provider
  account: string
  available?: boolean
  error?: string | null
  models: {
    id: string
    name: string
    inputs?: string[] | null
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
  base_rev?: string
  error?: string
}

export interface Version {
  current: string
  retained: string[]
}

// 状态由宿主按 D1 提供中文名称。消息按顺序升序，before 排除自身。
export type LoginStatus='development'|'enabled'|'requires-approval'|'disabled'|'failed'
export type LoginAction='status'|'enable'|'disable'|'settings'
export type NotificationAccess='default'|'granted'|'denied'|'failed'
export type PhoneOperation='status'|'begin'|'cancel'|'disable'|'revoke'|'approve'
export interface PhoneStatus {
  enabled:boolean;listening:boolean;awake:boolean;host:string;origin?:string;error:string
  setup?:{state:'installing'|'terminal'|'conflict'|'dns'|'certificate'|'connecting';records?:string[];preview?:string;digest?:string;message?:string}
  pending?:{id:string;expires:number;qr:string}
  devices:{id:string;name:string;host:string;created_at:number}[]
}
export interface ApprovalSummary {
  confirmed_by?:string
  decision_id?:string
  id:string; kind:string; reason:string; author:string; digest:string; created_at:number; goal_id?:string
}
export interface Approval extends ApprovalSummary {
  change:{before:unknown;after:unknown;diff?:string;path?:string;goal_id?:string;decision?:unknown}
  payload:string; public_key:string; generation:number
}
export interface ApprovalStatus {
  key:{generation:number;public_key:string;retry_at:number}
  pending:ApprovalSummary[]
  history?:(ApprovalSummary&{state:string;resolved_at:number})[]
  policies:{source:{rev:number;value:{directory:string}}}
}
export interface KeyResult { invalidated?:number; revoked?:number; recovery_code?:string; generation?:number; rejected?:boolean; retry_at?:number }

export type CheckSection = 'do'|'check'|'deliver'|'clean'
export interface WorkItem {
  id:string; section:CheckSection; kind:string; title:string; reason:string; owner:string
  created_at:number; completed_at?:number|null; proof?:string|null; commit_id?:string; review_at?:number; new_rule?:number
}
export interface RulePreview { category:string; scope:string; checks:string[] }
export interface WorkFlow {
  task_id:string; rev:number; goal_id:string; goal?:string; goal_state?:string; title:string; mode:'question'|'planning'|'code'|'fix'|'material'
  group_ids:string[]; items:WorkItem[]
  people:{id:string;group_id:string;kind:string;state:string;since:number}[]
  started_at:number; taken_at?:number; assigned_at?:number; candidate_at?:number; queued_at?:number; decision_at?:number
  first_reply_ms?:number|null; member_ms:number; finished_at?:number
  blocked?:string; blocked_at?:number; reason?:string; merge?:string; rollout?:string
}
export interface WorkCanvas {
  active:WorkFlow[]; finished:WorkFlow[]
  batch?:{at:number;number:number;lists:string[];step?:number;total?:number;phase?:string}|null
}

export interface View {
  canvas?: WorkCanvas
  human_name: string
  model_warning?:string
  login_waits?: {provider:Provider;total:number}[]
  collaboration?: Collaboration
  goal_state?: GoalState
  improvement?: Improvement
  approval?: ApprovalStatus
  dataset: string
  cursor: number
  goal_id: string
  goals: Goal[]
  revisions: Revision[]
  members: Member[]
  handoffs: Handoff[]
  handoff_count?:number
  tasks: Task[]
  messages: Message[]
  has_more: boolean
  message_count?:number|null
  decisions: Decision[]
  artifacts: Artifact[]
  notices: Notice[]
  follows: Follow[]
  follows_paused: boolean
  default_grant: Grant
  default_rev: number
  model: ModelChoice
  model_choices: Partial<Record<Provider, ModelChoice>>
  version?: Version
}

export interface Event {
  attempt_id?: string
  task_rev?: number
  seq: number
  kind: string
  task_id?: string
  member_id?: string
  goal_id?: string
  data: { provider?:Provider; from_group?:string; to_group?:string; code?: string; text?: string; delta?: string; status?: string; message_id?: string }
}

export interface Send {
  new_goal?: { name: string }
  request_id: string
  text: string
  media: string[]
  goal_id: string
  intent?: Intent | 'team_error'
  reply_to?: string
  task_id?: string
  reference?: string
  references?: string[]
}

export type Control = { request_id: string; id: string; rev?: number } & (
  | { action:'check_add'; rev:number; title:string }
  | { action:'check_remove'; rev:number; item_id:string }
  | { action:'check_rule'; rev:number; item_id:string; preview:RulePreview }
  | { action:'profile';name:string;initial?:boolean }
  | { action: 'pause' | 'terminate'; reason?: string }
  | { action: 'resume' | 'withdraw' | 'stop' | 'require_work' }
  | { action: 'goal' | 'rename'; text: string }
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

export interface ChangeQuery {
  goal_id?:string;group_id?:string;member_id?:string;task_id?:string;human?:boolean
  count_only?:boolean;before?:number;category?:string;query?:string;matching_kinds?:string[]
}
export interface ChangePage {rows:Collaboration['changes'];before?:number;total:number}
export interface ActivityQuery {
  goal_id:string
  group_id?:string
  task_id?:string
  pair?:[string,string]
  before?:{at:number;position?:number;id:string}
}
export interface ActivityEntry {
  id:string; at:number; sender:string; recipient:string; task_id:string; kind:string; text:string; source?:string; target?:string
}
export interface ActivityPage {
  entries:ActivityEntry[]
  before?:{at:number;position?:number;id:string}|null
}
export type DrawerCommand = {kind:'hide';visit?:string|{goal_id:string}} | {kind:'show';mode:'monitor'|'research'} |
  {kind:'page';page:string} | {kind:'discuss';image:string;destination:Navigate & {labels?:Record<string,string>}}
export interface WorkspaceAPI extends AppearanceReader {
  ready:()=>Promise<void>
  handoffs:(p:{before?:number;query?:string;member_id?:string;goal_id?:string})=>Promise<{rows:Handoff[];before?:number;total:number}>
  changes:(p:ChangeQuery)=>Promise<ChangePage>
  editLook:(patch:import('./appearance-api').EditLook)=>Promise<void>
  choosePicture:()=>Promise<void>
  drawerFrame(frame:{visible:false}|{visible:true;y:number;height:number}):Promise<void>
  onDrawer(listener:(command:DrawerCommand)=>void):()=>void
  activity(input:ActivityQuery):Promise<ActivityPage>
  attempts(task_id:string,goal_id:string):Promise<Attempt[]>
  meter(): Promise<Meter>
  system(): Promise<DesktopStatus>
  background(action:'start'|'stop'): Promise<void>
  keepCode(action:'copy'|'save',code:string): Promise<boolean>
  reveal(id:string):Promise<void>
  openResearch(to?: ResearchNavigate): Promise<void>
  identify(profile:{ name:string;color:number;image?:string }):Promise<void>
  openMonitor(to?: MonitorNavigate): Promise<void>
  checklist(task_id:string):Promise<{rule?:RulePreview}>
  read(params: {
    goal_id?: string; detail_goal_id?: string; before?: number; query?: string; message_id?: string; artifact_id?: string
  }): Promise<View>
  subscribe(listener: (event: Event) => void): () => void
  onNavigate(listener: (to: Navigate) => void): () => void
  stage(file: Attachment): Promise<Media>
  discard(id: string): Promise<void>
  media(id: string): Promise<Attachment>
  analysis(id:string,receipt:string):Promise<string>
  download(id: string): Promise<void>
  send(params: Send): Promise<{ message_id: string; task_id: string; goal_id?: string }>
  control(params: Control): Promise<unknown>
  approval(id:string): Promise<Approval>
  loginItem(action:LoginAction):Promise<LoginStatus>
  notifications(action:'request'|'settings'|'status'):Promise<void>
  conversation(goal?:string):Promise<void>
  phone(action:PhoneOperation,id?:string):Promise<PhoneStatus>
  connectPhone(login:string,host:string):Promise<PhoneStatus>
  confirm(p:{action:'phone';enable_only:boolean}|{action:'enroll'|'rotate'|'recover'|'approve';id?:string;digest?:string;recovery_code?:string}):Promise<KeyResult>
  reject(id:string): Promise<unknown>
  propose(p:{kind:string;rev:number;reason:string;value:unknown}):Promise<unknown>
  openConfig(member_id: string): Promise<void>
  config(member_id: string): Promise<Config>
  saveConfig(params: Pick<Config, 'member_id' | 'text' | 'rev' | 'draft_id'>): Promise<Config>
  models(provider: Provider, force?:boolean): Promise<Catalogue>
  login(provider: Provider): Promise<Catalogue>
  setModel(params: ModelChoice): Promise<unknown>
  chooseDirectory(): Promise<string | null>
  openArtifact(id: string): Promise<void>
}

declare global {
  interface Window {
    e0: WorkspaceAPI
  }
}

export interface DesktopStatus {
  directory: string; build: string; status:'active'|'stopped'|'starting'|'stopping'|'upgrading'|'disconnected'
  loginItem?: LoginStatus
  notifications?: NotificationAccess
  noticesBlocked?: boolean
  exchange?: number; keyAvailable?: boolean; verification?: string; step?:number
  previousBuild?:string; candidateBuild?:string; reverting?:boolean; phase?:string
}

export interface Spend {
  usd: number | null
  priced_usd?:number|null
  subscription?: boolean
  subscription_usd?: number | null
  extra_usd?: number | null
  unassigned_usd?: number | null
  missing_models?: string[]
  missing_usage?: boolean
}
export interface Meter {
  as_of: number
  lifetime: number | null
  lifetime_spend?: Spend
  yesterday?: Spend | null
  subscription_only?:boolean
  minutes: number[]
  hours: (Spend & { at: number; provider: Provider; model: string; selected_model?: string; requests: number; tokens: number | null
    output:number|null; rates?:[number,number,number]|null; priced_as?:string|null
    cached: number | null; input: number | null })[]
  limits: { at: number; provider: Provider; account: string; duration?: number; reset: number; used: number; name: string }[]
}

export interface GoalState {
  coordinator: string
  commitments: { id: string; text: string; task_id: string; due_at: number }[]
  preferences: { id: string; goal_id: string; text: string }[]
  overview: { id: string; coordinator: string; state: string; goal_rev: number; active: number; pending: number; next_due?: number }[]
}

export interface Attempt {
  id:string; member_id:string; created_at:number; ended_at?:number; state:string; rev:number
  provider:Provider; model:string; effort:string; actions:number; turns:number
}

export interface WorkGroup {
  delivered_at?:number; retained_at?:number; cleanup_at?:number; verified_at?:number; released_at?:number; release_reason?:string
  id: string; name: string; kind: 'work' | 'service'; goal_id: string; mission: string; exit_when: string
  workspace?: string; creator: string; status: 'active' | 'paused' | 'released'; temporary: number; created_at: number
  total: number; done: number; active: number; waiting: number
}

export interface MemberActivity {
  member_id:string; group_id:string; goal_id:string; action:string; since:number; state:'working'|'waiting'
  output?:string
}
export interface GroupLink {
  last_target?:string; last_seq?:number
  source:string; target:string; count:number; latest:string; at:number; busy:boolean; blocked:boolean
}

export interface LiveMember {
  id:string; group_id:string; role:Role; name:string; status:string
  activity?:MemberActivity; steps?:string[]
}
export interface LiveGroup {
  id:string; kind:'core'|'work'|'service'; goal_id:string; name:string; mission:string; status:string
  total:number; done:number; working:number; tools:number; tokens:number; usd:number|null
  members:LiveMember[]; quota?:{step:string;resume_at:number}
  latest:{at:number; seq:number; source:string; target:string; sender:string; recipient:string; text:string}|null
}
export interface LiveStep {
  id:string; group_id:string; member_id:string; at:number; finished_at?:number
  tone:'run'|'look'|'edit'|'check'|'wait'|'ask'|'say'; text:string
  command?:string; output?:string; result?:string; target?:string; recipient?:string
}
export interface Collaboration {
  feed?:LiveStep[]
  cards?:LiveGroup[]
  now?: MemberActivity[]
  links?: GroupLink[]
  groups: WorkGroup[]
  assignments: Task[]
  roster: (Member & { group_id: string })[]
  sessions: { member_id: string; goal_id: string; provider: Provider; compact: number; updated_at: number
    short_id?: string; tokens?: number; capacity?: number }[]
  runs: { member_id: string; goal_id: string; provider: Provider; account_tag?: string; model: string | null; effort: string | null; created_at: number
    state: string; ended_at?: number; task_id: string; title: string; progress: string; ephemeral: number
    requested_provider: string; requested_model: string; requested_effort: string }[]
  health: { message_id: string; goal_id: string; at: number; response_ms?: number; review: string
    checker?: string; result?: string; anomalies?: string }[]
  changes: { id: string; at: number; kind: string; goal_id: string; task_id: string; member_id: string; group_id: string
    group_name?: string | null; reason?: string | null; proposal_kind?: string | null }[]
  signals: { received: number; clusters: number; opened: number; today: number }
}

export interface Improvement {
  problems: { id: string; code: string; action?: string; reproduce: string; priority: number; frequency: number; state: string
    first_signal: string; last_signal: string; created_at: number; updated_at: number }[]
  signals: { id: string; code: string; receipt: string; metric: number; reproduce: string; created_at: number }[]
  runs: { id: string; issue: string; stage: string; fix_group: string; fix_task: string; check_group: string
    check_task: string; proposal: string; adopted_cursor?:number; initial_commit: string; commit_id: string; reason: string
    baseline: Record<string, unknown>; comparison: Record<string, unknown>; created_at: number; updated_at: number
    old_build?: string; new_build?: string; first_use?:string; permit?:boolean }[]
  receipts?:{id:string;kind:string;at:number;run:string;handshake?:string}[]
  checks: { receipt: string; command?:string; result_hash?:string; run: string; kind: string; revision: string; round: number; status: number; passed: number; at: number }[]
}
