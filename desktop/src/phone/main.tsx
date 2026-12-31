import { Fragment, lazy, Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import type { Decision } from '../api'
import { confirmed, Diff, kinds, original } from '../live/diff'
import { Icon } from '../renderer/icons'
import { Tile, jumpColor } from '../renderer/kit'
import { goalColor } from '../renderer/marks'
import { pending } from '../renderer/common'
import { Compose, Conversation, Now, type Draft } from './chat'
import { api, confirmChange, notificationPermission, query, subscribe, useSession, type PhoneGoal, type Review, type Snapshot } from './session'
import '../live/live.css'
import './phone.css'
import '../buttons.css'

const Groups=lazy(()=>import('./groups'))
const icon=document.querySelector<HTMLLinkElement>('link[rel=icon]')!.href

const operations={pause:'暂停',resume:'恢复',terminate:'终止'}
type Operation=keyof typeof operations
type Run=(action:()=>Promise<unknown>)=>void
function Goals({view,select,close,run}:{view:Snapshot;select:(id:string)=>void;close:()=>void;run:Run}){
  const [ask,set]=useState<{id:string;rev:number;op:Operation}>()
  function act(g:PhoneGoal,op:Operation){
    run(async()=>{
      await api('control',{request_id:crypto.randomUUID(),action:op,id:g.id,rev:g.rev})
      set(undefined)
    })
  }
  return <div className="gs" role="dialog" aria-label="目标列表">
    <div className="grip"/><div className="hh"><b>目标</b><button onClick={close}>完成</button></div>
    {view.goals.map(g=>{
      const action=ask?.id===g.id&&ask.rev===g.rev?ask.op:undefined
      return <div key={g.id} className={'gr'+(action?' ask':'')}><button className="t" {...jumpColor(goalColor(g.id))} onClick={()=>select(g.id)}>
        <Tile icon="frame" c={goalColor(g.id)}/><span><b>{g.name}</b><small>{view.details?g.status:'正在读取…'}{view.details&&g.progress&&g.progress!==g.status?' · '+g.progress:''}</small></span><span className="ext">›</span>
      </button>
      {view.details&&!['已终止','已完成'].includes(g.status)&&<>
        <div className="acts">{g.status==='人工暂停'?<button className="op pri" onClick={()=>act(g,'resume')}>恢复</button>:
          <button className="op plain" onClick={()=>set({id:g.id,rev:g.rev,op:'pause'})}>暂停</button>}
          <button className="op danger" onClick={()=>set({id:g.id,rev:g.rev,op:'terminate'})}>终止</button></div>
        {action&&<div className="cf">{action==='pause'?'暂停派发新工作，保留进度。之后可以恢复。':'中断所有在途和下游工作，保留已有成果与记录。终止后不能恢复。'}
          <div className="ops"><button className="op plain" onClick={()=>set(undefined)}>取消</button>
            <button className={'op '+(action==='terminate'?'danger':'ok')} onClick={()=>act(g,action)}>确认{operations[action]}</button></div></div>}
      </>}</div>
    })}
  </div>
}

function Confirmation({review:r,view,close,run}:{review:Review|Decision;view:Snapshot;close:()=>void;run:Run}){
  if('message_id' in r){
    const current=view.decisions.find(d=>d.id===r.id)
    const decide=(action:'approve'|'reject')=>run(async()=>{
      await api('control',{request_id:crypto.randomUUID(),action,id:r.id,rev:r.rev})
    })
    return <div className="cs" role="dialog" aria-label="确认改动"><div className="grip"/>
      <div className="hh"><b>{r.title||'确认改动'}</b><button onClick={close}>完成</button></div>
      <div className="rs">{r.text}</div>{r.basis&&<small>{r.basis}</small>}
      {r.changes?.map(c=><Fragment key={c.label}><div className="lbl">{c.label} · 差异原文</div><Diff {...c}/></Fragment>)}
      {current&&pending(current.status)&&current.rev===r.rev?<div className="acts">
        <button className="op plain" onClick={()=>decide('reject')}>不采纳</button>
        <button className="op ok" onClick={()=>decide('approve')}>确认采纳</button>
      </div>:<div className="done-l">{current?.status||'已失效'}</div>}
    </div>
  }
  const resolved=view.approval.history?.find(p=>p.id===r.id)
  const stale=!view.approval.pending.some(p=>p.id===r.id&&p.digest===r.digest)
  const extra=Object.entries(r.change).filter(([key])=>!['before','after','diff'].includes(key))
  return <div className="cs" role="dialog" aria-label="确认改动"><div className="grip"/>
    <div className="hh"><b>确认改动</b><button onClick={close}>完成</button></div>
    <div className="who">{r.author==='human'?view.human_name:r.author} · {kinds[r.kind]}</div>
    <div className="rs">{r.reason}</div>
    <div className="lbl">差异原文</div><Diff {...r.change}/>
    {!!extra.length&&<details><summary>相关内容</summary><pre>{original(Object.fromEntries(extra))}</pre></details>}
    <details className="sig"><summary>签名绑定本次提议、改动摘要和一次性随机数</summary>{r.id}<br/>{r.digest}</details>
    {resolved?<div className="done-l">{resolved.state==='applied'?confirmed(resolved):resolved.state==='rejected'?'已不采纳':'已作废'}</div>:
      stale?<p>提议已改变，请重新打开。</p>:<>
      <p className="sig">在系统提示中用通行密钥签署本次改动。取消后提议仍待确认。</p><div className="acts">
      <button className="op plain" onClick={()=>run(()=>api('reject',{id:r.id}))}>不采纳</button>
      <button className="op ok" onClick={()=>run(()=>confirmChange(r))}><Icon name="scan" size={19}/>用面容确认</button></div></>}
  </div>
}

function Device({close,run}:{close:()=>void;run:Run}){
  const [remove,ask]=useState(false),[done,set]=useState(false)
  const [permission,check]=useState(notificationPermission)
  const unavailable=permission==='unsupported',denied=permission==='denied'
  useEffect(()=>{
    const refresh=()=>check(notificationPermission())
    window.addEventListener('focus',refresh)
    document.addEventListener('visibilitychange',refresh)
    return ()=>{
      window.removeEventListener('focus',refresh)
      document.removeEventListener('visibilitychange',refresh)
    }
  },[])
  useEffect(()=>{
    if(permission==='granted'){
      void run(async()=>{
        const registration=await navigator.serviceWorker.getRegistration()
        if(await registration?.pushManager.getSubscription())set((await api<{subscribed:boolean}>('phone')).subscribed)
      })
    }else set(false)
  },[permission])
  return <div className="gs" role="dialog" aria-label="这台手机">
    <div className="grip"/><div className="hh"><b>这台手机</b><button onClick={close}>完成</button></div>
    <p>{unavailable?'提醒需要 iOS 16.4 或更新版本。在 Safari 轻点「分享 → 添加到主屏幕」，再从主屏幕打开 e0。':
      denied?'通知已关闭。请打开 iPhone「设置 → 通知 → e0」，开启「允许通知」后回到这里。':
      permission==='default'?'离开 Mac 时，提醒会显示发送方和第一句。在系统通知框点「允许」接收提醒，不允许也能查看对话。':
      '离开 Mac 时，提醒会显示发送方和第一句。'}</p>
    <button className="op pri" disabled={done} onClick={()=>unavailable||denied?check(notificationPermission()):run(async()=>{
      set(await subscribe());check(notificationPermission())
    })}>
      <Icon name="bell" size={16}/>{unavailable||denied?'重新检查':done?'已打开提醒':'打开提醒'}</button>
    <hr/>
    {remove&&<p>撤销后，这台手机会立即退出，推送也会停止。重新使用需要在 Mac 上配对。</p>}
    <button className="op danger" onClick={()=>remove?run(async()=>{await api('revoke');location.replace('/')}):ask(true)}>{remove?'确认撤销':'撤销这台手机'}</button>
  </div>
}

function FirstVisit({run}:{run:Run}){
  const standalone=matchMedia('(display-mode: standalone)').matches||(navigator as Navigator&{standalone?:boolean}).standalone
  const key=standalone?'e0.noticesShown':'e0.shareShown'
  const [show,set]=useState(()=>!localStorage.getItem(key)&&(!standalone||notificationPermission()==='default'))
  useEffect(()=>{if(show&&!standalone)localStorage.setItem(key,'1')},[])
  if(!show)return null
  function dismiss(){localStorage.setItem(key,'1');set(false)}
  return <aside className="first-visit" aria-label={standalone?'手机提醒':'添加到主屏幕'}>
    {standalone?<><span>iPhone 会询问是否允许通知。点「允许」接收提醒，取消则不打开。</span>
      <button className="op pri" onClick={()=>{dismiss();run(subscribe)}}>打开提醒</button></>:
      <span>要在 iPhone 上收到提醒：点「分享」，选「添加到主屏幕」。</span>}
    <button aria-label="关闭提示" onClick={dismiss}><Icon name="x" size={15}/></button>
  </aside>
}

const blank:Draft={text:'',images:[]}
function App(){
  const [goal,choose]=useState(query.get('goal')||'')
  const [live,setLive]=useState(query.has('live')||query.has('group'))
  const [filter,setFilter]=useState('')
  const [sheet,show]=useState<'goals'|'device'|Review|Decision>()
  const {view,offline,earlier}=useSession(goal,live,live?filter:'',sheet==='goals')
  const [working,lock]=useState(false)
  const [error,fail]=useState('')
  const [drafts,set]=useState<Record<string,Draft>>({})
  const draft=drafts[goal]??blank
  const request=useRef('')
  const change=(next:Draft)=>{request.current='';set(old=>({...old,[goal]:next}))}
  const close=()=>{show(undefined);fail('')}
  const select=(id:string)=>{close();query.delete('message');query.delete('group');choose(id);setLive(false)}
  const running=useRef(false)
  const run:Run=useCallback(async action=>{
    if(running.current)return
    running.current=true
    lock(true);fail('')
    try{await action()}catch(e){
      fail(e instanceof DOMException&&e.name==='NotAllowedError'?'验证已取消或超时。':
        e instanceof Error&&e.name==='Error'?e.message:'未完成，请检查网络后重试。')
    }finally{lock(false);running.current=false}
  },[])
  async function send(){
    request.current||=crypto.randomUUID()
    const task=draft.reply&&view?.tasks.find(t=>t.id===draft.reply?.task_id&&t.goal_id===goal)
    await api('send',{request_id:request.current,goal_id:goal,reply_to:draft.reply?.id,task_id:task?.id,text:draft.text,images:draft.images})
    change(blank);select(goal)
  }
  const review=useCallback(async(subject:string|Decision)=>show(typeof subject==='string'?await api<Review>('review',{id:subject}):subject),[])
  const reply=useCallback((message:NonNullable<Draft['reply']>)=>{
    request.current=''
    set(old=>({...old,[goal]:{...old[goal]??blank,reply:message}}))
    document.querySelector('textarea')?.focus()
  },[goal])
  const selected=live?filter:goal
  useLayoutEffect(()=>{
    document.querySelector<HTMLElement>('.tab.on')?.scrollIntoView({block:'nearest',inline:'nearest'})
  },[selected,live])
  const counts=view?.marks??{}
  const total=Object.values(counts).reduce((a,b)=>a+b,0)
  const flag=(n:number)=>n>0?<span className="n"><Icon name="flag" size={11}/>{n}</span>:null
  const locked=working||!!offline||!view||goal!==view.goal_id
  const tab=(id:string,name:string)=><button key={id} className={'tab'+(selected===id?' on':'')}
    {...jumpColor(id&&goalColor(id))} aria-pressed={selected===id} onClick={()=>live?setFilter(id):select(id)}>
    {name}{!live&&flag(counts[id]??0)}</button>
  return <main className={'scr'+(live?' dyn':'')+(sheet?typeof sheet==='object'?' conf':' sheet':'')} aria-busy={working}>
    <div className="veil"/>
    {offline&&<div className="offline" role="status">{offline}</div>}
    <header className="tb"><button className="logo-btn" aria-label="这台手机" onClick={()=>show('device')}><img className="logo" src={icon} width={26} height={26} alt="" draggable={false}/></button>
      <div className="seg"><button className={live?'':'on'} onClick={()=>setLive(false)}>对话{flag(total)}</button>
        <button className={live?'on':''} onClick={()=>setLive(true)}>动态</button></div>
      <button className="gbtn" onClick={()=>show('goals')}><Icon name="frame" size={16}/>目标</button>
    </header>
    <nav className="tabs">{tab('',live?'全部':'总对话')}{view?.goals.map(g=>tab(g.id,g.name))}</nav>
    {view?.model_warning&&<div className="offline model-warning" role="status">{view.model_warning}</div>}
    {view&&<FirstVisit run={run}/>}
    {view&&view.goal_id===goal?live?<Suspense fallback={<div className="lv" role="status">正在打开动态…</div>}><Groups view={view} filter={filter}/></Suspense>:<>
      <Now now={view.now} roles={view.roles} key={'now-'+goal}/>
      <Conversation key={goal} actions={{view,run,review,reply}} earlier={earlier}/>
    </>:<div className="feed"/>}
    <Compose draft={draft} change={change} run={run} send={send} locked={locked}
      placeholder={goal?'在「'+(view?.goals.find(g=>g.id===goal)?.name??'目标')+'」说话':'和核心群说…'}/>
    {sheet&&view&&<><div className="scrim" onClick={close}/>
      {sheet==='goals'?<Goals view={view} select={select} close={close} run={run}/>:sheet==='device'?<Device close={close} run={run}/>:
        <Confirmation review={sheet} view={view} close={close} run={run}/>}</>}
    {error&&<button className="failure" role="alert" onClick={()=>fail('')}>{error}<Icon name="x" size={14}/></button>}
  </main>
}

// iOS 键盘弹出后，布局视口不一定跟随可见区域改变。
const viewport=window.visualViewport
if(viewport){
  const fit=()=>{
    document.body.style.height=viewport.height+'px'
    document.body.style.top=viewport.offsetTop+'px'
  }
  viewport.addEventListener('resize',fit)
  viewport.addEventListener('scroll',fit)
  fit()
}
createRoot(document.getElementById('root')!).render(<App/>)
