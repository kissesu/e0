import { useLayoutEffect, useRef, useState, type RefObject } from 'react'
import type { Message } from '../api'
import type { Turn } from './turns'
import { useConversation } from './common'

const heightKey = 'e0.talk.height'
const maximum = () => Math.max(320, innerHeight - 80)
const clamp = (n: number) => Math.min(maximum(), Math.max(320, Math.round(n)))

export function TalkResize() {
  const ref = useRef<HTMLDivElement>(null)
  const drag = useRef<{ y: number; height: number } | null>(null)
  const [height, setHeight] = useState(() => clamp(Number(localStorage.getItem(heightKey)) || maximum()))
  const box = () => ref.current!.parentElement!
  function resize(value: number, save: boolean) {
    const next = clamp(value)
    box().style.setProperty('--talk-height', next + 'px')
    setHeight(next)
    if (!save) return
    if (next === maximum()) localStorage.removeItem(heightKey)
    else localStorage.setItem(heightKey, String(next))
  }
  useLayoutEffect(() => {
    const restore = () => resize(Number(localStorage.getItem(heightKey)) || maximum(), false)
    restore()
    window.addEventListener('resize', restore)
    return () => window.removeEventListener('resize', restore)
  }, [])
  return <div role="separator" aria-label="调整对话高度" aria-orientation="horizontal" tabIndex={0}
    aria-valuemin={320} aria-valuemax={maximum()} aria-valuenow={height} ref={ref} className="talk-resize"
    onPointerDown={e => {
      if (e.button !== 0) return
      e.currentTarget.setPointerCapture(e.pointerId)
      drag.current = { y: e.clientY, height: box().getBoundingClientRect().height }
      box().classList.add('resizing')
    }}
    onPointerMove={e => {
      if (drag.current) resize(drag.current.height + drag.current.y - e.clientY, false)
    }}
    onPointerUp={e => {
      if (drag.current) resize(drag.current.height + drag.current.y - e.clientY, true)
    }}
    onLostPointerCapture={() => { box().classList.remove('resizing'); drag.current = null }}
    onKeyDown={e => {
      if (!['Home', 'End', 'ArrowUp', 'ArrowDown'].includes(e.key)) return
      e.preventDefault()
      resize(e.key === 'Home' ? maximum() : e.key === 'End' ? 320 : height + (e.key === 'ArrowUp' ? 24 : -24), true)
    }}/>
}

const nearEnd = (node: HTMLElement) => node.scrollHeight - node.scrollTop - node.clientHeight < 48
const turnId = (id: string) => 'turn-' + id

export function useTurnList(turns: Turn[], recent: Set<string>, sent: RefObject<boolean>) {
  const { view, route, talking, streams, loadEarlier, report } = useConversation()
  const list = useRef<HTMLDivElement>(null)
  const pinned = useRef(true)
  const located = useRef<{route:typeof route; turn:string} | null>(null)
  const anchor = useRef<{ id: string; top: number; before?:number } | null>(null)
  const loading = useRef(false)
  const lastTop = useRef(0)
  const [choices, setChoices] = useState(new Map<string, boolean>())
  const [process, setProcess] = useState(new Set<string>())
  const id = talking ? route.message_id : undefined
  // 补全半轮后所在轮次的编号会改变。只有新定位和补齐时再次展开，尊重之后手动收起的选择。
  const match = id && turns.find(t => t.id === id || t.process.some(m => m.id === id)
    || t.visible.some(m => m.id === id))
  const target = match && (located.current?.route !== route || located.current.turn !== match.id) ? match : undefined
  const focus = target ? id : undefined
  const expanded = (t: Turn) => !t.human || t === target || (choices.get(t.id) ?? recent.has(t.id))
  const working = (t: Turn) => process.has(t.id) || t === target && (t.id === focus || t.process.some(m => m.id === focus))
  function remember(id?: string, before?:number) {
    const node = list.current!
    const y = node.getBoundingClientRect().top
    const first = id ? document.getElementById(turnId(id))??document.getElementById('msg-'+id)
      : [...node.querySelectorAll<HTMLElement>('.talk-turn')].find(n => n.getBoundingClientRect().bottom > y)
    if (first) anchor.current = { id: first.id, before, top: first.getBoundingClientRect().top - y }
    pinned.current = false
  }
  function toggle(turn: Turn) {
    remember(turn.id)
    setChoices(new Map(choices).set(turn.id, !expanded(turn)))
  }
  function all(open: boolean) {
    remember()
    setChoices(new Map(turns.map(t => [t.id, open])))
    if (!open) setProcess(new Set())
  }
  function toggleProcess(t: Turn) {
    remember(t.id)
    const next = new Set(process)
    if (next.has(t.id)) next.delete(t.id)
    else next.add(t.id)
    setProcess(next)
  }

  useLayoutEffect(() => {
    const node = list.current!
    if (!talking) { pinned.current = true; return }
    const requested = focus && document.getElementById('msg-' + focus)
    if (requested && target) {
      const navigate = located.current?.route !== route
      located.current = {route,turn:target.id}
      setChoices(new Map(choices).set(target.id, true))
      if (working(target)) setProcess(new Set(process).add(target.id))
      if(navigate || !anchor.current) {
        requested.scrollIntoView({ block: 'center' })
        pinned.current = nearEnd(node)
        anchor.current = null
      }
    }
    const saved=anchor.current
    if (saved) {
      // 后台推送或实时文本并不意味着更早的页面已经到达。
      if(saved.before==null || !turns.some(t=>t.earlier && t.first.seq===saved.before)){
        const start = document.getElementById(saved.id)
        if (start) node.scrollTop += start.getBoundingClientRect().top - node.getBoundingClientRect().top - saved.top
        anchor.current = null
      }
    } else if (!requested && (sent.current || pinned.current)) {
      node.scrollTop = node.scrollHeight
      pinned.current = true
      sent.current = false
    }
    lastTop.current = node.scrollTop
  }, [route, view.messages, streams, sent, talking, choices, process])

  useLayoutEffect(() => {
    const node = list.current!
    const resize = new ResizeObserver(() => {
      if (pinned.current) node.scrollTop = node.scrollHeight
      lastTop.current = node.scrollTop
    })
    resize.observe(node)
    return () => resize.disconnect()
  }, [])

  async function earlier(first: Message) {
    if (loading.current) return
    loading.current = true
    // 半轮补齐时原来的首行会并入新页面，以下一条稳定的人类消息作为锚点。
    const complete=turns.find(t => t.human && t.first.seq >= first.seq)
    remember(complete?.id ?? first.id, first.seq)
    if (!complete && anchor.current) anchor.current.id='msg-'+first.id
    try { await loadEarlier(first.seq) }
    catch (reason) { anchor.current = null; report(reason) }
    finally { loading.current = false }
  }
  function onScroll() {
    const node = list.current!
    const up = node.scrollTop < lastTop.current
    pinned.current = nearEnd(node)
    lastTop.current = node.scrollTop
    if (talking && up && !pinned.current && node.scrollHeight>node.clientHeight && node.scrollTop < 64 && turns[0]?.earlier) void earlier(turns[0].first)
  }
  return { list, focus, expanded, working, toggle, toggleProcess, all, earlier, onScroll, turnId }
}
