import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import type { LiveGroup, LiveMember, MemberActivity, Role } from '../api'
import { memberSuffix } from '../renderer/common'
import { Icon, type IconName } from '../renderer/icons'
import { memberColor, Tile, vars } from '../renderer/kit'
import { groupLook } from '../renderer/marks'
import anime from './anime.umd.min.cjs'

export const roleIcon:Record<Role,IconName>={co:'route',re:'search',en:'code',ve:'shieldok',ch:'scan'}
const reduced=()=>matchMedia('(prefers-reduced-motion: reduce)').matches
const clock=(ts:number)=>new Date(ts).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',hour12:false})
const tone=(m:LiveMember)=>m.status==='paused'?'pause':!m.activity?'idle':m.activity.state==='working'?'do':'wait'

export function Elapsed({activity:a}:{activity:MemberActivity}){
  const [now,tick]=useState(Date.now)
  useEffect(()=>{
    const timer=setInterval(()=>tick(Date.now()),1000)
    return ()=>clearInterval(timer)
  },[])
  const s=Math.max(0,Math.floor((now-a.since)/1000))
  return <span className={'vtm '+(a.state==='waiting'?'wait':'do')}><i/>{a.state==='waiting'?'已 '+Math.max(1,Math.round(s/60))+' 分':Math.floor(s/60)+':'+String(s%60).padStart(2,'0')}</span>
}

function Roll({value,dp=0}:{value:number;dp?:number}){
  const el=useRef<HTMLElement>(null)
  const n=useRef({v:value})
  useLayoutEffect(()=>{
    const draw=()=>{el.current!.textContent=n.current.v.toFixed(dp)}
    if(reduced()||n.current.v===value){n.current.v=value;draw();return}
    const a=anime.animate(n.current,{v:value,duration:800,ease:'out(3)',onUpdate:draw,onComplete:draw})
    return ()=>a.cancel()
  },[value,dp])
  return <b ref={el}/>
}

// 文本节点只由这一处更新，快速连续到达时取消上一次的解码。
function Action({text}:{text:string}){
  const el=useRef<HTMLSpanElement>(null)
  const first=useRef(true)
  useLayoutEffect(()=>{
    const node=el.current!
    node.textContent=text
    if(first.current||reduced()||!node.offsetWidth){first.current=false;return}
    const a=anime.animate(node,{textContent:anime.scrambleText({text,chars:'░▒',cursor:'▒',settleDuration:190,revealRate:Math.max(90,text.length*3)})})
    return ()=>a.cancel()
  },[text])
  return <span className="va" title={text} ref={el}/>
}

function Member({member:m}:{member:LiveMember}){
  const [open,toggle]=useState(false)
  const line=m.activity!.output
  const output=useRef<HTMLSpanElement>(null)
  useLayoutEffect(()=>{
    if(!output.current||reduced())return
    const a=anime.animate(output.current,{opacity:[.35,1],translateY:[3,0],duration:350,ease:'out(3)'})
    return ()=>a.revert()
  },[line])
  return <button className={'vmr '+tone(m)+(open?' open':'')} aria-label={m.name+' '+m.id}
    aria-expanded={open} data-m={m.id} data-label={m.name+' · '+memberSuffix(m.group_id,m.id)} data-hint={m.activity!.action} onClick={()=>toggle(!open)} onDoubleClick={e=>e.stopPropagation()}>
    <span className="vl"><Tile icon={roleIcon[m.role]} c={memberColor(m.role,m.id)} size="xs"/>
      <b>{memberSuffix(m.group_id,m.id)}</b><Action text={m.activity!.action}/><Elapsed activity={m.activity!}/></span>
    {line&&<span className="vo" ref={output} title={line}>{line}</span>}
    {!!m.steps?.length&&<span className="vtl">{m.steps.map((s,i)=><span key={i}><Icon name="check" size={11}/>{s}</span>)}</span>}
  </button>
}

function MessageLine({message:m}:{message:NonNullable<LiveGroup['latest']>}){
  return <><b>{m.sender}</b>{m.recipient&&<em>→ {m.recipient}</em>}<Action text={m.text}/><small>{clock(m.at)}</small></>
}

function Recent({stamp,children}:{stamp:string;children:ReactNode}){
  const ref=useRef<HTMLDivElement>(null)
  const previous=useRef<Node|undefined>(undefined)
  useLayoutEffect(()=>{
    const box=ref.current!,line=box.firstElementChild!
    const old=previous.current
    previous.current=line.cloneNode(true)
    if(!old||reduced()||!box.offsetWidth)return
    box.appendChild(old)
    const out=anime.animate(old,{translateY:[0,-28],opacity:[1,0],duration:270,ease:'in(2)',onComplete:()=>old.parentNode?.removeChild(old)})
    const enter=anime.animate(line,{translateY:[28,0],opacity:[0,1],delay:60,duration:460,ease:'out(4)'})
    return ()=>{enter.revert();out.cancel();old.parentNode?.removeChild(old)}
  },[stamp])
  return <div className="vlive" ref={ref}><div className="vlr">{children}</div></div>
}

function useMotion(id:string,busy:number,dots:string,index:number){
  const ref=useRef<HTMLDivElement>(null)
  useLayoutEffect(()=>{
    const card=ref.current!
    if(reduced())return
    const a=anime.animate(card,{translateY:[14,0],opacity:[0,1],delay:Math.min(index,8)*50,duration:480,ease:'out(3)'})
    return ()=>a.revert()
  },[id])
  useLayoutEffect(()=>{
    const card=ref.current!,sh=card.querySelector('.vsh'),ds=card.querySelectorAll('.vst i.do')
    if(!busy)return
    const pref=matchMedia('(prefers-reduced-motion: reduce)')
    let animations:ReturnType<typeof anime.animate>[]=[]
    const stop=()=>{for(const a of animations)a.revert();animations=[]}
    function start(){
      stop()
      if(pref.matches)return
      if(sh)animations.push(anime.animate(sh,{translateX:['-120%','300%'],duration:Math.max(1100,2300-busy*300),ease:'inOut(2)',loop:true,alternate:true,loopDelay:400}))
      if(ds.length)animations.push(anime.animate(ds,{opacity:[1,.28],scale:[1,.82],duration:720,delay:anime.stagger(150),loop:true,alternate:true,ease:'inOut(2)'}))
    }
    start()
    pref.addEventListener('change',start)
    return ()=>{stop();pref.removeEventListener('change',start)}
  },[busy,dots])
  return ref
}

// 群间消息在连线到达时换行。流入途中，刷新快照和画布重排都保留原消息。
function useArrival(g:LiveGroup,phone:boolean,card:React.RefObject<HTMLDivElement|null>){
  const [message,set]=useState(g.latest)
  const m=g.latest
  useLayoutEffect(()=>{
    if(!m||phone||m.source===m.target||m.target!==g.id||reduced()){set(m);return}
    const el=card.current!
    const finish=()=>set(m)
    el.addEventListener('arrival',finish)
    // 初次打开、来源卡已释放或此时不在画布上的消息没有飞行路径。
    const timer=setTimeout(finish,860)
    return ()=>{el.removeEventListener('arrival',finish);clearTimeout(timer)}
  },[m?.seq,m?.at,m?.text,g.id,phone])
  return message
}

export function LiveCard({group:g,phone=false,index=0,sub,openMember,extra}:{
  group:LiveGroup;phone?:boolean;index?:number;sub?:string;openMember?:(id:string)=>void;extra?:ReactNode
}){
  const [open,toggle]=useState(false)
  const full=useRef<HTMLDivElement>(null)
  const [icon,c]=groupLook(g,false),core=g.kind==='core'
  const active=g.members.filter(m=>m.activity&&m.status!=='paused')
  const rest=g.members.filter(m=>!active.includes(m))
  const busy=active.filter(m=>m.activity!.state==='working').length
  const card=useMotion(g.id,busy,g.members.map(tone).join()+g.total,index)
  const msg=useArrival(g,phone,card)
  useLayoutEffect(()=>{
    const box=full.current
    if(!open||!box||reduced())return
    const height=anime.animate(box,{height:[0,box.scrollHeight],ease:anime.spring({bounce:.22,duration:520}),onComplete:()=>{box.style.height=''}})
    const rows=anime.animate(box.querySelectorAll('.vmr,.vidle,.vmsg,.vft'),{translateY:[12,0],opacity:[0,1],delay:anime.stagger(45,{start:60}),duration:460,ease:'out(3)'})
    return ()=>{height.revert();rows.revert()}
  },[open])
  const latest=active.slice().sort((a,b)=>b.activity!.since-a.activity!.since)[0]
  const task=latest&&latest.activity!
  const showMessage=msg&&(!task||msg.at>task.since)
  const percent=g.total?g.done/g.total*100:0
  const Head=phone&&!g.quota?'button':'div'
  return <div className={'vgc'+(phone?' vfold':'')+(open?' open':'')} ref={card} data-g={g.id}>
    <Head className="vhd" onClick={Head==='button'?()=>toggle(!open):undefined} aria-expanded={Head==='button'?open:undefined}>
      <Tile icon={icon} c={c} solid={core&&!phone}/><span className="vnm"><b title={g.name}>{g.name}</b>
      {!g.quota&&<small>{sub||(core?'唯一直接对话的群 · '+g.members.length+' 名成员':g.mission||g.members.length+' 名成员')}</small>}</span>
      {!g.quota&&<><span className="vst">{g.members.map(m=><i className={tone(m)} key={m.id}/>)}</span>
      {core?<span className="vpc acc">{busy?busy+' 人在工作':'待命'}</span>:g.total>0&&<span className="vpc"><Roll value={percent}/>%</span>}
      {phone&&<span className="vchev"><Icon name="right" size={15}/></span>}</>}
    </Head>
    {g.quota?<div className="vwait"><Icon name="clock" size={13}/>停在{g.quota.step} · {clock(g.quota.resume_at)} 恢复</div>:<>
      {!!g.total&&!core&&<div className="vbar"><i className={percent?'':'vzero'} style={vars({width:percent+'%','--gc':c})}><b className="vsh"/></i></div>}
      <div className="vsummary" onClick={phone?()=>toggle(true):undefined}>
        <Recent stamp={showMessage?msg.seq+'-'+msg.at:latest?.id+task?.action+task?.since}>
          {showMessage?<><span className="vmi"><Icon name="chat" size={12}/></span><MessageLine message={msg}/></>:
            task?<><Tile icon={roleIcon[latest.role]} c={memberColor(latest.role,latest.id)} size="xs"/><b>{memberSuffix(g.id,latest.id)}</b>
              <Action text={task.action}/><Elapsed activity={task}/></>:
              <><span className="vmi"><Icon name="clock" size={12}/></span><span className="va">{g.status==='paused'?'已暂停':'等待安排'}</span></>}
        </Recent>
      </div>
      {(!phone||open)&&<div className="vfull" ref={full}>
        {!!active.length&&<div className={core&&!phone?'lgrid':'vrows'}>{active.map(m=><Member key={m.id} member={m}/>)}</div>}
        {!!rest.length&&<div className="vidle">{rest.map(m=>{
          const Label=openMember?'button':'span'
          return <Label key={m.id} data-role={m.role} style={openMember?vars({'--person':memberColor(m.role,m.id)}):undefined}
            aria-label={m.name+' '+m.id} onClick={()=>openMember?.(m.id)}>
            <Tile size="xs" icon={roleIcon[m.role]} c="#8a9bb5"/>{memberSuffix(g.id,m.id)} {m.status==='paused'||g.status==='paused'?'暂停':'空闲'}</Label>
        })}</div>}
        {msg&&<div className="vmsg"><MessageLine message={msg}/></div>}
        <div className="vft" title="今日累计"><span>工具 <Roll value={g.tools}/> 次</span><span>
          {g.tokens<10000?<Roll value={g.tokens}/>:<><Roll value={g.tokens/1e6} dp={2}/>M</>} Token</span>
          {g.usd!=null?<span>$<Roll value={g.usd} dp={2}/></span>:<span>费用未知</span>}{extra}</div>
      </div>}
    </>}
  </div>
}
