import type { Improvement,DesktopStatus } from '../api'
import { useWorkspace,stamp,when } from './common'
import { Chip, Icon } from './icons'
import { jumpColor, color,Grow,Head,List,Row,Section,Tile } from './kit'
import { changeName,stageName } from './activity'
import { Body,plainLine } from './body'
import { Details } from './cards'
import { groupLook } from './marks'

type Run=Improvement['runs'][number]
export function candidateName(data:Improvement|undefined,run:Run){
  const issue=data?.problems.find(p=>p.id===run.issue)
  return (issue&&plainLine(issue.reproduce))||(issue&&problemName(issue.code))||'候选版本'
}

export function transferRun(data:Improvement|undefined,state:DesktopStatus){
  const target=state.reverting?state.previousBuild:state.candidateBuild
  return data?.runs.find(r=>target?r.new_build===target:r.stage==='installing'||r.stage==='restoring')
}
export function transferTarget(state:DesktopStatus,run?:Run){
  return state.reverting?state.previousBuild||run?.old_build:state.candidateBuild||run?.new_build
}
export function transferText(state:DesktopStatus){
  if(state.phase==='preparing')return '核对候选程序，当前版本照常工作'
  if(state.phase==='waiting')return '暂停接新工作，收消息、查询和暂停终止照常'
  return ['正在暂停接新工作','正在交给新版本','正在核对数据','新版本已就绪'][state.step??0]
}

const problemNames:Record<string,string>={
  receipt_failed:'执行失败',timeout:'超时',repeated_failure:'重复失败',human_correction:'被纠正',
  usage_spike:'异常用量',wrong_goal:'目标归属错误',missing_followup:'遗漏跟进',decision_conflict:'与已确认决定冲突',
  slow_response:'响应超时',regression:'版本退步',environment:'检查环境',
}
export const problemName=(code:string)=>problemNames[code]||code
const tests:Record<string,string>={baseline:'原失败基线',original:'复现用例',normal:'已有用例',history:'历史恢复用例',rust:'离线测试',
  build:'构建',desktop:'桌面测试',clippy:'静态检查',package:'打包'}
export function SignalSummary(){
  const {view,go}=useWorkspace()
  const stats=view.collaboration?.signals
  return <Section title="问题信号" right={<button className="r" onClick={()=>go('signals')}>看全部</button>}>
    <div className="trio">{[['收到',stats?.received],['去重后',stats?.clusters],['立项',stats?.opened]].map(([name,n])=>
      <div key={name}><small>{name}</small><b>{n??'未上报'}</b></div>)}</div>
  </Section>
}
export function Signals() {
  const {view,go,report}=useWorkspace()
  const data=view.improvement
  return <>
    <Head icon="signal" c={color.service} title="问题信号" sub={<>由 <button {...jumpColor(color.service)} className="lk" onClick={()=>go('group','','problems')}>问题收集群</button> 去重、聚类和排序</>}/>
    <Section title="问题" count={data?.problems.length}>
      <List rows={data?.problems??[]} empty="尚未收到问题" filter={p=>stageName(p.state)} placeholder="查找错误码、复现或问题号"
        text={p=>[problemName(p.code),p.code,p.reproduce,p.id].join(' ')} render={p=>
          <Row key={p.id} icon="flag" c={color.orange} label={problemName(p.code)+' · '+plainLine(p.reproduce)}
            sub={p.state==='blocked'&&p.action?p.action:p.frequency+' 次 · 优先级 '+p.priority} badge={<Chip state={stageName(p.state)} small/>}
            onClick={()=>go('issue','e0-self',p.id)}/>}/>
    </Section>
    <Section title="最近信号" count={data?.signals.length}>
      <List rows={data?.signals??[]} filter={v=>problemName(v.code)} render={v=>
        <div key={v.id}><Row wrap label={problemName(v.code)+' · '+plainLine(v.reproduce)+' · 指标 '+v.metric} sub={stamp(v.created_at)}
          onClick={()=>window.e0.openMonitor({event_id:v.receipt}).catch(report)}/>
          <Details values={{信号:v.id,回执:v.receipt}}/></div>}/>
    </Section>
  </>
}

export function ProblemCard(){
  const {view,route,go,report}=useWorkspace()
  const data=view.improvement
  const p=data?.problems.find(p=>p.id===route.item)
  if(!data||!p)return <p className="hint">当前快照中未找到该问题。</p>
  const signals=data.signals.filter(s=>s.code===p.code&&s.reproduce===p.reproduce)
  const runs=data.runs.filter(r=>r.issue===p.id)
  return <>
    <Head icon="flag" c={color.orange} title={problemName(p.code)} sub={stageName(p.state)}/>
    <Details values={{问题编号:p.id}}/>
    {p.state==='blocked'&&p.action&&<Section title={'需要'+view.human_name+'处理'}><Body text={p.action} lines={4}/></Section>}
    <Section title="问题收集群"><div className="kv">
      <span>错误码</span><b className="mono">{p.code}</b><span>最小复现</span><Body text={p.reproduce} lines={3}/>
      <span>累计频次</span><b>{p.frequency}</b><span>优先级</span><b>{p.priority}</b>
      <span>首次</span><span>{stamp(p.created_at)}</span><span>最近</span><span>{stamp(p.updated_at)}</span></div></Section>
    <Section title="自我改进">
      <Row targetColor={color.violet} icon="e0" label="改进 e0" c={color.violet} sub={view.approval?.policies.source.value.directory?'已指定源码目录':'未指定源码目录 · 只收集信号和立项'}
        onClick={()=>go('goal','e0-self')}/>
      <List rows={runs} empty="未观察到修复工作" render={r=>
        <Row key={r.id} icon="code" label={stageName(r.stage)} sub={when(r.updated_at)} onClick={()=>go('run','e0-self',r.id)}/>}/>
    </Section>
    <Section title="问题信号"><List rows={signals} render={s=>
      <div key={s.id}><Row label={'指标 '+s.metric} wrap sub={stamp(s.created_at)}
        onClick={()=>window.e0.openMonitor({event_id:s.receipt}).catch(report)}/>
        <Details values={{信号:s.id,回执:s.receipt}}/></div>}/></Section>
  </>
}

function results(counts:Record<string,unknown>) {
  return typeof counts.total==='number'&&counts.total>0&&typeof counts.succeeded==='number'?
    counts.succeeded+' / '+counts.total+' 成功':'未观察'
}

export function RunEvidence({run:r,checks,inspect,children}:{children?:React.ReactNode;run:Run;checks:Improvement['checks'];inspect:(receipt:string)=>void}) {
  const rows=checks.filter(c=>c.run===r.id).reverse()
  const samples=[['original','复现用例'],['normal','已有用例'],['history','历史恢复用例']]
  const summary=!!children
  return <>
    {summary?<Section title="独立复跑" id="s-run">
      <div className="kv"><span>命令</span><span>e0 预先登记的检查命令</span>
        <span>来源</span><span>从冻结的提交重新导出，不沿用修复群的目录</span></div>
      <div className="facts">{samples.map(([kind,title])=>{
        const c=rows.findLast(x=>x.kind===kind)
        return <div key={kind} className="fact">
          <div className={c?c.passed?'yes':'no':'unkn'}><Icon name={!c?'dot':c.passed?'check':'x'} size={14}/></div>
          <span>{title}</span><small>{c?<button className="lk" title={c.command} onClick={()=>inspect(c.receipt)}>
            第 {c.round} 轮 · {c.passed?'通过':'未通过'}</button>:'未观察'}</small>
        </div>
      })}</div>
      <details className="rerun"><summary>全部 {rows.length} 条检查命令与运行记录</summary>
        <div className="kv"><span>基线</span><span>{r.initial_commit||'未上报'}</span>
          <span>冻结提交</span><span>{r.commit_id||'未上报'}</span></div>
        <RunList rows={rows} inspect={inspect}/></details>
      <p className="hint">没有新增复现用例、新用例在旧版上不失败、无法编译或任一项没过，都保留原版本。</p>
    </Section>:<Section title="独立复跑" count={rows.length}>
      <Details values={{基线:r.initial_commit||'未上报',冻结提交:r.commit_id||'未上报'}}/>
      <RunList rows={rows} inspect={inspect}/>
    </Section>}
    {children}
    <Section title="换版后观察">
      <Details values={{原构建:r.old_build||'未上报',候选构建:r.new_build||'未上报'}}/>
      <div className="kv">
        <span>启用位置</span><span>{r.adopted_cursor?'记录 '+r.adopted_cursor:'还没有'}</span>
        <span>换版前</span><span>{results(r.baseline)}</span><span>换版后</span><span>{results(r.comparison)}</span>
        <span>同类复发</span><span>{typeof r.comparison.recurrences==='number'&&(r.comparison.recurrences||r.comparison.total)?
          r.comparison.recurrences+' 次':'未观察'}</span></div>
      <p className="hint">从新版本启用后开始计数。同类问题再次出现，或同类任务的成功率低于换版前，就自动退回原版本。</p>
    </Section>
  </>
}
export function RunFacts({run:r,data,inspect}:{run:Run;data:Improvement;inspect:(receipt:string)=>void}) {
  const records=data?.receipts?.filter(v=>v.run===r?.id)??[]
  const get=(kind:string)=>records.find(e=>e.kind==='improvement.'+kind)
  const checks=data?.checks.filter(c=>c.run===r?.id)??[]
  const built=checks.find(c=>c.kind==='build')
  const round=Math.max(0,...checks.map(c=>c.round))
  const hand=get('adopted')?.handshake
  const observed=!!r&&(Number(r.comparison.total)>0||Number(r.comparison.recurrences)>0)
  const fact=(title:string,ok:boolean,label:string,event?:string,failed=false)=>
    <div className="fact"><div className={ok?'yes':failed?'no':'unkn'}><Icon name={ok?'check':failed?'x':'dot'} size={14}/></div>
      <span>{title}</span><small>{event?<button className="lk" title={event} onClick={()=>inspect(event)}>{label}</button>:label}</small></div>
  // 没通过或已停止的候选不会进入换版，后面几步写「未进入」，不提示关窗口。
  const ended=['failed','stopped','superseded','unresolved'].includes(r.stage)
  const failedCheck=ended&&!get('verified')&&round>0
  const skip=(text:string)=>ended?'未进入':text
  return <><Section title="分别记录的事实">
      {ended&&<div className="cons soft" role="status"><Icon name="info"/><span>{r.stage==='failed'?'本次验证没有通过，当前版本继续运行。':'这次修复已停止，当前版本继续运行。'}</span></div>}
      <div className="facts">
        {fact('构建候选',!!built?.passed,built?.passed?'通过 · 独立目录':built?'未通过':skip('尚未构建'),built?.receipt,!!built&&!built.passed)}
        {fact('独立复跑',!!get('verified'),get('verified')?'通过 · 第 '+round+' 轮':failedCheck?'未通过':round?'第 '+round+' 轮 · 进行中':skip('未完成'),get('verified')?.id,failedCheck)}
        {fact('换版许可',!!r.permit||!!hand,r.permit?'已允许换版':hand?'换版时已核对':r.stage==='awaiting'?'等待确认':skip('尚未取得'))}
        {fact('换到新版本',!!hand,hand?'新版本已启用':get('handoff')?'已交给新版本 · 等待启用':r.stage==='ready'?'关闭最后一个窗口后换版':skip('尚未开始'),hand||get('handoff')?.id)}
        {fact('任务首次采用',!!r.first_use,r.first_use?'已有任务用上':skip('还没有'),r.first_use)}
        {fact('换版后观察',observed,get('reverted')?'已回退':get('regressed')?'发现退步':observed?'有同类结果':skip('还没有'),get('reverted')?.id||get('compared')?.id,!!get('regressed'))}
      </div>{r.reason&&<p className="hint">{r.reason}</p>}
    </Section>
    <RunEvidence run={r} checks={data.checks} inspect={inspect}>
      <Section title="怎样换版">
        <p className="quote">复跑全部通过后才允许换版；改到 e0 内核的还需要确认。关闭最后一个窗口后，宿主换到新版本，核对无误后启用。</p>
      </Section>
    </RunEvidence>
  </>
}

export function ImprovementCard(){
  const {view,route,go,open,report}=useWorkspace()
  const data=view.improvement
  const run=data?.runs.find(r=>r.id===route.item)
  if(!data||!run)return <p className="hint">当前快照中未找到该次修复。</p>
  const p=data.problems.find(p=>p.id===run.issue)
  const proposal=view.approval?.pending.find(p=>p.id===run.proposal)
  const group=(id:string,label:string,task:string)=>{
    if(!id)return null
    const g=view.collaboration?.groups.find(v=>v.id===id)
    return <div className="row"><Tile icon={label==='修复群'?'code':'verify'} c={color.violet} size="sm"/>
      <button className="grow" {...jumpColor(g&&groupLook(g,g.status==='released')[1])} onClick={()=>go('group','e0-self',id)}><b>{g?.name||label}</b><small>{g?.name&&label}</small></button>
      {task&&<button className="lk" onClick={()=>go('task','e0-self',task)}>任务</button>}</div>
  }
  return <>
    <Head icon="e0" c={color.violet} title="自我改进" sub={stageName(run.stage)}/>
    <Details values={{修复记录:run.id,问题编号:run.issue,修复群:run.fix_group,验证群:run.check_group,提议:run.proposal}}/>
    <Section title="问题与处理">
      <Row icon="flag" label={p?problemName(p.code):'查看问题'} sub={p&&plainLine(p.reproduce)} onClick={()=>go('issue','e0-self',run.issue)}/>
      {group(run.fix_group,'修复群',run.fix_task)}{group(run.check_group,'验证群',run.check_task)}
      {run.reason&&<div className="quote"><Body text={run.reason} lines={3}/></div>}
      {proposal&&<Row icon="finger" label="修改 e0 内核" sub={plainLine(proposal.reason)} badge={<span className="lk">去确认</span>}
        onClick={()=>open('review',proposal.id)}/>}
    </Section>
    <RunEvidence run={run} checks={data.checks} inspect={event_id=>window.e0.openMonitor({event_id}).catch(report)}/>
    <button className="btn" onClick={()=>go('build','e0-self',run.id)}>查看版本与换版 <Icon name="ext" size={14}/></button>
  </>
}

function RunList({rows,inspect}:{rows:Improvement['checks'];inspect:(receipt:string)=>void}){
  return <List rows={rows} filter={c=>'第 '+c.round+' 轮'} size={6} empty="还没有运行结果" render={c=>
        <details key={c.receipt} className="rerun">
          <summary className="row"><span className={c.passed?'yes':'no'}><Icon name={c.passed?'check':'x'} size={14}/></span>
            <Grow label={tests[c.kind]||c.kind} sub={c.command||'固定命令未上报'} wrap/>
            <span className="chip">{c.round?'第 '+c.round+' 轮':'基线'}</span></summary>
          <div className="kv"><span>固定命令</span><span className="mono">{c.command||'未上报'}</span><span>运行提交</span><span className="mono">{c.revision}</span>
            <span>退出码</span><b>{c.status}</b><span>结果摘要</span><span className="mono">{c.result_hash||'未上报'}</span>
            <span>运行记录</span><button className="lk mono" onClick={()=>inspect(c.receipt)}>{c.receipt}</button></div></details>}/>
}

export function BuildCard(){
  const {view,route,desktop,report,go}=useWorkspace()
  const data=view.improvement
  const taking=desktop?.status==='upgrading'
  const r=route.item?data?.runs.find(row=>row.id===route.item):
    taking?transferRun(data,desktop):data?.runs[0]
  const current=taking?desktop.previousBuild||view.version?.current:view.version?.current||desktop?.build
  const target=taking?transferTarget(desktop,r):r?.new_build
  const step=taking?transferText(desktop):undefined
  const next=step||(desktop?.status==='stopped'?'先启动宿主，再继续核对版本。':
    !r?'暂无待换的版本。':r.stage==='awaiting'?'在待决定里核对改动并确认换版。':
    r.stage==='ready'?'关闭最后一个窗口后开始换版。':
    r.stage==='failed'||r.stage==='stopped'?'本次已停止，保留当前版本。':stageName(r.stage))
  const inspect=(event_id:string)=>window.e0.openMonitor({event_id}).catch(report)
  return <>
    <Head icon="box" c={color.blue} title="版本与换版" sub={taking?'正在交接':desktop?.status==='stopped'?'宿主已停止':'当前版本正在运行'}/>
    <div className="kv build-summary">
      <span>当前版本</span><span className="mono" title={current}>{current?.slice(0,14)||'未上报'}</span>
      <span>候选版本</span><span className="mono" title={target}>{target?.slice(0,14)||'暂无'}</span>
      <span>下一步</span><span>{next}</span>
    </div>
    <Details values={{当前版本:current,当前构建:desktop?.build,候选构建:target,保留版本:view.version?.retained.join('、')}}/>
    {data&&r?<RunFacts run={r} data={data} inspect={inspect}/>:<>
      <Section title="分别记录的事实">
        <div className="facts">{[
          ['构建候选',target?'已生成':'未上报'],['独立复跑','还没有记录'],['换版许可','没有对应记录'],
          ['换到新版本',step||'尚未开始'],['任务首次采用','还没有'],['换版后观察','还没有'],
        ].map(([title,label])=><div className="fact" key={title}>
          <div className="unkn"><Icon name="dot" size={14}/></div><span>{title}</span><small>{label}</small>
        </div>)}</div>
      </Section>
      <Section title="独立复跑" id="s-run">
        <div className="kv"><span>命令</span><span>e0 预先登记的检查命令</span>
          <span>来源</span><span>从冻结的提交重新导出，不沿用修复群的目录</span></div>
        <p className="hint">这个构建还没有复跑记录。</p>
      </Section>
      <Section title="怎样换版"><p className="quote">关闭最后一个窗口后，宿主开始换版。新版本核对无误后，后续任务才会使用它。</p></Section>
      <Section title="换版后观察"><Row label="还没有开始" icon="layers" sub="新版本启用后开始计数"/></Section>
    </>}
    <div className="acts">
      <button className="btn" onClick={()=>window.e0.openMonitor({page:'versions'}).catch(report)}>查看版本记录与成果 <Icon name="ext" size={13}/></button>
      {r&&<button className="btn" onClick={()=>go('run','e0-self',r.id)}>查看修复</button>}
    </div>
    {r&&<Section title="变更"><List rows={data?.receipts?.filter(v=>v.run===r.id)??[]} size={5}
      render={entry=><Row key={entry.id} label={changeName(entry.kind)} sub={stamp(entry.at)}
        onClick={()=>inspect(entry.id)}/>}/></Section>}
  </>
}
