import { useEffect, useState } from 'react'
import type { Network } from '../monitor-api'
import { stamp } from './common'
import { Icon } from './icons'
import { Card, Command, Head, List, Pop, Row, Tile, useKeys } from './kit'
import { MeterButton, Usage } from './meter'
import { ago,clock,goalName,groupName,isPast,Observer,useObserver,useQuery,
  type Location,type Period } from './observation'
import { NetworkPage, Overview } from './network'
import { TaskPage, TaskPicker, LogPage, Output } from './timeline'
import { Board } from './board'
import { Groups } from './groups'
import { Abilities } from './abilities'
import { Versions } from './versions'
import { Resources } from './resources'
import { Weekly } from './weekly'
import { ObserveSearch } from './observe-search'

const names:Record<Location['page'],string>={
  network:'协作网络',goal:'目标',groups:'群与连线',board:'消息板',task:'来龙去脉',tasks:'所有任务',member:'成员',
  human:'人类',edge:'群间消息',log:'变更与监控标注',output:'成果与证据链',versions:'版本',abilities:'能力',weekly:'订阅用量',notices:'通知',
}
function nameOf(n:Network,l?:Location){
  if(!l)return undefined
  if(l.label)return l.label
  if(l.page==='goal')return goalName(n,l.goal_id)
  if(l.page==='groups'&&l.group_id)return groupName(n,l.group_id)
  return names[l.page]
}
export function relative(label:string,at=Date.now()):Period{
  if(label==='全部')return {label}
  const from=label==='今天'?new Date(at).setHours(0,0,0,0):at-(label==='近 1 小时'?1:6)*3600_000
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
      {['近 1 小时','近 6 小时','今天','全部'].map(label=><button className={period.label===label?'on':''} key={label}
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
function StatusBar(){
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
  const sync=disconnected?'连接断开 · 画面停在 '+clock(head.synced_at):
    head.backlog?'正在补读 '+head.backlog+' 条事件':'已同步到 '+clock(head.synced_at)
  return <>
    {(disconnected||!!head.backlog)&&<div id="state" className="mon show" role="status">
      <Tile icon={disconnected?'unplug':'refresh'} c="#c97a12" size="sm"/>
      {disconnected?<><span title={'已断开 '+ago(now-disconnected)+'，恢复后按提交顺序补读，无法补齐的记录显示未知'}>
        <b>与本机后台的连接断开</b> · 画面停在 {clock(head.synced_at)}
        {available===true?'，团队仍在工作':available===false?'，工作区也未连接':''}</span>
        <span className="stp"><i className="cur"/>正在重连</span>
        <button className="op" onClick={()=>window.monitor.toCore({goal_id:location.goal_id??''}).catch(report)}>去沟通</button></>:<b>{sync}</b>}
    </div>}
    <div id="mfoot">
      <button id="msync" className={'sync'+(disconnected?' off':head.backlog?' gap':'')} onClick={()=>open('check')}>
        <i/>{sync}{!!gaps.length&&<b> · {gaps.length} 段缺口</b>}</button>
      {[['空闲','#34517b35'],['活跃 · 数字是条数','#34517baf'],['卡住','#d95652']].map(([label,color])=>
        <span className="lg" key={label}><svg width="26" height="8" aria-hidden="true">
          <path d="M1 4H25" stroke={color} strokeWidth="1.2"/></svg>{label}</span>)}
      <span className="lg"><i className="sq2"/>消息板</span>
    </div>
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
        sub={({reminder:'到期提醒',failure:'确认失败',decision:'等待决定'})[n.kind]+' · '+stamp(n.created_at)}
        onClick={()=>window.monitor.toCore({goal_id:n.goal_id,message_id:n.message_id}).catch(report)}/>}/>
  </>
}
function Contents(){
  const {location:l,network,previous,reverse,back}=useObserver()
  const id=JSON.stringify({...l,scroll:undefined})
  return <Card identity={id} scroll={l.scroll} reverse={reverse} previous={nameOf(network,previous)} back={back}>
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
    {l.page==='notices'&&<Notices/>}
  </Card>
}
function Toolbar(){
  const {location:l,all,pick,go,overlay,open,head,period,report,back,disconnected}=useObserver()
  const [days,range]=useState(1)
  const meter=useQuery({kind:'meter'})
  const active=all.goals.filter(g=>!isPast(g))
  const total=all.goals.reduce((n,p)=>n+p.group_count+(p.released_count??0),all.groups.filter(g=>!g.goal_id).length)
  const home=()=>pick({page:'network'})
  const tabs=[['network','协作网络'],['board','消息板'],['abilities','能力'],['versions','版本']] as const
  const current=l.page==='board'||l.page==='abilities'||l.page==='versions'?l.page:'network'
  useEffect(()=>{
    document.title='e0 · 观测区'
    void window.monitor.drawer?.({page:current}).catch(report)
  },[current,report])
  useKeys(back,()=>open('search'),()=>{
    if(overlay)open()
    else if(window.monitor.drawer)void window.monitor.drawer({close:true}).catch(report)
    else back()
  })
  return <>
    <header id="brand">
      <nav id="crumb" aria-label="观测区">
        <div role="tablist" id="drawer-tabs" aria-label="观测页面">{tabs.map(([page,title])=>
          <button key={page} role="tab" aria-selected={current===page} onClick={()=>pick({page})}>{title}</button>)}</div>
        <div className="scope-links">
      {l.far||l.zoom?<><button className="bk" onClick={home}><Icon name="left" size={14}/>推进中的目标</button>
        <span className="cur">{l.far?'全部历史':goalName(all,l.zoom)}</span>
        {l.far&&<span className="cnt">{all.goals.length} 个目标 · {total.toLocaleString('zh-CN')} 个群</span>}</>:
        <><button onClick={home}><span className="cur">推进中的目标</span><span className="cnt">{active.length}</span></button>
          <button style={{marginLeft:8}} onClick={()=>go({page:'network',far:true})}><Icon name="layers" size={14}/>
            &nbsp;全部历史 · {total.toLocaleString('zh-CN')} 个群</button></>}
        </div>
      </nav>
    </header>
    <div id="tr">
      <Command open={()=>open('search')}/>
      <button className="pill rng" id="mrng" aria-label="时间范围" title={period.to?stamp(period.from!)+' 至 '+stamp(period.to):period.label}
        disabled={!!disconnected} onClick={()=>open('range')}><Icon name="clock" size={15}/><span>范围 <b>{period.label}</b></span><Icon name="down" size={13}/></button>
      <MeterButton data={meter} open={()=>open('resources')}/>
      <button className="pill" aria-label="回到核心群" onClick={()=>window.monitor.toCore({goal_id:l.goal_id??l.zoom??''}).catch(report)}>
        <Icon name="chat"/><span>回到核心群</span><span className="ext"><Icon name="ext" size={13}/></span></button>
    </div>
    {(overlay==='range'||overlay==='dates')&&<Range/>}
    {overlay==='search'&&<ObserveSearch/>}
    {(overlay==='resources'||overlay==='usage'||overlay==='weekly')&&<Usage data={meter} roster={all.groups.find(g=>g.id==='core')?.members} groups={all.groups} close={()=>open()} error={disconnected?'连接已断开':''}
      dates={overlay==='resources'?<><span className="est">按原任务汇总</span>
        <div className="seg" id="urange">{[1,7,30].map(d=><button key={d} className={d===days?'on':''} onClick={()=>range(d)}>{d===1?'今日':d+' 天'}</button>)}</div></>:undefined}
      tabs={<div className="seg l" id="uview">{(['usage','resources','weekly'] as const).map((v,i)=>
        <button key={v} className={v===overlay?'on':''} onClick={()=>open(v)}>{['按模型','按原任务','按订阅'][i]}</button>)}</div>}
      choose={(group,member)=>go({page:member?'member':'groups',group_id:group||'core',member_id:member||undefined,goal_id:all.groups.find(g=>g.id===group)?.goal_id})}>
      {overlay==='resources'?<Resources days={days}/>:overlay==='weekly'?<Weekly now={head.synced_at}/>:undefined}
    </Usage>}
  </>
}

// 先取得目标聚合，再只取当前可见目标的群。远景保留聚合，钻取单个目标才读取其成员。
export function Surface(){
  const obs=useObserver()
  const {all,span,location:l}=obs
  const range=useQuery(span.from||span.to?{kind:'network',visible_goals:[''],...span}:undefined)
  const goals=range?.goals??all.goals
  const ids=goals.filter(g=>!isPast(g)).slice(0,12).map(g=>g.id)
  for(const id of [l.goal_id,l.zoom])if(id&&!ids.includes(id))ids.push(id)
  const page=useQuery({kind:'network',visible_goals:['',...ids],...span,roster:!!l.zoom,boards:true})
  const survey=useQuery({kind:'overview'})
  const network=page??range??all
  return <Observer.Provider value={{...obs,network,survey,all:range??all}}>
    <Toolbar/>
    <NetworkPage/>
    <Contents/>
    <StatusBar/>
  </Observer.Provider>
}
