import { useCallback,useEffect,useState } from 'react'
import type { MonitorHead, MonitorNavigate, MonitorResult } from '../monitor-api'
import { explain } from './common'
import { Icon,Logo } from './icons'
import { mergeNetwork,teamLinks,Observer,type Location,type Period,type Popup } from './observation'
import {remember} from './palette'
import { relative,Surface } from './monitor-shell'

export function Monitor() {
  const [location, setLocation] = useState<Location>({ page: 'network' })
  const [network, setNetwork] = useState<MonitorResult<'network'>>()
  const [head, setHead] = useState<MonitorHead>()
  const [disconnected, setDisconnected] = useState<number>()
  const [error, setError] = useState('')
  const report = useCallback((err: unknown) => setError(explain(err)), [])
  const [trail,history]=useState<Location[]>([])
  const [reverse,direction]=useState(false)
  const [overlay,open]=useState<Popup>()
  const [period,setPeriod]=useState<Period>(()=>relative('今天'))
  const [client,setClient]=useState<Awaited<ReturnType<typeof window.monitor.context>>>()
  const pick=useCallback((next:Location)=>{
    history([]);setLocation(next);direction(false);open(undefined);setError('')
  },[])
  useEffect(()=>{
    if(location.page==='groups')remember(head?.dataset,'群',location.group_id)
    if(location.page==='goal')remember(head?.dataset,'目标',location.goal_id)
    if(location.page==='task')remember(head?.dataset,'目标',location.task_id)
  },[location,head?.dataset])
  const change=(next:Period)=>{open(undefined);setPeriod(next)}
  useEffect(()=>{
    let live=true
    const refresh=()=>{
      if(document.hidden&&client)return
      void window.monitor.context?.().then(info=>{if(live)setClient(info)}).catch(report)
    }
    refresh()
    const timer=window.setInterval(refresh,10000)
    window.addEventListener('focus',refresh)
    return ()=>{live=false;clearInterval(timer);window.removeEventListener('focus',refresh)}
  },[report])
  useEffect(()=>{
    if(disconnected||period.to||period.label==='全部')return
    const timer=window.setInterval(()=>setPeriod(relative(period.label)),60000)
    return ()=>clearInterval(timer)
  },[period.label,period.to,disconnected])
  const go=(next:Location,restore?:Partial<Location>)=>{
    const frame={diagram:location.diagram,far:location.far,zoom:location.zoom,...next}
    if(frame.directory)frame.zoom=undefined
    if(frame.zoom&&frame.goal_id&&frame.zoom!==frame.goal_id)frame.zoom=undefined
    if(frame.far)frame.zoom=undefined
    const scroll=document.querySelector('#card .in')?.scrollTop
    const switching=frame.directory&&frame.directory===location.directory&&frame.page===location.page
    if(!switching&&JSON.stringify({...location,scroll:undefined})!==JSON.stringify(frame))history(list=>[...list,{...location,scroll,...restore}])
    setLocation(frame);direction(false);open(undefined);setError('')
  }
  const back=()=>{
    if(overlay){open(undefined);return}
    const previous=trail.at(-1)
    if(!previous){pick({page:'network'});return}
    history(list=>list.slice(0,-1));setLocation(previous);direction(true);setError('')
  }
  useEffect(() => {
    let live = true
    let retry: number | undefined
    let unsubscribe: (() => void) | undefined
    let pending:MonitorNavigate|undefined
    let snapshot:MonitorResult<'network'>|undefined
    const navigate = (to: MonitorNavigate) => {
      pending=undefined
      if(to.entry){
        if(!snapshot){pending=to;return}
        const target=teamLinks.find(([title])=>title===to.entry)?.[2](snapshot)
        if(!target)return report('未找到这个团队入口')
        if(typeof target==='string')open(target)
        else pick(target)
      }
      else if(to.page)pick({...to,page:to.page})
      else if(to.task_id)pick({...to,page:'task'})
      else if(to.event_id)pick({...to,page:'log'})
      else if(to.group_id)pick({...to,page:'groups'})
      else if(to.goal_id)pick({...to,page:'goal',zoom:to.goal_id})
      else pick({page:'network'})
    }
    const off = window.monitor.onNavigate(navigate)
    let latest: MonitorHead | undefined
    let loading = false
    const connect = async () => {
      if (loading || !live) return
      clearTimeout(retry)
      retry = undefined
      loading = true
      try {
        const page = await window.monitor.query({ kind: 'network', visible_goals: [''], after: snapshot?.cursor })
        if (!live) return
        if (snapshot && snapshot.dataset !== page.dataset) {
          snapshot = undefined
          latest = undefined
          unsubscribe?.()
          unsubscribe = undefined
          pick({page:'network'})
          return
        }
        if (!snapshot) setError('')
        snapshot = snapshot ? { ...page, ...mergeNetwork(snapshot, page) } : page
        setNetwork(snapshot)
        if(pending)navigate(pending)
        if (!latest || latest.cursor <= page.cursor) setHead(page)
        setDisconnected(undefined)
        if (!unsubscribe) {
          unsubscribe = window.monitor.subscribe({ dataset: page.dataset, cursor: page.cursor, note_cursor: page.note_cursor },
            update => {
              if (!live) return
              if (!('dataset' in update) || update.disconnected_since) {
                setDisconnected(current => current ?? update.disconnected_since ?? Date.now())
                return
              }
              setDisconnected(undefined)
              latest = update
              if (snapshot && update.dataset === snapshot.dataset) setHead(update)
              if (update.dataset !== snapshot?.dataset || update.cursor > snapshot.cursor || update.backlog) void connect()
            })
        }
      } catch (err) {
        if (!live) return
        setDisconnected(current => current ?? Date.now())
        if (!snapshot) report(err)
        retry = window.setTimeout(connect, 1500)
      } finally {
        loading = false
        if (live && !retry && (!snapshot || (latest && latest.cursor > snapshot.cursor))) {
          queueMicrotask(connect)
        }
      }
    }
    void connect()
    return () => { live = false; off(); unsubscribe?.(); clearTimeout(retry) }
  }, [pick, report])

  useEffect(()=>{
    if((head&&network)||!window.monitor.drawer)return
    const close=(event:KeyboardEvent)=>{
      if(event.key!=='Escape'||event.defaultPrevented||event.isComposing)return
      event.preventDefault()
      void window.monitor.drawer({close:true}).catch(report)
    }
    window.addEventListener('keydown',close)
    return ()=>window.removeEventListener('keydown',close)
  },[head,network,report])
  if (!head || !network) return <div className="starting"><Logo/>
    {error ? <><span>监控已断开 · {error}</span><button className="btn"
      onClick={() => window.monitor.toCore({ goal_id: location.goal_id ?? '' }).catch(report)}>去沟通</button></> : '连接中'}
  </div>
  const {from,to}=period
  return <Observer.Provider value={{location,go,head,all:network,network,disconnected,report,client,
    profile:client?.profile??{name:'e0',color:0},previous:trail.at(-1),reverse,back,pick,overlay,open,span:{from,to},period,change}}>
    <div className="app monitor-app" key={head.dataset} data-cursor={head.cursor} data-dataset={head.dataset}
      data-note-cursor={head.note_cursor} data-backlog={head.backlog} data-disconnected={!!disconnected}>
      <Surface/>
      {error&&<div role="alert" id="toast" className="show err"><Icon name="alert" size={15}/>{error}
        <button aria-label="关闭提示" onClick={()=>setError('')}><Icon name="x" size={14}/></button>
      </div>}
    </div>
  </Observer.Provider>
}
