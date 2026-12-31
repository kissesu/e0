import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import type { DesktopStatus, Message, Meter, Navigate, Provider, View } from '../api'
import { Establish } from './establish'
import { ModelSettings } from './model'
import { ConfigPanel } from './config'
import { actions, decisionsForUser, explain, memberName, Store, useWorkspace, type Overlay, type Page, type Route, type State } from './common'
import {remember,type SectionName} from './palette'
import { FirstFrame,useLayoutSnapshot } from './first-frame'
import { Icon } from './icons'
import { Brand, Card, Command, useKeys } from './kit'
import { LoginItem, MacNotifications, PhoneSettings } from './phone'
import { Keys, Review } from './approvals'
import { AccountSheet, loadProfile, storeAvatar, storeName, Personal, ProfileSheet, providers, Settings, settingTitles } from './profile'
import { Changes, Now } from './activity'
import { WorkspaceScene } from './canvas'
import { MeterButton, Usage, useMeter } from './meter'
import { Chat } from './chat'
import { Exchange, GoalGroups, GroupCard, TaskCard } from './work'
import { sectionTitles } from './cards'
import { plainLine } from './body'
import { BuildCard, ImprovementCard, ProblemCard, Signals, transferRun, transferTarget, transferText } from './improvement'
import { GrantCard, GoalSettings, Goals } from './goals'
import { Artifacts, Decisions, Follows, Notices, Search, workspaceLinks } from './records'
import { MemberCard, Members, Health } from './members'
import { Drawer,useDrawer } from './drawer'
import { Monitor } from './monitor'
import { Research } from './research'
import './design.css'
import './workspace.css'
import './monitor.css'
import './research.css'
import './drawer.css'
import {AppearanceRoot} from './appearance'
import './appearance.css'
import { installTips } from './tips'
import './controls.css'
import './model.css'
import '../buttons.css'

type Layer={type:Overlay;item?:string}
type Place=Route&{scroll?:number}
type Destination=Place&{thread:Navigate}
const detailPages=new Set<Page>(['goal','task','group','grant'])
const goalCards=new Set<Page>(['goal','goalGroups','exchange','grant','task','artifacts','group'])
function titleOf(view:View,r:Route,who:string) {
  if(r.page==='members'&&r.section==='roster')return '核心群成员'
  if(r.page==='members'&&r.section==='handoffs')return '交接记录'
  if(r.section==='changes')return '变更记录'
  if(r.section)return sectionTitles[r.section]
  const labels:Record<Page,string>={
    goalGroups:'目标下的群',exchange:'群间交流',canvas:'画布',flow:'工作清单',finished:'已结束的事',now:'实时',settings:settingTitles[r.item??'']||'设置',personal:who,members:'核心群',member:memberName(view.members,r.item)||'群成员',goals:'全部目标',goal:view.goals.find(g=>g.id===r.goal_id)?.name||'目标',
    grant:'目标与授权',task:'任务',health:'定期检查',group:view.collaboration?.groups.find(g=>g.id===r.item)?.name||'群',
    issue:'问题',build:'版本与换版',run:'自我改进',signals:'问题信号',changes:'变更记录',decisions:'决策记录',artifacts:'交付成果',follows:'跟进与记忆',chat:'对话',
  }
  return plainLine(labels[r.page])||'上一级'
}

export function Background({state,start,details,data}:{state?:DesktopStatus;start:()=>void;details?:()=>void;data?:View['improvement']}) {
  if(!state||state.status==='active')return null
  const labels={starting:'正在连接宿主',stopping:'宿主正在停止领取工作',stopped:'宿主已停止 · 进度已保存',
    disconnected:'与宿主的连接已断开 · 正在重连',upgrading:'正在换版'}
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
    {['stopped','disconnected'].includes(state.status)&&<button className="op pri" onClick={start}>启动宿主</button>}</div>
}
// 未取得工作区数据时保留同一排控件，只在搜索位显示状态和重试。
function WorkspaceHeader(props:{workspace:State;data?:Meter}|{workspace?:undefined;status:string;problem:string;retry:()=>void}){
  const w=props.workspace
  const tools=<>
    {w?<Command open={()=>w.open('search')}/>:<div className="connection" role="status" title={props.problem}>
      <Command label={props.problem?'无法连接宿主':props.status}/>
      {props.problem&&<button className="op pri" onClick={props.retry}>重新连接</button>}
    </div>}
    <div id="tr">
      <div className="view-tools" role="group" aria-label="工作区视图">
        <button className="pill now-entry" disabled={!w} aria-label="实时" aria-current={w?.route.page==='now'} onClick={()=>w?.pick('now')}><Icon name="pulse"/>实时{w?.inbox.total?<span className="cnt">{w.inbox.total}</span>:null}</button>
        <button className="pill" disabled={!w} aria-label="打开团队" onClick={()=>w&&window.e0.openMonitor({}).catch(w.report)}><Icon name="net"/>团队</button>
        <button className="pill" disabled={!w} aria-label="设置" aria-keyshortcuts="Meta+," aria-current={w?.route.page==='settings'}
          onClick={()=>w?.pick(w.route.page==='settings'&&!w.route.item?'canvas':'settings')}><Icon name="sliders"/>设置</button>
      </div>
      <MeterButton data={w?props.data:undefined} open={w&&(()=>w.open('usage'))}/>
    </div>
  </>
  return <Brand name="工作区" tools={tools}>
    <button disabled={!w} onClick={()=>w?.pick('goals')} aria-label="全部目标" aria-current={w?.route.page==='goals'}>
      <span className="cur">全部目标</span>{w&&<span className="cnt">{w.view.goals.length}</span>}</button>
    <button className="establish-link pri" disabled={!w} onClick={()=>w?.open('establish')}><Icon name="plus" size={14}/>新目标</button></Brand>
}
function WorkspaceBar({usage,meter}:{usage?:string;meter:ReturnType<typeof useMeter>}) {
  const {data,error}=meter
  const workspace=useWorkspace()
  const {view,pick,go,open,desktop,signingIn,login,report,system}=workspace
  const wait=view.login_waits?.[0]
  return <>
    <WorkspaceHeader workspace={workspace} data={data}/>
    {usage!=null&&<Usage focus={usage} data={data} accounts={workspace.accounts} error={error} close={()=>open()}/>}
    <Background state={desktop} data={view.improvement} details={()=>go('build')} start={()=>window.e0.background('start').then(system).catch(report)}/>
    {desktop?.status==='active'&&!wait&&(desktop.loginItem==='requires-approval'||desktop.loginItem==='failed'
      ?<LoginItem notice/>:<MacNotifications notice/>)}
    {desktop?.status==='active' && wait && <div id="state" role="status" className="show">
      <Icon name="warn"/><b>{wait.provider==='codex'?'Codex':'Claude'} 登录待恢复</b>
      <span>{wait.total} 项工作在等，其他工作照常</span>
      <button className="op pri" disabled={!!signingIn} onClick={()=>login(wait.provider)}>{signingIn?'请在浏览器登录':'重新登录'}</button>
      <button className="lk" onClick={()=>go('settings','','s-accounts')}>查看账号</button></div>}
  </>
}
function combine(previous: Message[], latest: Message[]) {
  const rows = new Map(previous.map(m => [m.id, m]))
  for (const m of latest) rows.set(m.id, m)
  return [...rows.values()].sort((a, b) => a.seq - b.seq)
}

function App() {
  const [route,setRoute]=useState<Destination>({page:'canvas',goal_id:'',thread:{goal_id:''}})
  const [pending,setPending]=useState<Destination>()
  const requested=pending??route
  const [history,stack]=useState<Place[]>([])
  const [reverse,setReverse]=useState(false)
  const [view,setView]=useState<View>()
  const [avatar,saveAvatar]=useState(loadProfile)
  const profile=useMemo(()=>({...avatar,name:view?.human_name??''}),[avatar,view?.human_name])
  const [first,setup]=useState(false)
  const [talking,talk]=useState(false)
  const [desktop,status]=useState<DesktopStatus>()
  const [accounts,identity]=useState<State['accounts']>({})
  const [rechecking,checking]=useState<State['rechecking']>({})
  const meter=useMeter('work')
  const [problem,setProblem]=useState('')
  const [banner,setBanner]=useState<{text:string;kind:'ok'|'info'}>()
  const [layer,popup]=useState<Layer>()
  const [streams,setStreams]=useState<State['streams']>(new Map())
  const active=useRef(route)
  const last=useRef<View|undefined>(undefined)
  const loadedDetail=useRef('')
  const needsRead=(to:Destination)=>last.current?.goal_id!==to.thread.goal_id||
    detailPages.has(to.page)&&loadedDetail.current!==to.goal_id
  const report=useCallback((reason:unknown)=>setProblem(explain(reason)),[])
  const toastTimer=useRef<number|undefined>(undefined)
  const toast=useCallback((text:string,kind:'ok'|'info'='ok')=>{
    clearTimeout(toastTimer.current);setBanner({text,kind})
    toastTimer.current=window.setTimeout(()=>setBanner(undefined),2800)
  },[])
  useEffect(()=>{if(profile.name)void window.e0.identify?.(profile).catch(report)},[profile,report])
  const open:State['open']=useCallback((type,item)=>popup(type?{type,item}:undefined),[])
  const close=()=>{if(first)setup(false);open()}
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
      checks.current[provider]++
      identity(old=>({...old,[provider]:info}))
    }catch(e){report(e)}
    finally{sign(undefined)}
  }
  const checks=useRef({codex:0,claude:0})
  const lastRead=useRef(0)
  const connect=useCallback((force=false,only?:Provider)=>{
    // 整个工作区共享同一份显示结果，切换卡片或后台重查不清空已有内容。
    if(!only&&!force&&Date.now()-lastRead.current<500)return
    if(!only)lastRead.current=Date.now()
    for(const provider of only?[only]:providers){
      const ticket=++checks.current[provider]
      if(force)checking(old=>({...old,[provider]:Date.now()}))
      // 强制核对先收到旧记录，等宿主发布本次核对的时间再结束进度提示。
      const finish=(at:number)=>checking(old=>{
        const start=old[provider]
        if(!start||at<start)return old
        const next={...old}
        delete next[provider]
        return next
      })
      window.e0.models(provider,force).then(value=>{
        if(value.checking||checks.current[provider]!==ticket)return
        if(value.provider!==provider)throw new Error('读到的模型列表不属于所选客户端，请刷新重试')
        finish(value.paused?Date.now():value.checked_at??Date.now())
        identity(old=>{
          const previous=old[provider]
          const switched=!!(previous?.account_tag&&value.account_tag&&
            (previous.account_tag!==value.account_tag||previous.switched))
          return {...old,[provider]:{...value,switched}}
        })
      }).catch(err=>{
        if(checks.current[provider]!==ticket)return
        finish(Date.now())
        if(force)report(err)
        identity(old=>({...old,[provider]:{provider,available:false,models:[],account:'无法读取',...old[provider],error:explain(err)}}))
      })
    }
  },[report])
  useEffect(()=>{
    system()
    connect()
    const changed=(e:StorageEvent)=>{if(e.key==='e0.profile')saveAvatar(loadProfile())}
    window.addEventListener('storage',changed)
    return ()=>{window.removeEventListener('storage',changed);clearTimeout(toastTimer.current)}
  },[system,open,connect])
  const moving=view?.improvement?.runs.some(r=>r.stage==='installing'||r.stage==='restoring')
  useEffect(()=>{
    if(desktop?.status!=='upgrading'&&!moving)return
    system()
    const timer=setInterval(system,500)
    return ()=>clearInterval(timer)
  },[desktop?.status,moving,system])

  const navigate=useCallback((to:Place,mode:'root'|'push'|'pop'|'thread',thread?:Navigate)=>{
    const current=active.current
    const groups:Partial<Record<Page,SectionName>>={goal:'目标',task:'目标',group:'群',members:'群',
      member:'成员',artifacts:'交付',issue:'问题',follows:'目标'}
    const section=groups[to.page]
    if(section)remember(last.current?.dataset,section,to.page==='members'?'core':to.page==='goal'?to.goal_id:to.item)
    const {page,goal_id,item}=current
    if(mode==='root'||mode==='push'&&page==='canvas'){
      const group=to.page==='member'&&last.current?.collaboration?.cards?.find(g=>g.members.some(m=>m.id===to.item))
      stack(group?[group.id==='core'?{page:'members',goal_id:''}:{page:'group',goal_id:group.goal_id,item:group.id}]:[])
    }
    if(mode!=='thread'&&to.page===page&&to.item===item&&to.section===current.section&&to.goal_id===goal_id){
      const box=document.querySelector('#card .in')
      if(box)box.scrollTop=to.scroll??0
    }
    // 窄窗展开的对话会遮挡卡片。导航到卡片时收起，草稿、附件和引用继续保留。
    if(mode!=='thread'){
      const chatBox=document.querySelector('#talk.open')?.getBoundingClientRect()
      const area=document.querySelector('.workflow .stage')?.getBoundingClientRect()
      if(chatBox&&area&&chatBox.right>area.left)talk(false)
    }
    const switching=page===to.page&&(page==='now'||page==='member'&&!current.section&&!to.section)
    if(mode==='push'&&page!=='canvas'&&!switching&&(page!==to.page||item!==to.item||goal_id!==to.goal_id||current.section!==to.section)){
      const scroll=document.querySelector('#card .in')?.scrollTop
      stack(places=>[...places.slice(-63),{page,goal_id,item,section:current.section,lists:current.lists,scroll}])
    }
    if(to.page==='settings'&&to.item&&mode==='push'&&(page!=='settings'||item)){
      stack(places=>[...places,{page:'settings',goal_id:''}])
    }
    // 直接打开目标的某一节时，返回先回到这个目标的总览，暂停和终止在总览里。
    if(to.page==='goal'&&to.section&&mode==='push'&&!(page==='goal'&&goal_id===to.goal_id&&!current.section)){
      stack(places=>[...places,{page:'goal',goal_id:to.goal_id}])
    }
    const next={...to,thread:thread??current.thread,lists:to.lists??new Map()}
    if(mode!=='thread'||goalCards.has(current.page))setReverse(mode==='pop')
    active.current=next
    // 卡片只改变详情范围。全局页（包括宿主交接期间的换版卡）无需切换或重新读取对话。
    if(!needsRead(next)){
      setPending(undefined)
      setRoute(next)
    }else setPending(next)
    popup(undefined);setProblem('')
  },[])
  const openedDuringTransfer=useRef(false)
  useEffect(()=>{
    if(desktop?.status!=='upgrading'){openedDuringTransfer.current=false;return}
    if(openedDuringTransfer.current||!view||first||layer)return
    openedDuringTransfer.current=true
    if(['canvas','now'].includes(active.current.page)&&!talking)navigate({page:'build',goal_id:active.current.goal_id},'push')
  },[desktop?.status,view,first,layer,talking,navigate])
  const openThread=useCallback((to:Navigate,expand=true)=>{
    navigate(active.current,'thread',to)
    if(expand)talk(true)
  },[navigate])
  const drawer=useDrawer(openThread,talk,report)
  const finishDiscussion=drawer.discuss?.finish
  const chat:State['chat']=(to,expand)=>{
    if(to.goal_id===active.current.thread.goal_id||!drawer.discuss||drawer.leave())openThread(to,expand)
  }
  const go:State['go']=(page,goal_id=active.current.goal_id,item,section)=>{
    if(page==='chat')return chat({goal_id})
    if(drawer.discuss&&!drawer.leave())return
    navigate({page,goal_id,item,section},'push')
  }
  const pick:State['pick']=(page,goal_id=active.current.goal_id,item)=>navigate({page,goal_id,item},'root')
  const back=()=>{
    if(history.length){
      const place=history.at(-1)!
      stack(history.slice(0,-1));navigate(place,'pop')
    }else if(route.page!=='canvas')pick('canvas')
  }
  useKeys(()=>{
    if(drawer.discuss) {
      if(!document.querySelector('#talk[aria-busy=true]'))drawer.discuss.finish()
    }
    else if(drawer.shown)drawer.hide()
    else if(talking)talk(false)
    else back()
  },()=>{if(!drawer.shown)open('search')},undefined,()=>{
    if(drawer.shown)drawer.hide()
    pick('settings')
  })

  const deferred=useRef<Navigate|undefined>(undefined)
  // 一次只读取当前对话的分页。旧窗口迟到的快照不能覆盖新目标或较新的提交。
  const read = useCallback(async (before?: number) => {
    const to = active.current
    const {goal_id,message_id}=to.thread
    const detail_goal_id=detailPages.has(to.page)?to.goal_id:goal_id
    const switching = needsRead(to)
    if (switching && before != null) return
    const outdated = () => active.current.thread.goal_id!==goal_id || active.current!==to&&
      (switching||detailPages.has(active.current.page)&&active.current.goal_id!==detail_goal_id)
    let snapshot = await window.e0.read({ goal_id, detail_goal_id, before })
    if (outdated()) return
    if(!last.current){
      const local=loadProfile()
      if(local.name){
        if(!snapshot.human_name){
          const human_name=await storeName(local.name,true)
          if(outdated())return
          snapshot={...snapshot,human_name}
        }
        storeAvatar(local)
      }
      if(!snapshot.human_name){setup(true);popup({type:'profile'})}
    }
    const old = last.current
    const cached = old?.goal_id === goal_id && old.dataset === snapshot.dataset &&
      old.messages.some(m => m.id === message_id)
    if (!before && message_id && !cached && !snapshot.messages.some(m => m.id === message_id)) {
      const page = await window.e0.read({ goal_id, detail_goal_id, message_id })
      if (outdated()) return
      if (page.dataset === snapshot.dataset) {
        snapshot = { ...page, messages: combine(snapshot.messages, page.messages) }
      }
    }
    const known = last.current
    const same = known?.goal_id === goal_id && known.dataset === snapshot.dataset
    if (same) {
      const stale = loadedDetail.current===detail_goal_id && snapshot.cursor < known.cursor
      const gotEarlier = (snapshot.messages[0]?.seq ?? Infinity) <= (known.messages[0]?.seq ?? Infinity)
      snapshot = {
        ...(stale ? known : snapshot),
        messages: stale ? combine(snapshot.messages, known.messages) : combine(known.messages, snapshot.messages),
        has_more: gotEarlier ? snapshot.has_more : known.has_more,
      }
    }
    loadedDetail.current=detail_goal_id
    last.current = snapshot
    if (switching) {
      setRoute(to)
      setPending(undefined)
    }
    setView(snapshot)
    const live = new Map(snapshot.tasks.filter(t=>actions.has(t.status)).map(t=>[t.id,t.rev]))
    setStreams(map=>{
      const valid=[...map].filter(([id,stream])=>live.has(id)&&(stream.rev==null||stream.rev===live.get(id)))
      return valid.length===map.size?map:new Map(valid)
    })
  }, [])

  const previousThread=useRef<Navigate>(route.thread)
  useEffect(() => {
    const changed=requested.thread!==previousThread.current
    previousThread.current=requested.thread
    if (needsRead(requested) ||
        (changed && requested.thread.message_id && !last.current?.messages.some(m => m.id === requested.thread.message_id))) {
      read().catch(err => {
        if (active.current !== requested) return
        if (needsRead(requested)) {
          active.current = route
          setPending(undefined)
          finishDiscussion?.()
        }
        report(err)
      })
    }
  }, [requested, route, read, report, finishDiscussion])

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
    // 当天结束的事按宿主本地日期归档，跨午夜即使没有新消息也要换日。
    let midnight:number
    function nextDay(){
      const date=new Date()
      midnight=window.setTimeout(()=>{schedule();nextDay()},date.setHours(24,0,0,0)-Date.now())
    }
    nextDay()
    const unsubscribe = window.e0.subscribe(event => {
      if(event.kind==='desktop.background'||event.kind==='desktop.login'||event.kind==='desktop.notifications'){system();return}
      if(event.kind==='meter.updated')return
      if(event.kind==='models.updated'){connect(false,event.data.provider);return}
      if(event.kind==='reconnect'){system();connect();setProblem('')}
      if(event.kind==='approval.key_changed'||event.kind==='improvement.handoff')system()
      if(event.kind==='model.selected'||event.kind==='model.changed'||event.kind==='model.egress'||event.kind==='task.waiting'&&['not_logged_in','account_changed'].includes(event.data.code??''))connect()
      const task = event.task_id
      if (event.kind !== 'delta') return schedule()
      const chunk = event.data.delta
      if (!task || !chunk || event.goal_id !== active.current.thread.goal_id) return
      const current=last.current?.tasks.find(t=>t.id===task)
      if(current&&event.task_rev!=null&&event.task_rev<current.rev)return
      const rev=event.task_rev??current?.rev
      setStreams(prev=>{
        const prior=prev.get(task)
        const same=prior&&prior.attempt_id===event.attempt_id&&prior.rev===rev
        return new Map(prev).set(task,{text:(same?prior.text:'')+chunk,member_id:event.member_id,
          attempt_id:event.attempt_id,rev})
      })
    })
    const stopNavigate = window.e0.onNavigate(to=>{
      if(document.querySelector('#sheet .lock')){deferred.current=to;return}
      if(drawer.leave())openThread(to)
    })
    return ()=>{mounted=false;unsubscribe();stopNavigate();clearTimeout(timer);clearTimeout(midnight)}
  },[openThread,read,report,system,connect,drawer.leave])
  useEffect(()=>{
    if(!layer&&!first&&deferred.current){
      const target=deferred.current;deferred.current=undefined
      if(drawer.leave())openThread(target)
    }
  },[first,layer,openThread,drawer.leave])
  const conversation=talking&&!layer&&!drawer.shown&&view?.goal_id===route.thread.goal_id?route.thread.goal_id:undefined
  useEffect(()=>{void window.e0.conversation(conversation).catch(report)},[conversation,report])
  useLayoutSnapshot(!!view&&!talking&&route.page==='canvas')
  if(!view)return <FirstFrame><WorkspaceHeader problem={problem} status={desktop?.status==='upgrading'?'正在换版':'正在连接宿主'}
    retry={()=>window.e0.system().then(s=>s.status==='stopped'||s.status==='disconnected'?window.e0.background('start'):undefined)
      .then(()=>read()).then(()=>setProblem('')).catch(report)}/></FirstFrame>
  const context:State={
    profile,desktop,system,accounts,connect,rechecking,limits:meter.data?.limits,signingIn,login,talking,toast,open,back,pick,
    discuss:drawer.discuss?.destination.goal_id===view.goal_id?drawer.discuss:undefined,
    talk:opened=>!opened&&drawer.discuss?drawer.discuss.finish():talk(opened),
    view,inbox:decisionsForUser(view),goal:view.goals.find(p=>p.id===route.goal_id),route,thread:route.thread,go,chat,report,streams,refresh:read,
    search:()=>open('conversation'),loadEarlier:read,
    control:async action=>{
      const response=await window.e0.control({request_id:crypto.randomUUID(),...action}) as {pending?:boolean;id?:string}|undefined
      await read().catch(report)
      if(response?.pending&&response.id)open('review',response.id)
      else toast('已更新')
    },
  }
  drawer.visit.current=target=>{
    if(typeof target==='string')workspaceLinks(profile.name).find(([name])=>name===target)?.[2](context)
    else if(view.goals.some(g=>g.id===target.goal_id))go('goal',target.goal_id)
    else go('goals')
  }
  const previous=history.at(-1)
  const {type,item}=layer??{}
  const onCanvas=['members','member','personal','group','goal','grant'].includes(route.page)
  const cardId=[route.page,goalCards.has(route.page)?route.goal_id:'',route.item,route.section].join(':')
  const navigation={identity:cardId,previous:previous&&titleOf(view,previous,profile.name),scroll:route.scroll}
  const content=<>
        {route.page==='now'&&<Now/>}
        {route.page==='settings'&&<Settings/>}
        {route.page==='personal'&&<Personal/>}
        {route.page==='members'&&<Members/>}
        {route.page==='member'&&<MemberCard/>}
        {route.page==='health'&&<Health/>}
        {route.page==='goals'&&<Goals/>}
        {route.page==='goal'&&<GoalSettings/>}
        {route.page==='grant'&&<GrantCard/>}
        {route.page==='task'&&<TaskCard/>}
        {route.page==='group'&&<GroupCard/>}
        {route.page==='goalGroups'&&<GoalGroups/>}
        {route.page==='exchange'&&<Exchange/>}
        {route.page==='signals'&&<Signals/>}
        {route.page==='issue'&&<ProblemCard/>}
        {route.page==='run'&&<ImprovementCard/>}
        {route.page==='build'&&<BuildCard/>}
        {route.page==='artifacts'&&<Artifacts/>}
        {route.page==='decisions'&&<Decisions/>}
        {route.page==='follows'&&<Follows/>}
        {route.page==='changes'&&<Changes type="all"/>}
  </>
  return <Store.Provider value={context}>
    <div className="app" onClickCapture={e=>{
      if(drawer.shown&&!drawer.discuss&&(e.target as Element).closest('.workspace-bar button'))drawer.hide()
    }}>
      <WorkspaceBar meter={meter} usage={type==="usage"?item??"":undefined}/>
      <WorkspaceScene>{onCanvas&&<Card {...navigation} previous={navigation.previous??'画布'} reverse={reverse} back={back} close={()=>pick('canvas')}>{content}</Card>}</WorkspaceScene>
      {route.page==='settings'&&route.item==='phone'?!type&&<PhoneSettings/>:!onCanvas&&!['canvas','flow','finished'].includes(route.page)&&
        <Card {...navigation} reverse={reverse} back={back} close={()=>pick('canvas')}>{content}</Card>}
      {view.model_warning&&<div role="status" className="model-warning">{view.model_warning}</div>}

      <Chat switching={!!pending&&pending.thread.goal_id!==view.goal_id}/>
      <Drawer title={drawer.title} shown={drawer.shown} hide={drawer.hide} preview={drawer.preview} report={report}/>
      {type==='establish'&&<Establish close={close}/> }
      {type==='model'&&<ModelSettings start={item} close={close}/>}
      {type==='config'&&<ConfigPanel start={item} close={close}/>}
      {type==='profile'&&<ProfileSheet first={first} close={close} save={p=>{
        saveAvatar(p);if(first)open('accounts');else close()
      }}/>}
      {type==='accounts'&&<AccountSheet prev={()=>open('profile')} next={()=>view.approval?.key.public_key?close():open('enroll')}/>}
      {(type==='enroll'||type==='recover')&&<Keys key={type} mode={type} first={first}
        prev={()=>open('accounts')} close={close} done={()=>{if(item&&type==='enroll')open('review',item);else close()}}/>}
      {type==='review'&&item&&<Review id={item} close={close}/>}
      {type==='notices'&&<Notices close={close}/>}
      {(type==='search'||type==='conversation')&&<Search local={type==='conversation'} close={close}/>}
      {(problem||banner)&&<div id="toast" role={problem?'alert':'status'} className={'show '+(problem?'err':banner!.kind)}>
        <Icon name={problem?'alert':banner!.kind==='ok'?'check':'info'} size={15}/>{problem||banner!.text}
        {problem&&<button aria-label="关闭提示" onClick={()=>setProblem('')}><Icon name="x" size={14}/></button>}</div>}
    </div>
  </Store.Provider>
}
installTips()
document.body.classList.add(window.research?'res':window.monitor?'mon':'work')
createRoot(document.getElementById('root')!).render(
  <AppearanceRoot>{window.research ? <Research/> : window.monitor ? <Monitor/> : <App/>}</AppearanceRoot>,
)
