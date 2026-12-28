import { useCallback, useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import type { DesktopStatus, Message, Navigate, Provider, View } from '../api'
import { Spec } from './spec'
import { ModelSettings } from './model'
import { ConfigPanel } from './config'
import { actions, explain, Store, useWorkspace, type Overlay, type Page, type Route, type State } from './common'
import { Icon, Logo } from './icons'
import { Brand, Card, Command, useKeys } from './kit'
import { Keys, Review } from './approvals'
import { AccountSheet, loadProfile, Personal, ProfileSheet, providers } from './profile'
import { Changes, Now } from './activity'
import { WorkspaceScene } from './canvas'
import { MeterButton, Usage, useMeter } from './meter'
import { Chat } from './chat'
import { GroupCard, TaskCard } from './work'
import { BuildCard, ImprovementCard, ProblemCard, Signals, transferRun, transferTarget, transferText } from './improvement'
import { GrantCard, GoalSettings, Goals, Start } from './goals'
import { Artifacts, Decisions, Follows, Notices, Search } from './records'
import { MemberCard, Members, Health } from './members'
import { Discussion } from './discussion'
import { Monitor } from './monitor'
import { Research } from './research'
import './design.css'
import './workspace.css'
import './monitor.css'
import './research.css'

type Layer={type:Overlay;item?:string;resumeStart?:boolean}
type Place=Route&{scroll?:number;zoom?:string}
function titleOf(view:View,r:Route,who:string) {
  const labels:Record<Page,string>={
    now:'此刻',personal:who,members:'核心群',member:r.item||'群成员',goals:'全部目标',goal:view.goals.find(g=>g.id===r.goal_id)?.name||'目标',
    grant:'目标与授权',task:'任务',health:'定期体检',group:view.collaboration?.groups.find(g=>g.id===r.item)?.name||'群',
    issue:'问题',build:'版本与换版',run:'自我改进',signals:'问题信号',changes:'变更',decisions:'决策记录',artifacts:'交付成果',follows:'跟进与记忆',chat:'对话',
  }
  return labels[r.page]
}

export function Background({state,start,details,data}:{state?:DesktopStatus;start:()=>void;details?:()=>void;data?:View['improvement']}) {
  if(!state||state.status==='active')return null
  const labels={starting:'正在连接本机后台',stopping:'后台正在停止领取工作',stopped:'后台已停止 · 进度已保存',
    disconnected:'本机后台连接已断开 · 正在重连',upgrading:'正在换版'}
  const steps=['暂停接新工作','交给新版本','核对数据','新版本就绪']
  const changing=state.status==='upgrading'
  const target=changing?transferTarget(state,transferRun(data,state)):undefined
  return <div id="state" className={'show'+(changing?' changing':'')} role="status">
    {changing?<span className="step-icon"><Icon name="refresh" size={15}/></span>:<Icon name="power" size={15}/>}
    <b>{state.reverting?'正在回退':changing&&target?'正在换到':labels[state.status]}
      {target&&<span className="step-target mono" title={target}> {target.slice(0,10)}</span>}</b>
    {changing&&<span className="step-info">{transferText(state)}</span>}
    {state.status==='upgrading'&&<div className="stp">{steps.map((s,i)=>
      <span key={s}><i className={state.phase==='preparing'?'':i===(state.step??0)?'cur':i<(state.step??0)?'on':''}/>{s}</span>)}</div>}
    {state.status==='upgrading'&&details&&<button className="lk" onClick={details}>换版详情</button>}
    {['stopped','disconnected'].includes(state.status)&&<button className="op" onClick={start}>启动后台</button>}</div>
}
function WorkspaceBar({zoomed,usage}:{zoomed?:string;usage?:string}) {
  const {data,error}=useMeter('work')
  const {goal,view,pick,go,zoom,open,desktop,signingIn,login,report,system}=useWorkspace()
  const wait=view.login_waits?.[0]
  return <>
    <Brand name="工作区">{zoomed?<><button className="bk" onClick={()=>zoom()}><Icon name="left" size={14}/>全部目标</button>
      <span className="cur">{view.goals.find(g=>g.id===zoomed)?.name}</span></>:
      <button onClick={()=>pick('goals')} aria-label="全部目标"><span className="cur">全部目标</span><span className="cnt">{view.goals.length}</span></button>}</Brand>
    <Command open={()=>open('search')}/>
    <div id="tr"><button className="pill" aria-label="在观测区打开协作网络"
      onClick={()=>window.e0.openMonitor(goal?{goal_id:goal.id}:{}).catch(report)}>
      <Icon name="net"/><span>协作网络</span><span className="ext"><Icon name="ext" size={13}/></span></button>
      <MeterButton data={data} open={()=>open('usage')}/>
    </div>
    {usage!=null&&<Usage focus={usage} data={data} roster={view.members} groups={view.collaboration?.groups} error={error} overage={(goal?.grant??view.default_grant).overage}
      close={()=>open()} choose={(group,member)=>group==='core'||!group?go('member',undefined,member):
        go('group',view.collaboration?.groups.find(g=>g.id===group)?.goal_id,group)}/>}
    <Background state={desktop} data={view.improvement} details={()=>go('build','e0-self')} start={()=>window.e0.background('start').then(system).catch(report)}/>
    {desktop?.status==='active' && wait && <div id="state" role="status" className="show">
      <Icon name="warn"/><b>{wait.provider==='codex'?'Codex':'Claude'} 登录待恢复</b>
      <span>{wait.total} 项工作在等，其他工作照常</span>
      <button className="op" disabled={!!signingIn} onClick={()=>login(wait.provider)}>{signingIn?'请在浏览器登录':'重新登录'}</button>
      <button className="lk" onClick={()=>pick('personal')}>查看账号</button></div>}
  </>
}
function combine(previous: Message[], latest: Message[]) {
  const rows = new Map(previous.map(m => [m.id, m]))
  for (const m of latest) rows.set(m.id, m)
  return [...rows.values()].sort((a, b) => a.seq - b.seq)
}

function App() {
  const [route,setRoute]=useState<Place>({page:'now',goal_id:''})
  const [history,stack]=useState<Place[]>([])
  const [reverse,setReverse]=useState(false)
  const [view,setView]=useState<View>()
  const [profile,saveProfile]=useState(loadProfile)
  useEffect(()=>{void window.e0.identify?.(profile).catch(report)},[profile])
  const [first,setup]=useState(()=>!profile.name)
  const [talking,talk]=useState(false)
  const [zoomed,setZoom]=useState<string>()
  const zoomRef=useRef<string|undefined>(undefined)
  zoomRef.current=zoomed
  const [desktop,status]=useState<DesktopStatus>()
  const [accounts,identity]=useState<State['accounts']>({})
  const [problem,setProblem]=useState('')
  const [banner,setBanner]=useState('')
  const [layer,popup]=useState<Layer|undefined>(()=>first?{type:'profile'}:undefined)
  const [streams,setStreams]=useState<State['streams']>(new Map())
  const active=useRef(route)
  const last=useRef<View|undefined>(undefined)
  const report=useCallback((reason:unknown)=>setProblem(explain(reason)),[])
  const toastTimer=useRef<number|undefined>(undefined)
  const toast=useCallback((message:string)=>{
    clearTimeout(toastTimer.current);setBanner(message)
    toastTimer.current=window.setTimeout(()=>setBanner(''),2800)
  },[])
  const open:State['open']=useCallback((type,item)=>popup(parent=>{
    if(!type)return
    const resumeStart=['review','enroll','recover'].includes(type)&&(parent?.type==='newGoal'||parent?.resumeStart)
    return {type,item,resumeStart}
  }),[])
  const close=()=>{if(first)setup(false);open(layer?.resumeStart?'newGoal':undefined)}
  const generation=useRef(0)
  const system=useCallback(()=>{
    const thisCall=++generation.current
    window.e0.system().then(d=>{if(thisCall===generation.current)status(d)}).catch(report)
  },[report])
  const [signingIn,sign]=useState<Provider>()
  const login=async(provider:Provider)=>{
    if(signingIn)return
    sign(provider)
    try{
      const info=await window.e0.login(provider)
      identity(old=>({...old,[provider]:info}))
    }catch(e){report(e)}
    finally{sign(undefined)}
  }
  const checked=useRef(0)
  const connect=useCallback((force=false)=>{
    if(!force&&checked.current)return
    const id=++checked.current
    for(const provider of providers)window.e0.models(provider).then(value=>{
      if(checked.current===id)identity(old=>({...old,[provider]:value}))
    }).catch(()=>{if(checked.current===id)identity(old=>({...old,[provider]:{provider,available:false,models:[],account:'无法读取'}}))})
  },[])
  useEffect(()=>{
    system()
    const changed=(e:StorageEvent)=>{if(e.key==='e0.profile'){const next=loadProfile();saveProfile(next);if(next.name){setup(false);open()}}}
    window.addEventListener('storage',changed)
    return ()=>{window.removeEventListener('storage',changed);clearTimeout(toastTimer.current)}
  },[system,open])
  const moving=view?.improvement?.runs.some(r=>r.stage==='installing'||r.stage==='restoring')
  useEffect(()=>{
    if(desktop?.status!=='upgrading'&&!moving)return
    system()
    const timer=setInterval(system,500)
    return ()=>clearInterval(timer)
  },[desktop?.status,moving,system])

  const navigate=useCallback((to:Place,mode:'root'|'push'|'pop'|'thread')=>{
    const current=active.current
    const {page,goal_id,item}=current
    if(mode==='root')stack([])
    // 窄窗展开的对话会遮挡卡片。导航到卡片时收起，草稿、附件和引用继续保留。
    if(mode!=='thread'){
      const chatBox=document.querySelector('#talk.open')?.getBoundingClientRect()
      const card=document.querySelector('#card')?.getBoundingClientRect()
      if(chatBox&&(!card||chatBox.right>card.left))talk(false)
    }
    if(mode==='push'&&(page!==to.page||item!==to.item||goal_id!==to.goal_id)){
      const scroll=document.querySelector('#card .in')?.scrollTop
      stack(places=>[...places.slice(-63),{page,goal_id,item,scroll,zoom:zoomRef.current}])
    }
    // 放大某个目标时去往另一个目标，画布、顶栏和详情一起换过去；返回时恢复原来的放大。
    if(mode==='pop'){if(zoomRef.current)setZoom((to as Place).zoom||zoomRef.current)}
    else if(zoomRef.current&&to.goal_id&&to.goal_id!==zoomRef.current)setZoom(to.goal_id)
    setReverse(mode==='pop');active.current=to;setRoute(to)
    popup(undefined);setProblem('')
  },[])
  const openedDuringTransfer=useRef(false)
  useEffect(()=>{
    if(desktop?.status!=='upgrading'){openedDuringTransfer.current=false;return}
    if(openedDuringTransfer.current||!view||first||layer)return
    openedDuringTransfer.current=true
    if(active.current.page==='now'&&!talking)navigate({page:'build',goal_id:active.current.goal_id},'push')
  },[desktop?.status,view,first,layer,talking,navigate])
  const chat=useCallback((to:Navigate)=>{
    const from=active.current
    const change=to.goal_id!==from.goal_id
    const page=change&&['goal','grant','task','artifacts','group'].includes(from.page)?(to.goal_id?'goal':'now'):from.page
    navigate({page,item:page===from.page?from.item:undefined,...to},'thread')
    talk(true)
    if(change)setZoom(z=>z&&to.goal_id||undefined)
  },[navigate])
  const go:State['go']=(page,goal_id=active.current.goal_id,item)=>{
    if(page==='chat')return chat({goal_id})
    navigate({page,goal_id,item},'push')
  }
  const pick:State['pick']=(page,goal_id=active.current.goal_id,item)=>navigate({page,goal_id,item},'root')
  const zoom=(id?:string)=>{setZoom(id);if(id)pick('goal',id)}
  const back=()=>{
    if(history.length){
      const place=history.at(-1)!
      stack(history.slice(0,-1));navigate(place,'pop')
    }else if(zoomed)zoom()
    else pick('now')
  }
  useKeys(()=>{if(talking)talk(false);else back()},()=>open('search'))

  const deferred=useRef<Navigate|undefined>(undefined)
  // 一次只读取当前对话的分页。旧窗口迟到的快照不能覆盖新目标或较新的提交。
  const read = useCallback(async (before?: number) => {
    const to = active.current
    const goal_id = to.goal_id
    let snapshot = await window.e0.read({ goal_id, before })
    if (active.current.goal_id !== goal_id) return
    const old = last.current
    const cached = old?.goal_id === goal_id && old.dataset === snapshot.dataset &&
      old.messages.some(m => m.id === to.message_id)
    if (!before && to.message_id && !cached && !snapshot.messages.some(m => m.id === to.message_id)) {
      const page = await window.e0.read({ goal_id, message_id: to.message_id })
      if (active.current.goal_id !== goal_id) return
      if (page.dataset === snapshot.dataset) {
        snapshot = { ...page, messages: combine(snapshot.messages, page.messages) }
      }
    }
    const known = last.current
    const same = known?.goal_id === goal_id && known.dataset === snapshot.dataset
    if (same) {
      const stale = snapshot.cursor < known.cursor
      const gotEarlier = (snapshot.messages[0]?.seq ?? Infinity) <= (known.messages[0]?.seq ?? Infinity)
      snapshot = {
        ...(stale ? known : snapshot),
        messages: stale ? combine(snapshot.messages, known.messages) : combine(known.messages, snapshot.messages),
        has_more: gotEarlier ? snapshot.has_more : known.has_more,
      }
    }
    last.current = snapshot
    setView(snapshot)
    const live = new Set(snapshot.tasks.filter(t => actions.has(t.status)).map(t => t.id))
    setStreams(map => {
      if ([...map.keys()].every(id => live.has(id))) return map
      return new Map([...map].filter(([id]) => live.has(id)))
    })
  }, [])

  useEffect(() => {
    if (last.current?.goal_id !== route.goal_id ||
        (route.message_id && !last.current?.messages.some(m => m.id === route.message_id))) {
      read().catch(report)
    }
  }, [route, read, report])

  useEffect(() => {
    let timer: number | undefined
    let dirty = false
    let reading = false
    let mounted = true
    const schedule = () => {
      dirty = true
      if (timer != null || reading) return
      timer = window.setTimeout(async () => {
        timer = undefined
        reading = true
        dirty = false
        try { await read() }
        catch (err) { report(err) }
        finally {
          reading = false
          if (dirty && mounted) schedule()
        }
      }, 70)
    }
    const unsubscribe = window.e0.subscribe(event => {
      if(event.kind==='desktop.background'){system();return}
      if(event.kind==='reconnect'){system();setProblem('')}
      if(event.kind==='approval.key_changed'||event.kind==='improvement.handoff')system()
      if(event.kind==='model.selected'||event.kind==='model.changed'||event.kind==='task.waiting'&&['not_logged_in','account_changed'].includes(event.data.code??''))connect(true)
      const task = event.task_id
      if (event.kind !== 'delta') return schedule()
      const chunk = event.data.delta
      if (!task || !chunk || event.goal_id !== active.current.goal_id) return
      setStreams(prev => new Map(prev).set(task, {
        text: (prev.get(task)?.text ?? '') + chunk, member_id: event.member_id,
      }))
    })
    const stopNavigate = window.e0.onNavigate(to=>{
      if(document.querySelector('#sheet .lock')){deferred.current=to;return}
      chat(to)
    })
    return ()=>{mounted=false;unsubscribe();stopNavigate();clearTimeout(timer)}
  },[chat,read,report,system,connect])
  useEffect(()=>{
    if(!layer&&!first&&deferred.current){
      const target=deferred.current;deferred.current=undefined;chat(target)
    }
  },[first,layer,chat])
  if(!view)return <>
    <Brand name="工作区"/><Background state={desktop} start={()=>window.e0.background('start').then(system).catch(report)}/>
    <div className="starting" role="status"><Logo/>{problem?<><span>{problem}</span>
      <button className="btn" onClick={()=>{read().then(()=>setProblem('')).catch(report)}}>重新连接</button></>:'连接中'}</div>
  </>
  const context:State={
    profile,desktop,system,accounts,connect,signingIn,login,talking,talk,zoom,zoomed,toast,open,back,pick,
    view,goal:view.goals.find(p=>p.id===route.goal_id),route,go,chat,report,streams,refresh:read,
    search:()=>open('conversation'),loadEarlier:read,
    control:async action=>{
      const response=await window.e0.control({request_id:crypto.randomUUID(),...action}) as {pending?:boolean;id?:string}|undefined
      await read().catch(report)
      if(response?.pending&&response.id)open('review',response.id)
      else toast('已更新')
    },
  }
  const previous=history.at(-1)
  const {type,item}=layer??{}
  return <Store.Provider value={context}>
    <div className="app">
      <WorkspaceBar zoomed={zoomed} usage={type==="usage"?item??"":undefined}/>
      <WorkspaceScene zoomed={zoomed}/>
      {view.goal_id===route.goal_id&&<><Card identity={[route.page,route.goal_id,route.item].join(':')} previous={previous&&titleOf(view,previous,profile.name)}
        reverse={reverse} scroll={route.scroll} back={back}>
        {route.page==='now'&&<Now/>}
        {route.page==='personal'&&<Personal/>}
        {route.page==='members'&&<Members/>}
        {route.page==='member'&&<MemberCard/>}
        {route.page==='health'&&<Health/>}
        {route.page==='goals'&&<Goals/>}
        {route.page==='goal'&&<GoalSettings/>}
        {route.page==='grant'&&<GrantCard/>}
        {route.page==='task'&&<TaskCard/>}
        {route.page==='group'&&<GroupCard/>}
        {route.page==='signals'&&<Signals/>}
        {route.page==='issue'&&<ProblemCard/>}
        {route.page==='run'&&<ImprovementCard/>}
        {route.page==='build'&&<BuildCard/>}
        {route.page==='artifacts'&&<Artifacts/>}
        {route.page==='decisions'&&<Decisions/>}
        {route.page==='follows'&&<Follows/>}
        {route.page==='changes'&&<Changes type="all"/>}
      </Card>
      <Chat key={view.goal_id}/></>}
      {type==='spec'&&<Spec close={close}/>}
      {(type==='newGoal'||layer?.resumeStart)&&<Start close={close}/>}
      {type==='model'&&<ModelSettings start={item} close={close}/>}
      {type==='config'&&<ConfigPanel start={item} close={close}/>}
      {type==='profile'&&<ProfileSheet first={first} close={close} save={p=>{
        saveProfile(p);if(first)open('accounts');else close()
      }}/>}
      {type==='accounts'&&<AccountSheet prev={()=>open('profile')} next={()=>view.approval?.key.public_key?close():open('enroll')}/>}
      {(type==='enroll'||type==='recover')&&<Keys key={type} mode={type} first={first}
        prev={()=>open('accounts')} close={close} done={()=>{if(item&&type==='enroll')open('review',item);else close()}}/>}
      {type==='review'&&item&&<Review id={item} close={close}/>}
      {type==='notices'&&<Notices close={close}/>}
      {(type==='search'||type==='conversation')&&<Search local={type==='conversation'} close={close}/>}
      {(problem||banner)&&<div id="toast" role={problem?'alert':'status'} className="show">{problem||banner}
        {problem&&<button aria-label="关闭提示" onClick={()=>setProblem('')}><Icon name="x" size={14}/></button>}</div>}
    </div>
  </Store.Provider>
}
document.body.classList.add(window.discussion?'discussion':window.research?'res':window.monitor?'mon':'work')
createRoot(document.getElementById('root')!).render(
  window.discussion ? <Discussion/> : window.research ? <Research/> : window.monitor ? <Monitor/> : <App/>,
)
