import {
  createContext, useContext, useLayoutEffect, useRef, useState,
  type ReactNode, type ButtonHTMLAttributes,
} from 'react'
import type {
  Control, Member, Navigate, Project, Role, Task, View,
} from '../api'
import { Chip, Icon, type IconName } from './icons'

export type Page = 'projects' | 'chat' | 'goal' | 'decisions' | 'artifacts' | 'members' | 'follows'
export interface Route extends Navigate {
  page: Page
  item?: string
}
type WithoutId<T> = T extends object ? Omit<T, 'request_id'> : never
export type Action = WithoutId<Control>

export interface State {
  view: View
  project?: Project
  route: Route
  go: (page: Page, project_id?: string, item?: string) => void
  chat: (to: Navigate) => void
  refresh: () => Promise<void>
  control: (action: Action) => Promise<void>
  search: () => void
  loadEarlier: (before: number) => Promise<void>
  report: (reason: unknown) => void
  streams: ReadonlyMap<string, { text: string; member_id?: string }>
}

export const Store = createContext<State | null>(null)
export function useWorkspace() {
  const state = useContext(Store)
  if (!state) throw new Error('工作区未连接')
  return state
}

export const roles: Record<Role, string> = {
  co: '协调者', re: '研究者', en: '工程师', ve: '验证者', ch: '检查者',
}
export const actions = new Set(['已收件', '待接手', '已接手', '执行中', '复核中', '等待资源', '排队中'])
export const currentTasks = (view: View) =>
  view.tasks.filter(t => t.project_id === view.project_id && actions.has(t.status))
// 核心群从总对话建立项目后，原消息仍然属于总对话。
export function locate(row: { project_id: string; conversation_id?: string; message_id?: string }): Navigate {
  return { project_id: row.conversation_id ?? row.project_id, message_id: row.message_id || undefined }
}
export const pending = (state: string) => state === '待人类决定' || state === '待你决定'
export const newest = <T extends { created_at: number }>(rows: T[]) =>
  rows.toSorted((a, b) => b.created_at - a.created_at)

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
  const { project } = useWorkspace()
  return <div className="ph">
    <div>
      <div className="crumb"><span>工作</span><Icon name="right" size={12}/>
        <span>{!global && project ? project.id + ' ' + project.name : '核心群'}</span>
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
  return (reason instanceof Error ? reason.message : String(reason))
    .replace(/^Error invoking remote method '[^']+': (?:Error: )?/, '')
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

export function Stop({ task }: { task: Task }) {
  const { control } = useWorkspace()
  if (!actions.has(task.status)) return null
  return <ActionButton className="btn sm dng" title={'停止 ' + task.id}
    action={() => control({ id: task.id, rev: task.rev, action: 'stop' })}>
    <Icon name="stop" size={13}/>停止
  </ActionButton>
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
