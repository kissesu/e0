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
 results.push(results[2])
 let i=0
 require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
 const m=JSON.parse(line)
 assert.equal(m.method,['initialize','initialized','account/read','account/rateLimits/read','account/read'][i])
 if(i===2||i===4)assert.deepEqual(m.params,{refreshToken:false})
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

test('R4 官方登录只接受本机确认，隔离凭据，取消、旧事件、失败、重启复查', async (t) => {
  const root = temp(),
    home = temp()
  t.after(() => {
    for (const dir of [root, home]) fs.rmSync(dir, { recursive: true, force: true })
  })
  // 与 Rust 的隔离根目录一致，兼容 macOS 的 /var 与 /private/var。
  const marker = path.join(fs.realpathSync(root), 'codex-account', 'marker')
  async function waitForLogin(active) {
    // 在客户端四秒超时前确认本次登录已开始，提前退出直接报告请求错误。
    const deadline = performance.now() + 3000
    while (performance.now() < deadline) {
      if (fs.existsSync(marker) && fs.readFileSync(marker, 'utf8') === 'wait') return
      if (await Promise.race([active, wait(20)])) assert.fail('登录提前完成')
    }
    assert.fail('未收到模拟登录开始标记')
  }
  function fake(mode) {
    fs.writeFileSync(
      path.join(home, 'codex'),
      `#!${process.execPath}
const assert=require('node:assert/strict'), fs=require('node:fs')
const mode='${mode}', marker=${JSON.stringify(marker)}
assert(!process.env.OPENAI_API_KEY)
const app=!!process.env.CODEX_HOME
if(app){
assert.equal(process.env.CODEX_HOME,require('node:path').dirname(marker))
assert.equal(process.env.HOME,process.env.CODEX_HOME)
assert(process.argv.includes('cli_auth_credentials_store="keyring"'))
}
require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
const {method,id,params}=JSON.parse(line)
function send(val){console.log(JSON.stringify(val))}
function reply(result){send({id,result})}
function done(loginId,success){send({method:'account/login/completed',params:{success,loginId}})}
if(method==='initialize')reply({userAgent:'rota_preview/2.0'})
else if(method==='account/login/start'){
assert(app)
assert.deepEqual(params,{type:'chatgpt'})
reply({type:'chatgpt',loginId:'current',authUrl:mode==='wrong'?'https://auth.openai.com.evil/oauth/authorize?private':'https://auth.openai.com/oauth/authorize?state=private&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback'})
done('other',true)
fs.writeFileSync(marker,mode)
if(mode!=='wait')done('current',mode!=='deny')
}else if(method==='account/login/cancel'){
assert.equal(params.loginId,'current')
fs.writeFileSync(marker,'cancelled')
reply({})
}else if(method==='account/read'){
const plan=app&&fs.existsSync(marker)&&({ok:'plus',switched:'pro'})[fs.readFileSync(marker,'utf8')]
reply({account:plan?{type:'chatgpt',planType:plan,email:mode==='other'?'other':'private'}:null})
}
else if(method==='account/rateLimits/read')reply({rateLimits:{limitId:'codex',primary:{usedPercent:42}}})
else assert.equal(method,'initialized')
})`,
      { mode: 0o700 },
    )
  }
  const launch = () =>
    start(t, root, home, {
      file: path.join(process.env.CARGO_TARGET_DIR || 'target', 'debug', 'rotad'),
      env: { HOME: home, TMPDIR: require('node:os').tmpdir() },
    })
  fake('wait')
  const c = await launch(),
    p = await c.project()
  await assert.rejects(c.run('loginCodex', { ticket: randomUUID() }), /确认登录/)
  const ticket = randomUUID(),
    active = c.loginCodex(ticket)
  await waitForLogin(active)
  await assert.rejects(c.loginCodex(randomUUID()), /已有登录/)
  await c.run('cancelAccounts', { ticket: randomUUID() })
  await c.run('create', { title: '登录中仍能建卡' })
  await c.run('cancelAccounts', { ticket })
  await assert.rejects(active, /登录未完成/)
  assert.equal(fs.readFileSync(marker, 'utf8'), 'cancelled')
  for (const mode of ['wrong', 'deny', 'expired']) {
    fake(mode)
    await assert.rejects(c.loginCodex(randomUUID()), /登录未完成/)
  }
  fake('ok')
  const a = await c.loginCodex(randomUUID())
  assert.equal(a.plan, 'plus')
  assert.equal(a.primary.used, 42)
  assert(!JSON.stringify(a).includes('private'))
  await c.close()
  const next = await launch()
  next.choose(p)
  const report = await next.run('accounts', { ticket: randomUUID() })
  assert.deepEqual(report.rotaCodex, a)
  assert.deepEqual(report.codex, { login: false })
  fake('other')
  const changed = await next.run('accounts', { ticket: randomUUID() })
  assert.equal(changed.rotaCodex, null)
  assert(!JSON.stringify(changed).includes('other'))
  fake('switched')
  assert.equal((await next.loginCodex(randomUUID())).plan, 'pro')
  fake('wait')
  const restarting = next.loginCodex(randomUUID())
  await waitForLogin(restarting)
  const pending = assert.rejects(restarting)
  const exited = require('node:events').once(next.child, 'exit')
  next.child.kill('SIGKILL')
  await Promise.all([exited, pending])
  const recovered = await launch()
  recovered.choose(p)
  const state = await recovered.run('accounts', { ticket: randomUUID() })
  assert.deepEqual(state.rotaCodex, { login: false })
  assert.equal(fs.readFileSync(marker, 'utf8'), 'wait')
})

test('预览入口遇到环境密钥也不会把订阅请求转到 API', async (t) => {
  const home = temp(),
    root = path.join(home, 'Library/Application Support/Rota-v2-Preview')
  fs.mkdirSync(root, { mode: 0o700, recursive: true })
  t.after(() => fs.rmSync(home, { recursive: true, force: true }))
  for (const provider of ['codex', 'claude'])
    fs.writeFileSync(path.join(home, provider), '#!/bin/sh\nexit 1\n', { mode: 0o700 })
  const c = await start(t, root, home, {
    mode: '--preview',
    env: { HOME: home, TMPDIR: require('node:os').tmpdir() },
  })
  await c.project()
  const { id } = await c.run('create', { title: '合成任务' })
  for (const provider of ['codex', 'claude']) {
    await c.run('ask', { id, provider, model: 'fixture', question: '只分析合成文字', rev: 1 })
    await c.until((s) =>
      s.feed.some(
        (x) =>
          x.text.toLowerCase().includes(provider + ' 未发送') && x.text.includes('已禁止 API Key 回退'),
      ),
    )
  }
  const history = await c.run('history', { id })
  assert.match(history.find((row) => row.provider === 'claude').blockedReason, /关闭额外用量/)
  assert(!fs.readdirSync(root).some((n) => n.startsWith('session-')))
})
