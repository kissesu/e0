// 在 import 成功、调度重新启动之前，独立核对来源与新库。输出只含汇总和固定检查项名。
import { DatabaseSync } from 'node:sqlite'
import { createHash } from 'node:crypto'
import { lstatSync, readFileSync, realpathSync } from 'node:fs'

const tables = ['inbox', 'inference', 'media', 'messages', 'notes', 'runs', 'settings', 'timers', 'watch']
const authors = new Map([['你', ''], ['宿主', ''], ['协调者', 'co-1'], ['研究者', 're-1'],
  ['工程师', 'en-1'], ['验证者', 've-1'], ['协调者的检查者', 'ch-1'],
  ['研究者的检查者', 'ch-2'], ['工程师的检查者', 'ch-3']])
const members = ['', ...[...authors.values()].filter(Boolean)]
const sha = value => createHash('sha256').update(value).digest('hex')
const ms = value => value * 1000
const rows = (db, sql, ...args) => db.prepare(sql).all(...args)
const row = (db, sql, ...args) => db.prepare(sql).get(...args)
const count = (db, table) => row(db, 'SELECT count(*) n FROM ' + table).n
const canonical = value => JSON.stringify(value, (_, v) =>
  v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.keys(v).sort().map(k => [k,v[k]])) : v)
let stage = '参数'
const check = ok => { if (!ok) throw new Error() }
const match = (actual, expected) => {
  check(actual !== undefined)
  for (const [key, value] of Object.entries(expected)) check(actual[key] === value)
}
function file(name) {
  check(realpathSync(name) === name && lstatSync(name).isFile())
  return name
}
function open(name) {
  const db = new DatabaseSync(file(name), {readOnly: true, allowExtension: false})
  db.exec('PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN')
  check(row(db, 'PRAGMA integrity_check').integrity_check === 'ok')
  check(!row(db, 'PRAGMA foreign_key_check'))
  return db
}

// 出厂能力行按文字摘要识别。用户增加或改写的能力须保留在输出中。
const factory = new Set([
  'abc93e76d0968feca7ac','cc413fb35f16225d7dda','63566ad902b40d992de4','ba785eb84adcae8e6fb0',
  'a83323b640d4a9266f90','3636198c61f58821072e','80cca7ee080056d6102c','5a3dd90321c1e3e00888',
  'd7d178578f92ec0ee36e','958ae153e43c59730bf1','6de12ea9e7f211b0403e','9363fa225ea81fa5a10e',
  '633d01b89cafde74e3ee','cf6e2834c908387acfff'
])
function sections(text) {
  const hits = [...text.matchAll(/^[ \t]*## (角色|能力|职责|规范)[ \t]*\r?$/gm)]
  check(hits.map(x => x[1]).join('') === '角色能力职责规范')
  const start = hits[1].index + hits[1][0].trimEnd().length
  return {header:text.slice(0,hits[0].index), role:text.slice(hits[0].index,start),
    abilities:text.slice(start,hits[2].index), duties:text.slice(hits[2].index,hits[3].index), rules:text.slice(hits[3].index)}
}
function verifyConfig(db, src, dst, map) {
  let roleChanges = 0, edits = 0
  const oldRole = '核心群是 e0 核心团队中直接与人类协作的 Agent 群'
  const newRole = '核心群就是 e0 的核心团队，也是唯一直接与人类协作的 Agent 群'
  for (const [index, member] of members.entries()) {
    const suffix = member ? 'members/' + member + '/AGENT.md' : 'GROUP.md'
    const target = 'groups/core/' + suffix
    const before = readFileSync(file(src + '/config/' + suffix),'utf8')
    const after = readFileSync(file(dst + '/' + target),'utf8')
    const {current, details} = map('config',index)
    check(current === target)
    match(details, {member_id:member,source_sha256:sha(before),sha256:sha(after)})
    match(row(db,'SELECT text FROM config_revisions WHERE rev=?',sha(after)), {text:after})
    const name = member ? row(db,"SELECT name FROM members WHERE id=? AND group_id='core'",member).name : '核心群'
    const prefix = '# ' + name + '\n\n## 角色\n'
    const original = row(db,'SELECT text FROM config_revisions WHERE instr(text,?)=1 ORDER BY rowid LIMIT 1',prefix)
    const generated = sections(original.text).abilities
    check(generated.trim().length > 0)
    const a = sections(before), b = sections(after)
    if (!member) {
      roleChanges = a.role.split(oldRole).length - 1
      a.role = a.role.replaceAll(oldRole,newRole)
    }
    match(b,{header:a.header,role:a.role,abilities:generated,duties:a.duties})
    check(b.rules.startsWith(a.rules))
    const occupied = new Set([a.header,a.role,generated,a.duties,a.rules].join('\n').split('\n').map(s => s.trim()))
    const extra = []
    for (const line of a.abilities.split(/\r?\n/)) {
      const content = line.trim()
      if (!content || factory.has(sha(content).slice(0,20)) || occupied.has(content)) continue
      extra.push(line)
      occupied.add(content)
    }
    const suffixText = extra.length ? (a.rules.endsWith('\n') ? '' : '\n') + extra.join('\n') + '\n' : ''
    check(b.rules === a.rules + suffixText)
    edits += extra.length
  }
  return {files:members.length, role_changes:roleChanges, preserved_ability_edits:edits}
}

function verify(src,dst,old,db) {
  stage = '来源表及映射'
  const counts = Object.fromEntries(tables.map(k => [k,count(old,k)]))
  check(counts.settings === 1 && counts.inference === 1)
  check(rows(old,"SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'").length === tables.length)
  for (const [entity,expected] of Object.entries({...counts,config:members.length})) {
    const found = row(db,'SELECT count(*) n, count(DISTINCT current) distinct_ids FROM legacy_map WHERE entity=?',entity)
    check(found.n === expected && found.distinct_ids === expected)
  }
  check(count(db,'legacy_map') === Object.values(counts).reduce((a,b)=>a+b, members.length))
  const map = (entity,key) => {
    const entry = row(db,'SELECT current,details FROM legacy_map WHERE entity=? AND original=?',entity,key)
    return {current:entry.current,details:JSON.parse(entry.details)}
  }
  stage = '记录顺序及摘要'
  let previous = ''
  for (const {seq,hash,...event} of db.prepare('SELECT * FROM events ORDER BY seq').iterate()) {
    check(event.prev_hash === previous)
    event.data = JSON.parse(event.data)
    check(sha(canonical(event)) === hash)
    previous = hash
  }
  stage = '偏好设置、暂停与模型'
  const prefs = row(old,'SELECT paused,generation FROM settings')
  const model = row(old,'SELECT model,effort FROM inference WHERE id=1')
  const settings = row(db,'SELECT * FROM settings WHERE id=1')
  match(settings,{...model,provider:'codex',follows_paused:prefs.paused,generation:prefs.generation})
  match(map('settings',1).details,prefs)
  match(map('inference',1).details,model)
  check(count(db,'sessions') === 0)
  const summary = JSON.parse(settings.imported)
  match(summary.counts,counts)
  stage = '收件、任务、原请求及未决状态'
  const inbox = new Map()
  const states = {done:0,failed:0,unknown:0,stopped:0,queued:0}
  const attempts = {delivered:0,failed:0,unknown:0,stopped:0,unsent:0}
  const saw = {messages:0,requests:0,media_bytes:0,pending_watch:0}
  const sourceMessages = rows(old,'SELECT * FROM messages ORDER BY id')
  const humans = new Map()
  const replies = new Map()
  for (const m of sourceMessages) {
    if (m.role === '你' && !humans.has(m.event)) humans.set(m.event,m)
    if (!['你','宿主'].includes(m.role)) replies.set(m.event,authors.get(m.role))
  }
  for (const r of rows(old,'SELECT * FROM inbox ORDER BY id')) {
    const run = row(old,'SELECT * FROM runs WHERE event=?',r.id)
    const human = humans.get(r.id)
    const source = human ? map('messages',human.id).current : ''
    const watch = r.kind === '复核方案'
    const timer = r.kind === '提醒'
    const state = new Map([['完成','done'],['失败','failed'],['已停止','stopped'],['中断','unknown'],
      ['运行中',run?.external === 0 ? 'queued':'unknown'],['等待',run?.external === 1 ? 'unknown':'queued']]).get(r.state)
    check(state)
    const {current,details:d} = map('inbox',r.id)
    match(d,{kind:r.kind,at:ms(r.at),original:r.id,key:r.key,state:r.state,result:r.result,
      sha256:sha(r.text),source:'personal',mapped_state:state,message_id:source})
    if (!human) check(d.text === r.text)
    else check(human.text === r.text)
    const event = row(db,'SELECT kind,task_id,data FROM events WHERE id=?',current)
    match(event,{kind:'personal.inbox',task_id:d.task_id})
    match(JSON.parse(event.data),{original:r.id,sha256:sha(r.text),message_id:source,mapped_state:state})
    const work = !!run || watch || timer || r.kind === 'say' || ['queued','unknown'].includes(state)
    check(!!d.task_id === work)
    const task = d.task_id && row(db,'SELECT * FROM tasks WHERE id=?',d.task_id)
    const caller = watch ? 're-1' : 'co-1'
    if (work) {
      match(task,{source,group_id:'core',project_id:'',created_at:ms(r.at),updated_at:ms(run?.updated ?? r.at),
        member_id:replies.get(r.id) ?? (run || state === 'queued' ? caller : ''),
        provider:'codex',model:run?.model ?? model.model,effort:run?.effort ?? model.effort,
        origin:watch ? 'watch' : timer ? 'timer':'human', snapshot:d.task_id})
      if (watch && state === 'queued') check(['stopped','done','queued'].includes(task.state))
      else check(task.state === state)
      check(task.cleaned === Number(task.state !== 'queued'))
      states[task.state]++
    }
    if (r.kind === 'say' && r.key.startsWith('user:')) {
      const request_id = r.key.slice(5)
      const media = rows(old,'SELECT id FROM media WHERE event=? ORDER BY id',r.id).map(m => map('media',m.id).current)
      const request = row(db,'SELECT * FROM requests WHERE id=?',request_id)
      const body = {request_id,media,text:human.text,project_id:''}
      match(request,{at:ms(r.at),hash:sha(canonical(['message.send',body]))})
      match(JSON.parse(request.response),{message_id:source,task_id:d.task_id,receipt:current,status:'已收件'})
      saw.requests++
    }
    inbox.set(r.id,{...r,task,source,caller,state})
  }
  check(count(db,'requests') === saw.requests)
  check(count(db,'tasks') === Object.values(states).reduce((a,b)=>a+b,0))

  stage = '原型运行、回合与队列'
  for (const run of rows(old,'SELECT * FROM runs ORDER BY event')) {
    const item = inbox.get(run.event)
    const {current,details} = map('runs',run.event)
    const a = row(db,'SELECT * FROM attempts WHERE id=?',current)
    const state = ({done:'delivered',queued:'unsent'})[item.state] ?? item.state
    match(details,{original:run.event,external:run.external,activity:run.activity,state,attempt_id:current,source:'personal'})
    match(a,{task_id:item.task.id,member_id:item.caller,created_at:ms(run.started),ended_at:ms(run.updated),
      state,model:run.model,effort:run.effort,provider:'codex',ephemeral:1,session_id:''})
    const j = row(db,'SELECT * FROM jobs WHERE id=?',a.job_id)
    match(j,{attempt_id:current,task_id:item.task.id,member_id:item.caller,result:item.result,
      state:item.kind === '复核方案' && state === 'unsent' ? 'stopped' : item.state})
    attempts[state]++
  }
  check(count(db,'attempts') === counts.runs)
  for (const j of rows(db,"SELECT j.*,t.state task_state FROM jobs j JOIN tasks t ON j.task_id=t.id WHERE j.state='queued'")) {
    check(j.task_state === 'queued')
    const entry = [...inbox.values()].find(v => v.task?.id === j.task_id)
    check(entry?.state === 'queued')
    if (entry.kind !== '复核方案') check(j.prompt === entry.text)
  }
  const queued = row(db,"SELECT count(*) n FROM jobs WHERE state='queued'").n
  check(queued === states.queued)

  stage = '消息原文、顺序、作者与关联'
  const targetMessages = rows(db,'SELECT * FROM messages ORDER BY seq')
  check(targetMessages.length === counts.messages)
  for (const [i,m] of sourceMessages.entries()) {
    const {current,details} = map('messages',m.id)
    const origin = inbox.get(m.event)
    const role = m.role === '你' ? 'human' : m.role === '宿主' ? 'host' : 'core'
    const task = origin.task?.id ?? ''
    match(details,{event:m.event,role:m.role,sha256:sha(m.text)})
    match(targetMessages[i],{id:current,seq:m.id,at:ms(m.at),text:m.text,member_id:authors.get(m.role),
      task_id:task,group_id:'core',project_id:'',role,reply_to:role === 'human' ? '' : origin.source})
    saw.messages++
  }
  stage = '媒体原件、摘要与归属'
  const positions = new Map()
  check(count(db,'media') === counts.media)
  for (const m of old.prepare('SELECT * FROM media ORDER BY event,id').iterate()) {
    const {current,details} = map('media',m.id)
    const origin = inbox.get(m.event)
    const position = positions.get(m.event) ?? 0
    const hash = sha(m.data)
    match(details,{position,event:m.event,sha256:hash})
    const item = row(db,'SELECT * FROM media WHERE id=?',current)
    match(item,{position,name:m.name,type:m.type,size:m.data.byteLength,hash,message_id:origin.source,created_at:ms(origin.at)})
    check(sha(item.data) === hash && Buffer.from(item.data).equals(m.data))
    positions.set(m.event,position + 1)
    saw.media_bytes += m.data.byteLength
  }

  for (const [entity,kind] of [['notes','preference'],['timers','reminder'],['watch','watch']]) {
    stage = {notes:'显式偏好', timers:'提醒时间与周期', watch:'关注决定、状态与基线'}[entity]
    for (const r of rows(old,'SELECT * FROM ' + entity)) {
      const {current,details} = map(entity,r.id)
      const owner = inbox.get(r.id)
      if (kind === 'watch') {
        const baseline = r.baseline ?? ''
        match(details,{status:r.status,failed:r.failed,has_baseline:r.baseline !== null,
          baseline_sha256:sha(baseline),subject_sha256:sha(r.text)})
        if (r.status === 'pending') {
          const card = row(db,'SELECT * FROM decisions WHERE id=?',current)
          match(card,{task_id:owner.task.id,kind:'proposal',state:'pending',created_at:ms(owner.at)})
          const message = row(db,'SELECT * FROM messages WHERE id=?',card.message_id)
          match(message,{task_id:owner.task.id,role:'host',kind:'decision',card:card.card})
          match(JSON.parse(card.card),{text:r.text,id:current})
          saw.pending_watch++
          continue
        }
      } else check(details.sha256 === sha(r.text))
      const follow = row(db,'SELECT * FROM follows WHERE id=?',current)
      match(follow,{kind,text:r.text,source:owner.source,project_id:'',provider:'codex',created_at:ms(owner.at)})
      if (entity === 'watch') {
        const calls = [...inbox.values()].filter(v => v.kind==='复核方案' && Number(v.text)===r.id)
        const last = calls.at(-1)
        const state = r.failed === 2 ? 'paused' : r.failed || last?.state === 'unknown' ? 'failed' : 'active'
        match(follow,{baseline:r.baseline ?? '',state})
        for (const c of calls) check(c.task.follow_id === current)
        if (follow.pending) {
          check(!prefs.paused && state === 'active' && last?.task.state === 'queued' && follow.pending === last.task.id)
          const job = row(db,"SELECT prompt FROM jobs WHERE task_id=? AND state='queued'",follow.pending)
          const data = JSON.parse(job.prompt.split('\n').at(-1))
          match(data,{'问题':r.text,'上次核对':follow.baseline,'本次内容':follow.observed})
        }
      } else if (entity === 'timers') {
        match(details,{due:r.due,period:r.period,clock:r.clock ?? ''})
        match(follow,{due_at:ms(r.due),period:ms(r.period),clock:r.clock ?? '',state:'active'})
      } else check(follow.state === 'active')
    }
  }
  check(count(db,'follows') === counts.notes + counts.timers + counts.watch - saw.pending_watch)
  check(count(db,'decisions') === saw.pending_watch)
  stage = '配置正文字段、角色替换及个人修改'
  const config = verifyConfig(db,src,dst,map)
  stage = '导入汇总与独立统计'
  match(summary,{verified:true,source:'personal',config_files:config.files,media_bytes:saw.media_bytes,
    paused:!!prefs.paused,unknown:states.unknown,queued,sessions_reused:0})
  return {verified:true,counts,states,attempts,config,...saw,paused:!!prefs.paused,queued,unknown:states.unknown}
}

let old, db
try {
  check(process.argv.length === 4)
  const src = realpathSync(process.argv[2]), dst = realpathSync(process.argv[3])
  check(src !== dst)
  stage = '两库只读快照及完整性'
  old = open(src + '/personal.sqlite')
  db = open(dst + '/e0.sqlite')
  console.log(JSON.stringify(verify(src,dst,old,db)))
} catch {
  console.error(JSON.stringify({verified:false,stage}))
  process.exitCode = 1
} finally {
  db?.close()
  old?.close()
}
