import { Fragment,useEffect,useLayoutEffect,useRef,useState,type ReactNode } from 'react'
import type { EdgeDetail,GroupDetail,NetGroup } from '../monitor-api'
import { Icon } from './icons'
import { jumpColor, color,memberColor,Grow,Head,List,Row,Section,Tile } from './kit'
import { memberSuffix,stamp } from './common'
import { stageName } from './activity'
import { plainLine } from './body'
import { Details } from './cards'
import { problemName } from './improvement'
import { effortLabel, groupCount, taskProgress } from './canvas'
import { goalColor, clientName } from './marks'
import { goalName,groupName,isReleased,isPast,useObserver,useQuery } from './observation'
import { groupHue, Badge,BoardRow,Discuss,edgeId,EventLink,goalHue,iconOf,LinkRow,look,OpenWork,roleOf,stateOf,TaskLink,TaskRow } from './net-parts'
import { Changes } from './timeline'
import { Outcomes } from './versions'

function Fields({rows}:{rows:[string,ReactNode][]}){
  return <div className="kv def">{rows.map(([k,v])=><Fragment key={k}><span>{k}</span><span>{v||'未登记'}</span></Fragment>)}</div>
}
function GroupRow({group:g,i}:{group:NetGroup;i:number}){
  const {go}=useObserver()
  const [icon,c]=look(g)
  return <Row targetColor={c} label={g.name} title={g.name+' · '+g.id} icon={icon} c={c}
    sub={[g.kind==='service'?'服务群':g.id==='core'?'核心群':'工作群',g.task_count+' 项任务'].join(' · ')}
    badge={<Badge state={stateOf(g)}/>} onClick={()=>go({page:'groups',label:g.name,group_id:g.id,goal_id:g.goal_id||undefined})}/>
}
function GroupList(){
  const {location:l,span,network:n,go}=useObserver()
  const data=useQuery({kind:'network',goal_id:l.goal_id,...span})
  const groups=data?.groups??[]
  const edges=data?.edges??[]
  const goal=n.goals.find(g=>g.id===l.goal_id)
  const primary=groups.filter(g=>!isReleased(g)),past=groups.filter(isReleased)
  return <>
    <Head icon="users" title="群与连线" sub={goalName(n,l.goal_id)+' · '+(goal?groupCount(goal):primary.length+' 个群')+' · 已释放 '+past.length}/>
    {n.goals.length>1&&<Section title="按目标查看" right={l.goal_id&&<button className="lk" onClick={()=>go({page:'groups'})}>全部目标</button>}>
      <List rows={n.goals} size={4} render={g=><Row targetColor={goalColor(g.id)} key={g.id} label={g.name} icon="frame"
        selected={l.goal_id===g.id} sub={g.status} onClick={()=>go({page:'groups',goal_id:g.id,label:g.name})}/>}/>
    </Section>}
    <Section title={span.to?'所选时段内的群':'当前的群'}><List rows={primary} filter={g=>g.kind==='service'?'服务群':g.id==='core'?'核心群':'工作群'} always
      render={(g,i)=><GroupRow key={g.id} group={g} i={i}/>}/></Section>
    {!!past.length&&<Section title="已释放的群" count={past.length}><List rows={past} filter={g=>goalName(n,g.goal_id)}
      render={(g,i)=><GroupRow key={g.id} group={g} i={i}/>}/></Section>}
    <Section title="群间往来" count={edges.length}><List rows={edges} text={e=>[e.source,e.target,groupName(n,e.source),groupName(n,e.target)].join(' ')}
      render={e=><LinkRow key={edgeId(e.source,e.target)} edge={e}/>}/></Section>
    <Changes filter={{goal_id:l.goal_id,category:'组织',group_changes:true}} title="组织变化"/>
  </>
}
function Goal(){
  const {network:n,location:l,span,go}=useObserver()
  const id=l.goal_id!
  const g=n.goals.find(g=>g.id===id)
  const data=useQuery({kind:'mission',goal_id:id})
  const tasks=useQuery({kind:'tasks',goal_id:id,...span,limit:5})
  if(!g)return <p className="hint">未找到这个目标。</p>
  const groups=n.groups.filter(g=>g.goal_id===id)
  const past=isPast(g)
  if(l.far||l.directory==='history'){
    const freed=new Map(data?.released?.map(row=>[row.id,row.bytes]))
    const count=g.group_count+(g.released_count??0)
    return <>
      <Head icon="layers" c={goalHue(g)} title={g.name}
        sub={g.status+' · '+groupCount(g)+' · 已释放 '+(g.released_count??0)+' · '+(g.active_count?g.active_count+' 个在运行':g.released_count===count&&count?'全部已释放':'暂无运行中的群')}/>
      <Section title={g.released_count?"群（含已释放）":"群"} count={count}>
        <List incremental rows={groups} filter={stateOf} placeholder="查找群" empty={count?'正在读取':'暂无群'} render={v=>{
          const bytes=freed.get(v.id)
          return <Row targetColor={look(v)[1]} key={v.id} icon="layers" c="#8a9bb5" label={v.name} title={v.id}
            sub={stateOf(v)+(bytes!=null?' · 回收 '+(bytes<1048576?bytes+' 字节':+(bytes/1048576).toFixed(2)+' MB'):'')}
            onClick={()=>go({page:'groups',group_id:v.id,goal_id:id,label:v.name,directory:l.directory?'goal':undefined})}/>
        }}/>
      </Section>
      <div className="acts">{!past&&<button {...jumpColor(goalColor(id))} className="btn" onClick={()=>go({page:'goal',goal_id:id,far:false,zoom:id})}>在团队中查看</button>}
        <OpenWork goal={id} card>在工作区查看目标</OpenWork></div>
    </>
  }
  const zoom=l.zoom===id
  const drill=()=>go({page:'goal',goal_id:id,far:false,zoom:zoom?undefined:id})
  return <>
    <Head icon={id==='e0-self'?'e0':'frame'} c={goalHue(g)} title={g.name}
      sub={[id==='e0-self'?'预设目标':'目标',g.goal_rev?'v'+g.goal_rev:'',g.status,groupCount(g)].filter(Boolean).join(' · ')}/>
    {!past&&data&&<Section title="目标版本">
      {data.revisions.length?<List rows={data.revisions} filter={r=>r.withdrawn?'已撤回':r.rev===data.current.goal_rev?'现行':'历史'}
        render={r=><div key={r.rev} className={'row'+(r.withdrawn||r.rev!==data.current.goal_rev?' off':'')}>
          <span className="idf">v{r.rev}</span><Grow label={r.text} wrap sub={[r.withdrawn?'已撤回':r.rev===data.current.goal_rev?'现行':'历史',
            stamp(r.created_at),r.member_id].filter(Boolean).join(' · ')}/></div>}/>:<Row wrap label={data.current.goal} sub={stamp(data.current.created_at)}/>}
      {data.current.progress&&<p className="hint">{taskProgress(data.current.progress)}</p>}
      <Row icon="route" label={'协调者 '+data.current.coordinator} onClick={()=>go({page:'member',member_id:data.current.coordinator,group_id:'core',goal_id:id})}/>
    </Section>}
    <Section title="群" count={groups.length}>
      <List rows={groups} filter={stateOf} placeholder="查找群" render={(g,i)=><GroupRow key={g.id} group={g} i={i}/>}/>
      {past&&<p className="hint">会话释放后，仍可查看工作记录、消息和核对结果。</p>}
    </Section>
    <Section title="消息板"><BoardRow goal={g} full/></Section>
    <Section title="来龙去脉" right={<button className="lk" onClick={()=>go({page:'tasks',goal_id:id})}>全部 {tasks?.total}</button>}>
      {tasks?.tasks.map(t=><TaskRow key={t.id} task={t}/>)}{!tasks?.tasks.length&&<small>当前范围内暂无任务</small>}
    </Section>
    <Section title="成果"><Outcomes goal={id}/></Section>
    <Changes filter={{goal_id:id}}/>
    <div className="acts"><button className="ghost" onClick={drill}>{zoom?'回到全部':'放大查看'}</button>
      <Discuss goal={id} ids={[id]}/><OpenWork goal={id} card>在工作区查看目标</OpenWork></div>
  </>
}
function SignalReport(){
  const {survey,go}=useObserver()
  const stats=survey?.stats
  const data=survey?.improvement
  return <>
    <Section title="累计"><div className="trio quad">{([['信号',stats?.received],['去重后',stats?.clusters],
      ['立项',stats?.opened],['拒收',stats?.rejected]] as const).map(([k,v])=><div key={k}><small>{k}</small><b>{v??'—'}</b></div>)}</div>
      {!!survey?.rejections?.length&&<p className="gap"><Icon name="warn" size={13}/><span>{
        survey.rejections.map(r=>({raw_material:'信号里夹带了原始材料',invalid_format:'不符合固定格式',unverified:'来源没有通过核对',unknown:'原因未记录'}[r.category]+' '+r.total+' 次')).join('，')
        }。被拒的内容不进入服务群。</span></p>}</Section>
    <Section title="归类" count={data?.problems.length}>
      <List rows={data?.problems??[]} filter={p=>stageName(p.state)} empty="尚未归类"
        render={p=><div key={p.id}><Row label={problemName(p.code)+' · '+plainLine(p.reproduce)} sub={stageName(p.state)}
          badge={<span className="pct">{p.frequency}</span>} onClick={()=>{
            const run=data?.runs.find(r=>r.issue===p.id)
            if(run)go({page:'versions',build:run.id})
            else go({page:'goal',goal_id:'e0-self'})
          }}/><Details values={{问题编号:p.id}}/></div>}/>
    </Section>
    <Section title="最近收到的信号"><List rows={data?.signals??[]} size={4} filter={s=>problemName(s.code)}
      render={s=><div key={s.id}><Row wrap label={problemName(s.code)+' · '+plainLine(s.reproduce)}
        sub={'指标 '+s.metric+' · '+stamp(s.created_at)} badge={<EventLink id={s.receipt}>查看回执</EventLink>}/>
        <Details values={{信号:s.id,类型:s.code,回执:s.receipt}}/></div>}/></Section>
  </>
}


function Release({data}:{data:GroupDetail}){
  const get=(kind:string)=>data.phases?.find(t=>t.kind==='group.'+kind)
  const verified=get('released')
  const steps=[['交付',get('delivered')],['留存',get('retained')],['释放',get('cleanup_started')],['核对',verified]] as const
  const dirs=verified?.directories
  const bytes=verified?.bytes
  const details:[string,ReactNode][]=[]
  if(Array.isArray(dirs))details.push(['删除',dirs.length?<details><summary>{dirs.length} 个目录</summary>
    {dirs.map(d=><div className="mono" key={d}>{d}</div>)}</details>:'没有待删除目录'])
  if(bytes!=null)details.push(['回收空间',bytes>=1048576?(bytes/1048576).toFixed(2)+' MB':bytes.toLocaleString('zh-CN')+' 字节'])
  if(verified)details.push(['核对',verified.verified?'成员会话已清除、接手登记已撤销'+
    (verified.remaining!=null?' · 剩余跟踪进程 '+verified.remaining:''):'未核对'])
  return <Section title="释放记录" id="rel">
    <div className="steps4 two">{steps.map(([title,row])=>
      <div className={row?'on':''} key={title}><b>{title}</b>{row?<EventLink id={row.id}>{stamp(row.at)}</EventLink>:'未观察'}</div>)}</div>
    {!!details.length&&<Fields rows={details}/>}
  </Section>
}
function Group(){
  const {network:n,profile,location:l,go,open,survey,span}=useObserver()
  const id=l.group_id!
  const data=useQuery({kind:'group',group_id:id,limit:30,...span})
  const tasks=useQuery({kind:'tasks',group_id:id,goal_id:l.goal_id,...span,limit:4})
  const inRange=n.groups.find(g=>g.id===id)
  const g=data?.group&&inRange?{...data.group,task_count:inRange.task_count,done:inRange.done,status:inRange.status}:data?.group??inRange
  if(!g||!data)return <p className="hint">正在读取群定义</p>
  const core=id==='core',service=g.kind==='service',past=isReleased(g)
  const goal=g.goal_id||l.goal_id||''
  const members=g.members??[]
  const [icon,c]=look(g)
  const network=n.edges.filter(e=>e.source===id||e.target===id)
  const session=(m:string)=>data.sessions?.filter(s=>s.member_id===m)
  const model=core?survey?.stats:data.model
  const permission=(v?:number)=>v==null?'未登记':v?'开':'关'
  const creator=g.creator||data.creator
  const creatorName=creator==='core'?'核心群':n.groups.find(t=>t.id===creator)?.name
  const identity=[creator==='human'?'由'+profile.name+'设立':creatorName?'由'+creatorName+'创建':'',
    data.created_at&&stamp(data.created_at)].filter(Boolean).join(' · ')
  const scope=service?'不属于任何目标':core?'唯一与'+profile.name+'直接沟通':goalName(n,goal)
  const flags=members.map(m=>roleOf(m.role)+' '+memberSuffix(id,m.id)).join('、')
  const category=core?'核心群':service?'服务群':'工作群'
  const pct=g.task_count&&g.done!=null?Math.round(g.done/g.task_count*100):undefined
  return <>
    <Head icon={icon} c={c} solid={core} title={g.name} sub={core?scope+' · '+members.length+' 名成员 · '+(data.sessions?.length??'未知')+' 个会话':<>
      {service?category:<button {...jumpColor(goalColor(goal))} className="lk" onClick={()=>go({page:'goal',goal_id:goal})}>{scope}</button>}
      {' · '+(service?scope:category)+' · '+(data.temporary?'临时':'长期')+' · '+stateOf(g)}</>}/>
    {!past&&!core&&!service&&<Section title={span.to?'所选时段内的任务':'当前任务'}>
      {tasks?.tasks[0]?<TaskRow task={tasks.tasks[0]}/>:<small>当前范围没有任务</small>}
      {pct!=null&&<><div className="bar" style={{color:c}}><i style={{width:pct+'%'}}/></div><small>任务完成 {pct}% · {stateOf(g)}</small></>}
    </Section>}
    {past&&<>
      {(data.mission||data.lifecycle?.reason)&&<Section title="工作与交付">
        {data.mission&&<p>{data.mission}</p>}{data.lifecycle?.reason&&<p>{data.lifecycle.reason}</p>}</Section>}
      <Release data={data}/>
    </>}
    <Section title="群定义" id="def">
      <Fields rows={[
        ['身份',identity],['类型',category+' · '+(data.temporary?'完成使命后释放':'长期存在')],
        [past?'完成条件':'期限与使命',past?data.condition:[data.mission,data.condition?'完成条件为'+data.condition:'',data.lifecycle?.reason].filter(Boolean).join(' · ')],
        ['成员',flags],
        [service?'输入':'操作',service?'问题类型、相关记录、影响次数和复现步骤':past?'已结束':core?'与'+profile.name+'对话、分管目标、安排工作、检查与交付':'群内协作、提交成果、按授权使用工具'],
        ['工具和权限',core?'按目标授权和成员角色核对':service?'只收限定信号，不读取目标原始材料':
          '可联网 · 按群授权写入目录'],
        ['工作环境',data.workspace?g.name+(past&&getVerified(data)?' · 已删除':''):service?'隔离服务环境':'未登记'],
        ['记忆和消息板',service?'读不到任何目标的资料、记忆和消息板':core?'按当前目标分别读取':
          scope+' · 读取'+permission(data.board_read)+' · 发布'+permission(data.board_write)],
        ['状态',past?'已释放':span.to?'未知':data.status==='paused'?'暂停':stateOf(g)],
      ]}/>
      <Details values={{群编号:g.id,工作环境:data.workspace,创建群编号:creator?.startsWith('G-')?creator:undefined}}/>
    </Section>
    {id==='problems'&&<SignalReport/>}
    <Section title={core?'成员与会话':'成员'} count={members.length}>
      <List rows={members} size={past?2:8} filter={m=>roleOf(m.role)} render={m=>
        <Row targetColor={memberColor(m.role,m.id)} key={m.id} icon={iconOf(m.role)} c={memberColor(m.role,m.id)} label={roleOf(m.role)+' '+memberSuffix(id,m.id)}
          title={m.name+' · '+m.id} sub={[m.target?'检查 '+memberSuffix(id,m.target):'',past&&getVerified(data)?'已清除会话':
            '会话 '+(session(m.id)?.length??'未上报')].filter(Boolean).join(' · ')} badge={<Badge state={span.to?'未知':m.status}/>}
          onClick={()=>go({page:'member',member_id:m.id,group_id:id,goal_id:goal||undefined,label:m.name||m.id})}/>}/>
    </Section>
    {core&&<Section title="定期体检"><List rows={survey?.health??[]} size={3} filter={r=>r.anomalies?'异常':'已抽查'}
      render={r=><Row key={r.message_id} icon="verify" c={color.teal} label={stamp(r.at)+' · '+(r.checker||'e0 抽查')}
        sub={[goalName(n,r.goal_id),r.response_ms!=null?r.response_ms+' ms':'响应未知',r.anomalies?.split(',').map(problemName).join('、')].filter(Boolean).join(' · ')}
        onClick={()=>go({page:'log',goal_id:r.goal_id,search:r.message_id})}/>}/></Section>}
    {!!network.length&&<Section title="群间往来"><List rows={network} render={e=><LinkRow key={edgeId(e.source,e.target)} edge={e}/>}/></Section>}
    {model&&<Section title="客户端与模型"><Fields rows={[['客户端',clientName(model.provider)],
      ['模型',<button className="lk mono" onClick={()=>open('usage')}>{model.model||'自动选型'}</button>],['思考深度',effortLabel(model.effort)]]}/>
      <small>{core?'核心群默认设置，实际请求以运行记录为准':'最近任务的请求设置'}</small></Section>}
    <Section title="来龙去脉" count={tasks?.total} right={<button className="lk" onClick={()=>go({page:'tasks',goal_id:l.goal_id,group_id:id})}>全部任务</button>}>
      {tasks?.tasks.map(t=><TaskRow key={t.id} task={t}/>)}
    </Section>
    {g.merged_into&&<Row targetColor={groupHue(n,g.merged_into)} label={'已并入 '+groupName(n,g.merged_into)} onClick={()=>go({page:'groups',group_id:g.merged_into,goal_id:goal})}/>}
    <Changes filter={{group_id:id}}/>
    <div className="acts"><Discuss goal={goal} ids={[id]}/><OpenWork goal={goal}/></div>
  </>
}
const getVerified=(data:GroupDetail)=>data.phases?.some(t=>!!t.verified)


function Member(){
  const {network,location:l,span,go}=useObserver()
  const id=l.member_id!,group=l.group_id||'core'
  const data=useQuery({kind:'group',group_id:group,...span})
  const tasks=useQuery({kind:'tasks',member_id:id,...span,limit:5})
  const member=data?.group?.members?.find(m=>m.id===id)
  const sessions=data?.sessions?.filter(s=>s.member_id===id)??[]
  const goals=network.goals.filter(g=>g.coordinator===id)
  return <>
    <Head c={member&&memberColor(member.role,id)} icon={member?iconOf(member.role):'user'} title={(member?roleOf(member.role)+' ':'')+memberSuffix(group,id)}
      sub={<><button {...jumpColor(groupHue(network,group))} className="lk" onClick={()=>go({page:'groups',group_id:group,goal_id:l.goal_id})}>{data?.group?.name||groupName(network,group)}</button>
        {' · '+(span.to?'所选时段的状态未知':member?.status||'未登记')}</>}/>
    <Section title="身份"><Fields rows={[['编号',id],['名称',member?.name],['检查对象',member?.target||'无']]}/></Section>
    {!!goals.length&&<Section title="分管目标"><List rows={goals} render={g=>
      <Row targetColor={goalColor(g.id)} key={g.id} label={g.name} icon="frame" sub={g.status} onClick={()=>go({page:'goal',goal_id:g.id})}/>}/></Section>}
    <Section title="会话" count={sessions.length}><List rows={sessions} text={s=>[s.provider,s.goal_id,goalName(network,s.goal_id)].join(' ')}
      render={s=><Row targetColor={s.goal_id&&goalColor(s.goal_id)} key={s.provider+':'+s.goal_id} label={s.goal_id?goalName(network,s.goal_id):group==='core'?'总对话':'本群会话'}
        icon="chat" sub={[s.provider,stamp(s.updated_at),s.compact?'有压缩记录':''].filter(Boolean).join(' · ')}
        onClick={s.goal_id?()=>go({page:'goal',goal_id:s.goal_id}):undefined}/>}/></Section>
    <Section title="任务" count={tasks?.total} right={<button className="lk" onClick={()=>go({page:'tasks',member_id:id})}>全部</button>}>
      {tasks?.tasks.map(t=><TaskRow key={t.id} task={t}/>)}
    </Section>
    <Changes filter={{member_id:id}}/><div className="acts"><Discuss goal={l.goal_id} ids={[id]}/><OpenWork goal={l.goal_id}/></div>
  </>
}
function Messages(){
  const {location:l,network,profile,period,go,report,span,disconnected}=useObserver()
  const {source:a,target:b,goal_id}=l
  const human=a==='human'||b==='human'
  const params={source:a,target:b,goal_id,limit:60,...(l.message_id?{}:span)}
  const data=useQuery({kind:'edge',...params})
  const [past,set]=useState<EdgeDetail>()
  const [selected,select]=useState(l.message_id)
  const [busy,wait]=useState(false)
  const rows=[...new Map([...(past?.messages??[]),...(data?.messages??[])].map(m=>[m.id,m])).values()].sort((a,b)=>b.seq-a.seq)
  const more=past?.has_more??data?.has_more
  const name=(k?:string)=>k==='human'?profile.name:groupName(network,k)
  const title=name(a)+' ⇄ '+name(b)
  const active=rows.find(m=>m.id===selected)??rows[0]
  const [reset,redraw]=useState(0)
  const current=useRef<HTMLDivElement>(null)
  useLayoutEffect(()=>{if(reset)current.current?.scrollIntoView({block:'center'})},[reset])
  const locate=async(id?:string)=>{
    let messages=rows
    wait(true)
    try{
      if(!id||!messages.some(r=>r.id===id)){
        while(more&&messages.length){
          const before=messages.at(-1)!.seq
          const page=await window.monitor.query({kind:'edge',...params,before})
          if(page.dataset!==data?.dataset||page.messages.some(m=>m.seq>=before))return
          messages=messages.concat(page.messages)
          set({...page,messages})
          if(!id||!page.has_more||!page.messages.length||page.messages.some(m=>m.id===id))break
        }
      }
      if(id){
        if(!messages.some(m=>m.id===id))throw new Error('当前范围内找不到原消息')
        select(id);redraw(v=>v+1)
      }
    }catch(e){report(e)}finally{wait(false)}
  }
  useEffect(()=>{if(data&&l.message_id&&!busy)void locate(l.message_id)},[!!data,l.message_id])
  const post=(id:string,goal:string)=>go({page:'board',goal_id:goal,post_id:id})
  return <>
    <Head icon={human?'chat':'swap'} c={human?color.ink:'#5f84c4'} title={title}
      sub={(data?.total??'—')+' 条消息 · '+(l.message_id?'全部':period.label)+(!more&&rows.length?' · 首条 '+stamp(rows.at(-1)!.at):'')}/>
    {human?<><p className="quote" style={{marginTop:12}}>{profile.name}与核心群的对话在工作区里，按目标分开。</p>
      <div className="acts"><OpenWork goal={goal_id}>在工作区打开对话</OpenWork></div></>:null}
    <Section title="往来" count={data?.total}>
      <List key={reset} rows={rows} focus={reset?rows.findIndex(m=>m.id===selected):undefined}
        filter={m=>m.kind} empty={data?'暂无消息':'正在读取'} placeholder="搜索已加载的消息" render={m=>
        <div key={m.id} ref={m.id===selected?current:null} className="edge-record">
          <button className={'row lm'+(m.id===selected?' on':'')} aria-pressed={m.id===selected} title={m.id}
            onClick={()=>select(m.id===selected?undefined:m.id)}>
            <Tile icon={m.source==='core'?'hub':human?'user':'users'} c={m.source==='core'?color.blue:color.teal} size="xs"/>
            <Grow wrap label={m.text||'未保存原文'} sub={[name(m.source),m.kind,stamp(m.at)].join(' · ')}/>
          </button>
          {(selected===m.id||m.post_id||m.reply_to)&&<div className="links">
            {m.reply_to&&<button className="lk" disabled={busy} onClick={()=>m.post_id?post(m.reply_to!,m.goal_id):void locate(m.reply_to!)}>
              <span title={m.reply_to}>{m.post_id?'回复的帖子':'原消息'}</span></button>}
            {m.post_id&&<button className="lk" title={m.post_id} onClick={()=>post(m.post_id!,m.goal_id)}>所在帖子</button>}
            <TaskLink goal={m.goal_id} id={m.task_id}>相关任务</TaskLink><EventLink id={m.event_id}>查看事件</EventLink>
            {!!m.references?.length&&<span className="idf" title={m.references.join('\n')}>引用 {m.references.length} 项</span>}
            {human&&<OpenWork goal={m.goal_id} message={m.id}/>}
          </div>}
        </div>}/>
      {more&&<button className="more2" disabled={busy||!!disconnected} onClick={()=>locate()}>查看更早的消息 · 已载入 {rows.length} / {data?.total}</button>}
    </Section>
    <div className="acts">{active&&<Discuss goal={active.goal_id} ids={[active.post_id||active.id]}/>}
      {[a,b].map(g=>g&&g!=='human'&&<button {...jumpColor(groupHue(network,g))} className="ghost" key={g}
        onClick={()=>go({page:'groups',group_id:g,goal_id:network.groups.find(k=>k.id===g)?.goal_id||undefined})}>{name(g)}</button>)}</div>
  </>
}
export function Groups(){
  const {location:l,period,profile,go}=useObserver()
  if(l.page==='human')return <>
    <Head icon="user" c={color.ink} title={profile.name} sub="通过核心群沟通"/>
    <div className="acts"><OpenWork>回到核心群</OpenWork><button className="ghost"
      onClick={()=>go({page:'edge',source:'human',target:'core'})}>与核心群的往来</button></div>
    <Changes filter={{member_id:'human'}} title={profile.name+"介入"}/>
  </>
  if(l.page==='goal'&&l.goal_id)return <Goal/>
  if(l.page==='member'&&l.member_id)return <Member/>
  if(l.source&&l.target)return <Messages key={period.label+period.to}/>
  return l.group_id?<Group/>:<GroupList/>
}
