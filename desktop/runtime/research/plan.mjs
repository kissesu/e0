// 分配和评价规则在第一个被测回合之前锁定。组名和版本映射不传给盲评子进程。
import assert from 'node:assert/strict'
import { createHash, randomInt, randomUUID } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { existsSync, lstatSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'

export const hash = x => createHash('sha256').update(typeof x==='string'||Buffer.isBuffer(x)?x:JSON.stringify(x)).digest('hex')
export const read = path => JSON.parse(readFileSync(path,'utf8'))
export const save = (path,value) => writeFileSync(path, JSON.stringify(value)+'\n',{flag:'wx',mode:0o600})
export const token = tag => tag+'-'+randomUUID().replaceAll('-','').slice(0,16)
const text = x => typeof x==='string' && x.trim() && !x.includes('\0')
const leaf = name => text(name) && basename(name)===name && name!=='.' && name!=='..'
const validId = id => leaf(id) && !/[\r\n]/.test(id)
const shaFile = path => hash(readFileSync(path))

export function validate(plan) {
  const {name,designer,baseline,continuous,held_out,rounds,resources}=plan
  assert(text(name) && text(designer) && text(baseline?.task_id) && text(continuous?.task_id),'缺少研究名称、设计者或版本来源')
  assert(text(resources?.model)&&text(resources?.effort),'需事先锁定模型与思考深度')
  assert(Array.isArray(held_out) && held_out.length && held_out.every(text),'至少留出一个未参与初始设计的领域')
  assert(rounds?.length>0,'没有分配任务')
  const ids=new Set(), seen=new Set()
  let n=0
  for (const r of rounds) {
    assert(r.round===++n && r.assignments?.length,'轮次须从一开始，按次序分配')
    for (const q of r.assignments) {
      assert(validId(q.id)&&!ids.has(q.id)&&text(q.prompt)&&text(q.domain)&&text(q.title),'题号、领域、题目缺失或重复')
      assert(q.round===undefined && q.interventions===undefined && q.message_id===undefined && q.request_id===undefined,'题目不能预填回合和实际人工参与')
      assert(Array.isArray(q.inputs)&&q.inputs.every(f=>leaf(f.path)&&typeof f.text==='string'),'输入应为具名的文本文件')
      const paths=new Set(q.inputs.map(f=>f.path.toLowerCase().normalize('NFC')))
      assert(paths.size===q.inputs.length,'输入名称重复')
      const fresh=hash([q.prompt,q.inputs.map(f=>f.text).sort()])
      assert(!seen.has(fresh),'同一原题不能作为新题重复分配')
      ids.add(q.id);seen.add(fresh)
      assert(q.criteria?.length && new Set(q.criteria.map(c=>c.id)).size===q.criteria.length,'缺少判据或判据编号重复')
      assert(leaf(q.output??'answer.json'),'请指定交付文件名')
      for(const c of q.criteria) {
        const output=c.path??q.output??'answer.json'
        assert(validId(c.id)&&text(c.label)&&leaf(output)&&!paths.has(output.toLowerCase().normalize('NFC')),'判据无效或输入与交付件重叠')
        if(c.op==='continuity') {
          const f=q.inputs.find(f=>f.path===c.input)
          assert(f&&Array.isArray(JSON.parse(f.text)),'核对记录需要事先冻结输入数组')
        } else {
          assert(c.op==='json' && (Object.hasOwn(c,'expected') || Array.isArray(c.keys)),'无法识别判据')
        }
      }
    }
  }
  assert(rounds.flatMap(r=>r.assignments).some(q=>!held_out.includes(q.domain)),'缺少参与设计的领域')
}

// 不将另一应用、客户端的私有环境或凭证经命令行转发。替身只用于开发目录的自动化验证。
export function environment(profile, development=false) {
  const keep=['HOME','PATH','USER','LOGNAME','LANG','LC_ALL','TMPDIR','TZ','CODEX_HOME']
  if (development) keep.push('E0_CODEX_BIN',...Object.keys(process.env).filter(k=>k.startsWith('E0_FIXTURE_')))
  const env=Object.fromEntries(keep.filter(k=>process.env[k]).map(k=>[k,process.env[k]]))
  if (profile) env.CODEX_HOME=realpathSync(profile)
  return env
}
export function invoke(bin,root,command,input={},env=environment()) {
  const result=execFileSync(bin,[...command,'--data',root],{
    input:JSON.stringify(input),env,stdio:['pipe','pipe','pipe'],encoding:'utf8',maxBuffer:64*1024*1024,
  })
  return JSON.parse(result)
}

export function executable() {
  const local=resolve(import.meta.dirname,'../../e0d')
  if(existsSync(join(dirname(local),'release.json')))return realpathSync(local)
  return realpathSync(resolve(import.meta.dirname,'../../../e0d/target/debug/e0d'))
}

// 同一实际构建可检验知识和能力差异。指定历史包时，先核对完整签名和服务摘要再启动。
export function versionProgram(bin,frozen,programs) {
  if(!programs?.[frozen.release_id])return bin
  const app=realpathSync(programs[frozen.release_id])
  const other=join(app,'Contents/Resources/e0d')
  assert(lstatSync(other).isFile()&&realpathSync(other)===other&&shaFile(other)===frozen.build,'指定的运行程序与来源不符')
  execFileSync('/usr/bin/codesign',['--verify','--strict','--deep',app],{stdio:'pipe'})
  const manifest=read(join(dirname(other),'release.json'))
  assert.deepEqual(manifest,frozen.manifest,'历史构建清单不符')
  return other
}

export function allocate(plan,versions) {
  const list=[]
  let current=plan.continuous
  for (const {round,assignments,continuous} of plan.rounds) {
    if (continuous) current=continuous
    const original=versions[hash(plan.baseline)],next=versions[hash(current)]
    const batch=[]
    for (const q of assignments) {
      const {ability_id}=q
      if (ability_id) {
        assert(next.abilities.some(a=>a.id===ability_id) && !original.abilities.some(a=>a.id===ability_id),'移除项必须是实际新增的能力修订')
      }
      for (const arm of ability_id?['A','B','C']:['A','B']) {
        batch.push({round,id:q.id,arm,spec:hash(arm==='A'?plan.baseline:current),
          blind:token('J'),request_id:token('REQ')})
      }
    }
    // 各组匿名编号与运行顺序均不表达版本次序。
    for (let i=batch.length-1;i>0;i--) {
      const j=randomInt(i+1)
      ;[batch[i],batch[j]]=[batch[j],batch[i]]
    }
    list.push(...batch)
  }
  return list
}

export function sources(plan) {
  return [plan.baseline,plan.continuous,...plan.rounds.map(r=>r.continuous).filter(Boolean)]
}
export function codeDigests() {
  return Object.fromEntries(['run','plan','trial','evaluator','report'].map(name=>[name,shaFile(join(import.meta.dirname,name+'.mjs'))]))
}
export function assignment(lock,trial) {
  const {round,id}=trial
  const {ability_id,title,...q}=lock.plan.rounds[round-1].assignments.find(q=>q.id===id)
  return {...q,round,request_id:trial.request_id}
}
