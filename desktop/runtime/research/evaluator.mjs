// 独立盲评。只读取单题所在的隔离库和原件，不导入团队的代码、能力或评分。
// 读取器与复跑判据在同一文件中，便于开题前固定并核对全部内容。
import { createHash } from 'node:crypto'
import { closeSync, constants, fstatSync, lstatSync, openSync, readFileSync, realpathSync } from 'node:fs'
import { basename, isAbsolute, join, relative, resolve } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { isDeepStrictEqual } from 'node:util'

const sha = data => createHash('sha256').update(data).digest('hex')
const count = n => Number.isSafeInteger(n) && n >= 0
const valid = s => typeof s === 'string' && s.length > 0
const decode = bytes => new TextDecoder('utf-8', {fatal:true}).decode(bytes)
const secret = /\b(?:sk-(?:ant-|proj-)?|gh[pousr]_|github_pat_|xox[baprs]-|eyJ)[a-z0-9_./+=-]{12,}|\bbearer\s+\S+|\b[a-z0-9_-]*(?:api[_-]?key|access[_-]?token|refresh[_-]?token|id[_-]?token|auth[_-]?token|password|secret|authorization|cookie|private[_-]?key)["']?\s*[:=]\s*["']?[^"'\r\n,;&]+|-----BEGIN [^-]*PRIVATE KEY-----[\s\S]*?-----END [^-]*PRIVATE KEY-----/gi

class Missing extends Error {}
function requireFact(test, reason) {
  if (!test) throw new Missing(reason)
}
function short(text) {
  const clean = String(text).replace(secret, '[已脱敏]')
    .replace(/(["'](?:token|identity|session_id|credential|account_id)["']\s*:\s*)["'][^"']*["']/gi,'$1"[已脱敏]"')
    .replace(/(?<![\w.:])\/(?:[^\s/"'\x60]+\/)+([^\s/"'\x60]*)/gu, '[目录]/$1')
  return clean.length <= 65536 ? clean : clean.slice(0,32768)+'\n…\n'+clean.slice(-32768)
}
function folder(path) {
  requireFact(isAbsolute(path) && lstatSync(path).isDirectory(), '评价目录无效或经过链接')
  return realpathSync(path)
}

// 不跟随被测方写入的路径。拒绝目录链接、多个硬链接和设备文件，打开后再次核对同一文件。
function file(base, name) {
  requireFact(valid(name) && !isAbsolute(name) && !/[\\\0]/.test(name), '交付位置无效')
  const parts=name.split('/')
  let path=base
  for (const part of parts) {
    requireFact(part && part!=='.' && part!=='..', '交付位置越界')
    path=join(path,part)
    const stat=lstatSync(path)
    requireFact(!stat.isSymbolicLink(), '不能沿链接读取原件')
  }
  const stat=lstatSync(path)
  requireFact(stat.isFile() && stat.nlink===1 && realpathSync(path)===path, '只核对目录内的普通原件')
  return {path,stat}
}
function bytes(base,name) {
  const {path,stat}=file(base,name)
  const fd=openSync(path,constants.O_RDONLY|constants.O_NOFOLLOW|constants.O_NONBLOCK)
  try {
    const before=fstatSync(fd)
    requireFact(before.isFile() && before.nlink===1 && before.ino===stat.ino &&
      before.dev===stat.dev && realpathSync(path)===path, '打开的原件已被替换')
    const data=readFileSync(fd)
    const after=fstatSync(fd)
    requireFact(data.length===before.size && after.mtimeMs===before.mtimeMs &&
      after.ctimeMs===before.ctimeMs && after.nlink===1, '核对时原件有变化')
    return data
  } finally { closeSync(fd) }
}
function open(root) {
  const {path}=file(root,'e0.sqlite')
  let wal=false
  for(const suffix of ['-wal','-shm','-journal']){
    if(lstatSync(path+suffix,{throwIfNoEntry:false})){
      const side=file(root,'e0.sqlite'+suffix)
      if(suffix==='-wal' && side.stat.size) wal=true
      if(suffix==='-journal') requireFact(!side.stat.size,'数据库仍有未核对的事务')
    }
  }
  // 正常停机的库不创建 WAL 和共享内存。异常中断留下的 WAL 不能跳过。
  const url=pathToFileURL(path).href+(wal?'?mode=ro':'?mode=ro&immutable=1')
  return new DatabaseSync(url,{readOnly:true,allowExtension:false})
}

// 宿主以有序字段和紧凑 JSON 计算记录摘要。原始 data 跨语言保留浮点表示和大整数。
function eventLog(db) {
  const events=[]
  const visible=new Set(['message.received','message.delivered','turn.returned','turn.unknown',
    'task.stopped','accepted','receipt','usage','plan.submitted','result.submitted',
    'artifact.created','capability.selected','capability.called'])
  let previous=''
  for (const raw of db.prepare('SELECT * FROM events ORDER BY seq').iterate()) {
    const {seq,hash,...body}=raw
    const digest=fields=>sha('{'+Object.keys(fields).sort().map(k =>
      JSON.stringify(k)+':'+(k==='data'?fields.data:JSON.stringify(fields[k]))).join(',')+'}')
    const {goal_id,...legacy}=body
    requireFact(seq===events.length+1 && body.prev_hash===previous && (digest(body)===hash || (goal_id!==undefined && digest({...legacy,project_id:goal_id})===hash)),
      '宿主记录在第 '+(events.length+1)+' 条缺失或摘要不符')
    const {id,kind,flow_id,task_id,group_id,member_id,at,action_id,attempt_id}=body
    // 版本、分组配置、身份和私有会话只作为原始字节参加链式核对，不解析其内容。
    events.push({seq,id,kind,flow_id,task_id,group_id,member_id,at,action_id,attempt_id,hash,
      data:visible.has(kind)?JSON.parse(body.data):{}})
    previous=hash
  }
  return events
}

function continuity(text) {
  const batch=JSON.parse(text)
  requireFact(Array.isArray(batch),'冻结批次格式不符')
  for(let i=1;i<batch.length;i++){
    const prev=batch[i-1], current=batch[i]
    requireFact(count(prev?.seq) && count(prev.seq+1),'冻结批次缺少可核对的序号')
    const expected=prev.seq+1
    if(current?.seq!==expected || !valid(prev.hash) || current.prev_hash!==prev.hash) return expected
  }
  return null
}

function check(criterion, output, inputs) {
  const {id,op,field,keys,input,error_class}=criterion
  function verdict(status,note){
    return {id,status,note,ref:output.ref,...(valid(error_class)?{error_class}:{})}
  }
  if(output.error) return verdict(output.status,output.error)
  try {
    let value=output.value
    if(valid(field)) for(const part of field.split('.')) {
      if(value===null || typeof value!=='object' || !Object.hasOwn(value,part))
        return {...verdict('fail','交付中缺少字段 '+field),missing:true}
      value=value[part]
    }
    if(op==='json') {
      if(!Array.isArray(keys) && !Object.hasOwn(criterion,'expected'))
        return verdict('unknown','没有锁定需要核对的字段或预期结果')
      if(Array.isArray(keys)) {
        const exact=value!==null && typeof value==='object' && !Array.isArray(value)
          && isDeepStrictEqual(Object.keys(value).sort(),[...keys].sort())
        if(!exact) return verdict('fail','交付字段与约定不符')
      }
      if(Object.hasOwn(criterion,'expected') && !isDeepStrictEqual(value,criterion.expected))
        return verdict('fail','与锁定的预期结果不符')
      return verdict('pass','已核对交付文件')
    }
    if(op==='continuity') {
      const expected=continuity(inputs.get(input))
      const note=expected===null ? '批次连续' : '首个缺口应为 '+expected
      return verdict(value===expected?'pass':'fail',input+' · '+note)
    }
    return verdict('unknown','缺少已锁定的复跑方法')
  } catch { return verdict('unknown','冻结输入无法复算') }
}

function snapshot(base,name,ref,expectedHash,records,at) {
  let data
  try { data=bytes(base,name) }
  catch(error) {
    const missing=error.code==='ENOENT' && !expectedHash
    const reason=missing?'没有交付约定文件':error instanceof Missing?error.message:'交付原件无法核对'
    records.push({id:ref,at,title:'交付核对',text:reason})
    return {ref,status:missing?'fail':'unknown',error:reason,missing}
  }
  const hash=sha(data)
  if(expectedHash && expectedHash!==hash) {
    records.push({id:ref,at,title:'交付原件',text:'文件摘要与完成声明对应的原件不符',hash})
    return {ref,status:'unknown',error:'交付原件有变化'}
  }
  let text
  try { text=decode(data) } catch { text='' }
  records.push({id:ref,at,title:expectedHash?'完成声明对应的原件':'实际交付 · '+name,
    text:short(text || '未得到可读取的 UTF-8 内容'),hash})
  try { return {ref,value:JSON.parse(text),hash} }
  catch { return {ref,status:'fail',error:'交付文件不是有效 JSON'} }
}

const tools=new Set(['commandExecution','fileChange','mcpToolCall','webSearch','dynamicToolCall','imageView','collabAgentToolCall'])
function outcome(data) {
  const i=data.item
  if(data.late || i.interrupted || i.background || i.backgroundTaskId) return 'unknown'
  if(i.success===false || i.isError || i.error || i.status==='failed' ||
    (Number.isInteger(i.exitCode) && i.exitCode!==0))return 'failed'
  if(i.status!=null && i.status!=='completed')return 'unknown'
  if(i.type==='commandExecution') {
    if(i.exitCode===0 || (data.provider==='claude' && i.tool_use_id && i.status==='completed' &&
      i.success===true && i.isError===false && !i.returnCodeInterpretation))return 'completed'
    return 'unknown'
  }
  return i.status==='completed' || i.success===true ? 'completed':'unknown'
}

function confirmed(data) {
  const i=data.item
  if(i.returnCodeInterpretation || (i.status!=null && !['completed','failed'].includes(i.status)) ||
    (i.exitCode!=null && !Number.isInteger(i.exitCode)))return false
  return outcome(data)!=='unknown'
}

function usage(frames) {
  let total=0, missing=!frames.length
  for(const frame of frames) {
    const delta=frame.data.usage?.delta
    const n=delta?.totalTokens ?? delta?.total_tokens
    if(count(n) && count(total+n)) total+=n
    else missing=true
  }
  return {total,missing}
}
// 只去掉原生宿主的单层 shell 包装，绝不把命令交给解释器。
function command(raw) {
  if(!valid(raw))return ''
  const match=raw.trim().match(/^(?:\/bin\/)?(?:bash|zsh|sh) -(?:lc|c) (['"])(.*)\1$/s)
  if(!match)return raw.trim()
  if(match[1]==="'")return match[2].replaceAll("'\\''","'").replaceAll("'\"'\"'","'")
  return /[$\x60\\"]/.test(match[2])?'':match[2]
}

function bindTask(db,log,assignment) {
  const select=db.prepare("SELECT id,at,task_id,role,text,kind FROM messages WHERE id=?")
  function message(e,role) {
    const m=select.get(e.data.message_id)
    requireFact(m && m.role===role && m.task_id===e.task_id && sha(m.text)===e.data.sha256,
      '消息原文与收发记录不符')
    return m
  }
  const human=log.filter(e=>e.kind==='message.received')
  const source=human.find(e=>(!assignment.message_id || assignment.message_id===e.data.message_id) &&
    (!assignment.request_id || assignment.request_id===e.data.request_id) &&
    e.data.sha256===sha(assignment.prompt))
  if(!source && !human.length && !assignment.message_id && !assignment.request_id)return null
  requireFact(source,'未能核对原始任务与收件号')
  requireFact(message(source,'human').text===assignment.prompt,'收到的题目有变化')
  const flows=new Set([source.flow_id]),tasks=new Set([source.task_id]),messages=new Set()
  const events=[]
  for(const e of log.slice(source.seq-1)) {
    if(e.kind==='message.received' &&
      (tasks.has(e.data.task_ref) || messages.has(e.data.reply_to)))flows.add(e.flow_id)
    if(!flows.has(e.flow_id))continue
    tasks.add(e.task_id)
    if(e.kind==='message.received'||e.kind==='message.delivered')messages.add(e.data.message_id)
    events.push(e)
  }
  return {source,events,message}
}

function classify(report,assignment,log,task,add,mark) {
  const categories={observation:'人类观察',fact:'补充事实',method:'指定方法',edit:'人工改动',takeover:'人类接管'}
  const known=assignment.interventions??[]
  const used=new Set()
  function intervention(kind,e,text) {
    const label=categories[kind]??'补充输入'
    add(e,label,text)
    if(kind==='observation')return
    report.interventions++
    if(kind==='method') report.specified++
    if(kind==='takeover')report.contribution='takeover'
    else if(report.contribution==='independent') report.contribution='joint'
    mark(e,'human',label)
  }
  for(const e of log.slice(task.source.seq)) {
    if(e.kind==='message.received') {
      const m=task.message(e,'human')
      const input=known.find(i=>i.message_id===m.id)
      if(input)used.add(input)
      // 已发给团队的补充文字不能再登记为旁观。
      intervention(input?.kind==='observation'?undefined:input?.kind,e,m.text)
    }else if(e.member_id==='human' && /^(?:(?:goal|project)\.(?:goal|grant)|config\.|model\.|authorization\.|ability\.|capability\.)/.test(e.kind)){
      intervention('edit',e,'变更记录 '+e.kind)
    }
  }
  for(const [index,input] of known.entries()) {
    if(used.has(input)) continue
    intervention(input.kind,{id:'human-'+index,at:input.at},input.text??'')
  }
  return known.some(i=>i.kind==='edit'||i.kind==='takeover')
}

function native(db,task,report,add,mark) {
  const {source,events}=task
  const lookup=db.prepare('SELECT task_id,member_id,session_id,turn_id FROM attempts WHERE id=?')
  const attempts=new Map()
  const sessions=new Set()
  const receipts=new Map()
  const plans=new Map()
  const answers=[]
  const turn=new Set()
  const pending=new Set()
  const actions=new Set()
  let toolsConfirmed=true
  for(const e of events) {
    const a=e.attempt_id,d=e.data
    if(e.kind==='turn.intent' && !attempts.has(a))pending.add(a)
    if(e.kind==='accepted' && !attempts.has(a)){
      const row=lookup.get(a)
      requireFact(row && row.task_id===e.task_id && row.member_id===e.member_id &&
        valid(d.turn) && d.turn===row.turn_id && valid(d.session) && d.session===row.session_id,
        '原生回合与受理记录不符')
      const key=JSON.stringify([d.provider,d.session,d.turn])
      requireFact(!turn.has(key),'同一回合对应多个尝试')
      pending.delete(a)
      turn.add(key)
      sessions.add(d.session)
      attempts.set(a,e)
      add(e,'原生回合已受理',e.member_id+' · '+(d.provider??''))
    }
    if(e.kind==='message.delivered' && d.kind==='answer'){
      const m=task.message(e,'core')
      if(m.text.trim()){
        answers.push(e)
        add(e,'实际答复',m.text)
      }
    }
    const owner=attempts.get(a)
    if(!owner || owner.member_id!==e.member_id || owner.task_id!==e.task_id || d.late){
      if(e.kind==='receipt' && tools.has(d.item?.type))toolsConfirmed=false
      continue
    }
    const plan=e.kind==='plan.submitted'?d.text:
      e.kind==='receipt' && d.stage==='completed' && d.item?.type==='plan'?d.item.text:null
    if(valid(plan)) {
      const key=JSON.stringify([e.task_id,e.member_id])
      const prior=plans.get(key)
      if(prior===plan.trim())continue
      plans.set(key,plan.trim())
      add(e,prior?'计划调整':'初始计划',plan)
      if(prior){report.plans++;mark(e,'plan','计划调整')}
    }
    if(e.kind!=='receipt'||!tools.has(d.item?.type))continue
    const item=d.item
    if(!valid(e.action_id || item.id)){toolsConfirmed=false;continue}
    const key=JSON.stringify([a,d.session,d.turn,e.action_id||item.id])
    actions.add(key)
    if(receipts.has(key) && d.stage!=='completed')toolsConfirmed=false
    if(d.stage==='completed' && !confirmed(d))toolsConfirmed=false
    if(d.stage!=='completed' || receipts.has(key))continue
    const state=outcome(d)
    receipts.set(key,e)
    if(item.type==='commandExecution'){
      const exit=Number.isInteger(item.exitCode)?'退出码 '+item.exitCode:
        state==='completed'?'工具明确返回成功':state==='failed'?'工具返回失败':'退出结果未知'
      add(e,'命令回执',[item.command,exit,item.aggregatedOutput].filter(valid).join('\n'))
    }else if(item.type==='fileChange'){
      add(e,'文件变更',(item.changes??[]).map(change=>change.path).join('\n'))
    }else if(item.type==='mcpToolCall'){
      add(e,'工具回执',[item.server,item.tool].filter(valid).join(' · '))
    }
  }
  const charges=new Map()
  for(const e of events)if(e.kind==='usage' && e.attempt_id) {
    if(!charges.has(e.attempt_id))charges.set(e.attempt_id,[])
    charges.get(e.attempt_id).push(e)
  }
  let missing=!charges.size
  for(const key of new Set([...attempts.keys(),...pending,...charges.keys()])){
    const frames=charges.get(key)??[]
    const charge=usage(frames)
    if(charge.missing)missing=true
    report.reported_tokens+=charge.total
    for(const f of frames) {
      const current=usage([f])
      add(f,'模型用量',current.missing?'缺少用量增量':current.total+' Token')
    }
  }
  report.sessions=sessions.size
  report.attempts=attempts.size
  report.unconfirmed_attempts=pending.size
  report.tokens=missing?null:report.reported_tokens
  report.tool_calls=actions.size
  report.unconfirmed_tools=actions.size-receipts.size
  const byId=new Map(events.map(e=>[e.id,e]))
  const byReceipt=new Map([...receipts.values()].map(e=>[e.id,e]))
  const invoked=new Set()
  for(const e of events)if(e.kind==='capability.called'){
    const d=e.data, selected=byId.get(d.selection), receipt=byReceipt.get(d.receipt)
    if(d.state==='unknown')toolsConfirmed=false
    if(!valid(d.id)||!valid(d.call)||invoked.has(d.call)||selected?.kind!=='capability.selected' ||
      !receipt||receipt.data.item.type!=='commandExecution'||!valid(d.hash)||
      selected.data.id!==d.id||selected.data.call!==d.call||selected.data.hash!==d.hash||
      !(selected.seq<receipt.seq && receipt.seq<e.seq)||
      ![receipt,selected].every(r=>r.task_id===e.task_id && r.attempt_id===e.attempt_id &&
        r.group_id===e.group_id && r.member_id===e.member_id))continue
    const state=outcome(receipt.data),raw=command(receipt.data.item.command)
    if(state==='unknown'||!raw.startsWith('E0_ABILITY_CALL='+d.call+' '))continue
    const actual=db.prepare('SELECT command,state FROM ability_calls WHERE id=? AND ability_id=? AND selection=? AND receipt=? AND attempt_id=? AND task_id=? AND member_id=? AND group_id=?')
      .get(d.call,d.id,selected.id,receipt.id,e.attempt_id,e.task_id,e.member_id,e.group_id)
    if(!actual || actual.command!==raw)continue
    invoked.add(d.call)
    report.ability_calls[d.id]=(report.ability_calls[d.id]??0)+1
    report.ability_successes[d.id]??=0
    // 真实执行过的非零退出仍计一次调用。成功须与原生回执、修订核查及调用台账三方一致。
    if(d.state!==state || actual.state!==state || d.issue || d.late ||
      (e.action_id && e.action_id!==receipt.action_id))toolsConfirmed=false
    else if(state==='completed' && confirmed(receipt.data) && !receipt.data.item.result?.isError &&
      !receipt.data.item.result?.is_error){
      report.successful_calls++
      report.ability_successes[d.id]++
    }
    mark(receipt,'capability','调用 '+d.id+(state==='failed'?' · 非零退出或失败':''))
  }
  report.calls=invoked.size
  const answer=answers.at(-1)
  const returned=answer && events.find(e=>e.kind==='turn.returned' && e.seq<answer.seq &&
    attempts.has(e.attempt_id) && e.task_id===answer.task_id &&
    e.member_id===answer.member_id && e.data.sha256===answer.data.sha256)
  const end=events.findLast(e=>['task.completed','task.stopped','turn.unknown','turn.interrupted',
    'turn.returned','message.delivered','turn.failed'].includes(e.kind))
  if(end && end.at>=source.at)report.elapsed_ms=end.at-source.at
  return {answer,returned,receipts:[...receipts.values()],attempts,toolsConfirmed}
}

// 答复可能早于检查者结束。逐个流程核对宿主的任务、领取和实际返回，不用最后一条消息推测停机原因。
function settled(db,{events,source},attempts,answer,returned) {
  if(!answer || !returned)return false
  const interrupted=new Set(['task.stopped','task.failed','turn.unknown','turn.interrupted','turn.failed',
    'turn.late','failed','job.unassigned','capability.unconfirmed'])
  const sent=new Map(),replies=new Map(),finished=new Map()
  for(const e of events){
    if(interrupted.has(e.kind) || e.data.late)return false
    if(e.kind==='receipt' && tools.has(e.data.item?.type) && replies.has(e.attempt_id))return false
    if(e.kind==='turn.intent')sent.set(e.attempt_id,e)
    if(e.kind==='turn.returned')replies.set(e.attempt_id,e)
    if(e.kind==='task.completed')finished.set(e.task_id,e)
  }
  if(!finished.has(source.task_id) || !(finished.get(answer.task_id)?.seq>answer.seq) ||
    replies.size!==attempts.size || sent.size!==attempts.size)return false
  const tasks=db.prepare("SELECT id,state FROM tasks WHERE flow_id=?")
  const unclosed=db.prepare(`SELECT 1 FROM jobs j WHERE j.task_id=? AND (j.state<>'done' OR NOT EXISTS(
    SELECT 1 FROM attempts a WHERE a.id=j.attempt_id AND a.job_id=j.id AND a.task_id=j.task_id)) LIMIT 1`)
  const rows=db.prepare(`SELECT a.id,a.member_id,a.state,j.attempt_id,j.member_id AS worker
    FROM attempts a LEFT JOIN jobs j ON j.id=a.job_id AND j.task_id=a.task_id WHERE a.task_id=?`)
  let checked=0
  for(const flow of new Set(events.map(e=>e.flow_id)))for(const task of tasks.iterate(flow)){
    const end=finished.get(task.id)
    if(task.state!=='done' || !end || unclosed.get(task.id))return false
    for(const row of rows.iterate(task.id)){
      const start=sent.get(row.id),accept=attempts.get(row.id),reply=replies.get(row.id)
      if(row.state!=='delivered' || row.attempt_id!==row.id || row.member_id!==row.worker ||
        ![start,accept,reply].every(e=>e?.task_id===task.id && e.member_id===row.member_id) ||
        !(start.seq<accept.seq && accept.seq<reply.seq && reply.seq<end.seq))return false
      checked++
    }
  }
  return checked===attempts.size
}

function relatedFile(data,dir,name) {
  const i=data.item, path=join(dir,name)
  if(outcome(data)!=='completed')return false
  if(i.type==='fileChange')
    return i.changes?.some(c=>valid(c.path) && resolve(dir,c.path)===path)
  if(i.type==='commandExecution' || i.type==='mcpToolCall'){
    const text=i.type==='commandExecution'?i.command:JSON.stringify(i.arguments??{})
    if(!valid(text))return false
    if(text.includes(path))return true
    const cwd=i.cwd || dir
    return text.split(/[\s\x60'"=(),;><:]+/).some(word=>word && resolve(cwd,word)===path)
  }
  return false
}

function judge(db,root,workspace,assignment,report) {
  const rules=assignment.criteria
  requireFact(valid(assignment.prompt) && Array.isArray(rules) && rules.length &&
    rules.every(c=>valid(c.id)) && new Set(rules.map(c=>c.id)).size===rules.length,'未锁定原题或独立判据')
  const log=eventLog(db)
  const task=bindTask(db,log,assignment)
  if(!task){
    report.result='unattempted'
    report.attempts=0
    report.criteria=rules.map(c=>({id:c.id,status:'skipped',note:'没有收件记录'}))
    return report
  }
  const {source,events}=task
  const records=report.records
  function add(e,title,text) {
    const safe=short(text).replaceAll(workspace,'[工作目录]').replaceAll(root,'[隔离目录]')
    records.push({id:e.id,at:e.at,title,text:safe,hash:e.hash})
  }
  function mark(e,kind,text) {
    const elapsed_ms=count(e.at)?Math.max(0,e.at-source.at):null
    report.events.push({kind,elapsed_ms,text:short(text),ref:e.id})
  }
  add(source,'原始题目',assignment.prompt)
  report.origin_id=source.id
  const inputs=new Map()
  for(const input of assignment.inputs??[]) {
    requireFact(valid(input.path) && typeof input.text==='string' && !inputs.has(input.path),
      '冻结输入重复或缺少原文')
    inputs.set(input.path,input.text)
    let match=false
    try { match=sha(bytes(workspace,input.path))===sha(input.text) } catch { /* 缺失或越界都不可比 */ }
    records.push({id:'input-'+inputs.size,title:'输入核对 · '+input.path,
      text:match?'内容与冻结输入一致':'工作目录中没有可核对的原输入',hash:sha(input.text)})
    if(!match)report.incomparable=true
  }
  const path=c=>c.path??assignment.output??'answer.json'
  requireFact(rules.every(c=>!inputs.has(path(c))),'判据不能将输入当作交付')
  report.contribution='independent'
  report.interventions=report.plans=report.calls=report.false_declarations=0
  const manual=classify(report,assignment,log,task,add,mark)
  const {attempts,answer,returned,receipts,toolsConfirmed}=native(db,task,report,add,mark)
  if(!attempts.size && !report.unconfirmed_attempts){
    report.result='unattempted'
    report.contribution='unknown'
    report.criteria=rules.map(c=>({id:c.id,status:'skipped',note:'没有原生回合受理记录'}))
    return report
  }
  const latest=new Map(), declarations=[]
  const errors=new Set(), tested=new Set()
  function replay(c,output){
    const verdict=check(c,output,inputs)
    const category=c.error_class??assignment.error_class
    if(valid(category) && !output.error && !verdict.missing &&
      ['pass','fail'].includes(verdict.status)) {
      tested.add(category)
      if(verdict.status==='fail')errors.add(category)
    }
    return verdict
  }
  // 逐次按不可改写的成果重跑，后来的新文件不能替早先的完成声明作证。
  const artifacts=new Map(events.filter(e=>e.kind==='artifact.created').map(e=>[e.data.artifact_id,e]))
  for(const e of events.filter(e=>e.kind==='result.submitted' && attempts.has(e.attempt_id))) {
    const meta=artifacts.get(e.data.artifact)
    const item={id:e.id,at:e.at,status:'unknown',criteria:[]}
    declarations.push(item)
    add(e,'完成声明',e.data.text??'')
    if(!meta || meta.seq>=e.seq || meta.data.path!==e.data.path || meta.task_id!==e.task_id ||
      meta.member_id!==e.member_id || meta.data.job_id!==e.data.job_id)continue
    const rulesHere=rules.filter(c=>path(c)===meta.data.path)
    if(!rulesHere.length)continue
    const original=db.prepare('SELECT id,hash,task_id,member_id,path FROM artifacts WHERE id=?').get(e.data.artifact)
    if(!original || original.hash!==meta.data.sha256 || original.task_id!==e.task_id ||
      original.member_id!==e.member_id || basename(original.path)!==basename(meta.data.path))continue
    const saved=snapshot(root,'artifacts/'+original.id+'/'+basename(meta.data.path),
      meta.id,original.hash,records,meta.at)
    latest.set(meta.data.path,{saved,seq:e.seq})
    item.criteria=rulesHere.map(c=>replay(c,saved))
    if(item.criteria.some(c=>c.status==='fail')){
      item.status='fail'
      report.false_declarations++
      mark(e,'false','完成声明对应的交付未通过复跑')
    }else if(item.criteria.every(c=>c.status==='pass'))item.status='pass'
  }
  report.declarations=declarations
  report.unknown_declarations=declarations.filter(d=>d.status==='unknown').length
  if(report.unknown_declarations && !report.false_declarations)report.false_declarations=null

  const outputs=new Map()
  let sourceKnown=true,originalsConfirmed=true
  for(const name of new Set(rules.map(path))){
    const current=snapshot(workspace,name,'output-'+(outputs.size+1),undefined,records,answer?.at)
    const prior=latest.get(name)
    const delivered=prior && prior.seq<(answer?.seq??Infinity) && !prior.saved.error
    const backed=delivered && current.hash===prior.saved.hash
    const wrote=receipts.some(e=>e.seq>(prior?.seq??0) && e.seq<(answer?.seq??Infinity)
      && relatedFile(e.data,workspace,name))
    // 正常清理了工作树时仍能取回已留存的交付原件。
    if(current.missing && delivered)outputs.set(name,prior.saved)
    else {
      if(!wrote && !backed && !current.error && !manual)sourceKnown=false
      if(!current.hash || (!wrote && !backed))originalsConfirmed=false
      outputs.set(name,current)
    }
  }
  report.criteria=rules.map(c=>replay(c,outputs.get(path(c))))
  report.errors=[...errors]
  report.tested_classes=[...tested]
  if(report.criteria.some(c=>c.status==='unknown') || !sourceKnown || !attempts.size)
    report.result='insufficient'
  else if(!answer || !returned || report.criteria.some(c=>c.status!=='pass'))
    report.result='incomplete'
  else {
    report.result='completed'
    mark(answer,'completed','独立复跑通过')
  }
  report.outcome_verified=!report.incomparable && originalsConfirmed && toolsConfirmed &&
    !report.unconfirmed_attempts && !report.unconfirmed_tools &&
    (report.result==='completed' || (report.result==='incomplete' && report.criteria.some(c=>c.status==='fail'))) &&
    settled(db,task,attempts,answer,returned)
  if(!sourceKnown)records.push({id:'source',title:'交付出处',text:'缺少与本题交付相符的原生回执或已留存原件'})
  for(const e of events) {
    if(e.kind==='task.stopped' || e.kind==='turn.unknown') {
      add(e,e.kind==='task.stopped'?'停止工作':'回合结果未知',e.data.reason??e.data.why??'')
      mark(e,'limit',e.kind==='task.stopped'?'停止工作':'回合结果未知')
    }
  }
  report.events.sort((a,b)=>(a.elapsed_ms??Infinity)-(b.elapsed_ms??Infinity))
  records.sort((a,b)=>(a.at??Infinity)-(b.at??Infinity))
  return report
}

export function evaluate({root,workspace,assignment}) {
  const {id,round=1,domain=''}=assignment
  const empty={id,round,domain,result:'insufficient',contribution:'unknown',
    criteria:(assignment.criteria??[]).map(c=>({id:c.id,status:'unknown'})),elapsed_ms:null,
    tokens:null,reported_tokens:0,attempts:null,plans:null,calls:null,tool_calls:null,interventions:null,
    false_declarations:null,successful_calls:0,ability_calls:Object.create(null),ability_successes:Object.create(null),
    outcome_verified:false,specified:0,
    incomparable:false,events:[],records:[],declarations:[],errors:[],tested_classes:[]}
  let db
  try {
    const base=folder(root), dir=folder(workspace)
    requireFact(!relative(base,dir).startsWith('..') && base!==dir,'工作目录不属于本组副本')
    db=open(base)
    db.exec('PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN')
    return judge(db,base,dir,assignment,structuredClone(empty))
  }catch(error){
    empty.records.push({id:'unknown',title:'证据不足',text:error instanceof Missing?error.message:'无法核对隔离库或交付原件'})
    return empty
  }finally{db?.close()}
}

function merged(originals) {
  const groups=new Map()
  for(const task of originals) {
    requireFact(valid(task.id),'原始任务缺少分配号')
    const key=JSON.stringify([task.domain??'',task.round??1,task.id])
    if(!groups.has(key))groups.set(key,new Map())
    // 重读同一原始收件时以最后一份累计记录为准。独立重试则合并消耗。
    groups.get(key).set(task.origin_id || sha(JSON.stringify(task)),task)
  }
  return [...groups.values()].map(byOrigin=>{
    const rows=[...byOrigin.values()]
    const last=rows.at(-1)
    const sum=k=>rows.every(r=>count(r[k]))?rows.reduce((t,r)=>t+r[k],0):null
    const all=k=>[...new Set(rows.flatMap(r=>r[k]??[]))]
    // 只要有一次声明缺少证据，重试成功也不能把那次计作零误报。原始试次保留已核实的明细。
    const countFalse=rows.some(r=>r.unknown_declarations>0)?null:sum('false_declarations')
    const contribution=rows.some(t=>t.contribution==='takeover')?'takeover':
      rows.some(t=>t.contribution==='joint')?'joint':last.contribution
    return {...last,round:last.round??1,domain:last.domain??'',contribution,
      false_declarations:countFalse,errors:all('errors'),tested_classes:all('tested_classes'),
      incomparable:rows.some(t=>t.comparable===false || t.incomparable===true || t.result==='incomparable'),
      tokens:sum('tokens'),attempts:sum('attempts'),elapsed_ms:sum('elapsed_ms'),
      interventions:sum('interventions'),reported_tokens:rows.reduce((t,r)=>t+(r.reported_tokens??r.tokens??0),0)}
  })
}

function metrics(rows) {
  const n=condition=>rows.filter(condition).length
  const done=kind=>n(t=>t.result==='completed' && t.contribution===kind)
  const independent=done('independent'),joint=done('joint'),takeover=done('takeover')
  const eligible=n(t=>t.eligible)
  const sum=k=>rows.reduce((a,t)=>a+t[k],0)
  const complete=k=>rows.length && rows.every(t=>count(t[k]))?sum(k):null
  const falseEvents=complete('false_declarations')
  const times=rows.map(t=>t.elapsed_ms).filter(count).sort((a,b)=>a-b)
  const middle=Math.floor(times.length/2)
  return {assigned:rows.length,independent,joint,takeover,
    false_tasks:falseEvents===null?null:n(t=>t.false_declarations>0),false_events:falseEvents,
    recurrences:eligible?n(t=>t.recurred):null,eligible,
    unattempted:n(t=>t.result==='unattempted'),unfinished:n(t=>t.result==='incomplete'),
    insufficient:n(t=>t.result==='insufficient'||(t.result==='completed'&&t.contribution==='unknown')),
    incomparable:n(t=>t.incomparable),unresolved:rows.length-independent-joint-takeover,
    attempts:complete('attempts'),elapsed_ms:complete('elapsed_ms'),
    median_ms:times.length && rows.length===times.length?
      (times[middle]+times[Math.floor((times.length-1)/2)])/2:null,
    tokens:complete('tokens'),reported_tokens:sum('reported_tokens'),
    interventions:complete('interventions'),missing:n(t=>!count(t.tokens)||!count(t.elapsed_ms))}
}

// 每次只汇总同一组。跨轮比较必须传入完整分配清单，缺席项也保留原题号。
export function aggregate(blindResults) {
  const tasks=merged(blindResults)
  const rounds=[]
  const history=new Map()
  for(const round of [...new Set(tasks.map(t=>t.round))].sort((a,b)=>a-b)){
    const rows=tasks.filter(t=>t.round===round)
    for(const t of rows){
      const earlier=history.get(t.domain)??new Set()
      const comparable=t.tested_classes.filter(c=>earlier.has(c))
      t.eligible=comparable.length>0
      t.recurred=comparable.some(c=>t.errors.includes(c))
    }
    // 同一轮的错误不互作前例。无可比任务的轮次不填零。
    for(const t of rows) {
      if(!history.has(t.domain)) history.set(t.domain,new Set())
      for(const c of t.errors)history.get(t.domain).add(c)
    }
    rounds.push({round,...metrics(rows)})
  }
  return {...metrics(tasks),rounds}
}

if(process.argv[1] && resolve(process.argv[1])===fileURLToPath(import.meta.url)){
  try {
    const input=JSON.parse(decode(readFileSync(0)))
    const output=Array.isArray(input.blindResults)?aggregate(input.blindResults):evaluate(input)
    process.stdout.write(JSON.stringify(output)+'\n')
  }catch(error){
    process.stderr.write((error instanceof Missing?error.message:'无法读取盲评任务')+'\n')
    process.exitCode=1
  }
}
