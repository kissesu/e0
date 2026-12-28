import type { NetGroup,NetGoal } from '../monitor-api'
import { Icon } from './icons'
import { color,Head,List,Row,Section,Tile,vars } from './kit'
import { Face } from './profile'
import { clientName } from './marks'
import { effortLabel } from './canvas'
import { isPast,isReleased,short,useObserver,useQuery,type Location } from './observation'
import { board,boardId,BoardRow,columns,edgeId,goalHue,iconOf,LinkRow,look,roleOf,stateOf,TaskRow } from './net-parts'
import { Scene,type Frame,type Link,type NodeCard } from './scene'
import { Far } from './far'
import { Integrity } from './timeline'
import { Outcomes } from './versions'

function Core({group}:{group:NetGroup}){
  const {go,survey,network,profile}=useObserver()
  const roster=(group.members??[]).filter(m=>m.status!=='已停用')
  const active=roster.filter(m=>m.status==='工作中').length
  const owners=roster.filter(m=>m.role==='co')
  const model=survey?.stats
  return <>
    <div className="nh" title={group.task_count+' 项任务'}><Tile icon="hub" solid/><div className="tt">
      <div className="tl"><b>核心群</b><span className={'st '+(group.status==='未知'?'wait':'live')}>{group.status==='未知'?'未知':active?active+' 人在工作':'待命'}</span></div>
      <small>唯一与{profile.name}直接沟通 · {group.member_count} 名成员{model?' · '+model.session_count+' 个会话':''}</small>
    </div></div>
    <div className="roster">{roster.slice(0,12).map(m=><button key={m.id} className={'mt '+(group.status==='未知'?'wt':m.status==='工作中'?'on':m.status==='已暂停'?'wt':'')}
      data-hint={group.status==='未知'?'所选时段的状态未知':m.status} data-label={roleOf(m.role)+' '+m.id}
      onClick={()=>go({page:'member',member_id:m.id,group_id:'core',label:m.name||m.id})}><Icon name={iconOf(m.role)} size={13}/>
      {roleOf(m.role).slice(0,2)}{m.role==='ch'||m.role==='co'&&owners.length>1?' '+m.id.split('-').at(-1):''}</button>)}
      {roster.length>12&&<span className="mt">+{roster.length-12}</span>}</div>
    <div className="cline"><Icon name="route" size={13}/>
      <span>{owners.length===1?'协调者 '+owners[0].id:owners.length+' 名协调者'} 分管 {network.goals.filter(g=>!isPast(g)).length} 个目标</span>
      {model&&<><span>·</span><span>{clientName(model.provider)} · {model.model||'自动选型'} · {effortLabel(model.effort)}</span></>}
    </div>
  </>
}
function WorkNode({group:g,index}:{group:NetGroup;index:number}){
  const {go,survey}=useObserver()
  const [icon,c]=look(g)
  const pct=g.task_count&&g.done!=null?Math.round(g.done*100/g.task_count):null
  const active=g.status==='协作中',service=g.kind==='service',past=isReleased(g)
  const sub=service?'汇总各处的问题，不读取目标资料':g.task_count?'已完成 '+(g.done??'未知')+' / '+g.task_count+' 项任务':'暂无任务'
  return <>
    <div className="nh"><Tile icon={icon} c={c}/><div className="tt"><div className="tl"><b title={g.name}>{g.name}</b>
      <span className={'st'+(active?'':' wait')}>{service?'服务群':active&&pct!=null?pct+'%':stateOf(g)}</span></div><small>{sub}</small></div></div>
    {service?<div className="nf">{survey?<><span>今日 {survey.stats.today} 条信号</span><span>·</span>
      <span>立项 {survey.stats.opened}</span><span>·</span><span>拒收 {survey.stats.rejected}</span></>:'正在读取'}</div>:
      past?<div className="nf">交付 → 留存 → 释放 → 核对</div>:<>
        <div className={'pb'+(active?' run':'')} title="已完成任务占比"><i style={{width:(pct??0)+'%'}}/></div>
        <div className="nf"><span>{g.member_count} 名成员</span><span>·</span><span>{g.temporary?'临时':'长期'}</span>
          <span className="sp"/><span>{active?'协作中':''}</span></div>
        <div className="more"><div><div className="mrow one">{g.members?.map(m=>
          <button className="tag" key={m.id} data-label={roleOf(m.role)+' '+m.id} data-hint={g.status==='未知'?'所选时段的状态未知':m.status}
            onClick={()=>go({page:'member',group_id:g.id,member_id:m.id,goal_id:g.goal_id,label:m.name||short(m.id)})}>
            <Icon name={iconOf(m.role)} size={12}/>{m.id.startsWith(g.id+'-')?m.id.slice(g.id.length+1):short(m.id)}</button>)}</div></div></div>
      </>}
  </>
}
function BoardNode({goal:g}:{goal:NetGoal}){
  const {network}=useObserver()
  const s=board(network,g.id)
  return <>
    <div className="nh"><Tile icon="board" c="#e39a2d"/><div className="tt"><div className="tl">
      <b>消息板</b><span className="st">{s.posts?s.posts+' 帖':'空'}</span></div><small>本目标的群可读写</small></div></div>
    {!!s.posts&&<div className="bk4">{columns.map(([k,t,c])=><span key={k} style={vars({'--c':c})}><b>{s[k]}</b>{t}</span>)}</div>}
  </>
}
export function NetworkPage(){
  const {network:n,location:l,go,pick,period,profile}=useObserver()
  if(l.far)return <Far/>
  const goals=n.goals.filter(g=>!isPast(g)||g.id===l.goal_id||g.id===l.zoom)
  const visible=goals.slice(0,12)
  const focus=goals.find(g=>g.id===(l.zoom||l.goal_id))
  if(focus&&!visible.includes(focus))visible.splice(-1,1,focus)
  const tasks=(g:NetGoal)=>n.groups.filter(t=>t.goal_id===g.id)
  const services=n.groups.filter(g=>g.kind==='service')
  const core=n.groups.find(g=>g.id==='core')
  const side=visible.length>=3?visible.filter(g=>g.id!=='e0-self'&&tasks(g).length<=1)
    .sort((a,b)=>board(n,a.id).posts-board(n,b.id).posts||Number(isReleased(tasks(a)[0]))-Number(isReleased(tasks(b)[0])))[0]:undefined
  const frames:Frame[]=[],nodes:NodeCard[]=[],links:Link[]=[]
  const selected=l.page==='human'?'human':l.page==='edge'?edgeId(l.source??'',l.target??''):l.page==='board'?boardId(l.goal_id??''):
    l.page==='groups'||l.page==='member'?l.group_id:l.page==='network'?undefined:l.group_id??l.goal_id
  const related=new Set<string>(selected?[selected]:[])
  const reset=()=>pick({page:'network'})
  const far=(id?:string)=>go({page:id?'goal':'network',goal_id:id,far:true})
  const addGroup=(g:NetGroup,x:number,y:number,w:number,i:number)=>{
    const show=()=>go({page:'groups',group_id:g.id,goal_id:g.goal_id||undefined,label:g.name})
    nodes.push({id:g.id,cls:'grp'+(isReleased(g)?' past':''),x,y,w,c:look(g)[1],name:g.name,hint:stateOf(g),pick:show,
      zoom:g.goal_id?()=>go({page:'groups',group_id:g.id,goal_id:g.goal_id,zoom:g.goal_id}):undefined,
      content:<WorkNode group={g} index={i}/>})
  }
  nodes.push({id:'human',cls:'me',button:true,center:true,x:530,y:6,c:color.ink,name:profile.name,
    pick:()=>go({page:'human',label:profile.name}),content:<><Face profile={profile}/><b>{profile.name}</b></>})
  if(core)nodes.push({id:'core',cls:'core',x:300,y:74,w:460,c:color.blue,name:'核心群',
    pick:()=>go({page:'groups',group_id:'core',label:'核心群'}),content:<Core group={core}/>})
  services.forEach((g,i)=>addGroup(g,800,88+i*110,240,i))
  let nextY=Math.max(330,100+services.length*110+48)
  const bottom=visible.filter(g=>g!==side).sort((a,b)=>Number(a.id==='e0-self')-Number(b.id==='e0-self'))
  let last=0
  function frame(g:NetGoal,x:number,y:number,w:number,small:boolean){
    const items=tasks(g),current=items.filter(g=>!isReleased(g)),past=items.filter(isReleased)
    const show=()=>go({page:'goal',goal_id:g.id,label:g.name})
    const zoom=()=>go({page:'goal',goal_id:g.id,zoom:g.id,label:g.name,far:false})
    const c=goalHue(g)
    const chosen=current.slice(0,8)
    if(past.length===1&&(!small||!current.length))chosen.push(past[0])
    const focused=items.filter(t=>t.id===l.group_id||t.id===l.source||t.id===l.target)
    for(const group of focused)if(!chosen.includes(group)){
      if(chosen.length>=(small?1:8))chosen.splice(chosen.findLastIndex(g=>!focused.includes(g)),1)
      chosen.push(group)
    }
    const overflow=items.filter(k=>!chosen.includes(k))
    const cols=small?1:2
    const split=Math.max(0,Math.ceil(Math.max(0,chosen.length-1)/cols))
    const full=chosen.length%cols===0
    const rowHeight=170
    const boardY=small?y+(chosen.length?192:74):y+56+split*rowHeight
    const boardW=small||!full?204:w-40
    // 末行只有一张群卡时，它与消息板共用一行。留出二者中较高的一格。
    const bh=Math.max(!small&&!full?rowHeight:0,board(n,g.id).posts?(boardW===204?186:126):74)
    const h=Math.max(small?262:404,boardY-y+bh+(overflow.length?74:0))
    frames.push({id:g.id,x,y,w,h,c,cls:g.id==='e0-self'?'preset':'',name:g.name,pick:show,zoom,
      content:<><Tile size="sm" icon={g.id==='e0-self'?'e0':'frame'} c={c}/><b title={g.name}>{g.name}</b>
        <small>{g.id==='e0-self'?'预设目标 · ':''}{g.status}{g.goal_rev?' · v'+g.goal_rev:''}</small></>})
    for(const [i,t] of chosen.entries())addGroup(t,x+20+i%cols*(w-244),y+(small?36:56)+Math.floor(i/cols)*rowHeight,204,small?2:i)
    nodes.push({id:boardId(g.id),cls:'board'+(boardW>204?' wide':''),x:x+(full||small?20:w-224),y:boardY,w:boardW,
      name:g.name+'消息板',c:'#e39a2d',pick:()=>go({page:'board',goal_id:g.id}),
      zoom:()=>go({page:'board',goal_id:g.id,panel:true}),content:<BoardNode goal={g}/>})
    if(overflow.length){
      const key=overflow.some(t=>!isReleased(t))?'其他群':'已释放的群'
      nodes.push({id:'more:'+g.id,cls:'grp past slim',x:x+20,y:boardY+bh-10,w:w-40,c:color.gray,name:key,pick:()=>far(g.id),
        content:<div className="nh"><Tile icon="layers" c="#8a9bb5" size="sm"/><div className="tt"><div className="tl"><b>{key} · {overflow.length} 个</b>
          <span className="st wait">远景</span></div><small>查看这个目标的全部群与释放记录</small></div></div>})
    }
    if(selected===g.id){related.add('core');related.add(boardId(g.id));chosen.forEach(t=>related.add(t.id))}
    if(selected===boardId(g.id)||chosen.some(t=>selected===t.id))related.add(g.id)
    if(selected===boardId(g.id))chosen.forEach(t=>related.add(t.id))
    return h
  }
  if(side)nextY=Math.max(nextY,68+frame(side,20,40,244,true))
  for(let i=0;i<bottom.length;i+=2){
    const solo=bottom.length===1
    const height=frame(bottom[i],solo?282:20,nextY,496,false)
    const other=bottom[i+1]?frame(bottom[i+1],532,nextY,508,false):0
    last=nextY+Math.max(height,other);nextY=last+36
  }
  const byId=new Map(nodes.map(t=>[t.id,t]))
  const seen=new Set<string>()
  function link(a:string,b:string,count?:number,boardGoal?:string){
    const id=edgeId(a,b)
    if(seen.has(id)||!byId.has(a)||!byId.has(b))return
    seen.add(id)
    let u=byId.get(a)!,v=byId.get(b)!
    const horizontal=Math.abs(u.y-v.y)<55
    if(!horizontal&&u.y>v.y)[u,v]=[v,u]
    const source=n.groups.find(g=>(g.id===a||g.id===b)&&g.id!=='core'&&g.goal_id)
    const goal=boardGoal||source?.goal_id||n.groups.find(g=>g.id===b)?.goal_id||undefined
    const title=boardGoal?byId.get(a)!.name+' · 消息板':u.name+' ⇄ '+v.name
    const released=[a,b].some(id=>isReleased(n.groups.find(g=>g.id===id)))
    const detail:Location=boardGoal?{page:'board',group_id:a,goal_id:goal,label:title}:
      {page:'edge',goal_id:goal,source:a,target:b,label:title}
    links.push({a:u.id,b:v.id,id,kind:horizontal?'h':'v',name:title,count:count||undefined,
      hint:[(count??0)+(boardGoal?' 次发帖与接手':' 条消息'),period.label].join(' · '),
      dash:!count||released,active:!!count&&!!selected&&[id,a,b].includes(selected)&&!released,
      pa:horizontal?.4:u.id==='core'?Math.max(.06,Math.min(.94,(v.x+102-300)/460)):boardGoal&&u.x<v.x?.92:undefined,
      pb:horizontal?.4:boardGoal&&u.x<v.x?.12:undefined,pick:()=>go(detail)})
    if(selected===id||selected===a||selected===b){related.add(a);related.add(b)}
  }
  n.edges.forEach(e=>link(e.source,e.target,e.count))
  link('human','core')
  for(const g of n.groups){
    if(g.id==='core'||!byId.has(g.id))continue
    if(!isReleased(g))link(byId.has(g.creator??'')?g.creator!:'core',g.id)
    if(g.goal_id){
      const hits=n.activities?.find(x=>x.group_id===g.id&&x.goal_id===g.goal_id)
      if(hits||!isReleased(g))link(g.id,boardId(g.goal_id),hits?.count,g.goal_id)
    }
  }
  const height=Math.max(last+6,740)
  if(l.page==='edge'){if(l.source)related.add(l.source);if(l.target)related.add(l.target)}
  return <Scene w={1060} h={height+12} view={{x:10,y:0,w:1040,h:Math.min(height,1100)}} nodes={nodes} frames={frames}
    links={links} zoom={l.zoom} selected={selected} related={related} clear={reset} far={()=>l.page==='edge'?go({...l,far:true}):far()}/>
}


export function Overview(){
  const {network,period,span,go,open,report,head,client,all,location:l}=useObserver()
  const tasks=useQuery({kind:'tasks',...span,limit:3})
  const hot=network.edges.filter(e=>e.source!=='human'&&e.count>0).sort((a,b)=>(b.last_seq??0)-(a.last_seq??0))
  const active=network.goals.filter(g=>!isPast(g))
  const count=all.goals.reduce((n,g)=>n+g.group_count+(l.far?g.released_count??0:0),all.groups.filter(g=>!g.goal_id).length)
  const links=hot.reduce((n,e)=>n+e.count,0)
  return <>
    <Head icon="net" solid title="协作网络" sub={period.label+' · '+active.length+' 个目标在推进 · '+count.toLocaleString('zh-CN')+
      ' 个群'+(l.far?' · 全部历史':' · '+links+' 条群间消息')}/>
    <Section title="此刻在动" right={<button className="lk" onClick={()=>go({page:'groups'})}>全部群</button>}>
      <List rows={hot} size={4} empty={l.far?'选择目标查看群与连线':'当前范围内还没有群间消息'}
        render={e=><LinkRow key={edgeId(e.source,e.target)} edge={e}/>}/>
      <p className="hint">选中连线可以查看原消息和回复。</p>
    </Section>
    <Section title="消息板"><List rows={l.far?network.goals:active} size={5} empty="还没有目标" filter={g=>g.status}
      render={g=><BoardRow key={g.id} goal={g}/>}/></Section>
    <Section title="来龙去脉" right={<button className="lk" onClick={()=>go({page:'tasks'})}>全部 {tasks?.total}</button>}>
      {tasks?.tasks.map(t=><TaskRow key={t.id} task={t}/>)}
      {!tasks?.tasks.length&&<small>{tasks?'当前范围内暂无任务':'正在读取'}</small>}
    </Section>
    <Section title="成果与能力"><Outcomes/></Section>
    <Section title="资源与研究">
      <Row icon="chart" label="按原任务汇总" sub={(tasks?tasks.total+' 项任务 · ':'')+'监控自身开销另列'} onClick={()=>open('resources')}/>
      <Row icon="flask" c="#5f6f88" label="研究区" sub="查看已公布的研究" badge={<Icon name="ext" size={13}/>}
        onClick={()=>window.monitor.openResearch().catch(report)}/>
    </Section>
    <Section title="记录的一致性" right={<button className="lk" onClick={()=>go({page:'log'})}>变更与监控标注</button>}>
      <Integrity filter={span}/><p className="hint">摘要一致只说明所核对的记录一致。</p>
    </Section>
    <Section title="监控本身">
      <div className="kv"><span>读取</span><span>观测不会打扰团队工作</span>
        <span>窗口开销</span><span>CPU {client?.cpu!=null?client.cpu.toFixed(1)+'%':'未上报'} · 内存 {client?.memory!=null?Math.round(client.memory/1024)+' MB':'未上报'}</span>
        <span>标注</span><span>{head.note_cursor??0} 条 · 只保存在监控侧</span></div>
      <Row icon="bell" label="通知" sub="到期提醒、确认失败、等待决定" onClick={()=>go({page:'notices'})}/>
    </Section>
  </>
}
