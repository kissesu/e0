// 在独立目录中让两次安装包的宿主先后接手同一项工作，不启动个人宿主。
import { strict as assert } from 'node:assert'
import { randomUUID } from 'node:crypto'
import { execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdtempSync, realpathSync, rmSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { setTimeout as wait } from 'node:timers/promises'

const old = process.argv[2] ? realpathSync(process.argv[2]) : join(homedir(), 'Applications/e0.app')
const next = resolve(import.meta.dirname, '../release/e0.app')
for (const app of [old, next]) execFileSync('/usr/bin/codesign',['--verify','--strict','--deep',app])
const sandbox = realpathSync(mkdtempSync('/tmp/e0-upgrade-'))
let root = join(sandbox, 'empty')
let child, executable, db
function request(method, fields = {}) {
  return JSON.parse(execFileSync(executable,['rpc',method,'--data',root],{
    input:JSON.stringify(fields),encoding:'utf8',stdio:['pipe','pipe','pipe'],timeout:10000
  }))
}
async function until(test) {
  const deadline = Date.now() + 30000
  while (!test()) {
    assert(Date.now()<deadline,'等待升级核对超时')
    await wait(60)
  }
}
async function boot(app, restricted=false) {
  executable = join(app,'Contents/Resources/e0d')
  const command = [executable,'serve','--data',root]
  // 只限制这个离线进程。让它看不到开发工具和客户端，验证打包的 Git 真正参与首次启动。
  command.unshift('/usr/bin/sandbox-exec','-p',[
    '(version 1)(allow default)',
    restricted ? '(deny process-exec (literal "/usr/bin/git") (literal "/usr/bin/xcrun") (literal "/usr/bin/python3"))' : '',
    '(deny file-read* (subpath "/opt/homebrew") (subpath "/usr/local"))',
  ].join(''))
  child = spawn(command[0],command.slice(1),{
    env:{HOME:sandbox,PATH:'/usr/bin:/bin',HTTPS_PROXY:'http://127.0.0.1:1'},stdio:['ignore','ignore','inherit']
  })
  await until(()=>{
    assert.equal(child.exitCode,null)
    try { return !!request('status').dataset } catch { return false }
  })
  db = new DatabaseSync(join(root,'e0.sqlite'),{readOnly:true})
  db.exec('PRAGMA busy_timeout=3000')
  const {dataset} = request('status')
  const id = execFileSync(executable,['build'],{encoding:'utf8'}).trim()
  console.log('握手成功',id.slice(0,16),dataset)
  return dataset
}
async function stop() {
  db?.close()
  db = null
  if (child?.exitCode === null) {
    assert(request('shutdown').stopping)
    await until(()=>child.exitCode !== null)
    assert.equal(child.exitCode,0)
  }
  assert(!existsSync(join(root,'instance.json'))&&!existsSync(join(root,'e0.sock')))
}
try {
  await boot(next,true)
  const fresh=request('view.read',{goal_id:''})
  assert.equal(fresh.members.length,7)
  assert.deepEqual(fresh.messages,[])
  assert.deepEqual(fresh.goals.map(g=>[g.id,g.name]),[['e0-self','改进 e0']])
  assert.equal(fresh.approval.policies.source.value.directory,'')
  assert.deepEqual(fresh.problems,[])
  assert.deepEqual(fresh.problem_signals,[])
  assert(existsSync(join(root,'work/core/.git/HEAD')))
  for(const provider of ['codex','claude']){
    let catalog
    await until(()=>!(catalog=request('models.list',{provider})).checking)
    assert.equal(catalog.available,false)
    assert.deepEqual(catalog.models,[])
    assert.equal(catalog.paused,true)
    assert.match(catalog.error,/无法核对模型请求的出口/)
  }
  await stop()
  console.log('独立空库核对通过，系统 Git 不可执行，核心群 7 人，离线时两家模型目录都暂停核对')
  root=join(sandbox,'state')
  const dataset = await boot(old)
  const message = {request_id:randomUUID(),text:'3 秒后提醒我核对升级记录',goal_id:'',media:[]}
  const reply = request('message.send',message)
  await until(()=>db.prepare('SELECT count(*) n FROM follows WHERE state=?').get('active').n===1)
  const {due_at:due} = db.prepare('SELECT due_at FROM follows').get()
  assert(due>Date.now())
  await stop()
  await wait(Math.max(0,due-Date.now()+50))
  assert.equal(await boot(next),dataset)
  assert.deepEqual(request('message.send',message),reply)
  await until(()=>db.prepare("SELECT count(*) n FROM messages WHERE kind='reminder'").get().n>0)
  await stop()
  assert.equal(await boot(next),dataset)
  const count=kind=>db.prepare('SELECT count(*) n FROM events WHERE kind=?').get(kind).n
  assert.equal(count('message.received'),1)
  assert.equal(count('timer.due'),1)
  assert.equal(count('accepted'),0)
  assert.equal(db.prepare("SELECT count(*) n FROM messages WHERE kind='reminder'").get().n,1)
  console.log('跨版续接与重启核对通过，同号收件、到期提醒各 1 次，模型受理 0 次')
} finally {
  await stop()
  if (sandbox.startsWith('/private/tmp/e0-upgrade-')||sandbox.startsWith('/tmp/e0-upgrade-'))
    rmSync(sandbox,{recursive:true})
}
