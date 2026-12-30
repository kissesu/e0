import { useLayoutEffect, useRef, useState } from 'react'
import type { ResearchMetrics, ResearchNavigate, ResearchTask, ResearchView } from '../research-api'
import { sum, type Question, type StudySummary, type studyResults } from '../research-summary'
import { stamp } from './common'
import { count, duration } from './experiment'
import { Icon, type IconName } from './icons'
import { color, jumpColor, Row, Tile } from './kit'
import { goalColor } from './marks'

type Results=ReturnType<typeof studyResults>
type Go=(target:ResearchNavigate)=>void
const command=[
  'APP="$HOME/Applications/e0.app/Contents"',
  'DATA="$HOME/Library/Application Support/e0"',
  'ELECTRON_RUN_AS_NODE=1 "$APP/MacOS/e0" --no-warnings \\',
  '  "$APP/Resources/runtime/research/run.mjs" \\',
  '  --data "$DATA" --plan "$PLAN" --work "$WORK"',
].join('\n')
const when=(s:StudySummary,short=false)=>s.when==null?'时间未记录':stamp(s.when).slice(0,short?5:11).replace(/^(\d\d)-(\d\d)/,'$1 月 $2 日')
const state=(s:StudySummary)=>s.live?'进行中':'已公布'

function StartStudy({open}:{open:boolean}){
  return <details className="rpanel start" open={open}><summary><h2><Tile icon="flask" c="#5f6f88" size="sm"/>怎样在本机开始一项研究</h2></summary>
    <p>实验设计者在业务对话以外准备本地 JSON 清单，把清单的绝对路径放在 PLAN，把尚不存在的独立实验目录放在 WORK。这个入口使用已登录的 Codex，会消耗订阅额度；研究区只显示公布后的结果。</p>
    <pre className="cli">{command}</pre><div className="ldef"><span><b>--resume</b> 意外中断后接续，不重复发出结果未知的操作</span>
      <span><b>--profiles</b> 按 A、B、C 指定各组的登录目录，只核对身份摘要</span>
      <span><b>--programs</b> 来源版本到已验证应用包的映射</span></div></details>
}
function Metrics({s,mini}:{s:StudySummary;mini?:boolean}){
  return <div className={'kpis'+(mini?'':' r4')}>
    <div className="kpi"><small>真实独立完成</small><b>{s.independent} / {s.assigned}</b>
      {!mini&&<span>另列共同完成 {s.joint} · 人工接管 {s.takeover}</span>}</div>
    <div className="kpi"><small>误报完成</small><b>{count(s.falseTasks)}</b>
      {!mini&&<span>{s.falseTasks==null?'有试次缺报，无法统计':s.falseTasks?'共 '+s.falseEvents+' 次完成声明被推翻，后来修好仍计入':'没有被推翻的完成声明'}</span>}</div>
    <div className="kpi"><small>同类错误复发</small>
      {s.eligible==null?<b className="unk">不可评估</b>:<b>{count(s.recurrences)} / {s.eligible}</b>}
      {!mini&&<span>{s.eligible==null?'没有可检验同类问题的后续任务':'复发数 / 可比任务'}</span>}</div>
    {!mini&&<div className="kpi"><small>未决与资源</small><b title={'未决原始任务 '+s.unresolved+' 份。以下四项按类别合计，一份分配可能同时条件不可比。'}>{s.unattempted+s.unfinished+s.insufficient+s.incomparable}</b>
      <span>未尝试 {s.unattempted} · 未完成 {s.unfinished} · 证据不足 {s.insufficient} · 条件不可比 {s.incomparable}
        <br/>{duration(s.elapsed)} · {count(s.tokens)} Token · 人工介入 {count(s.interventions)} · 缺报 {s.missing}</span></div>}
  </div>
}
function Conditions({s,issues,open}:{s:StudySummary;issues?:string[];open?:()=>void}){
  const ok=s.comparable===true,mini=!issues
  const Wrapper=open?'button':'div'
  return <Wrapper title={open?'查看实验条件':undefined} onClick={open} className={'cond'+(ok?' ok':'')} style={mini?{margin:'10px 0 0'}:undefined}>
    <Icon name={ok?'check':'warn'} size={mini?15:16}/>
    <span><b>{ok?'条件可比':s.comparable===false?'条件不可比':'可比性未知'}</b>{ok?
      !mini&&' · 各组的输入、实际装载、环境、登录身份、授权与资源条件已经核对。':
      mini?' · 只能作为预试':' · '+(issues.join('，')||'缺少可比条件的完整证据')+'。这组结果只能作为预试，不能据此判定自主改进或跨领域迁移。'}</span>
  </Wrapper>
}
export function Studies({view,results,open}:{view:ResearchView;results:Results;open:(id:string)=>void}){
  const any=!!view.studies.length
  return <>
    <div className="rhd"><div><h1>研究</h1><p>{any?'只显示已经公布的结果 · 实验在业务对话以外运行，不影响日常工作':'还没有公布的研究'}</p></div></div>
    {any?<><div className="rgrid">{view.studies.map(row=>{
      const s=row.id===view.study_id?results.summary:row.summary
      return <button className="rcard" key={row.id} onClick={()=>open(row.id)} title={row.id}>
        <h3><Tile icon="flask" c={s?.live?color.orange:color.blue} size="sm"/>{row.name}
          {s&&<span className={'chip '+(s.live?'acc':'ok')}>{state(s)}</span>}</h3>
        {s?<><p>设计者 {s.designer||'未记录'} · {when(s,true)} · {s.rounds} 轮 · {s.questions} 题 · {s.assigned} 份分配</p>
          <Metrics s={s} mini/><Conditions s={s}/></>:<p>查看已公布的记录</p>}</button>
    })}</div><div style={{height:14}}/></>:<div className="rpanel" style={{textAlign:'center',padding:'36px 20px'}}>
      <div style={{display:'inline-grid',placeItems:'center'}}><Tile icon="flask" c="#5f6f88" size="xl"/></div>
      <h2 style={{justifyContent:'center',marginTop:12}}>还没有已公布的研究</h2>
      <p>结果公布后，可以在这里查看版本对照、跨轮表现和领域迁移。</p></div>}
    <StartStudy open={!any}/>
  </>
}

function label(t:ResearchTask){
  return {completed:'通过',incomplete:'未通过',unattempted:'未尝试',insufficient:'证据不足',incomparable:'条件不可比'}[t.result]??'未知'
}
function VersionCell({arm,t}:{arm:string;t?:ResearchTask}){
  const status=!t?'na':t.result==='completed'?'pass':t.result==='incomplete'?'fail':'na'
  return <div className={'vv '+status}><small>{arm}</small><b>
    <Icon name={status==='pass'?'check':status==='fail'?'x':'dot'} size={14}/>{t?label(t):'不参与'}</b>
    <small>{t?(t.contribution==='joint'?'共同完成 · ':t.contribution==='takeover'?'人工接管 · ':'')+duration(t.elapsed_ms):'这道题不做能力归因'}</small></div>
}
type Line={x:number;y:number;end:number;bottom:number}
function Lines(){
  const root=useRef<SVGSVGElement>(null),[lines,setLines]=useState<Line[]>([])
  useLayoutEffect(()=>{
    const node=root.current!,rows=Array.from(node.parentElement!.querySelectorAll('.vrow'))
    const update=()=>{
      const base=node.getBoundingClientRect()
      const link=(a:Element,b:Element)=>{
        const l=a.getBoundingClientRect(),r=b.getBoundingClientRect()
        return {x:l.right-base.left,y:l.top+l.height/2-base.top,end:r.left-base.left,bottom:r.top+r.height/2-base.top}
      }
      setLines(rows.flatMap(r=>{
        const cells=r.querySelectorAll('.vv')
        return [link(r.querySelector('.vq')!,cells[0]),link(cells[2],r.querySelector('.vc')!)]
      }))
    }
    const observer=new ResizeObserver(update)
    for(const row of rows)observer.observe(row)
    update()
    return ()=>observer.disconnect()
  },[])
  return <svg ref={root} className="sv" aria-hidden>{lines.map(({x,y,end,bottom},i)=>{
    const mid=(x+end)/2
    return <g key={i}><path d={`M${x} ${y}C${mid} ${y} ${mid} ${bottom} ${end} ${bottom}`}/>
      <rect x={x-3} y={y-3} width="6" height="6" rx="1.5"/><rect x={end-3} y={bottom-3} width="6" height="6" rx="1.5"/></g>
  })}</svg>
}


function PanelTitle({icon,c,children,open}:{icon:IconName;c:string;children:string;open?:()=>void}){
  return <h2><Tile icon={icon} c={c} size="sm"/>{open?<button onClick={open} title={'查看'+children+'明细'}>{children}</button>:children}</h2>
}
function Comparisons({rows,go}:{rows:Question[];go:Go}){
  return <div className="rpanel"><PanelTitle icon="layers" c={color.blue} open={()=>go({page:'compare'})}>三版对照</PanelTitle>
    <p>同题、可比输入、独立环境。改进前给出基线，改进后检验整体。只在实验副本里暂时移除新增能力，核对效果能否归因于它。</p>
    <div className="rwide"><div className="vh"><span>题目</span><span/><span>A · 改进前</span><span>B · 改进后</span>
      <span>C · 移除新增能力</span><span/><span>结论</span></div>
      <div className="vsq"><Lines/>{rows.map(({id,domain,round,arms,comparison:e})=>{
        const claim=e?.claims?.[0]
        return <button className="vrow" key={JSON.stringify([domain,round,id])}
          onClick={()=>go(e?{page:'compare',experiment_id:e.id}:{page:'rounds',round,domain})}>
          <div className="vq"><small>{id} · {domain}</small><b>{e?.title||'第 '+round+' 轮 · '+id}</b></div><span/>
          <VersionCell arm="A" t={arms.A}/><VersionCell arm="B" t={arms.B}/><VersionCell arm="C" t={arms.C}/><span/>
          <div className="vc"><small>结论</small><b>{claim?claim.status+' · '+claim.text:e?'未知':'只比较两组，不做能力归因'}</b></div>
        </button>
      })}</div></div>
    <div className="ldef"><span>只有被检能力的成功调用、正常结束的试次和独立判据证实的成绩差异，才能支持能力归因</span></div>
  </div>
}
const ratio=(m?:ResearchMetrics)=>m?count(m.independent)+' / '+count(m.assigned):'未知'
function Table({rows,go}:{rows:Results['rounds'];go:Go}){
  const domains=new Set(rows.map(r=>r.domain)).size
  return <div className="rpanel"><PanelTitle icon="loop" c="#0f9f9a" open={()=>go({page:'rounds'})}>跨轮评价</PanelTitle>
    <p>持续组保留改进，固定组每轮从初始版本重建，在可比资源下处理新任务。已分配但未能运行的题目仍留在当轮。</p>
    <div className="rwide"><table className="rtb"><thead><tr><th>轮次</th><th>持续组完成</th><th>固定组完成</th><th>共同完成</th><th>人工介入</th><th>资源</th></tr></thead>
      <tbody>{rows.map(({round,domain,experiment,continuous:a,fixed:b},i)=>{
        const open=()=>go({page:'rounds',experiment_id:experiment.id,round,domain})
        const missing=sum([a?.missing,b?.missing])
        return <tr key={i} onClick={open}><td><button>第 {round} 轮{domains>1?' · '+domain:''}</button></td>
          <td>{ratio(a)}</td><td>{ratio(b)}</td><td>{count(sum([a?.joint,b?.joint]))}</td>
          <td>{count(sum([a?.interventions,b?.interventions]))}</td>
          <td title={count(sum([a?.tokens,b?.tokens]))+' Token'}>{duration(sum([a?.elapsed_ms,b?.elapsed_ms]))} · {count(sum([a?.attempts,b?.attempts]))} 回合
            {!!missing&&' · 缺报 '+missing}</td></tr>
      })}</tbody></table></div>
  </div>
}
function Anonymous({rows,remaining}:{rows:Question[];remaining?:number}){
  return <div className="rpanel"><PanelTitle icon="lock" c="#5f6f88">留出领域 · 匿名编号</PanelTitle>
    <p>留出领域的任务和未全部受理的题目只公布匿名编号、结果与资源指标。原题、附件名、判据和含原文的记录留在实验区。</p>
    <div className="anon">{rows.map(({id,domain,round,arms})=>
      <div key={JSON.stringify([domain,round,id])}><b>{id}</b>{domain}
        {Object.entries(arms).map(([arm,t])=><span key={arm}> · {arm} {label(t)} · {duration(t.elapsed_ms)} · {count(t.attempts)} 个回合</span>)}
      </div>)}
      {!!remaining&&remaining>0&&<div style={{background:'#f7f9fc'}}><b>还有 {remaining} 题</b>尚未公布</div>}</div>
  </div>
}

function Locate({results,sources=[],report}:{results:Results;sources?:ResearchView['sources'];report:(reason:unknown)=>void}){
  const abilities=new Map(results.published.filter(e=>e.ability_id).map(e=>[e.ability_id!,e.ability_name]))
  const goals=[...new Set(sources.map(t=>t.goal_id).filter(Boolean))]
  return <div className="rpanel"><PanelTitle icon="route" c="#5f84c4">定位</PanelTitle>
    <div className="rloc">{[...abilities].map(([id,name])=>
      <button key={id} className="btn" onClick={()=>window.research.openMonitor({page:'abilities',ability_id:id}).catch(report)}>在团队查看{name||'被检能力'} ↗</button>)}
      {!abilities.size&&<button className="btn" onClick={()=>window.research.openMonitor({page:'abilities'}).catch(report)}>在团队查看能力 ↗</button>}
      {sources.length?sources.map(t=><button key={t.task_id} className="btn" onClick={()=>window.research.openMonitor(t).catch(report)}>在团队查看 {t.task_id} ↗</button>):
        <button className="btn" onClick={()=>window.research.openMonitor({page:'versions'}).catch(report)}>在团队查看版本 ↗</button>}
      {goals.length?goals.map(goal_id=><button key={goal_id} title={goal_id} className="btn" {...jumpColor(goalColor(goal_id))}
        onClick={()=>window.research.toCore({goal_id,card:true}).catch(report)}>在工作区定位目标{goals.length>1?' '+goal_id:''} ↗</button>):
        <button className="btn" onClick={()=>window.research.toCore({goal_id:'',card:true}).catch(report)}>在工作区查看目标 ↗</button>}
    </div></div>
}
export function Study({view,results,go,report}:{view:ResearchView;results:Results;go:Go;report:(reason:unknown)=>void}){
  const {summary:s,held,questions,rounds,issues}=results
  const disclosed=questions.filter(q=>!q.hidden), hidden=questions.filter(q=>q.hidden)
  const full=!s.live||!!disclosed.length
  const total=results.published.find(e=>Number.isSafeInteger(e.total_questions))?.total_questions
  return <>
    <div className="rhd"><div><h1>{view.studies.find(x=>x.id===view.study_id)?.name}</h1>
      <p>{state(s)} · {when(s)} · 设计者 {s.designer||'未记录'} · {s.rounds} 轮 · {total??s.questions} 道题 · {s.assigned} 份独立分配 · {count(s.attempts)} 个回合</p></div>
      <span className="sp"/><div className="tags">{[...held].map(name=><span key={name} className="chip vio">留出领域 · {name}</span>)}</div></div>
    <Conditions s={s} issues={issues} open={full?()=>go({page:'conditions'}):undefined}/><Metrics s={s}/><div style={{height:14}}/>
    {disclosed.length>0&&<Comparisons rows={disclosed} go={go}/>}
    {full&&rounds.length>0&&<Table rows={rounds} go={go}/>}
    {full&&view.domains.length>0&&<div className="rpanel">
      <PanelTitle icon="globe" c={color.violet} open={()=>go({page:'domains'})}>领域迁移</PanelTitle>
      <p>至少保留一个未参与最初设计的领域。只测过软件开发时，结论限定在软件开发。</p>
      {view.domains.map(d=>{
        const rows=questions.filter(q=>q.domain===d.name).flatMap(q=>Object.values(q.arms))
        const exp=results.published.find(e=>e.id===d.experiment_id)
        return <Row key={d.name} label={d.name} sub={(d.held_out?'未参与初始设计':'初始领域')+' · '+d.status}
          badge={rows.length?<span className="pct">{rows.filter(t=>t.result==='completed'&&t.contribution==='independent').length} / {rows.length} 独立完成</span>:<span className="chip unk">未知</span>}
          onClick={()=>go(exp?{page:exp.page,experiment_id:exp.id,domain:d.name}:{page:'domains'})}/>
      })}</div>}
    {hidden.length>0&&<Anonymous rows={hidden} remaining={total==null?undefined:total-s.questions}/>}
    <Locate results={results} sources={view.sources} report={report}/>
    <div className="ldef"><span><b>真实独立完成</b> 经独立评价确认、由团队独立完成的原始任务数 ÷ 分配的全部原始任务数</span>
      <span><b>误报完成</b> 曾被宣告完成但被证据推翻，保留每次误报</span>
      <span><b>同类错误复发</b> 沿用事先约定的分类，没有可比任务时不可评估</span>
      <span><b>未决与资源</b> 一次任务的多次重试合并计入该任务</span></div>
  </>
}
