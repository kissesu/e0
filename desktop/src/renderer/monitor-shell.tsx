import { useEffect, useState } from 'react'
import type { Network } from '../monitor-api'
import { stamp } from './common'
import { Icon } from './icons'
import { Card, Head, List, Pop, Row, Tile, useKeys } from './kit'
import { Usage } from './meter'
import { ago,clock,goalName,groupName,isPast,Observer,useObserver,useQuery,
  type Location,type Period } from './observation'
import { NetworkPage, Overview, Team } from './network'
import { TaskPage, TaskPicker, LogPage, Output } from './timeline'
import { Board } from './board'
import { Groups } from './groups'
import { Abilities } from './abilities'
import { Versions } from './versions'
import { Resources, WorkWeek } from './resources'
import { Weekly } from './weekly'
import { ObserveSearch } from './observe-search'

const names:Record<Location['page'],string>={
  network:'群与成员',goal:'目标',groups:'群与连线',board:'消息板',task:'来龙去脉',tasks:'所有任务',member:'成员',
  human:'个人',edge:'群间消息',log:'变更与监控标注',output:'成果与证据链',versions:'版本记录与成果',abilities:'能力',weekly:'订阅用量',work_week:'工作周报',notices:'通知',
}
function nameOf(n:Network,name:string,l?:Location){
  if(!l)return undefined
  if(l.page==='human')return name
  if(l.label)return l.label
  if(l.page==='board'&&l.goal_id)return l.post_id?'帖子':'消息板 · '+goalName(n,l.goal_id)
  if(l.page==='goal')return goalName(n,l.goal_id)
  if(l.page==='groups'&&l.group_id)return groupName(n,l.group_id)
  return names[l.page]
}
export function relative(label:string,at=Date.now()):Period{
  if(label==='全部')return {label}
  const from=label==='今天'?new Date(at).setHours(0,0,0,0):at-(label==='近 1h'?1:6)*3600_000
  return {label,from}
}
function Range(){
  const {period,change,open,overlay}=useObserver()
  const button=document.getElementById('mrng')!.getBoundingClientRect()
  const toLocal=(at:number)=>new Date(at-60_000*new Date(at).getTimezoneOffset()).toISOString().slice(0,16)
  const [from,start]=useState(toLocal(period.from??Date.now()-86400_000))
  const [to,finish]=useState(toLocal(period.to??Date.now()))
  const after=new Date(from).getTime(),before=new Date(to).getTime()+59_999
  return <Pop id="menu" title="时间范围" close={()=>open()} style={{top:button.bottom+8,maxHeight:'calc(100vh - '+(button.bottom+16)+'px)',overflowY:'auto',right:Math.max(28,innerWidth-button.right)}}>
    {overlay==='range'?<>
      {['近 1h','近 6h','今天','全部'].map(label=><button className={period.label===label?'on':''} key={label}
        onClick={()=>change(relative(label))}><Icon name={period.label===label?'check':'dot'} size={15}/>
        {label}{label==='全部'&&<small>从第一个目标开始</small>}</button>)}
      <button onClick={()=>open('dates')}><Icon name="clock" size={15}/>自定起止时间</button>
    </>:<div className="dates">
      <label>开始时间<input type="datetime-local" value={from} onChange={e=>start(e.target.value)}/></label>
      <label>结束时间<input type="datetime-local" value={to} onChange={e=>finish(e.target.value)}/></label>
      <button className="on" disabled={!(before>after)} onClick={()=>change({label:'自定',from:after,to:before})}>查看这段时间</button>
    </div>}
  </Pop>
}
function StatusBar({sync}:{sync:string}){
  const {head,disconnected,open,overlay,report,location}=useObserver()
  const [now,tick]=useState(Date.now)
  const [available,connected]=useState<boolean>()
  useEffect(()=>{
    if(!disconnected){connected(undefined);return}
    let live=true
    const test=()=>{void window.monitor.query({kind:'business'}).then(ok=>{if(live)connected(ok)}).catch(()=>{if(live)connected(false)})}
    test()
    const timer=window.setInterval(()=>tick(Date.now()),1000)
    const retry=window.setInterval(test,5000)
    return ()=>{live=false;clearInterval(timer);clearInterval(retry)}
  },[disconnected])
  const gaps=head.gaps??[]
  return <>
    {(disconnected||!!head.backlog)&&<div id="state" className="mon show" role="status">
      <Tile icon={disconnected?'unplug':'refresh'} c="#c97a12" size="sm"/>
      {disconnected?<><span title={'已断开 '+ago(now-disconnected)+'，恢复后按提交顺序补读，无法补齐的记录显示未知'}>
        <b>与宿主的连接已断开 · 正在重连</b> · 画面停在 {clock(head.synced_at)}
        {available===true?'，团队仍在工作':available===false?'，工作区也未连接':''}</span>
        <button className="op" onClick={()=>window.monitor.toCore({goal_id:location.goal_id??''}).catch(report)}>去沟通</button></>:<b>{sync}</b>}
    </div>}
    {showGraph(location)&&<div id="mfoot">
      {([['群间联系','#a9bbd8',.75],['传递消息 · 数字是条数','#8ea5cc',1]] as const).map(([label,color,opacity])=>
        <span className="lg" key={label}><svg width="26" height="8" aria-hidden="true">
          <path d="M1 4H25" stroke={color} strokeWidth="1.6" opacity={opacity}/></svg>{label}</span>)}
      <span className="lg"><i className="sq2"/>消息板</span>
    </div>}
    {overlay==='check'&&<Pop id="sync-log" title="同步记录" close={()=>open()}>
      <b>{sync}</b>
      {disconnected&&<p>连接恢复后会按顺序补齐，补不上的记录会标为未知。</p>}<p>提交位置 #{head.cursor} · 监控标注 #{head.note_cursor??0}</p>
      <List rows={gaps} empty="没有观察到缺口" render={gap=><Row key={gap.from_seq} wrap icon="warn" label={'#'+gap.from_seq+' 到 #'+gap.to_seq}
        sub={[gap.from_at?stamp(gap.from_at):'',gap.to_at?stamp(gap.to_at):'','已补读 '+(gap.recovered??'未知'),'仍未知 '+(gap.unknown??'未知')].filter(Boolean).join(' · ')}/>}/>
    </Pop>}
  </>
}
function Notices(){
  const {report}=useObserver()
  const data=useQuery({kind:'notices'})
  return <><Head icon="bell" title="通知" sub="到期提醒、确认失败和待决定的事情"/>
    <List rows={data?.notices??[]} filter={n=>n.kind} empty={data?'暂无通知':'正在读取'}
      render={n=><Row key={n.message_id} icon="chat" wrap label={n.text}
        sub={({answer:'答复',reminder:'到期提醒',failure:'确认失败',decision:'待决定'})[n.kind]+' · '+stamp(n.created_at)}
        onClick={()=>window.monitor.toCore({goal_id:n.goal_id,message_id:n.message_id}).catch(report)}/>}/>
  </>
}
function Contents(){
  const {location:l,network,profile,previous,reverse,back}=useObserver()
  const id=JSON.stringify({...l,scroll:undefined,post_id:l.page==='board'?undefined:l.post_id})
  return <Card identity={id} scroll={l.scroll} reverse={reverse} previous={nameOf(network,profile.name,previous)} back={back}>
    {l.page==='network'&&<Overview/>}
    {['groups','goal','human','member','edge'].includes(l.page)&&<Groups/>}
    {l.page==='board'&&<Board/>}
    {l.page==='task'&&<TaskPage/>}
    {l.page==='tasks'&&<TaskPicker/>}
    {l.page==='log'&&<LogPage/>}
    {l.page==='output'&&<Output/>}
    {l.page==='abilities'&&<Abilities/>}
    {l.page==='versions'&&<Versions/>}
    {l.page==='weekly'&&<Weekly now={Date.now()}/>}
    {l.page==='work_week'&&<WorkWeek/>}
    {l.page==='notices'&&<Notices/>}
  </Card>
}
function Toolbar(){
  const {location:l,profile,all,pick,overlay,open,head,period,report,back,previous,disconnected}=useObserver()
  const [days,range]=useState(1)
  const [revision,refresh]=useState(0)
  useEffect(()=>{
    const update=()=>refresh(n=>n+1)
    window.addEventListener('meter-updated',update)
    return ()=>window.removeEventListener('meter-updated',update)
  },[])
  const meter=useQuery(overlay==='resources'||overlay==='usage'||overlay==='weekly'?{kind:'meter'}:undefined,revision)
  const home=()=>pick({page:'network'})
  const tabs=[['network','群与成员'],['board','消息板'],['abilities','能力'],['versions','版本记录与成果']] as const
  const current=l.page==='board'||l.page==='abilities'||l.page==='versions'?l.page:'network'
  const label=nameOf(all,profile.name,l)
  const sync=disconnected?'连接断开 · 画面停在 '+clock(head.synced_at):
    head.backlog?'正在补读 '+head.backlog+' 条事件':'已同步到 '+clock(head.synced_at)
  useEffect(()=>{
    document.title='e0 · 团队'
    void window.monitor.drawer?.({page:current,label}).catch(report)
  },[current,label,report])
  useKeys(back,()=>open('search'),()=>{
    if(overlay)open()
    else if(l.page==='board'&&l.goal_id&&previous)back()
    else if(window.monitor.drawer)void window.monitor.drawer({close:true}).catch(report)
    else back()
  })
  return <>
    <header id="brand">
      <nav id="crumb" aria-label="团队">
        <div role="tablist" id="drawer-tabs" aria-label="团队页面">{tabs.map(([page,title])=>
          <button key={page} role="tab" aria-selected={current===page} onClick={()=>pick({page})}>{title}</button>)}</div>
        <button id="msync" className={'sync'+(disconnected?' off':head.backlog?' gap':'')} onClick={()=>open('check')}>
          <i/><span>{sync}{!!head.gaps?.length&&<b> · {head.gaps.length} 段缺口</b>}</span></button>
        {l.diagram&&!l.far&&!l.zoom&&!l.directory&&<button className="bk" onClick={()=>pick({...l,diagram:false})}><Icon name="list" size={14}/>成员列表</button>}
        {(l.far||l.zoom)&&<button className="bk" onClick={home}><Icon name="left" size={14}/>
          {l.zoom?goalName(all,l.zoom):'返回当前团队'}</button>}
      </nav>
    </header>
    <div id="tr">
      <button className="pill rng" id="mrng" aria-label="时间范围" data-tip={period.to?stamp(period.from!)+' 至 '+stamp(period.to):'时间范围'}
        disabled={!!disconnected} onClick={()=>open('range')}><Icon name="clock" size={15}/><b>{period.label}</b><Icon name="down" size={13}/></button>
    </div>
    <StatusBar sync={sync}/>
    {(overlay==='range'||overlay==='dates')&&<Range/>}
    {overlay==='search'&&<ObserveSearch/>}
    {(overlay==='resources'||overlay==='usage'||overlay==='weekly')&&<Usage data={meter} close={()=>open()} error={disconnected?'连接已断开':''}
      dates={overlay==='resources'?<><span className="est">按原任务汇总</span>
        <div className="seg" id="urange">{[1,7,30].map(d=><button key={d} className={d===days?'on':''} onClick={()=>range(d)}>{d===1?'今日':d+' 天'}</button>)}</div></>:undefined}
      tabs={<div className="seg l" id="uview">{(['usage','resources','weekly'] as const).map((v,i)=>
        <button key={v} className={v===overlay?'on':''} onClick={()=>open(v)}>{['按模型','按原任务','按订阅'][i]}</button>)}</div>}>
      {overlay==='resources'?<Resources days={days}/>:overlay==='weekly'?<Weekly now={head.synced_at}/>:undefined}
    </Usage>}
  </>
}

const showGraph=(l:Location)=>!l.directory&&!!(l.diagram||l.far||l.zoom)

// 先取得目标聚合，再读取可见目标。成员列表和单个目标的关系图需要成员数据。
export function Surface(){
  const obs=useObserver()
  const {all,span,location:l}=obs
  const range=useQuery(span.from||span.to?{kind:'network',visible_goals:[''],...span}:undefined)
  const goals=range?.goals??all.goals
  const ids=goals.filter(g=>!isPast(g)).slice(0,12).map(g=>g.id)
  for(const id of [l.goal_id,l.zoom])if(id&&!ids.includes(id))ids.push(id)
  const team=!l.directory&&!showGraph(l)
  const page=useQuery({kind:'network',visible_goals:['',...ids],...span,roster:team||!!l.zoom,boards:true})
  const survey=useQuery({kind:'overview'})
  const network=page??range??all
  return <Observer.Provider value={{...obs,network,survey,all:range??all}}>
    <Toolbar/>
    {team?<Team/>:<NetworkPage/>}
    <Contents/>
  </Observer.Provider>
}
