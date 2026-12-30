import type {AppearanceReader} from './appearance-api'
import type { Notice } from './api'
import type { MonitorNavigate } from './monitor-api'

export type ResearchPage = 'compare' | 'rounds' | 'domains' | 'conditions'
export interface ResearchNavigate {
  fromTeam?: string
  page?: ResearchPage
  study_id?: string
  experiment_id?: string
  domain?: string
  round?: number
}
// 观测区只要关联和结论，不能借此读取留出任务或评价材料。
export interface ResearchLink {
  study_id: string
  experiment_id: string
  page: 'compare' | 'rounds'
  title: string
  status: string
  text: string
  ability_id?: string
  versions: string[]
  at?: number
}
export interface ResearchClaim {
  title: string
  status: string
  text: string
  ref?: string
}
export interface ResearchRecord {
  id: string
  at?: number
  title: string
  text: string
  hash?: string
}
export interface ResearchConditions {
  locked_at?: number
  blind?: boolean
  prompt?: string
  criteria: { id: string; name: string; text?: string }[]
  items: { name: string; text: string; hash?: string; status?: string }[]
}
export interface ResearchEvent {
  kind: 'plan' | 'capability' | 'false' | 'completed' | 'human' | 'limit'
  elapsed_ms: number | null
  text: string
  ref?: string
}
export interface ResearchTask {
  id: string
  round: number
  domain: string
  criteria: { id: string; status: 'pass' | 'fail' | 'unknown' | 'skipped'; note?: string; ref?: string }[]
  result: 'completed' | 'incomplete' | 'unattempted' | 'insufficient' | 'incomparable'
  contribution: 'independent' | 'joint' | 'takeover' | 'unknown'
  elapsed_ms: number | null
  tokens: number | null
  reported_tokens?: number
  incomparable?: boolean
  attempts: number | null
  plans: number | null
  calls: number | null
  interventions: number | null
  false_declarations: number | null
  sessions?: number
  events: ResearchEvent[]
  records: ResearchRecord[]
}
export interface ResearchArm extends ResearchTask {
  arm: 'A' | 'B' | 'C'
  version: string
}
export interface ResearchMetrics {
  version: string
  assigned: number
  independent: number
  joint: number
  takeover: number
  false_tasks: number | null
  false_events: number | null
  recurrences: number | null
  eligible: number
  unattempted: number
  unfinished: number
  insufficient: number
  incomparable: number
  unresolved: number
  attempts: number | null
  elapsed_ms: number | null
  median_ms: number | null
  tokens: number | null
  reported_tokens?: number
  interventions: number | null
  missing: number
  tasks?: ResearchTask[]
}
export interface ResearchRound {
  round: number
  domain: string
  at?: number
  status: string
  published: boolean
  continuous?: ResearchMetrics
  fixed?: ResearchMetrics
}
export interface ResearchExperiment {
  id: string
  page: 'compare' | 'rounds'
  title: string
  status: string
  published: boolean
  domain?: string
  started_at?: number
  ended_at?: number
  total_questions?: number
  designer?: string
  reviewer?: string
  ability_id?: string
  ability_name?: string
  conditions?: ResearchConditions
  claims?: ResearchClaim[]
  checks?: ResearchClaim[]
  rules?: ResearchClaim[]
  records?: ResearchRecord[]
  arms?: ResearchArm[]
  rounds?: ResearchRound[]
}
export interface ResearchDomain {
  name: string
  status: string
  held_out?: boolean
  text?: string
  experiment_id?: string
}
export interface ResearchView {
  studies: { id: string; name: string; hash?: string; summary?: import('./research-summary').StudySummary }[]
  study_id: string
  experiments: ResearchExperiment[]
  domains: ResearchDomain[]
  notices?: Notice[]
  sources?: { task_id: string; goal_id: string }[]
}
export interface ResearchAPI extends AppearanceReader {
  query(target?: ResearchNavigate): Promise<ResearchView>
  close(): Promise<void>
  onNavigate(listener: (target: ResearchNavigate) => void): () => void
  toCore(target: { goal_id: string; message_id?: string; card?: boolean }): Promise<void>
  openMonitor(target?: MonitorNavigate): Promise<void>
}
declare global {
  interface Window { research: ResearchAPI }
}
