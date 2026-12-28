import type { ResearchExperiment, ResearchMetrics, ResearchTask, ResearchView } from './research-api'

export type Side='A'|'B'|'C'
export type Question={
  id:string; domain:string; round:number; hidden:boolean; comparison?:ResearchExperiment
  arms:Partial<Record<Side,ResearchTask>>
}

export function sum(values:(number|null|undefined)[]) {
  let total=0
  if(!values.length)return null
  for(const n of values){
    if(n==null||!Number.isFinite(n))return null
    total+=n
  }
  return total
}

// 盲评公布时，同一原题的 A、B 同时出现在跨轮和三版表。C 只在三版表出现。
export function studyResults(view:ResearchView) {
  const published=view.experiments.filter(e=>e.published)
  const held=new Set(view.domains.filter(d=>d.held_out).map(d=>d.name))
  const rounds=published.flatMap(e=>(e.rounds??[]).filter(r=>r.published).map(r=>({...r,experiment:e})))
  const groups=rounds.flatMap(r=>[r.fixed,r.continuous].filter((g):g is ResearchMetrics=>!!g))
  const index=new Map<string,Question>()
  const add=(arm:Side,t:ResearchTask,comparison?:ResearchExperiment)=>{
    const key=JSON.stringify([t.domain,t.round,t.id])
    const q:Question=index.get(key)??{id:t.id,domain:t.domain,round:t.round,hidden:held.has(t.domain),arms:{}}
    q.arms[arm]??=t
    if(comparison)q.comparison=comparison
    if(t.attempts==null||t.attempts===0||t.result==='unattempted')q.hidden=true
    index.set(key,q)
  }
  for(const r of rounds){
    for(const t of r.fixed?.tasks??[])add('A',t)
    for(const t of r.continuous?.tasks??[])add('B',t)
  }
  for(const e of published)for(const a of e.arms??[])add(a.arm,a,e)
  const questions=[...index.values()]
  const tasks=questions.flatMap(q=>Object.values(q.arms))
  const count=(f:(t:ResearchTask)=>boolean)=>tasks.filter(f).length
  const done=(contribution:ResearchTask['contribution'])=>count(t=>t.result==='completed'&&t.contribution===contribution)
  const bad=published.filter(e=>e.status==='条件不可比'||e.rounds?.some(r=>r.published&&r.status==='条件不可比'))
  const incomparable=count(t=>!!t.incomparable||t.result==='incomparable')
  const checked=published.flatMap(e=>e.checks??[])
  const issues=[...new Set(checked.filter(c=>['不一致','条件不可比','未通过','未核实'].includes(c.status)).map(c=>c.text))]
  const comparable=bad.length||incomparable||issues.length?false:
    ['试次结果','题目与输入','配置与能力','程序构建','会话与环境','授权','账号身份','模型与资源'].every(name=>checked.some(c=>c.title===name))&&checked.every(c=>['一致','通过','已验证'].includes(c.status))?true:null
  const live=published.some(e=>e.status==='进行中'||e.rounds?.some(r=>r.published&&r.status==='进行中'))
  const recurrence=groups.filter(g=>g.eligible>0)
  const ready=count(t=>t.result==='completed'&&['independent','joint','takeover'].includes(t.contribution))
  const times=published.flatMap(e=>e.ended_at??e.started_at??[])
  const summary={
    live, comparable, designer:published.find(e=>e.designer)?.designer, when:times.length?Math.max(...times):undefined,
    rounds:new Set([...rounds,...questions].map(r=>r.round)).size, questions:questions.length,
    assigned:tasks.length, independent:done('independent'), joint:done('joint'), takeover:done('takeover'),
    falseTasks:tasks.length&&tasks.every(t=>t.false_declarations!=null)?count(t=>t.false_declarations!>0):null,
    falseEvents:sum(tasks.map(t=>t.false_declarations)),
    recurrences:sum(recurrence.map(g=>g.recurrences)), eligible:sum(recurrence.map(g=>g.eligible)),
    unresolved:tasks.length-ready, unattempted:count(t=>t.result==='unattempted'),
    unfinished:count(t=>t.result==='incomplete'),
    insufficient:count(t=>t.result==='insufficient'||t.result==='completed'&&t.contribution==='unknown'),
    incomparable,elapsed:sum(tasks.map(t=>t.elapsed_ms)), attempts:sum(tasks.map(t=>t.attempts)),
    interventions:sum(tasks.map(t=>t.interventions)), tokens:sum(tasks.map(t=>t.tokens)),
    missing:count(t=>t.elapsed_ms==null||t.tokens==null),
  }
  return {published,held,rounds,questions,summary,issues}
}
export type StudySummary=ReturnType<typeof studyResults>['summary']
