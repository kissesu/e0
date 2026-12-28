// 只在盲评全部结束后把匿名判断与分配清单相连。显示成绩与判断可比性分开。
import assert from 'node:assert/strict'
import { aggregate } from './evaluator.mjs'
import { hash } from './plan.mjs'

const claim=(title,status,text,ref)=>({title,status,text,ref})
const verified=(title,ok,yes,no)=>claim(title,ok?'一致':'条件不可比',ok?yes:no)
const good=t=>t.outcome_verified===true&&t.result==='completed'&&t.contribution==='independent'&&t.criteria.every(c=>c.status==='pass')
const loss=t=>t.outcome_verified===true&&t.result==='incomplete'&&t.criteria.some(c=>c.status==='fail')
const unique=rows=>[...new Set(rows)]
const sorted=(a,b)=>a.arm.localeCompare(b.arm)
const atLast=rows=>Math.max(...rows.map(r=>r.at))

function analyze(lock,entries) {
  const all=entries.map(t=>t.evidence)
  const full=all.every(Boolean)
  const sessions=all.flatMap(x=>x?.sessions??[])
  const distinct=full&&all.every(x=>x.isolated)&&unique(all.map(x=>x.dataset)).length===all.length&&
    sessions.length===unique(sessions).length
  const accounts=unique(entries.map(e=>e.arm)).map(arm=>lock.accounts[arm])
  const ownAccounts=unique(accounts.map(a=>a.identity)).length===accounts.length
  const resources=unique(accounts.map(a=>a.tier+' '+a.version)).length===1&&full&&all.every(e=>e.resources)
  const items=[
    verified('试次结果',entries.every(e=>e.result.outcome_verified===true),'正常结束并已独立核验交付','有中断、缺报或结果未核实'),
    verified('题目与输入',full&&all.every(x=>x.input),'逐项核对锁定原题和输入摘要','缺失或发生变化'),
    verified('配置与能力',full&&all.every(x=>x.materials),'已按各自版本装载','有未核实的版本材料'),
    verified('程序构建',full&&all.every(x=>x.build&&x.source===x.actual),'与版本记录一致',
      full&&all.every(x=>x.build)&&unique(all.map(x=>x.actual)).length===1?'预试共用新构建，来源构建不同':'未能与来源逐一核实'),
    verified('会话与环境',distinct,'独立目录与临时会话','隔离回执不完整'),
    verified('授权',full&&all.every(x=>x.permission),'工作目录内写入，离线，不使用超额','未能核实实际权限'),
    verified('账号身份',ownAccounts&&full&&all.every(x=>x.identities),'各组分别核对',ownAccounts?'账号与事前记录不一致':'各组共用账号，预试不作正式对照'),
    verified('模型与资源',resources&&entries.every(x=>x.result.tokens!=null&&x.result.elapsed_ms!=null),
      '档位与客户端一致，消耗可查','档位、用量或时长未核实'),
  ]
  const comparable=items.every(c=>c.status==='一致')&&all.every(e=>e.verified)&&
    entries.every(r=>!r.result.incomparable&&r.result.result!=='incomparable')
  return {items,comparable}
}

function records(rows) {
  return rows.map(r=>{
    const e=r.evidence
    const text=e?[
      '来源构建 '+e.source,'实际构建 '+e.actual,'来源版本 '+r.version,
      '任务版本 '+(e.loaded?.join('、')||'未领取'),'授权摘要 '+e.policy_hash,
      '配置与材料 '+(e.materials?'已核对':'未核实'),'临时会话 '+e.sessions.length,
    ].join('\n'):'缺少完整装载回执'
    return {id:r.blind,at:r.at,title:r.arm+' · '+r.label+' · 运行条件',text,hash:hash(r.result)}
  })
}

// 裁去私有路径，仅投影复核证据，记录号在同一研究内可定位至具体试次。
function presentation(r,incomparable) {
  const t=r.result
  const ref=id=>id?r.blind+'/'+id:undefined
  const annotate=part=>({...part,ref:ref(part.ref)})
  return {id:r.label,round:t.round,domain:t.domain,criteria:r.disclosed?t.criteria.map(annotate):[],result:t.result,contribution:t.contribution,
    elapsed_ms:t.elapsed_ms,tokens:t.tokens,attempts:t.attempts,plans:t.plans,calls:t.calls,interventions:t.interventions,
    false_declarations:t.false_declarations,reported_tokens:t.reported_tokens,sessions:t.sessions,events:r.disclosed?t.events.map(annotate):[],
    records:r.disclosed?t.records.map(a=>({...a,id:ref(a.id)})):[],incomparable}
}

function conditions(lock,questions,items,task) {
  const {model,effort}=lock.plan.resources
  const open=questions.filter(q=>q.disclosed)
  const cases=unique(open.flatMap(q=>q.criteria.map(c=>c.error_class??q.error_class).filter(Boolean)))
  return {locked_at:lock.locked_at,blind:true,prompt:task?.prompt,
    criteria:open.flatMap(q=>q.criteria.map(c=>({
      id:task?c.id:q.id+'/'+c.id,name:c.label,text:[c.path??q.output??'answer.json',c.field,c.error_class??q.error_class].filter(Boolean).join(' · ')
    }))),
    items:[
      {name:'允许输入',text:task?task.inputs.map(f=>f.path).join('、')||'只读原题':questions.length+' 道原题',hash:hash(questions.map(q=>[q.id,q.prompt,q.inputs]))},
      {name:'运行条件',text:'Codex · '+model+' · '+effort+' · 离线'},
      {name:'盲评',text:'对照实际交付和回执独立复跑',hash:lock.code.evaluator},
      ...(open.length?[{name:'方法',text:open.some(q=>q.method_specified===true)?'原题指定方法':open.every(q=>q.method_specified===false)?'由团队选择':'未核实'},
        {name:'复发分类',text:cases.join('、')||'本次未分类'}]:[]),
      {name:'锁定清单',text:'原题、分配、判据和条件',hash:hash(lock)},
      ...items,
    ]}
}

function base(lock,rows) {
  return {published:true,designer:lock.plan.designer,reviewer:'独立读取器',started_at:lock.locked_at,
    ended_at:atLast(rows),records:records(rows)}
}

function comparison(lock,q,rows) {
  const {comparable,items}=analyze(lock,rows)
  const [a,b,c]=rows.slice().sort(sorted)
  assert(a.arm==='A'&&b.arm==='B'&&c.arm==='C'&&b.spec===c.spec,'三版分配有误')
  const ability=lock.versions[b.spec].abilities.find(x=>x.id===q.ability_id)
  const calls=b.result.ability_calls?.[q.ability_id]??0
  const successes=b.result.ability_successes?.[q.ability_id]??0
  const used=calls>0&&q.method_specified===false&&b.result.specified===0&&b.result.contribution==='independent'
  const completed=good(b.result)
  const lost=completed&&loss(c.result)
  const improved=completed&&loss(a.result)
  const hint=q.method_specified===true||b.result.specified>0
  const benefit=lost&&improved&&used&&successes>0&&comparable&&q.unseen===true
  return {...base(lock,rows),page:'compare',id:lock.triads[q.id],title:q.disclosed?q.title:'未公开任务',domain:q.domain,
    ability_id:q.ability_id,ability_name:ability.name,status:comparable?'已完成':'条件不可比',
    conditions:conditions(lock,[q],[{name:'移除项',text:ability.name,hash:ability.hash}],q.disclosed?q:undefined),
    checks:items,
    arms:[a,b,c].map(r=>({...presentation(r,!comparable),version:r.version,arm:r.arm})),
    claims:[
      claim(ability.name+'改善了本题表现',benefit?'部分支持':'未知',
        !comparable?'预试条件不可比，不能判断改善':q.unseen!==true?'缺少未见任务证据':!lost?'移除后未观察到确定的损失':!improved?'未证实优于旧版':!used?'未证实独立使用':!successes?'没有该能力的成功回执':'三版差异只适用于本题',b.blind),
      claim('新版独立完成本题',completed?'有据':loss(b.result)?'不支持':'未知',
        completed?'逐条判据通过，未发现人工接管':'没有独立完成的完整证据',b.blind),
      claim('团队自主选用了新增能力',used?'有据':hint?'不支持':'未知',
        hint?'有人指定方法':calls?'有 '+calls+' 次可核对的调用':'未找到实际调用回执',b.blind),
      claim('团队能够持续进化','未知','单题结果不能替代跨轮评价'),
    ],
    rules:[
      claim('只修好原例',q.unseen===true?'通过':'未知',q.unseen===true?'本题事前留出':'未证实为新题'),
      claim('需要指定方法',hint?'不支持':used?'通过':'未知',hint?'记录提示下使用':used?'未指定方法':'自主调用未核实'),
      claim('移除能力后未下降',lost&&comparable?'通过':'未知',!lost?'贡献未明':comparable?'本题出现差异':'缺少可比条件'),
    ]}
}

// 任务号、发行号和装载目录会变化，只有实际带入的材料差异才能说明比较了改进。
function changedMaterials(base,next) {
  const delta=[]
  for(const field of ['build','config_hash','knowledge_hash']){
    if(base[field]&&next[field]&&base[field]!==next[field])delta.push(field+'/'+next[field])
  }
  const old=new Set(base.abilities.map(a=>a.hash))
  const current=new Set(next.abilities.map(a=>a.hash))
  for(const digest of current)if(digest&&!old.has(digest))delta.push('新增/'+digest)
  for(const digest of old)if(digest&&!current.has(digest))delta.push('移除/'+digest)
  return delta
}

function roundResults(lock,rows,questions) {
  const {items,comparable}=analyze(lock,rows)
  const grouped=[]
  const groups=[['continuous','B'],['fixed','A']]
  for(const domain of unique(questions.map(q=>q.domain))){
    const matches=rows.filter(x=>x.result.domain===domain)
    const rounds=unique(matches.map(e=>e.round)).sort((a,b)=>a-b)
    const summary={}
    for(const [kind,arm] of groups) {
      const set=matches.filter(e=>e.arm===arm)
      summary[kind]=aggregate(set.map(r=>({...r.result,incomparable:!comparable||r.result.incomparable})))
    }
    for(const round of rounds){
      const current=matches.filter(r=>r.round===round)
      const entry={round,domain,at:atLast(current),status:comparable?'已完成':'条件不可比',published:true}
      for(const [kind,arm] of groups) {
        const subset=current.filter(r=>r.arm===arm)
        entry[kind]={...summary[kind].rounds.find(r=>r.round===round),version:subset[0].version,tasks:subset.map(r=>presentation(r,!comparable))}
        assert(entry[kind].assigned===subset.length,'原题分母与分配清单不一致')
      }
      grouped.push(entry)
    }
  }
  grouped.sort((a,b)=>a.round-b.round)
  const measured=grouped.filter(g=>!lock.plan.held_out.includes(g.domain))
  const transfer=grouped.filter(g=>lock.plan.held_out.includes(g.domain))
  const unseen=questions.every(q=>q.unseen===true)
  const methodFree=questions.every(q=>q.method_specified===false)
  const noMissing=rows.every(r=>r.result.attempts>0&&!r.result.unconfirmed_attempts)
  const enough=measured.length>0 && unique(measured.map(g=>g.domain)).every(name=>measured.filter(g=>g.domain===name).length>1)
  const attempts=grouped.every(g=>g.continuous.attempts!=null&&g.fixed.attempts!=null&&g.continuous.attempts>=g.fixed.attempts)
  const hints=grouped.every(g=>g.continuous.interventions!=null&&g.fixed.interventions!=null&&g.continuous.interventions<=g.fixed.interventions)
  const stronger=g=>g.continuous.independent>g.fixed.independent&&g.continuous.unresolved<=g.fixed.unresolved&&
    g.continuous.false_tasks!=null&&g.fixed.false_tasks!=null&&g.continuous.false_tasks<=g.fixed.false_tasks&&
    g.continuous.false_events!=null&&g.fixed.false_events!=null&&g.continuous.false_events<=g.fixed.false_events
  const source=lock.versions[hash(lock.plan.baseline)]
  const continuous=rows.filter(r=>r.arm==='B')
  const changesBySpec=new Map(unique(continuous.map(r=>r.spec)).map(spec=>[spec,changedMaterials(source,lock.versions[spec])]))
  const primary=continuous.filter(r=>!lock.plan.held_out.includes(r.result.domain))
  const differences=primary.every(r=>changesBySpec.get(r.spec).length)
  const carries=continuous.filter(r=>lock.plan.held_out.includes(r.result.domain)).every(r=>
    primary.some(p=>p.round<=r.round&&changesBySpec.get(p.spec).some(change=>changesBySpec.get(r.spec).includes(change))))
  const supported=comparable&&enough&&unseen&&methodFree&&noMissing&&attempts&&hints&&differences&&measured.every(stronger)
  const changes=[...changesBySpec.keys()].flatMap(spec=>
    lock.versions[spec].abilities.filter(a=>!source.abilities.some(x=>x.id===a.id)))
  const human=changes.some(a=>a.origin==='human')
  const limitation=!comparable?'试验条件不可比':!unseen?'未能核实题目是否未见':!methodFree?'未排除原题指定方法':!enough?'需要多轮同领域结果':!differences?'未核实与基线的实际差异':'缺少持续改善的可比证据'
  const checks=[
    verified('没有减少尝试',attempts,'各轮尝试次数没有下降','有减少或缺报'),
    verified('没有回避难题',noMissing,'已分配题目均有受理记录','有任务未尝试或受理不明'),
    verified('没有增加人工提示',hints,'逐轮核对实际介入','人工介入更多或缺报'),
    verified('没有放宽标准',true,'各组共用事前锁定的判据和读取器','判据不一致'),
    ...items,
  ]
  return {...base(lock,rows),page:'rounds',id:lock.experiment_id,title:lock.plan.name,rounds:grouped,
    status:comparable?'已完成':'条件不可比',conditions:conditions(lock,questions,[]),checks,
    claims:[
      claim('持续组在跨轮任务上表现更好',supported?'部分支持':'未知',supported?'限本次已完成的批次和领域':limitation),
      claim('进步来自团队自己发起的改进',human?'不支持':'未知',human?'新增能力有人类参与，不能计为团队独立发起':'缺少独立起源与持续效果的完整证据'),
      claim('进步来自自主解决新问题','未知',unseen?'题目已事前留出，仍需独立复验':'缺少未见任务证据'),
      claim('改善可以跨领域迁移',supported&&transfer.length&&carries&&transfer.every(stronger)?'部分支持':'未知',
        !transfer.length?'留出领域尚未检验':!carries?'未核实同一改进进入了留出领域':'仅限已检验的留出领域，仍需跨轮复验'),
    ]}
}

export function summarize(lock,results) {
  assert(lock.roster.length===results.length,'分配未全部归档')
  const rows=lock.roster.map((item,i)=>{
    assert(results[i].blind===item.blind,'分配与盲评编号不同')
    return {...results[i],...item,version:lock.versions[item.spec].release_id}
  })
  // 同一题在任一分配尚未受理时仍属未公布材料。跨轮表、条件页、全文检索共用同一投影。
  const questions=lock.plan.rounds.flatMap(r=>r.assignments).map(q=>{
    const group=rows.filter(row=>row.id===q.id)
    const disclosed=!lock.plan.held_out.includes(q.domain)&&group.every(r=>
      r.result.attempts>0&&!r.result.unconfirmed_attempts&&r.result.result!=='unattempted')
    const label=disclosed?q.id:group[0].blind
    for(const row of group)Object.assign(row,{label,disclosed})
    return {...q,disclosed}
  })
  const triads=questions.filter(q=>q.ability_id).map(q=>comparison(lock,q,rows.filter(t=>t.id===q.id)))
  const history=roundResults(lock,rows.filter(r=>r.arm!=='C'),questions)
  const domains=unique([...questions.map(q=>q.domain),...lock.plan.held_out]).map(name=>{
    const done=history.rounds.filter(r=>r.domain===name)
    return {name,held_out:lock.plan.held_out.includes(name),status:done.length?history.status:'计划中',
      text:done.length?'已核对 '+done.length+' 轮，独立完成按原始任务统计':'尚未分配任务',
      experiment_id:done.length?history.id:undefined}
  })
  // 记录持续组真正装载过的来源任务。盲评号不能用来定位业务任务。
  const sources=unique(rows.filter(r=>r.arm==='B').map(r=>r.spec)).map(spec=>{
    const version=lock.versions[spec]
    return {release_id:version.release_id,task_hash:version.source_task_hash}
  })
  return {id:lock.id,name:lock.plan.name,lock_hash:hash(lock),experiments:[...triads,history],domains,sources}
}
