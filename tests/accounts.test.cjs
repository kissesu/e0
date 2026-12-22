const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { randomUUID } = require('node:crypto')
const { start, temp } = require('./client.cjs')
const wait = require('node:timers/promises').setTimeout

test('设置查询只返回脱敏状态，等待中可写、可取消，超时回收', async (t) => {
  const root = temp(),
    home = temp()
  t.after(() => {
    for (const dir of [root, home]) fs.rmSync(dir, { recursive: true, force: true })
  })
  function fixture(name, code) {
    fs.writeFileSync(
      path.join(home, name),
      `#!${process.execPath}
 const assert=require('node:assert/strict')
 assert(!process.env.OPENAI_API_KEY&&!process.env.ANTHROPIC_API_KEY)
 ${code}`,
      { mode: 0o700 },
    )
  }
  fixture(
    'codex',
    `
 assert.equal(process.argv[2],'app-server')
 const results=[{userAgent:'rota_preview/2.0'},null,{account:{type:'chatgpt',email:'private',planType:'plus'}},{rateLimits:{limitId:'codex',primary:{usedPercent:0,windowDurationMins:300,resetsAt:1900000000},secondary:null,credits:{balance:'private'}}}]
 let i=0
 require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
 const m=JSON.parse(line)
 assert.equal(m.method,['initialize','initialized','account/read','account/rateLimits/read'][i])
 if(i===2)assert.deepEqual(m.params,{refreshToken:false})
 if(i===3)assert.deepEqual(m.params,{})
 const result=results[i++]
 if(result)console.log(JSON.stringify({id:m.id,result}))
 })`,
  )
  fixture(
    'claude',
    `
 assert.deepEqual(process.argv.slice(2),['auth','status','--json'])
 console.log(JSON.stringify({loggedIn:true,authMethod:'claude.ai',subscriptionType:'pro',email:'private',sdk:true}))`,
  )
  const c = await start(t, root, home, {
    file: path.join(process.env.CARGO_TARGET_DIR || 'target', 'debug', 'rotad'),
    env: { HOME: home, TMPDIR: require('node:os').tmpdir() },
  })
  const body = { ticket: randomUUID() }
  await assert.rejects(c.run('accounts', body))
  await c.project()
  await assert.rejects(c.run('accounts', { ...body, login: true }))
  const data = await c.run('accounts', body)
  assert.deepEqual(data.claude, { login: true, method: 'claude.ai', plan: 'pro' })
  assert.deepEqual(data.codex, {
    login: true,
    plan: 'plus',
    primary: { minutes: 300, used: 0, reset: 1900000000 },
    secondary: { minutes: null, used: null, reset: null },
  })
  fixture('claude', "console.log('x'.repeat(70000))")
  fixture(
    'codex',
    "require('node:fs').writeFileSync(process.env.HOME+'/started','1');setTimeout(()=>{},20000)",
  )
  const ticket = randomUUID()
  const pending = c.run('accounts', { ticket })
  for (let i = 0; i < 100 && !fs.existsSync(path.join(home, 'started')); i++) await wait(10)
  assert(fs.existsSync(path.join(home, 'started')))
  await c.run('create', { title: '等待期间写入' })
  await c.run('cancelAccounts', { ticket })
  assert.deepEqual(await pending, { codex: null, claude: null })
  const before = Date.now()
  assert.deepEqual(await c.run('accounts', { ticket: randomUUID() }), { codex: null, claude: null })
  assert(Date.now() - before >= 2800)
})
