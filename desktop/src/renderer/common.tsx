import {
  createContext, useContext, useLayoutEffect, useRef, useState,
  type ReactNode, type ButtonHTMLAttributes,
} from 'react'
import type {
  Catalogue, Control, DesktopStatus, Member, Meter, Navigate, Goal, Provider, Role, Task, View,
} from '../api'
import { Chip, Icon, type IconName } from './icons'
import { Pop } from './kit'
import { plainLine } from './body'

export const accountLabel=(summary?:string)=>summary?.replace(/\S*@\S*/g,'').trim()||'核对中'
type WindowReading={duration?:number;used:number;reset?:number;at:number}
// 账号核对与回合回执可能只更新其中一个窗口。仅在同一客户端、同一登录身份内逐个取最新读数。
export function subscriptionWindows(provider:Provider,info?:Catalogue,history:Meter['limits']=[],at=Date.now()){
  const rows:WindowReading[]=[]
  if(info?.logged_in===false)return rows
  const records=history.filter(r=>r.provider===provider&&r.reset>at)
  const account=info?info.account_tag:records.toSorted((a,b)=>b.at-a.at)[0]?.account
  if(account)rows.push(...records.filter(r=>r.account===account&&(r.duration===300||r.duration===10080)))
  for(const part of Object.values(info?.limits??{})){
    if(!part||!Number.isFinite(part.usedPercent))continue
    const end=part.resetsAt
    const reset=end&&end<1e12?end*1000:end
    if(reset!=null&&reset<=at)continue
    rows.push({duration:part.windowDurationMins,reset,used:part.usedPercent,at:info?.quota_updated_at??info?.checked_at??at})
  }
  rows.sort((a,b)=>b.at-a.at)
  const windows=[300,10080].flatMap(duration=>rows.filter(r=>r.duration===duration).slice(0,1))
  return windows.length?windows:rows.filter(r=>r.duration==null).slice(0,1)
}
export function accountSummary(info?:Catalogue & {switched?:boolean}, models=false,history?:Meter['limits']) {
  const windows=info?subscriptionWindows(info.provider,info,history):[]
  return [accountLabel(info?.account),info?.switched?'账号已切换':'',
    models&&info?.models.length?info.models.filter(m=>m.id).length+' 个模型':'',
    ...windows.map(row=>(row.duration===300?'5 小时':row.duration===10080?'本周':'额度')+'已用 '+Math.round(row.used*100)/100+'%')
  ].filter(Boolean).join(' · ')
}
export const isPast=(g?:{status:string})=>g?.status==='已完成'||g?.status==='已终止'

export type Page = 'canvas' | 'now' | 'settings' | 'personal' | 'member' | 'group' | 'goalGroups' | 'exchange' | 'grant' | 'task' | 'health' | 'signals' | 'issue' | 'run' | 'build' | 'changes' | 'goals' | 'chat' | 'goal' | 'decisions' | 'artifacts' | 'members' | 'follows'
export type CardSection = 'roster' | 'assign' | 'model' | 'config' | 'handoffs' | 'changes' | 'mission' |
  'release' | 'discussion' | 'tasks' | 'goal' | 'understanding' | 'story' | 'outputs' | 'runs' | 'commitments' | 'preferences'
export type CardFilter = {query:string;kind:string;page:number}
export interface Route extends Navigate {
  page: Page
  item?: string
  section?: CardSection
  lists?: Map<string,CardFilter>
}
type WithoutId<T> = T extends object ? Omit<T, 'request_id'> : never
export type Action = WithoutId<Control>

export interface Profile { name:string; color:number; image?:string }
export type Overlay = 'profile' | 'accounts' | 'enroll' | 'recover' | 'review' | 'search' |
  'conversation' | 'notices' | 'model' | 'config' | 'usage' | 'establish'
export interface State {
  profile: Profile
  desktop?: DesktopStatus
  system: () => void
  open: (type?:Overlay, item?:string) => void
  accounts: Partial<Record<Provider,Catalogue & {switched?:boolean}>>
  limits?:Meter['limits']
  rechecking:Partial<Record<Provider,number>>
  connect: (force?:boolean,provider?:Provider) => void
  signingIn?:Provider
  login: (provider:Provider) => Promise<void>
  toast: (message:string, kind?:'ok'|'info') => void
  discuss?:{destination:Navigate & {labels?:Record<string,string>};finish:()=>void;keep:()=>void;preserve?:{current:(()=>void)|undefined}}
  talking: boolean
  talk: (open:boolean) => void
  zoomed?:string
  zoom: (id?:string) => void
  pick: (page:Page,goal_id?:string,item?:string) => void
  back: () => void
  view: View
  goal?: Goal
  route: Route
  go: (page: Page, goal_id?: string, item?: string, section?:CardSection) => void
  inbox: ReturnType<typeof decisionsForUser>
  thread: Navigate
  chat: (to: Navigate, expand?:boolean) => void
  refresh: () => Promise<void>
  control: (action: Action) => Promise<void>
  search: () => void
  loadEarlier: (before: number) => Promise<void>
  report: (reason: unknown) => void
  streams: ReadonlyMap<string, { text: string; member_id?: string; attempt_id?:string; rev?:number }>
}

export const Store = createContext<State | null>(null)
export function useWorkspace() {
  const state = useContext(Store)
  if (!state) throw new Error('工作区未连接')
  return state
}

// 卡片和输入框可同时查看不同的目标。草稿、回复定位和滚动都跟随对话。
export function useConversation(){
  const w=useWorkspace()
  return {...w,route:w.thread,goal:w.view.goals.find(g=>g.id===w.view.goal_id)}
}

export const roles: Record<Role, string> = {
  co: '协调者', re: '研究者', en: '工程师', ve: '验证者', ch: '检查者',
}
export const actions = new Set(['已收件', '待接手', '已接手', '执行中', '复核中', '等待资源', '环境阻塞', '排队合并', '等待换版', '排队中'])
export const currentTasks = (view: View) =>
  view.tasks.filter(t => t.goal_id === view.goal_id && actions.has(t.status))
// 核心群从总对话建立目标后，原消息仍然属于总对话。
export function locate(row: { goal_id: string; conversation_id?: string; message_id?: string }): Navigate {
  return { goal_id: row.conversation_id ?? row.goal_id, message_id: row.message_id || undefined }
}
export const pending = (state: string) => state === '待人类决定' || state === '待你决定'
export function decisionsForUser(view:View) {
  const proposals=view.approval?.pending??[]
  // 一项对话提议进入本人签名环节后，保留可直接核对差异的入口，只计一次。
  const signing=new Set(proposals.map(p=>p.decision_id))
  const rows=view.decisions.filter(d=>pending(d.status)&&!signing.has(d.id))
  const questions=rows.filter(d=>d.kind==='question')
  const changes=rows.filter(d=>d.kind==='proposal')
  return {questions,changes,proposals,total:questions.length+changes.length+proposals.length}
}
export const newest = <T extends { created_at: number }>(rows: T[]) =>
  rows.toSorted((a, b) => b.created_at - a.created_at)

export function memberSuffix(group:string,id:string){
  const prefix=group+'-'
  return group&&id.startsWith(prefix)&&id.length>prefix.length?id.slice(prefix.length):id
}

export function memberName(members: Member[], id?: string) {
  const member = members.find(m => m.id === id)
  if (!member) return id ?? ''
  return [member.name || roles[member.role], member.id].filter((v, i, a) => a.indexOf(v) === i).join(' · ')
}

export function Avatar({ member, size = '' }: { member?: Member | 'human'; size?: 'lg' | 'sm' | '' }) {
  if (!member) return <span className={'av core ' + size}>核</span>
  if (member === 'human') return <span className={'av h ' + size}>人</span>
  return <span className={'av ' + size + (member.role === 'ch' ? ' ch' : '')} title={member.id}>
    {roles[member.role]?.[0]}
  </span>
}

export function Heading({ title, meta, children, global }: {
  title: string; meta?: ReactNode; children?: ReactNode; global?: boolean
}) {
  const { goal } = useWorkspace()
  return <div className="ph">
    <div>
      <div className="crumb"><span>工作</span><Icon name="right" size={12}/>
        <span>{!global && goal ? goal.id + ' ' + goal.name : '核心群'}</span>
      </div>
      <h1>{title}</h1>
      {meta && <div className="meta">{meta}</div>}
    </div>
    {children && <div className="ph-a">{children}</div>}
  </div>
}

export function Id({ children }: { children: ReactNode }) {
  return <span className="id" title={typeof children === 'string' ? children : undefined}>{children}</span>
}

export function Panel({ title, icon, extra, children, cls = '' }: {
  title: string; icon: IconName; extra?: ReactNode; children: ReactNode; cls?: string
}) {
  return <section className={'card ' + cls}>
    <div className="card-h"><h3><Icon name={icon}/>{title}</h3>{extra}</div>
    {children}
  </section>
}

export function Empty({ children }: { children: string }) {
  return <div className="empty">{children}</div>
}

export function explain(reason: unknown) {
  const message=(reason instanceof Error ? reason.message : String(reason))
    .replace(/^Error invoking remote method '[^']+': (?:Error: )?/, '')
  if(/(?:ENOENT|ECONNREFUSED).*\/(?:instance\.json|e0\.sock)\b/.test(message))return '宿主暂时未连接，请在启动或换版完成后重试。'
  return message
}

export function useSubmit() {
  const [busy, setBusy] = useState(false)
  const running = useRef(false)
  const [error, setError] = useState('')
  async function run(fn: () => Promise<unknown>) {
    if (running.current) return
    running.current = true
    setBusy(true)
    setError('')
    try {
      await fn()
    } catch (err) {
      setError(explain(err))
    } finally {
      running.current = false
      setBusy(false)
    }
  }
  return { run, busy, error, setError }
}

export function Feedback({ error }: { error?: string }) {
  return error ? <p role="alert" className="feedback">{error}</p> : null
}

export function ActionButton({ action, ...rest }: Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'onClick'> & {
  action: () => Promise<unknown>
}) {
  const { report } = useWorkspace()
  const [busy, setBusy] = useState(false)
  return <button type="button" {...rest} disabled={busy || rest.disabled} onClick={async e => {
    e.stopPropagation()
    setBusy(true)
    try { await action() }
    catch (err) { report(err) }
    finally { setBusy(false) }
  }}/>
}

// 打开时保留目标、修订与动作。后台更新不能把已打开的确认层指向另一次修改。
export function Confirm({question,detail,accept,reason,action,children,...props}:
  Omit<ButtonHTMLAttributes<HTMLButtonElement>,'onClick'> & {
    question:string; detail:string; accept:string; reason?:boolean
    action:(reason:string)=>Promise<unknown>
  }){
  const [item,show]=useState<{anchor:HTMLElement;question:string;detail:string;action:typeof action}>()
  const [text,edit]=useState('')
  const {run,error,setError,busy}=useSubmit()
  const close=()=>{if(!busy)show(undefined)}
  return <>
    <button type="button" {...props} aria-haspopup="dialog" onClick={e=>{
      e.stopPropagation()
      setError('');edit('')
      show({anchor:e.currentTarget,question,detail,action})
    }}>{children}</button>
    {item&&<Pop id="confirm" anchor={item.anchor} title={item.question} close={close}>
      <form onSubmit={e=>{
        e.preventDefault();e.stopPropagation()
        void run(async()=>{await item.action(text.trim());show(undefined)})
      }}>
        <b>{item.question}</b><p>{item.detail}</p>
        {reason&&<input data-focus value={text} onChange={e=>edit(e.target.value)} aria-label="原因" placeholder="原因（可不填）"/>}
        <Feedback error={error}/>
        <div className="acts"><button type="button" className="ghost" disabled={busy} onClick={close}>取消</button>
          <button type="submit" className={props.className?.includes('danger')?'btn danger':'btn ok'} disabled={busy}>{accept}</button></div>
      </form>
    </Pop>}
  </>
}

export function Stop({ task }: { task: Task }) {
  const { control } = useWorkspace()
  if (!actions.has(task.status)) return null
  const label='停止「'+(plainLine(task.title)||'这项任务')+'」'
  return <Confirm className="btn sm danger" title={label} question={label+'？'} accept="停止"
    detail="停下这项工作和它分出去的子任务。已经完成的部分和记录都会保留，其他任务照常进行。"
    action={() => control({ id: task.id, rev: task.rev, action: 'stop' })}>
    <Icon name="stop" size={13}/>停止
  </Confirm>
}

export function TaskLine({ task, stop }: { task: Task; stop?: boolean }) {
  const { chat, view } = useWorkspace()
  return <div className="task-line">
    <button className="row-main" onClick={() => chat(locate(task))}>
      <span><Id>{task.id}</Id><strong>{task.title}</strong></span>
      <small>{[memberName(view.members, task.member_id), task.progress].filter(Boolean).join(' · ')}</small>
    </button>
    <Chip state={task.status} small/>{stop && <Stop task={task}/>}
  </div>
}

export function Dialog({ title, icon, hint, className, children, onClose, footer }: {
  title: string; icon?: IconName; hint?: string; className?: string; children: ReactNode
  onClose: () => void; footer?: ReactNode
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const node = ref.current!
    node.showModal()
    node.querySelector<HTMLElement>('[data-focus]')?.focus()
    return () => node.close()
  }, [])
  return <dialog ref={ref} aria-label={title} className={'modal ' + (className ?? '')}
    onCancel={e => { e.preventDefault(); onClose() }}
    onClick={e => {
      if (e.target !== ref.current) return
      const r = e.currentTarget.getBoundingClientRect()
      if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) onClose()
    }}>
    <div className="md-h">
      {icon && <span className="md-ic"><Icon name={icon} size={18}/></span>}
      <div><h2>{title}</h2>{hint && <p>{hint}</p>}</div>
      {!footer && <button className="icb" aria-label="关闭" onClick={onClose}><Icon name="x"/></button>}
    </div>
    <div className="md-b">{children}</div>
    {footer && <div className="md-f">{footer}</div>}
  </dialog>
}

const pad = (v: number) => String(v).padStart(2, '0')
export const date = (ts: number) => {
  const d = new Date(ts)
  return pad(d.getMonth() + 1) + '-' + pad(d.getDate())
}
export const time = (ts: number) => {
  const d = new Date(ts)
  return pad(d.getHours()) + ':' + pad(d.getMinutes())
}
export function stamp(ts: number) {
  return date(ts) + ' ' + time(ts)
}
export const sameDay = (a: number, b: number) => new Date(a).toDateString() === new Date(b).toDateString()
export function day(ts: number) {
  const d = new Date(ts)
  const prefix = d.getFullYear() !== new Date().getFullYear() ? d.getFullYear() + ' 年 ' : ''
  return prefix + (d.getMonth() + 1) + ' 月 ' + d.getDate() + ' 日 周' + '日一二三四五六'[d.getDay()]
}
export function when(ts: number) {
  return sameDay(ts, Date.now()) ? time(ts) : date(ts)
}
export function sizeText(size: number) {
  if (size < 1024) return size + ' B'
  if (size < 1048576) return Math.ceil(size / 1024) + ' KiB'
  return (size / 1048576).toFixed(1) + ' MiB'
}
