import type { DesktopStatus } from '../api'
import { useWorkspace,stamp } from './common'
import { Chip, Icon } from './icons'
import { jumpColor, color,Head,List,Row,Section } from './kit'
import { stageName } from './activity'
import { Body,plainLine } from './body'
import { Details } from './cards'
import { flowResults } from './checklist'

export function transferTarget(state:DesktopStatus){
  return state.reverting?state.previousBuild:state.candidateBuild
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
  return <>
    <Head icon="signal" c={color.service} title="问题信号" sub={<>由 <button {...jumpColor(color.service)} className="lk" onClick={()=>go('group','','problems')}>问题收集群</button> 去重、聚类和排序</>}/>
    <Section title="问题" count={view.problems?.length}>
      <List rows={view.problems??[]} empty="尚未收到问题" filter={p=>stageName(p.state)} placeholder="查找错误码、复现或问题号"
        text={p=>[problemName(p.code),p.code,p.reproduce,p.id].join(' ')} render={p=>
          <Row key={p.id} icon="flag" c={color.orange} label={problemName(p.code)+' · '+plainLine(p.reproduce)}
            sub={p.state==='blocked'&&p.action?p.action:p.frequency+' 次 · 优先级 '+p.priority} badge={<Chip state={stageName(p.state)} small/>}
            onClick={()=>go('issue','e0-self',p.id)}/>}/>
    </Section>
    <Section title="最近信号" count={view.problem_signals?.length}>
      <List rows={view.problem_signals??[]} filter={v=>problemName(v.code)} render={v=>
        <div key={v.id}><Row wrap label={problemName(v.code)+' · '+plainLine(v.reproduce)+' · 指标 '+v.metric} sub={stamp(v.created_at)}
          onClick={()=>window.e0.openMonitor({event_id:v.receipt}).catch(report)}/>
          <Details values={{信号:v.id,回执:v.receipt}}/></div>}/>
    </Section>
  </>
}

export function ProblemCard(){
  const {view,route,go,report}=useWorkspace()
  const p=view.problems?.find(p=>p.id===route.item)
  if(!p)return <p className="hint">当前快照中未找到该问题。</p>
  const signals=(view.problem_signals??[]).filter(s=>s.code===p.code&&s.reproduce===p.reproduce)
  const lists=view.canvas?.issue_lists.filter(l=>l.issue_id===p.id)??[]
  return <>
    <Head icon="flag" c={color.orange} title={problemName(p.code)} sub={stageName(p.state)}/>
    <Details values={{问题编号:p.id}}/>
    {p.state==='blocked'&&p.action&&<Section title={'需要'+view.human_name+'处理'}><Body text={p.action} lines={4}/></Section>}
    <Section title="问题收集群"><div className="kv">
      <span>错误码</span><b className="mono">{p.code}</b><span>最小复现</span><Body text={p.reproduce} lines={3}/>
      <span>累计频次</span><b>{p.frequency}</b><span>优先级</span><b>{p.priority}</b>
      <span>首次</span><span>{stamp(p.created_at)}</span><span>最近</span><span>{stamp(p.updated_at)}</span></div></Section>
    {!!lists.length&&<Section title="工作清单" count={lists.length}>
      <List rows={lists} render={l=><Row key={l.task_id} icon="doc" label={l.title} sub={stamp(l.created_at)}
        badge={<Chip small state={flowResults[l.state]??'在办'}/>}
        onClick={()=>go('flow','e0-self',l.task_id)}/>}/>
    </Section>}
    <Section title="自我改进">
      <Row targetColor={color.violet} icon="e0" label="改进 e0" c={color.violet} sub={view.approval?.policies.source.value.directory?'已指定源码目录':'未指定源码目录 · 只收集信号和立项'}
        onClick={()=>go('goal','e0-self')}/>
    </Section>
    <Section title="问题信号"><List rows={signals} render={s=>
      <div key={s.id}><Row label={'指标 '+s.metric} wrap sub={stamp(s.created_at)}
        onClick={()=>window.e0.openMonitor({event_id:s.receipt}).catch(report)}/>
        <Details values={{信号:s.id,回执:s.receipt}}/></div>}/></Section>
  </>
}

export function BuildCard(){
  const {view,desktop,report}=useWorkspace()
  const taking=desktop?.status==='upgrading'
  const current=taking?desktop.previousBuild||view.version?.current:view.version?.current||desktop?.build
  const target=taking?transferTarget(desktop):undefined
  return <>
    <Head icon="box" c={color.blue} title="版本与换版" sub={taking?'正在交接':desktop?.status==='stopped'?'宿主已停止':'当前版本正在运行'}/>
    <div className="kv build-summary">
      <span>当前版本</span><span className="mono" title={current}>{current?.slice(0,14)||'未上报'}</span>
      {taking&&<>
        <span>目标版本</span><span className="mono" title={target}>{target?.slice(0,14)||'未上报'}</span>
        <span>换版进度</span><span>{transferText(desktop)}</span>
      </>}
    </div>
    <Details values={{当前版本:current,当前构建:desktop?.build,目标构建:target,保留版本:view.version?.retained.join('、')}}/>
    <Section title="怎样换版"><p className="quote">宿主为合并并推送的提交打包。涉及受保护的改动时，需要先核对差异并确认。关闭最后一个窗口后，宿主换版并核对实际运行的版本。</p></Section>
    <div className="acts">
      <button className="btn" onClick={()=>window.e0.openMonitor({page:'versions'}).catch(report)}>查看版本记录与成果 <Icon name="ext" size={13}/></button>
    </div>
  </>
}
