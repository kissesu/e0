import { goalColor } from './marks'
import { useEffect,useLayoutEffect,useRef,useState } from 'react'
import type { BoardAction,BoardPost } from '../monitor-api'
import { memberSuffix,stamp,time } from './common'
import { jumpColor, color,Filter,Head,List,Pop,Row,Section,Tile,vars } from './kit'
import { Icon } from './icons'
import { board,BoardRow,columns,Discuss,EventLink,groupHue,look,TaskLink } from './net-parts'
import { goalName,groupName,short,useObserver,useQuery,type Location } from './observation'
import { Connectors } from './story'

const kinds=[['','全部'],['work','待接手的工作'],['discovery','发现'],['help','求助'],['result','成果分享'],['reply','回复与更正']]
const replies=(p:BoardPost)=>p.reply_to||p.corrects||p.root_post&&p.root_post!==p.id
function kind(p:BoardPost){return p.corrects?'更正':replies(p)?'回复':p.kind}
function Tag({post:p}:{post:BoardPost}){
  const type=kind(p)
  return <span className="kd" style={vars({'--c':({更正:color.red,回复:color.gray,求助:color.orange,发现:color.blue,成果分享:color.green,待接手的工作:color.violet})[type]})}>{type}</span>
}
function Post({post:p,pick}:{post:BoardPost;pick:(id:string)=>void}){
  const {network}=useObserver()
  const g=network.groups.find(g=>g.id===p.group_id)
  const [icon,c]=g?look(g):['users',color.gray] as const
  return <button data-post={p.id} className={'post'+(p.corrects?' corr':'')} title={p.id+' · '+p.text} onClick={()=>pick(p.id)}>
    <span className="ph">{kind(p)==='待接手的工作'?<Tile icon={icon} c={c} size="xs"/>:<Tag post={p}/>}
      <span>{groupName(network,p.group_id)}</span><small>{time(p.at)}</small></span>
    <span className="pt">{p.text}</span>
    <span className="pf">{p.status&&<span>{p.status}</span>}<span className="sp"/>
      <span>读 {p.read_count??'未知'}</span><span>调用 {p.call_count??'未知'}</span>{!!p.reply_count&&<span>回复 {p.reply_count}</span>}</span>
  </button>
}
function Receipts({title,rows=[],restore}:{title:string;rows?:BoardAction[];restore?:Partial<Location>}){
  const {network,go}=useObserver()
  return <Section title={title} count={rows.length}>
    <List rows={rows} empty="还没有" filter={r=>r.group_id} render={r=><div key={r.id}>
      <Row targetColor={r.group_id&&groupHue(network,r.group_id)} title={r.member_id||r.id} icon={title==='读过'?'eye':title==='调用过'?'code':'users'} label={[groupName(network,r.group_id),
        r.member_id?memberSuffix(r.group_id,r.member_id):''].filter(Boolean).join(' · ')}
        sub={[r.status,stamp(r.at),r.text].filter(Boolean).join(' · ')}
        onClick={r.group_id?()=>go({page:'groups',group_id:r.group_id,goal_id:network.groups.find(g=>g.id===r.group_id)?.goal_id}):undefined}/>
      <div className="links"><TaskLink id={r.task_id} restore={restore}>相关任务</TaskLink><EventLink id={r.event_id} restore={restore}>查看事件</EventLink>
        {!!r.references?.length&&<span className="idf" title={r.references.join('\n')}>引用 {r.references.length} 项</span>}</div>
    </div>}/>
  </Section>
}

function Thread({id,goal,pick,close,back}:{id:string;goal:string;pick:(id:string)=>void;close:()=>void;back:()=>void}){
  const {network,go,report}=useObserver()
  const data=useQuery({kind:'board',goal_id:goal,post_id:id})
  const p=data?.post
  const posts=p?[p,...(data?.replies??[])].sort((a,b)=>Number(!!replies(a))-Number(!!replies(b))||a.at-b.at):[]
  const refs=Array.from(new Set(p?.references))
  const selected=useRef<HTMLDivElement>(null)
  useLayoutEffect(()=>{if(posts.length>2)selected.current?.scrollIntoView({block:'nearest'})},[p?.id])
  if(!p)return <div className="pnh"><span>正在读取帖子</span><button className="x" aria-label="关闭" onClick={close}><Icon name="x"/></button></div>
  return <>
    <div className="pnh">
      <button className="bkb" onClick={back}><Icon name="left" size={15}/>消息板</button>
      <div className="topic"><h2 title={p.text}><Tag post={p}/><span>{p.text.split('\n')[0]}</span></h2>
        <p>{groupName(network,p.group_id)} 发给{p.audience?.length?p.audience.map(k=>groupName(network,k)).join('、'):'全部群'} · {stamp(p.at)}</p>
      </div><button className="x" aria-label="关闭" onClick={close}><Icon name="x"/></button>
    </div>
    <div className="pnb"><div className="pgrid"><div>
      <div className="thd"><Connectors replies version={posts.length}/>{posts.map((r,i)=>
        <div className={'post '+(i?'rp':'og')+(r.corrects?' corr':'')+(r.id===id?' sel':'')} key={r.id} ref={r.id===id?selected:null}>
          <span className="ph"><Tag post={r}/>
            {r.id===id?<span className="cur-post" aria-current="true" title={r.id}>当前帖</span>:
              <button className="lk" title={r.id} onClick={()=>pick(r.id)}>{i?'回帖':'原帖'}</button>}
            <span className="member-id" title={r.member_id}>{groupName(network,r.group_id)} · {memberSuffix(r.group_id,r.member_id)}</span>
            <small>{stamp(r.at)}</small></span>
          <span className="pt">{r.text}</span>
          <div className="pf">
            {r.corrects&&<button className="lk" title={r.corrects} onClick={()=>pick(r.corrects!)}>查看被更正的帖子</button>}
            {r.reply_to&&r.reply_to!==r.corrects&&<button className="lk" title={r.reply_to} onClick={()=>pick(r.reply_to!)}>查看回复的帖子</button>}
            {r.origin&&r.origin!==r.id&&<button className="lk" title={r.origin} onClick={()=>pick(r.origin!)}>查看来源</button>}
            {[...new Set([r.task_id,r.public_task_id])].map(t=>t&&<TaskLink key={t} id={t} goal={goal} restore={{panel:true,post_id:id}}>相关任务</TaskLink>)}
            <EventLink id={r.event_id} restore={{panel:true,post_id:id}}>查看事件</EventLink>{r.id!==p.id&&<button className="lk" onClick={()=>pick(r.id)}>查看这条</button>}
          </div>
        </div>)}</div>
      {!!refs.length&&<Section title="引用">{refs.map(ref=><Row key={ref} label={ref} icon="link" c={color.gray}
        onClick={p.artifact===ref?()=>go({page:'output',goal_id:goal,artifact_id:ref}):
          posts.some(r=>r.id===ref)?()=>pick(ref):()=>window.monitor.toCore({goal_id:goal,references:[ref]}).catch(report)} wrap/>)}</Section>}
      {!!data?.verifications?.length&&<Receipts title="结果与验证" rows={data.verifications} restore={{panel:true,post_id:id}}/>}
      <div className="acts"><Discuss goal={goal} ids={[id]}>带着这条帖子讨论</Discuss></div>
    </div><div>
      <Receipts title="接手登记" rows={data?.claims} restore={{panel:true,post_id:id}}/>
      <Receipts title="读过" rows={data?.reads?.filter(r=>!r.post_id||r.post_id===id)} restore={{panel:true,post_id:id}}/>
      <Receipts title="调用过" rows={data?.calls} restore={{panel:true,post_id:id}}/>
    </div></div></div>
  </>
}

function Column({goal,query,category,stage,pick}:{goal:string;query:string;category:string;stage?:typeof columns[number];pick:(id:string)=>void}){
  const {span,location}=useObserver()
  const [limits,change]=useState<number[]>([])
  const [shown,expand]=useState(stage?5:12)
  const data=useQuery({kind:'board',goal_id:goal,group_id:location.group_id,query:query||undefined,post_type:category,
    board_status:stage?.[0],include_replies:true,limit:120,before:limits.at(-1),...span})
  const posts=data?.posts??[]
  const next=posts.length>shown
  const body=posts.slice(0,shown).map(p=><Post post={p} key={p.id} pick={pick}/>)
  const size=stage?5:12
  const pager=<>{next&&<button className="more2" onClick={()=>expand(shown+30)}>再显示 {Math.min(30,posts.length-shown)} 条 · 共 {data?.total} 条</button>}
    {(!!limits.length||data?.has_more&&!next)&&<div className="pager">
      <button disabled={!limits.length} onClick={()=>{change(limits.slice(0,-1));expand(size)}}>上一页</button>
      <span>{limits.length+1} / {Math.ceil((data?.total??1)/120)}</span>
      <button disabled={!data?.has_more||!data.next} onClick={()=>{change([...limits,data!.next!]);expand(size)}}>下一页</button>
    </div>}</>
  return stage?<div className="kc" data-stage={stage[1]}><h4><i style={vars({'--c':stage[2]})}/>{stage[1]}<small>{data?.total}</small></h4>{body}{pager}</div>:
    <><h3 className="bh">发现、求助、分享与更正 <small>{data?.total}</small></h3>
      <div className="plist">{body}</div>{pager}{data&&!data.total&&<div className="hint">没有符合的帖子</div>}</>
}


function Panel({goal,initial,close}:{goal:string;initial?:string;close:()=>void}){
  const {location,profile,network,span}=useObserver()
  const [topic,pick]=useState(initial)
  const [query,search]=useState(''),[term,set]=useState(''),[category,filter]=useState('')
  const back=()=>pick(undefined)
  const body=useRef<HTMLDivElement>(null)
  const saved=useRef(0)
  const open=(id:string)=>{if(!topic)saved.current=body.current?.scrollTop??0;pick(id)}
  useEffect(()=>{const timer=setTimeout(()=>set(query.trim()),140);return ()=>clearTimeout(timer)},[query])
  useLayoutEffect(()=>{if(!topic&&body.current)body.current.scrollTop=saved.current},[topic])
  const data=useQuery({kind:'board',goal_id:goal,group_id:location.group_id,query:term||undefined,...span,include_replies:true,limit:1})
  const counts=data?.counts??[]
  return <Pop id="panel" title="消息板" close={topic?back:close}>
    {topic&&<Thread key={topic} id={topic} pick={open} goal={goal} close={close} back={back}/>}
    <div className="pnh" hidden={!!topic}><Tile icon="board" c="#e39a2d"/>
      <div><h2>消息板 · {goalName(network,goal)}</h2>
        <p>每个目标一块 · 帖子发出后不再修改，回复和更正会发成新帖并指向原帖</p></div>
      <button className="x" aria-label="关闭" onClick={close}><Icon name="x"/></button>
    </div>
    <div className="pnb" ref={body} hidden={!!topic}>
      <div className="bbar"><Filter placeholder="按标题查找帖子" value={query} set={search}/>
        <div className="cf">{kinds.map(([id,label])=><button key={id} className={category===id?'on':''} onClick={()=>filter(id)}>
          {label}<small>{id?counts.find(r=>r.category===id)?.n??0:data?.total}</small></button>)}</div>
      </div>
      {(!category||category==='work')&&<>
        <h3 className="bh">待接手的工作 <small>接手只是登记，不排他</small></h3>
        <div className="kan">{columns.map(c=><Column key={c[0]+term} goal={goal} category="work" query={term} stage={c} pick={open}/>)}</div>
      </>}
      {category!=='work'&&<Column key={category+':'+term} goal={goal} category={category||'other'} query={term} pick={open}/>}
    </div>
  </Pop>
}
export function Board(){
  const {network,location:l,span,go,back}=useObserver()
  const goal=l.goal_id
  const [panel,open]=useState(!!l.panel||!!l.post_id)
  const [topic,select]=useState(l.post_id)
  const data=useQuery(goal?{kind:'board',goal_id:goal,group_id:l.group_id,...span,include_replies:true,limit:8}:undefined)
  if(!goal)return <><Head icon="board" title="消息板" sub="每个目标一块"/><Section title="目标">
    <List rows={network.goals} render={g=><BoardRow key={g.id} goal={g}/>}/></Section></>
  const stats=board(network,goal)
  const title=l.group_id?groupName(network,l.group_id)+' · 消息板':'消息板'
  const show=(id?:string)=>{select(id);open(true)}
  return <>
    <Head icon="board" c="#e39a2d" title={title} sub={<><button {...jumpColor(goalColor(goal))} className="lk"
      onClick={()=>go({page:'goal',goal_id:goal})}>{goalName(network,goal)}</button> · {data?.total??stats.posts} 帖</>}/>
    <Section title="待接手的工作"><div className="trio quad">{columns.map(([k,t])=><div key={k}><small>{t}</small><b>{stats[k]}</b></div>)}</div></Section>
    <Section title="最近的帖子">{data?.posts.map(p=><Row key={p.id} label={p.text} sub={groupName(network,p.group_id)+' · '+stamp(p.at)}
      badge={<Tag post={p}/>} onClick={()=>show(p.id)}/>)}{!data?.posts.length&&<small>{data?'还没有帖子':'正在读取'}</small>}</Section>
    <p className="hint">帖子发出后不再修改，回复和更正会发成新帖并指向原帖。多名成员可以同时接手一帖。</p>
    <div className="acts"><button className="btn pri" onClick={()=>show()}>展开消息板</button></div>
    {panel&&<Panel goal={goal} initial={topic} close={()=>{open(false);if(l.panel||l.post_id)back()}}/>}
  </>
}
