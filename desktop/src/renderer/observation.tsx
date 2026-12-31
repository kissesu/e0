import { createContext, useContext, useEffect, useRef, useState } from 'react'
import type {
  EventList, LogType, MonitorEvent, MonitorHead, MonitorNavigate, MonitorQuery,
  MonitorResult, Network, QueryKind,
} from '../monitor-api'
import type { IconName } from './icons'

// 只替换宿主生成的事件标题。原始消息、摘要和标注保留原文。
export function eventTitle(event:MonitorEvent,name:string) {
  return event.title.replace('人类',()=>name).replace(/^宿主/,'e0 ')
}

export interface Location extends Omit<MonitorNavigate, 'page'> {
  member_id?:string
  artifact_id?:string
  message_id?:string
  build?:string
  label?:string
  scroll?:number
  anchor?:number
  tab?:string
  search?:string
  event_kind?:string
  group_changes?:boolean
  category?:import('../monitor-api').Category
  zoom?:string
  far?:boolean
  diagram?:boolean
  directory?:'history'|'released'|'goal'
  page: 'human'|'member'|'goal'|'edge'|'output'|'notices'|'network' | 'weekly' | 'work_week' | 'groups' | 'board' | 'tasks' | 'task' | 'log' | 'abilities' | 'versions'
  source?: string
  target?: string
  post_id?: string
  from?: number
  to?: number
  object_type?: LogType
  object_id?: string
  attempt_id?: string
}
export function historyOf(n:Network):Location{
  const first=n.goals.find(g=>g.released_count)??n.goals[0]
  return first?{page:'goal',directory:'history',goal_id:first.id,far:false,label:first.name}:{page:'groups'}
}
export interface Period { from?:number;to?:number;label:string }
export type Popup = 'search'|'range'|'resources'|'usage'|'weekly'|'dates'|'check'
export const teamLinks:[title:string,icon:IconName,target:(n:Network)=>Location|Popup,keywords?:string][]=[
  ['搜索团队','search',()=>'search','查找群或成员'],
  ['目标历史','layers',historyOf,'已释放 结束 终止'],
  ['群与连线','users',()=>({page:'groups'}),'全部群 组织 交接 角色'],
  ['关系图','net',()=>({page:'network',diagram:true})],
  ['所有任务','list',()=>({page:'tasks'}),'来龙去脉 全部任务'],
  ['成果与证据链','doc',()=>({page:'output'})],
  ['资源','chart',()=>'resources','按原任务汇总 用量 花费 等待 耗时 未上报'],
  ['工作周报','clock',()=>({page:'work_week'}),'原始委托 首次回复 清单完成 排队 用时 检查 复核 打包'],
  ['订阅用量','gauge',()=>'weekly','Token 每日 每周 每月 历史 额度 按订阅'],
  ['变更与监控标注','log',()=>({page:'log'}),'日志 原文 纠错 核对 事件'],
  ['时间范围','clock',()=>'range','自定范围'],
  ['同步记录','refresh',()=>'check','已同步 断开'],
]
export interface Observation {
  previous?:Location
  reverse?:boolean
  back:()=>void
  pick:(next:Location)=>void
  overlay? : Popup
  open:(type?:Popup)=>void
  period:Period
  span:Pick<Period,'from'|'to'>
  change:(next:Period)=>void
  client?:Awaited<ReturnType<typeof window.monitor.context>>
  survey?:import('../monitor-api').Observed
  all:Network
  profile:import('./common').Profile
  location: Location
  go: (next: Location, restore?:Partial<Location>) => void
  head: MonitorHead
  network: Network
  disconnected?: number
  report: (reason: unknown) => void
}
export const Observer = createContext<Observation | null>(null)
export function useObserver() {
  const context = useContext(Observer)
  if (!context) throw new Error('观测窗口未连接')
  return context
}

const edgeId = (row: Network['edges'][number]) => JSON.stringify([row.source, row.target])
const keyId = (row: { id: string }) => row.id
function merge<T>(current: T[], updates: T[], key: (entry: T) => string) {
  if (!updates.length) return current
  const rows = new Map(current.map(row => [key(row), row]))
  for (const row of updates) rows.set(key(row), row)
  return [...rows.values()]
}
export function mergeNetwork(current: Network, delta: Network): Network {
  const now=delta.now??current.now
  const busy=new Set(now?.filter(m=>m.state==='working').map(m=>m.group_id))
  const waiting=new Set(now?.filter(m=>m.state==='waiting').map(m=>m.group_id))
  const edges=merge(current.edges,delta.edges,edgeId).filter(e=>e.count>0)
  return {
    now,goals: merge(current.goals, delta.goals, keyId),
    groups: merge(current.groups, delta.groups, keyId),
    // 增量里没有新消息时，旧边仍须响应成员的开工、等待及停工。
    edges:!now?edges:edges.map(edge=>{
      const ends=[edge.source,edge.target]
      const active=ends.some(id=>busy.has(id))
      return {...edge,busy:active,blocked:!!edge.blocked_message||(!active&&ends.some(id=>waiting.has(id)))}
    }),
    task_count: delta.task_count,
    boards:delta.boards??current.boards,activities:delta.activities??current.activities,
  }
}

// 同一查询只允许一次在途读取。更新快于绘制时，读取完成后直达最新游标。
export function useQuery<K extends QueryKind>(params: MonitorQuery<K> | undefined, refresh = 0) {
  const { head, disconnected, report } = useObserver()
  const key = JSON.stringify(params)
  const cursor = params?.kind === 'detail' || params?.kind === 'events'
    ? [head.cursor, head.note_cursor].join('/') : String(head.cursor)
  const [answer, setAnswer] = useState<{ key: string; value: MonitorResult<K> }>()
  const pump = useRef<() => void>(() => {})
  useEffect(() => {
    if (!params || disconnected) {
      pump.current = () => {}
      return
    }
    let live = true
    let busy = false
    let pending = false
    let last: MonitorResult<K> | undefined
    const read = async () => {
      if (busy) { pending = true; return }
      busy = true
      try {
        const delta = params.kind === 'network' && last && params.to == null
        const page = await window.monitor.query(delta ? { ...params, after: last!.cursor } : params)
        if (!live || page.dataset !== head.dataset) return
        last = delta && last
          ? { ...page, ...mergeNetwork(last as MonitorResult<'network'>, page as MonitorResult<'network'>) }
          : page
        setAnswer({ key, value: last })
      } catch (reason) { if (live) report(reason) }
      finally {
        busy = false
        if (pending && live) { pending = false; void read() }
      }
    }
    pump.current = read
    return () => { live = false }
  }, [key, disconnected, head.dataset, report])
  useEffect(() => { pump.current() }, [key, disconnected, head.dataset, cursor, refresh])
  return key && answer?.key === key && answer.value.dataset === head.dataset ? answer.value : undefined
}

// 以选中的序号为界，两个方向各自按游标取一页。旧记录不需要从最新页连续翻到底。
export function useEvents(params: Omit<MonitorQuery<'events'>, 'kind'>, refresh = 0, anchor?: number) {
  const { report, head } = useObserver()
  const key = JSON.stringify([params, anchor])
  const first = useQuery({kind:'events', ...params, before: anchor ? anchor + 1 : undefined}, refresh)
  const above = useQuery(anchor ? {kind:'events', ...params, after:anchor} : undefined, refresh)
  const [history, setHistory] = useState<{key:string; page:EventList; more?:boolean; newer?:boolean}>()
  const previous = history?.key === key ? history : undefined
  const rows = [...above?.events ?? [], ...first?.events ?? []]
  const events = merge(previous?.page.events ?? [], rows, keyId).sort((a,b) => b.seq - a.seq)
  const annotations = merge(previous?.page.annotations ?? [],
    [...first?.annotations ?? [], ...above?.annotations ?? []], keyId)
  const loading = useRef(false)
  const read = async (up:boolean) => {
    if (loading.current || !events.length) return
    loading.current = true
    try {
      const cursor = up ? {after:events[0].seq} : {before:events.at(-1)!.seq}
      const page = await window.monitor.query({kind:'events', ...params, ...cursor})
      if (page.dataset !== head.dataset) return
      setHistory({key, page:{...page, events:merge(events,page.events,keyId),
        annotations:merge(annotations,page.annotations ?? [],keyId)},
        more:up ? previous?.more : page.has_more, newer:up ? page.has_more : previous?.newer})
    } catch (err) { report(err) }
    finally { loading.current = false }
  }
  return { events, annotations, total:first?.total ?? events.length, earlier:()=>read(false), later:()=>read(true),
    more:previous?.more ?? first?.has_more, newer:previous?.newer ?? above?.has_more, ready:!!first && (!anchor || !!above) }
}

export const isReleased=(g?:{status:string})=>g?.status==='已解散'||g?.status==='已并入'||g?.status==='已释放'
export { isPast } from './common'
export const scopeOf=(group?:string)=>group&&group!=='core'?group:undefined
export function goalName(n:Network,id?:string){
  return id===undefined?'全部目标':!id?'总对话':n.goals.find(p=>p.id===id)?.name??short(id)
}
export function groupName(n:Network,id?:string){
  return id==='core'?'核心群':n.groups.find(g=>g.id===id)?.name??short(id)
}
export const types: [LogType, string, IconName][] = [
  ['flow', '流程', 'split'], ['task', '任务', 'list'], ['group', '群', 'users'], ['action', '动作', 'receipt'],
]
export const objectId = (e: MonitorEvent, type: LogType) => e[`${type}_id` as const] ?? ''
export function logFor(event: MonitorEvent, type?: LogType): Location {
  const kind = type ?? (event.action_id ? 'action' : event.task_id ? 'task' : event.flow_id ? 'flow' : 'group')
  return {
    page: 'log', goal_id: event.goal_id, task_id: kind==='action'?event.task_id:undefined,
    object_type: kind, object_id: objectId(event, kind), event_id: event.id,
    attempt_id: kind === 'action' ? event.attempt_id : undefined,
  }
}
export function openEvent(event: MonitorEvent): Location {
  return event.task_id ? { page: 'task', goal_id: event.goal_id, task_id: event.task_id, event_id: event.id }
    : logFor(event)
}
export const human = (e: MonitorEvent) => e.member_id === 'human'
export const tone = (e: MonitorEvent) => human(e) ? 'h' : /失败|需要修正/.test(e.status ?? '') ? 'b'
  : /已验证|验证通过/.test(e.status ?? '') ? 'g' : e.category === '计划' ? 'k' : ''
export function symbol(e: MonitorEvent): IconName {
  if (human(e)) return 'user'
  if (e.action_id || e.kind === 'receipt') return 'receipt'
  if (e.category === '组织') return 'merge'
  if (e.category === '计划') return 'split'
  if (e.category === '能力') return 'zap'
  if (e.category === '纠错') return 'alert'
  if (e.category === '成果') return 'box'
  return e.kind.startsWith('message.') ? 'chat' : 'list'
}
export const short = (id = '') => id.length > 14 ? id.slice(0, 5) + '…' + id.slice(-5) : id
export const clock = (ms: number) => new Date(ms).toTimeString().slice(0, 8)
export const ago = (ms: number) => ms >= 60_000 ? Math.floor(ms / 60_000) + ' 分钟' :
  Math.max(0, Math.floor(ms / 1000)) + ' 秒'
