import { after, before, test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { checkButtons,checkTone } from './buttons'
import { fileURLToPath } from 'node:url'
import { build } from 'esbuild'
import { canvasFixture } from './fixtures/canvas'
import { chromium, type Browser, type Locator, type Page } from 'playwright-core'
import type { ActivityEntry, ActivityQuery, ChangeQuery, Control, Handoff, Member, View, WorkGroup } from '../src/api'

// 内存打包当前工作区入口，保留真实路由、渲染和事件订阅。所有读写在测试夹具中完成。
let browser: Browser, css: string, script: string
before(async () => {
  const entry = fileURLToPath(new URL('../src/renderer/main.tsx', import.meta.url))
  const bundle = await build({ write: false, bundle: true, entryPoints: [entry], outfile: 'cards.js',
    jsx: 'automatic', target: 'es2023', external: ['*.jpg'], define: { 'process.env.NODE_ENV': '"production"' } })
  css = bundle.outputFiles.find(f => f.path.endsWith('.css'))!.text
  script = bundle.outputFiles.find(f => f.path.endsWith('.js'))!.text
  const mac = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  browser = await chromium.launch({ executablePath: process.env.CHROME_PATH || (existsSync(mac) ? mac : undefined), headless: true })
})
after(async () => browser?.close())

const at = Date.now() - 122000
const grant = { roots: [] }
const goal = 'plan'
const work = 'G-a2293edee574'
const member = work + '-en-1'
const content = JSON.stringify({ conclusion: '**已复核**', evidence: ['三档窗口的卡片宽度一致', '逐项检查所有边界'],
  next_step: '整理下周排期', event_id: 'EV-123abc40de98', hash: 'a'.repeat(64) })
const titles = ['成员', '负责的目标', '客户端与模型', '授权', '规范', '跟进', '定期检查', '交接记录', '变更记录']
const bars = ['s-members', 's-assign', 's-model', 's-auth', 's-config', 's-follows', 's-health', 's-handoffs', 's-changes']
const entry = (n: number, text: string, kind = 'message'): ActivityEntry => ({
  id: 'line-' + n, sender: member, recipient: work + '-ve-1', source: work, target: work, task_id: 'job', at: at + n, kind, text,
})
const groups = Array.from({ length: 12 }, (_, i): WorkGroup => ({
  id: i ? 'g-' + i : work, name: i === 0 ? '界面复核群' : '排期群 ' + i, mission: '**核对布局** ' + i,
  creator: 'core', goal_id: goal, created_at: at, status: i < 2 ? 'active' : 'released', temporary: 1, kind: 'work',
  exit_when: '独立复核通过', total: 1, done: Number(i >= 2), active: Number(i < 2), waiting: 0,
  ...(i >= 2 ? { delivered_at: at, retained_at: at + 10, cleanup_at: at + 20, released_at: at + i * 30,
    verified_at: i === 11 ? undefined : at + i * 30, release_reason: '交付清单已留存' } : {}),
}))
const roster: Member[] = (['co', 're', 'en', 've', 'ch', 'ch', 'ch'] as const).map((role, i) => ({
  id: role + '-' + (role === 'ch' ? i - 3 : 1), name: '负责全平台交付质量检查的成员'.repeat(4), role, status: '可接手',
}))
const handoffs = Array.from({ length: 85 }, (_, i): Handoff => ({
  id: 'h-' + i, created_at: at - i, sender: i % 2 ? 'co-1' : 'en-1', recipient: 've-1', goal_id: goal,
  text: i ? '请核对第 ' + i + ' 份记录' : content, task_id: 'job',
}))
function fixture(rich: boolean): View {
  const team = roster.map(m => ({ ...m, group_id: work, id: work + '-' + m.id }))
  const now = rich ? [...team.slice(1, 4), ...roster.map(m => ({ ...m, group_id: 'core' }))].map(m => ({
    member_id: m.id, group_id: m.group_id, since: Date.now()-122000, goal_id: goal, state: 'working' as const,
    action: m.id === member ? '正在运行 cargo test' : '正在复查' + '多端交付材料'.repeat(8),
  })) : []
  return { dataset: 'cards', human_name:'清禾', cursor: 1, default_grant: grant, default_rev: 1, goal_id: '',
    goals: rich ? [{ id: goal, goal: '## **核对排期** EV-abc123def456', name: '多端交付'.repeat(14), goal_rev: 2, rev: 3,
      group_count: 2, member_count: 7, status: '推进中', grant, created_at: at, updated_at: at }] : [],
    members: roster, model: { provider: 'claude', model: 'default', effort: 'high', rev: 1 }, model_choices: {},
    revisions: rich ? [{ seq: 1, goal_id: goal, kind: 'understanding', text: '## 团队理解\n\n已知事实\n**正在复查**\n\n假设\n周五交付\n\n待确认问题\n是否逐项检查', created_at: at, rev: 1 }] : [],
    messages: [], follows: [], notices: [], tasks: [], artifacts: [], decisions: [], follows_paused: false,
    handoffs: rich ? handoffs.slice(0, 60) : [], has_more: false,
    collaboration: { groups: rich ? groups : [], assignments: rich ? [{ id: 'job', group_id: work, goal_id: goal,
      title: '**核对排期**', created_at: at, updated_at: at, member_id: member, message_id: '', rev: 1, status: '执行中',
      provider: 'codex', model: 'dev', effort: 'medium' }] : [], roster: rich ? team : [], sessions: [], runs: [],
      health: rich ? ['a', 'b'].map(message_id => ({ message_id, goal_id: goal, at, review: 'check', checker: 'ch-1', result: 'health.reviewed' })) : [],
      changes: rich ? Array.from({ length: 100 }, (_, i) => ({ at, id: 'EV-abc123def456-' + i,
        kind: i % 2 ? 'group.created' : 'member.handoff', member_id: member, goal_id: goal, group_id: work, task_id: 'job' })) : [],
      signals: { received: 0, clusters: 0, opened: 0, today: 0 }, now,
      links: rich ? [{ source: 'core', target: work, at, busy: true, blocked: false, latest: '已核对', count: 2 }] : [] } }
}

async function open(t: TestContext, rich = true, canvas=false) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, reducedMotion: 'reduce' })
  const errors: string[] = []
  const state = structuredClone(fixture(rich))
  if(canvas){
    // 固定替身快照对应的时刻，避免慢机器跨过下一个整分钟。
    await page.clock.setFixedTime(canvasFixture(state))
  }
  const activity = [entry(1, '请复核', 'delegate'), entry(2, '开始检查', 'update'), entry(3, '正在复核', 'update'),
    entry(4, content, 'result'), { ...entry(5, '只读推理摘要', 'reasoning'), source:'' }, entry(6, '**结论可靠**', 'check')]
  const monitors: unknown[] = []
  const queries: ActivityQuery[] = []
  const controls: Control[] = []
  const history={rows:state.collaboration!.changes,reads:[] as ChangeQuery[]}
  page.on('pageerror', error => errors.push(error.message))
  t.after(async () => { await page.close(); assert.deepEqual(errors, []) })
  page.setDefaultTimeout(3000)
  await page.route('**/*', r => {
    const url=r.request().url()
    if(url==='https://cards.invalid/icon.png'||url==='https://cards.invalid/ice-lake.jpg')
      return r.fulfill({path:fileURLToPath(new URL('../dist/'+url.split('/').at(-1),import.meta.url))})
    return r.request().resourceType()==='document'
      ? r.fulfill({contentType:'text/html',body:'<!doctype html><body><div id="root"></div>'}) : r.abort()
  })
  await page.exposeFunction('snapshot', (goal_id: string) => {
    const collaboration=state.collaboration!
    const cards=[{id:'core',kind:'core',goal_id:'',name:'核心群',members:state.members.map(m=>({...m,group_id:'core'}))},
      ...collaboration.groups.filter(g=>g.status!=='released').map(g=>({...g,members:collaboration.roster.filter(m=>m.group_id===g.id)}))]
      .map(g=>({tools:0,tokens:0,usd:0,total:0,...g,members:g.members.map(m=>({...m,
        activity:collaboration.now?.find(a=>a.member_id===m.id)}))}))
    return {...state,goal_id,collaboration:{...collaboration,cards},
      messages:state.messages.filter(m=>m.goal_id===goal_id),handoff_count:rich?handoffs.length:0}
  })
  await page.exposeFunction('control', (q: Control) => {
    controls.push(q)
    const flow=state.canvas?.active.find(f=>f.task_id===q.id)
    if(flow){
      assert.equal(q.rev,flow.rev)
      if(q.action==='check_add')flow.items.push({id:'added',section:'check',kind:'custom',title:q.title,reason:'独立验证者实测',owner:'human',created_at:Date.now()})
      if(q.action==='check_remove')flow.items=flow.items.filter(i=>i.id!==q.item_id)
      if(q.action==='check_rule'){
        assert.equal(q.preview.category,'ui')
        Object.assign(flow.items.find(i=>i.id===q.item_id)!,{owner:'rule',reason:'改了界面代码',new_rule:1})
      }
    }
    if(q.action==='rename')state.goals[0].name=q.text
    if(q.action==='goal')state.goals[0].goal=q.text
    state.cursor++
  })
  await page.exposeFunction('observe', (input: unknown) => { monitors.push(input) })
  await page.exposeFunction('changePage',(q:ChangeQuery)=>{
    history.reads.push(q)
    const rows=history.rows.filter(v=>(!q.goal_id||v.goal_id===q.goal_id)&&(!q.group_id||v.group_id===q.group_id)&&
      (!q.task_id||v.task_id===q.task_id)&&(!q.member_id||v.member_id===q.member_id)&&
      (!q.human||v.member_id==='human'||v.kind.startsWith('approval.'))&&
      (!q.category||v.kind.startsWith(q.category+'.'))&&(!q.query||q.matching_kinds?.includes(v.kind)||v.id.includes(q.query)))
    const start=q.before??0
    return {total:rows.length,rows:q.count_only?[]:rows.slice(start,start+60),
      before:!q.count_only&&start+60<rows.length?start+60:undefined}
  })
  await page.exposeFunction('handover', (input: { before?: number; member_id?: string; query?: string }) => {
    const data = handoffs.filter(h => (!input.member_id || [h.sender, h.recipient].includes(input.member_id)) &&
      (!input.query || h.text.includes(input.query)))
    const start = input.before ?? 0
    return { rows: data.slice(start, start + 60), before: start + 60 < data.length ? start + 60 : undefined, total: data.length }
  })
  await page.exposeFunction('activity', (q: ActivityQuery) => {
    queries.push(q)
    if (q.pair) return { entries: [entry(7, '请核对交付物'), entry(8, '已核对全部材料')] }
    const data = activity.filter(e => !q.before || e.at < q.before.at)
    const entries = data.slice(-60)
    return { entries:entries.filter(e=>e.text.trim()), before: data.length > 60 ? { id: entries[0].id, at: entries[0].at } : null }
  })
  await page.goto('https://cards.invalid/')
  await page.addStyleTag({ content: css })
  await page.addScriptTag({ content: [
    "localStorage.setItem('e0.profile',JSON.stringify({name:'清禾',color:0}))",
    "window.e0 = {conversation:async()=>{},loginItem:async()=>'development',system:async()=>({status:'active'}),read:({goal_id})=>snapshot(goal_id),openMonitor:observe,activity,control,changes:changePage,",
    "handoffs:async q=>{const result=await handover(q);Object.freeze(result.rows);return Object.freeze(result)},",
    "checklist:async()=>({rule:{category:'ui',scope:'改动 desktop/src/renderer 下的界面代码',checks:['类型检查','群卡测试']}}),",
    "meter:async()=>({as_of:Date.now(),minutes:[],hours:[],limits:[]}),attempts:async()=>[],",
    "onNavigate:()=>()=>{},subscribe:fn=>{const notify=e=>fn(e.detail);addEventListener('receive',notify);return ()=>removeEventListener('receive',notify)},",
    "config:async id=>({member_id:id,text:'## **规范正文**',rev:'ed45abcd12345678'}),",
    "models:async provider=>({provider,available:true,logged_in:true,account:'已登录',quota_known:true,models:[{id:'dev',name:'测试模型',efforts:[]}]})}",
  ].join('\n') })
  await page.addScriptTag({ content: script })
  await page.locator('#say').waitFor()
  const refresh = async () => {
    state.cursor++
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('receive', { detail: { kind: 'receipt', data: {} } })))
  }
  return { page, state, card: page.locator('#card'), refresh, activity, monitors, queries, controls,history }
}

test('登录启动未授权时给出可关闭的引导，登记失败时只重试登记',async t=>{
  const {page}=await open(t)
  await page.setViewportSize({width:1280,height:800})
  await page.evaluate(()=>{
    let loginItem:'requires-approval'|'enabled'|'failed'='requires-approval'
    const update=new CustomEvent('receive',{detail:{kind:'desktop.login'}})
    window.e0.system=async()=>({status:'active',loginItem,build:'',directory:''})
    window.e0.loginItem=async action=>{
      document.body.dataset.loginAction=action
      if(action==='status'||action==='enable'){loginItem='enabled';window.dispatchEvent(update)}
      return loginItem
    }
    window.addEventListener('registration-failed',()=>{loginItem='failed';window.dispatchEvent(update)})
    window.dispatchEvent(update)
  })
  const help=page.getByRole('status',{name:'登录启动提示'})
  await help.getByText('允许登录时启动宿主',{exact:true}).waitFor()
  assert.equal(await page.locator('dialog[open]').count(),0)
  await checkButtons(page,'登录启动提示')
  await checkTone(help.getByRole('button',{name:'打开登录项'}),'primary',32)
  await checkTone(help.getByRole('button',{name:'重新检查'}),'normal')
  if(process.env.E0_PHONE_SHOTS)await page.screenshot({path:process.env.E0_PHONE_SHOTS+'/25-后台运行授权-1280.png'})
  await help.getByText('打开登录项').click()
  assert.equal(await page.locator('body').getAttribute('data-login-action'),'settings')
  await help.getByText('重新检查').click()
  await help.waitFor({state:'hidden'})
  await page.evaluate(()=>window.dispatchEvent(new Event('registration-failed')))
  await checkButtons(page,'重新登记登录项')
  await checkTone(help.getByRole('button',{name:'重新登记'}),'primary',32)
  await help.getByRole('button',{name:'重新登记'}).click()
  await help.waitFor({state:'hidden'})
  assert.equal(await page.locator('body').getAttribute('data-login-action'),'enable')
  await page.evaluate(()=>window.dispatchEvent(new Event('registration-failed')))
  await help.getByRole('button',{name:'稍后处理'}).click()
  await help.waitFor({state:'hidden'})
  await page.locator('.home [data-k=core] .group-entry').click()
  await page.locator('#card .card-settings summary').waitFor()
})

test('Mac 通知先说明用途，按钮触发授权，被拒后直达系统设置',async t=>{
  const {page}=await open(t)
  await page.setViewportSize({width:1280,height:800})
  await page.evaluate(()=>{
    let notifications:'default'|'denied'|'granted'='default',noticesBlocked=false
    const update=new CustomEvent('receive',{detail:{kind:'desktop.notifications',data:{}}})
    window.e0.system=async()=>({status:'active',notifications,noticesBlocked,build:'',directory:''})
    window.e0.notifications=async action=>{
      document.body.dataset.notifications=action
      if(action==='request')notifications='denied'
      window.dispatchEvent(update)
    }
    window.addEventListener('reminder',()=>{noticesBlocked=true;window.dispatchEvent(update)})
    window.addEventListener('allowed',()=>{notifications='granted';window.dispatchEvent(update)})
    window.dispatchEvent(update)
  })
  const help=page.getByRole('status',{name:'通知权限提示'})
  assert.equal(await help.count(),0)
  await page.evaluate(()=>window.dispatchEvent(new Event('reminder')))
  await help.getByText(/macOS 通知框/).waitFor()
  assert.equal(await page.locator('body').getAttribute('data-notifications'),null)
  assert.equal(await page.locator('dialog[open]').count(),0)
  await checkButtons(page,'通知说明')
  if(process.env.E0_PHONE_SHOTS)await page.screenshot({path:process.env.E0_PHONE_SHOTS+'/27-通知说明-1280.png'})
  await help.getByRole('button',{name:'开启通知'}).click()
  await help.getByText(/系统设置 → 通知 → e0/).waitFor()
  assert.equal(await page.locator('body').getAttribute('data-notifications'),'request')
  await help.getByRole('button',{name:'稍后处理'}).click()
  await page.getByRole('button',{name:'设置',exact:true}).click()
  await page.locator('#s-settings .row').filter({hasText:'宿主与版本'}).click()
  const row=page.locator('#card .row').filter({hasText:'Mac 通知'})
  await row.scrollIntoViewIfNeeded()
  await checkButtons(page,'打开通知设置')
  if(process.env.E0_PHONE_SHOTS)await page.screenshot({path:process.env.E0_PHONE_SHOTS+'/27-打开通知设置-1280.png'})
  await row.getByRole('button',{name:'打开通知设置'}).click()
  assert.equal(await page.locator('body').getAttribute('data-notifications'),'settings')
  await page.evaluate(()=>window.dispatchEvent(new Event('allowed')))
  await row.getByText(/已允许/).waitFor()
})

async function fits(page: Page) {
  for (const [width, height] of [[1280, 800], [1600, 1000], [1920, 1080]]) {
    await page.setViewportSize({ width, height })
    // 切换尺寸后读取右栏实际可用空间。
    await page.evaluate(()=>new Promise<void>(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))))
    const size=await page.locator('#card .in').evaluate(n=>{
      const card=n.parentElement!,box=card.getBoundingClientRect()
      return {overflow:n.scrollWidth-n.clientWidth,height:card.offsetHeight,x:box.x,y:box.y,right:box.right,bottom:box.bottom}
    })
    assert.equal(size.overflow,0,width+' 下卡片不能横向滚动')
    // 卡片浮在画布右侧，不盖左栏，画布照常露在左边。
    const home=await page.locator('.workflow .home').boundingBox()
    const stage=await page.locator('.workflow .stage').boundingBox()
    assert.ok(home&&stage&&size.x>=home.x+home.width&&size.right<=width&&size.bottom<=height&&stage.x<size.x,
      JSON.stringify({size,home,stage}))
  }
}

async function openGoal(page:Page){
  await page.getByRole('button',{name:'全部目标',exact:true}).click()
  await page.locator('#card .grow>button').filter({hasText:'多端交付'}).first().click()
}
async function openGroup(page:Page){
  if(await page.locator('#card').count())await page.getByRole('button',{name:'关闭卡片'}).click()
  await page.locator('.gcard[data-k="'+work+'"]').click()
}
async function settings(card:Locator) {
  const closed=card.locator('.card-settings:not([open])>summary')
  if(await closed.count())await closed.click()
}
const back = (card: Locator) => card.locator('.back').click()
const noRaw = async (card: Locator) => assert.doesNotMatch(await card.innerText(), /##|\*\*|EV-|ISS-|G-a2293|a{64}|\{"|event_id/)

for (const rich of [true, false]) test((rich ? '满员工作' : '全部待命') + '时核心群先显示工作，九个入口收进设置，三种尺寸无横向溢出', async t => {
  const { page, card } = await open(t, rich)
  // 首次加载受 GPU 编译影响。先验证页面实际成帧，再计量控件响应。
  assert.ok((await page.screenshot({timeout:15000})).length>0)
  await page.locator('.home [data-k=core] .group-entry').click()
  await card.locator('#s-now').waitFor()
  assert.equal(await page.locator('.home .mrow').count(),rich?7:0)
  assert.equal(await page.locator('.home .standby').count(),rich?0:7)
  assert.equal(await card.locator('.card-settings[open]').count(),0)
  await card.locator('#s-now').waitFor()
  await settings(card)
  await card.locator('#s-config').getByText(/修订/).waitFor()
  await fits(page)
  assert.deepEqual(await card.locator('.card-entry b').allInnerTexts(), titles)
  assert.match(await card.innerText(), rich ? /7 名成员 · 7 人在做/ : /7 人待命/)
  assert.equal(await card.locator('.doing').count(), rich ? 7 : 0)
  assert.match(await card.innerText(), /Claude · default · 高/)
  await noRaw(card)
  for (const id of bars) {
    await settings(card)
    await card.locator('#' + id).click()
    await card.getByRole('button', { name: '返回核心群' }).waitFor()
    await noRaw(card)
    await back(card)
  }
})

test('核心群和成员都在右栏换页，切换成员不移动左栏，返回仍回到群',async t=>{
  const {page,card}=await open(t)
  await page.setViewportSize({width:2560,height:1050})
  const home=page.locator('.home [data-k=core]')
  await home.locator('.group-entry').click()
  const left=await home.boundingBox()
  await card.locator('.doing').first().waitFor()
  const box=await card.boundingBox()
  await card.locator('.doing').first().click()
  for(const id of ['co-1','en-1','ve-1']){
    if(id!=='co-1')await home.locator('[data-member="'+id+'"]').click()
    await card.getByRole('button',{name:'返回核心群'}).waitFor()
    assert.equal(await card.locator('.ch h2').innerText(),id)
    assert.deepEqual(await card.boundingBox(),box)
    assert.deepEqual(await home.boundingBox(),left)
  }
  await back(card)
  await card.locator('.doing').first().waitFor()
  await page.keyboard.press('Escape')
  assert.equal(await card.count(),0)
})

test('核心群配置保留账号状态、主动核对与选型，成员入口可以逐层返回', async t => {
  const { page, card } = await open(t)
  await page.locator('.home [data-k=core] .group-entry').click()
  await settings(card)
  await card.locator('#s-model').click()
  await card.getByText('模型账号', { exact: false }).first().waitFor()
  await card.getByText('重新核对').click()
  const accounts=card.locator('#s-accounts .row')
  await accounts.filter({hasText:'已登录 · 1 个模型'}).last().waitFor()
  assert.equal(await accounts.filter({hasText:'已登录 · 1 个模型'}).count(),2)
  assert.doesNotMatch(await card.innerText(),/已连接|已成功运行|不自动换/)
  await card.locator('#s-model').getByRole('button', { name: '调整' }).click()
  await page.getByRole('dialog',{name:'客户端、模型与思考深度'}).waitFor()
  await page.keyboard.press('Escape')
  await back(card)
  await settings(card)
  await card.locator('#s-members').click()
  await card.locator('.mc').filter({ hasText: 'en-1' }).click()
  await settings(card)
  await card.getByText('编辑 AGENT.md').waitFor()
  await back(card)
  assert.equal(await card.locator('#s-members .mc').count(), 7)
  await back(card)
  assert.equal(await card.locator('.card-entry').count(), 9)
})

test('核心群交接按三行预览、展开字段、查找旧页、按成员筛选，编号只在详情中出现', async t => {
  const { page, card } = await open(t)
  await page.locator('.home [data-k=core] .group-entry').click()
  await settings(card)
  await card.locator('#s-handoffs').click()
  await card.getByText('已复核', { exact: true }).waitFor()
  await noRaw(card)
  const row = card.locator('.handoff').first()
  assert.equal(await row.locator('details').count(),1)
  assert.ok(await row.locator('.lk').evaluate(n=>n.getBoundingClientRect().height<30))
  const h = (await row.boundingBox())!.height
  await row.getByText('展开全文').click()
  assert.ok((await row.boundingBox())!.height > h)
  assert.match(await row.innerText(), /结论[\s\S]*证据[\s\S]*下一步/)
  await row.getByText('详情', { exact: true }).first().click()
  assert.match(await row.innerText(), /EV-123abc40de98/)
  assert.match(await row.innerText(), /h-0/)
  const inset=await card.locator('.in').evaluate(el=>{
    el.scrollTop=(el.scrollHeight-el.clientHeight)/2
    const box=el.getBoundingClientRect(),outer=el.parentElement!.getBoundingClientRect()
    return {top:box.top-outer.top,bottom:outer.bottom-box.bottom,scroll:el.scrollTop}
  })
  assert.ok(inset.scroll>0&&inset.top>=5&&inset.bottom>=4,JSON.stringify(inset))
  await card.getByText('下一页', { exact: true }).click()
  assert.doesNotMatch(await card.innerText(), /已复核/)
  await card.getByPlaceholder('查找交接').fill('第 83 份')
  await card.getByText('请核对第 83 份记录').waitFor()
  await card.getByLabel('筛选交接成员').selectOption('en-1')
  await card.getByText('没有找到符合条件的记录').waitFor()
})

test('目标卡进入群列表，当前群优先，记录区分释放和核对证据，返回时保留查找条件', async t => {
  const { page, card } = await open(t)
  assert.equal(await page.locator('.workflow .gcard').count(),2)
  await openGoal(page)
  await card.locator('#s-groups').filter({hasText:'10 个已释放'}).click()
  await card.getByText('目标下的群', { exact: true }).waitFor()
  assert.deepEqual((await card.locator('.group-record b').allInnerTexts()).slice(0, 2), ['界面复核群', '排期群 1'])
  await noRaw(card)
  assert.match(await card.innerText(), /核对布局 11[\s\S]*交付 → 留存 → 释放 → 核对/)
  await card.getByPlaceholder('查找群').fill('排期群 11')
  await card.locator('.group-record').click()
  await card.getByText('释放记录', { exact: true }).first().waitFor()
  assert.match(await card.innerText(), /交付清单已留存[\s\S]*核对[\s\S]*未记录/)
  await back(card)
  assert.equal(await card.getByPlaceholder('查找群').inputValue(), '排期群 11')
  await card.getByPlaceholder('查找群').fill('')
  await card.locator('.group-record').first().click()
  await card.locator('#s-discussion').filter({hasText:'群里刚说的'}).waitFor()
  await back(card)
  assert.equal(await card.getByPlaceholder('查找群').inputValue(), '')
})

test('开始清理不算作释放，群列表与记录的释放时间一致',async t=>{
  const {page,card,state,refresh}=await open(t)
  const pool=state.collaboration!.groups
  for(const n of [7,8])pool[n].cleanup_at=new Date(2026,5,2,8,15).getTime()
  pool[7].released_at=new Date(2026,5,2,9,45).getTime()
  pool[8].released_at=undefined
  await refresh()
  assert.equal(await page.locator('.workflow .gcard').count(),2)
  await openGoal(page)
  await card.locator('#s-groups').filter({hasText:'10 个已释放'}).click()
  for(const n of [7,8]){
    const row=card.locator('.group-record').filter({hasText:'排期群 '+n})
    const expected=n===7?'06-02 09:45':'未记录'
    // 群列表可以在宿主刷新完成前打开，等这一行收到新快照。
    await row.locator('.steps [title="'+expected+'"]').filter({hasText:'释放'}).waitFor()
    assert.equal(await row.locator('.steps').getByText('释放',{exact:true}).getAttribute('title'),expected)
    await row.click()
    await card.getByText('释放记录',{exact:true}).first().waitFor()
    assert.match(await card.innerText(),/开始清理.*06-02 08:15/)
    assert.equal(await card.locator('.row').filter({hasText:'释放'}).locator('small').innerText(),expected)
    await back(card)
  }
})

test('目标和群变更先限定范围再计数、翻页、查找和筛选，核心群保留全部目标',async t=>{
  const {page,card,state,monitors,history,refresh}=await open(t)
  const latest=state.collaboration!.changes.map(r=>({...r,goal_id:'other',group_id:'other',task_id:'other',member_id:'co-1'}))
  const early=state.collaboration!.changes.slice(0,65).map((r,i)=>({...r,id:'EV-old-'+i,kind:i===64?'group.delivered':i%2?'member.handoff':'member.operation'}))
  history.rows=[...latest,{...early[0],id:'EV-goal',kind:'goal.rename',group_id:'core',member_id:'human'},...early]
  state.collaboration!.changes=latest
  await openGoal(page)
  await card.locator('#s-changes').getByText('66',{exact:true}).waitFor()
  assert.deepEqual(history.reads.map(q=>[q.goal_id,q.count_only]),[[goal,true]])
  await card.locator('#s-changes').click()
  await card.getByText(/修改目标名称/).waitFor()
  const packed=()=>page.waitForFunction(()=>{
    const list=document.querySelector<HTMLElement>('#card .change-list')!
    const last=list.lastElementChild as HTMLElement
    if(!last)return false
    const gap=list.getBoundingClientRect().bottom-last.getBoundingClientRect().bottom
    return gap>=-1&&gap<40
  })
  await packed()
  const capacity=await card.locator('.change-list button.cg').count()
  await page.setViewportSize({width:1920,height:1080})
  await packed()
  const enlarged=await card.locator('.change-list').evaluate(el=>Math.floor((el.clientHeight+6)/40))
  assert.ok(enlarged>capacity)
  assert.equal(await card.locator('.change-list button.cg').count(),enlarged)
  await card.getByPlaceholder('查找变更').fill('交付')
  await card.getByText(/^交付 · /).waitFor()
  await card.getByLabel('筛选变更').selectOption({label:'成员'})
  await card.getByText('没有找到符合条件的记录').waitFor()
  await openGroup(page)
  await settings(card)
  await card.locator('#s-changes').getByText('65',{exact:true}).waitFor()
  await card.locator('#s-changes').click()
  const next=card.getByRole('button',{name:'下一页'}),delivered=card.getByText(/^交付 · /)
  await card.locator('.change-list button.cg').first().waitFor()
  // 翻到已读出的最后一页会向宿主补读，读完后交付记录出现在本页，或下一页恢复可点。
  for(let i=0;i<65;i++){
    await delivered.or(card.locator('.pager button:enabled',{hasText:'下一页'})).first().waitFor()
    if(await delivered.count())break
    await next.click()
  }
  assert.ok(await next.isDisabled())
  await card.getByText(/^交付 · /).click()
  assert.deepEqual(monitors.at(-1),{event_id:'EV-old-64'})
  assert.ok(history.reads.some(q=>q.group_id===work&&q.before===60))
  await noRaw(card)
  await page.locator('.home [data-k=core] .group-entry').click()
  await settings(card)
  await card.locator('#s-changes').getByText('166',{exact:true}).waitFor()
  const calls=history.reads.length
  state.collaboration!.now!.find(r=>r.group_id==='core')!.action='只更新回执'
  await refresh()
  await card.getByText('只更新回执',{exact:true}).waitFor()
  assert.equal(history.reads.length,calls)
  history.rows.unshift({...early[0],id:'EV-new'})
  state.collaboration!.changes=history.rows.slice(0,100)
  await refresh()
  await card.locator('#s-changes').getByText('167',{exact:true}).waitFor()
})

test('连续清理记录跨宿主分页合并，展开后可以定位原事件', async t=>{
  const {page,card,monitors,history}=await open(t)
  const row=history.rows[0]
  const cleaned=Array.from({length:63},(_,i)=>({...row,id:'clean-'+i,member_id:work+'-ve-'+i,kind:'member.cleaned'}))
  history.rows=[...cleaned,{...row,id:'change',kind:'member.operation'},{...cleaned[0],id:'later'}]
  await page.locator('.home [data-k=core] .group-entry').click()
  await settings(card)
  await card.locator('#s-changes').click()
  const run=card.locator('.repeated')
  await run.getByText('63 次').waitFor()
  assert.equal(await run.count(),1)
  await card.locator('.change-list>button.cg').nth(1).waitFor()
  assert.equal(await card.locator('.change-list>button.cg').count(),2)
  assert.ok(history.reads.some(q=>q.before===60))
  await run.locator('summary').click()
  await run.locator('button.cg').last().click()
  assert.deepEqual(monitors.at(-1),{event_id:'clean-62'})
})

test('目标首屏保留改名和控制，目标、理解、任务、成果、群、授权逐层可达并可返回', async t => {
  const { page, card } = await open(t)
  await openGoal(page)
  await card.locator('#s-goal').waitFor()
  await fits(page)
  await noRaw(card)
  await card.getByRole('button', { name: '改名' }).click()
  await page.getByLabel('名称', { exact: true }).waitFor()
  await page.keyboard.press('Escape')
  for (const id of ['s-goal', 's-und', 's-task', 's-out', 's-story', 's-groups', 's-auth', 's-changes']) {
    await card.locator('#' + id).click()
    await card.locator('.back').waitFor()
    await noRaw(card)
    if (id === 's-goal') await card.getByRole('button', { name: '修改' }).waitFor()
    if (id === 's-und') assert.match(await card.innerText(), /事实[\s\S]*假设[\s\S]*待确认/)
    if (id === 's-task') {
      await card.getByRole('button',{name:/未完成/}).click()
      await card.getByPlaceholder('查找任务').fill('核对')
      await card.locator('.row').filter({ hasText: '核对排期' }).click()
      await card.getByText('尝试', { exact: true }).waitFor()
      await noRaw(card)
      await back(card)
      assert.equal(await card.getByPlaceholder('查找任务').inputValue(),'核对')
      assert.match(await card.locator('.cf .on').innerText(),/未完成/)
    }
    await back(card)
  }
  await card.getByRole('button', { name: '暂停目标' }).waitFor()
})

test('群卡显示实时动作和交流摘要，按类型查看更新和完整消息，隐藏思路并跳转到正确的协作对象', async t => {
  const { page, state, card, refresh, monitors } = await open(t)
  await openGroup(page)
  await card.getByText('正在运行 cargo test', { exact: true }).waitFor()
  await card.getByText('结论可靠', { exact: true }).first().waitFor()
  assert.equal(await card.locator('.doing .tile').count(), 3)
  assert.match(await card.innerText(), /en-1[\s\S]*正在运行 cargo test[\s\S]*2m(?:[1-9]\d?s)?/)
  await fits(page)
  state.collaboration!.now!.find(m => m.member_id === member)!.action = '正在修改 desktop/src/main.ts'
  await refresh()
  await card.getByText('正在修改 desktop/src/main.ts', { exact: true }).waitFor({ timeout: 1000 })
  await card.locator('#s-discussion .r').click()
  await card.getByText('2 条更新').click()
  await card.getByText('开始检查').waitFor()
  assert.doesNotMatch(await card.innerText(), /只读推理摘要/)
  assert.equal(await card.getByRole('button',{name:/思路/}).count(),0)
  assert.equal(await card.getByText('只读推理摘要').count(),0)
  await noRaw(card)
  await card.getByLabel('筛选交流类型').selectOption({ label: '检查意见' })
  assert.doesNotMatch(await card.innerText(), /开始检查/)
  await card.getByRole('button', { name: '在团队中查看' }).click()
  assert.deepEqual(monitors.at(-1), { goal_id: goal, group_id: work })
})

test('在右侧群详情点群间消息时使用两个端点和目标查询原消息', async t => {
  const { page, card, queries, activity } = await open(t)
  activity.push({...entry(7,'来自核心群'),source:'core',sender:'co-1'},
    {...entry(8,'发给核心群'),target:'core',recipient:'co-1'})
  await openGroup(page)
  await card.getByText('来自核心群').click()
  await card.getByText('已核对全部材料').waitFor()
  assert.match(await card.innerText(), /请核对交付物[\s\S]*已核对全部材料/)
  assert.deepEqual(queries.at(-1), { goal_id: goal, pair: ['core', work] })
  await back(card)
  await card.getByText('发给核心群').click()
  await card.getByText('已核对全部材料').waitFor()
  assert.deepEqual(queries.at(-1), { goal_id: goal, pair: ['core', work] })
})

test('最近整页没有公开摘要时，群内交流继续读取最近一条可见消息',async t=>{
  const {page,card,activity}=await open(t)
  for(let i=7;i<67;i++)activity.push(entry(i,i%3?'private summary':'',i%2?'reasoning':'thinking'))
  await openGroup(page)
  await card.getByText('结论可靠',{exact:true}).waitFor()
  await card.locator('#s-discussion .r').click()
  await card.getByText('结论可靠',{exact:true}).waitFor()
  assert.doesNotMatch(await card.innerText(),/private summary/)
  await noRaw(card)
})

test('跨群委派的封装只显示原文和成果，原文内的结构化结果继续拆成字段',async t=>{
  const {page,card,activity}=await open(t)
  const wrapped=JSON.stringify({artifacts:[{name:'周末回归报告',status:'已核验',id:'A-404a22aa',hash:'a'.repeat(64)}],
    evidence:[{id:'EV-41bc7812',kind:'verification.submitted',evidence:JSON.stringify({observed:'界面复核无溢出'})}],
    delegation:'DG-64b924f1',from_group:'core',to_group:work,kind:'result',message_id:'GM-456abc789',
    sender:'co-1',recipient:member,rev:4,state:'done',text:content})
  activity.splice(0,activity.length,{...entry(7,wrapped,'result'),sender:'co-1',source:'core',recipient:member})
  await openGroup(page)
  await card.locator('.note-summary').getByText('已复核',{exact:true}).waitFor()
  await card.locator('#s-discussion .r').click()
  await card.getByText('展开全文').click()
  await card.getByText('周末回归报告',{exact:false}).first().waitFor()
  assert.match(await card.innerText(),/结论[\s\S]*证据[\s\S]*下一步/)
  assert.match(await card.innerText(),/观察[\s\S]*界面复核无溢出/)
  assert.doesNotMatch(await card.innerText(),/from_group|to_group|sender|result|delegation|done/)
  await noRaw(card)
  await card.getByText('详情',{exact:true}).click()
  assert.match(await card.innerText(),/DG-64b924f1/)
})

test('活动突增超出两页后不丢中段，旧页被完成替换的工具开始不会残留', async t => {
  const { page, card, activity, refresh } = await open(t)
  activity.splice(0, activity.length, entry(1, '旧的工具动作', 'tool'), entry(2, '最初的材料'))
  await openGroup(page)
  await card.locator('#s-discussion .r').click()
  await card.getByText('旧的工具动作').first().waitFor()
  activity.shift()
  for (let n = 3; n <= 145; n++) activity.push(entry(n, '追加消息 ' + n))
  activity.push(entry(146, '工具已完成', 'tool'))
  await refresh()
  await card.getByText('工具已完成').first().waitFor()
  await card.getByText('查看更早的活动').click()
  await card.getByText('追加消息 80',{exact:true}).waitFor()
  await card.getByText('查看更早的活动').click()
  await card.getByText('追加消息 20',{exact:true}).waitFor()
  for(let i=0;i<2;i++)await card.getByText('下一页',{exact:true}).click()
  await card.getByText('最初的材料',{exact:true}).waitFor()
  assert.doesNotMatch(await card.innerText(),/旧的工具动作/)
  for (const text of ['追加消息 71', '最初的材料', '旧的工具动作']) {
    await card.getByPlaceholder('查找交流').fill(text)
    if (text === '旧的工具动作') await card.getByText('没有找到符合条件的记录').waitFor()
    else await card.getByText(text, { exact: true }).waitFor()
  }
})

test('交接翻到首批 60 条之后，不更改只读快照',async t=>{
  const { page,card }=await open(t)
  await page.locator('.home [data-k=core] .group-entry').click()
  await settings(card)
  await card.locator('#s-handoffs').click()
  for(let i=0;i<8;i++)await card.getByRole('button',{name:'下一页'}).click()
  await card.getByText('请核对第 64 份记录').waitFor()
  assert.equal(await card.locator('[role=alert]').count(),0)
})

test('没有理解记录时不把进度当成团队理解，授权记录显示具体操作',async t=>{
  const {page,card,state,history}=await open(t)
  state.revisions=[]
  state.goals[0].progress='已完成'
  history.rows=[{...history.rows[0],kind:'goal.grant'}]
  await openGoal(page)
  await card.locator('#s-goal').waitFor()
  assert.equal(await card.locator('#s-und').count(),0)
  await card.locator('#s-changes').click()
  await card.getByText(/调整目标授权/).waitFor()
})

test('个人卡分开显示提议和确认的具体内容，记录之间留有间距',async t=>{
  const {page,card,history}=await open(t)
  const item={...history.rows[0],member_id:'human',proposal_kind:'grant',reason:'开启运行环境：模拟器',goal_id:''}
  history.rows=[{...item,kind:'approval.applied'},{...item,id:'proposed',kind:'approval.proposed'}]
  await page.locator('.home .me .face').click()
  await card.locator('h3').filter({hasText:'我的操作与确认'}).waitFor()
  assert.equal(await card.locator('.av').count(),1)
  const line=card.locator('.profile-line')
  assert.ok(await line.locator('.av').evaluate(n=>(n as HTMLElement).offsetWidth>=40))
  assert.ok(await line.locator('h2').evaluate(n=>parseFloat(getComputedStyle(n).fontSize)>=18))
  assert.ok(await line.evaluate(el=>[...el.children].every(child=>Math.abs(child.getBoundingClientRect().top+child.getBoundingClientRect().height/2-el.getBoundingClientRect().top-el.getBoundingClientRect().height/2)<1)))
  const rows=card.locator('button.cg')
  await rows.nth(1).waitFor()
  assert.match(await rows.first().innerText(),/已确认 · 开启运行环境：模拟器/)
  assert.match(await rows.last().innerText(),/收到提议 · 开启运行环境：模拟器/)
  assert.ok(await rows.evaluateAll((items:HTMLElement[])=>items[1].offsetTop-items[0].offsetTop-items[0].offsetHeight)>=4)
})

test('模型账号先显示已有结果，重新核对未结束时也保留',async t=>{
  const {page,card}=await open(t)
  await page.locator('.home [data-k=core] .group-entry').click()
  const received=await page.evaluate(async()=>{
    window.e0.models=()=>new Promise(()=>{})
    const start=performance.now()
    document.querySelector<HTMLButtonElement>('#s-model')!.click()
    await new Promise<void>(done=>requestAnimationFrame(()=>done()))
    return {ms:performance.now()-start,body:document.querySelector<HTMLElement>('#card')!.innerText}
  })
  t.diagnostic('已有账号首帧耗时 '+received.ms+' 毫秒')
  assert.ok(received.ms<200,'账号首帧耗时 '+received.ms+' 毫秒')
  assert.doesNotMatch(received.body,/核对中/)
  assert.equal(received.body.match(/已登录 · 1 个模型/g)?.length,2)
  await card.getByText('重新核对').click()
  assert.ok(await card.getByText('正在刷新…').isDisabled())
  assert.equal(await card.locator('#s-accounts .row').filter({hasText:'已登录 · 1 个模型'}).count(),2)
  assert.doesNotMatch(await card.locator('#s-accounts').innerText(),/核对中|已连接/)
})

test('进入当前目标的原话，目标改名、修改和撤回仍带当前修订',async t=>{
  const {state,page,card,controls}=await open(t)
  Object.assign(state.goals[0],{origin_id:'origin',origin:'逐项复核',origin_conversation_id:goal})
  state.messages=[{id:'origin',goal_id:goal,seq:1,author:'human',text:'逐项复核',created_at:at}]
  state.revisions.push(...[2,1].map(rev=>({goal_id:goal,kind:'goal' as const,text:'版本 '+rev,created_at:at,rev})))
  await openGoal(page)
  await card.getByRole('button',{name:'改名'}).click()
  await page.getByLabel('名称',{exact:true}).fill('新版排期')
  await page.getByRole('button',{name:'保存',exact:true}).click()
  await card.getByText('新版排期',{exact:true}).waitFor()
  await card.locator('#s-goal').click()
  await card.getByRole('button',{name:'修改',exact:true}).click()
  await page.getByLabel('目标',{exact:true}).fill('改进本周排期')
  await page.getByRole('button',{name:'保存',exact:true}).click()
  await card.getByText('改进本周排期',{exact:true}).waitFor()
  await card.getByRole('button',{name:'撤回当前版本'}).click()
  await back(card)
  assert.deepEqual(controls.map(c=>[c.id,c.action,c.rev]),[[goal,'rename',3],[goal,'goal',3],[goal,'withdraw',3]])
  await card.locator('#s-story').click()
  await card.getByText('逐项复核',{exact:true}).click()
  await page.locator('#msg-origin.located').waitFor()
})

test('来龙去脉定位另一个对话的原话，卡片保留正在查阅的目标',async t=>{
  const {state,page,card}=await open(t)
  const other='original'
  state.goals.push({...state.goals[0],id:other,name:'原始排期'})
  Object.assign(state.goals[0],{origin_id:'origin',origin:'逐项检查',origin_conversation_id:other})
  state.messages=[{id:'origin',goal_id:other,seq:1,author:'human',text:'逐项检查',created_at:at}]
  await openGoal(page)
  await card.locator('#s-story').click()
  await card.getByText('逐项检查',{exact:true}).click()
  await page.locator('#msg-origin.located').waitFor()
  assert.equal(await page.locator('#destination span').innerText(),'原始排期')
  assert.equal(await card.locator('.ch h2').innerText(),state.goals[0].name)
  await card.locator('.story').waitFor()
})

test('实时只列正在工作的群，计数和状态与画布相同，等待和已完成不混入',async t=>{
  const {state,page,card,refresh}=await open(t)
  await page.locator('.now-entry').click()
  const doing=card.locator('.sec').filter({hasText:'在做'})
  await doing.getByText('界面复核群',{exact:true}).waitFor()
  assert.match(await doing.innerText(),/推进中 · 2 个工作群 \+ 核心群/)
  assert.equal(await page.locator('.gcard').count(),2)
  assert.equal(await page.locator('.gcard .mchip.on').count(),2)
  assert.equal(await page.locator('.gcard .mchip').filter({hasText:'另 5 人'}).count(),1)
  assert.doesNotMatch(await doing.innerText(),/排期群|已完成|待命/)
  await doing.getByText('界面复核群',{exact:true}).click()
  await card.locator('#s-now .doing').first().waitFor()
  assert.equal(await card.locator('#s-now .doing').count(),3)
  assert.equal(await page.locator('.stage .gcard').count(),2)
  await card.getByRole('button',{name:'返回实时'}).click()
  await doing.getByText('界面复核群',{exact:true}).waitFor()
  const data=state.collaboration!
  for(const member of data.now!)member.state='waiting'
  await refresh()
  await doing.getByText('当前没有在途工作').waitFor()
  assert.equal(await doing.locator('.row').count(),0)
})

test('工作群有人转为待命时，右栏成员和设置保持原位，返回显示最新人员',async t=>{
  const {state,page,card,refresh}=await open(t)
  await openGroup(page)
  await card.locator('#s-now .doing').last().click()
  await card.getByRole('button',{name:'返回界面复核群'}).waitFor()
  assert.equal(await card.locator('.ch h2').innerText(),'ve-1')
  assert.match(await card.locator('[data-clock]').innerText(),/^2m(?:[1-9]\d?s)?$/)
  await settings(card)
  const box=await card.boundingBox()
  state.collaboration!.now!.splice(0,1)
  state.collaboration!.now!.find(p=>p.member_id===work+'-ve-1')!.action='正在核验新内容'
  await refresh()
  await card.getByText('正在核验新内容',{exact:true}).waitFor()
  assert.deepEqual(await card.boundingBox(),box)
  assert.equal(await card.locator('.card-settings[open]').count(),1)
  await back(card)
  await card.locator('#s-now .doing').first().waitFor()
  assert.equal(await card.locator('#s-now .doing').count(),2)
  assert.match(await card.locator('#s-now .standby').innerText(),/5 人待命/)
})

test('当前概览和成员多的群仍隐藏编号，群内每名在做成员都能查到',async t=>{
  const {state,page,card,refresh}=await open(t)
  await page.getByRole('button',{name:'实时',exact:true}).click()
  await noRaw(card)
  const data=state.collaboration!
  data.roster.push(...Array.from({length:9},(_,i)=>({...data.roster[0],id:work+'-en-'+(i+2),role:'en' as const})))
  data.now!.push(...Array.from({length:9},(_,i)=>({group_id:work,goal_id:goal,member_id:work+'-en-'+(i+2),
    since:at,action:'正在检查 '+(i+2),state:'working' as const})))
  await refresh()
  await openGroup(page)
  await card.getByText('结论可靠',{exact:true}).waitFor()
  const notes=card.locator('#s-discussion .note-summary')
  assert.equal(await notes.count(),3)
  assert.ok(await notes.evaluateAll((rows:HTMLElement[])=>rows[1].offsetTop-rows[0].offsetTop-rows[0].offsetHeight>=5))
  await fits(page)
  assert.equal(await card.locator('#s-now .doing').count(),12)
  await card.getByText('正在检查 10',{exact:true}).waitFor()
  await noRaw(card)
  await openGoal(page)
  await card.locator('#s-groups').click()
  await card.locator('.group-record').first().click()
  await card.getByText('结论可靠',{exact:true}).waitFor()
  await fits(page)
})

test('流程画布在四种窗口完整显示四群、十步和宿主进度，清单在右侧打开',async t=>{
  const {page,state}=await open(t,true,true)
  const stage=page.locator('.workflow .stage')
  const group=page.locator('.gcard').filter({hasText:'思路标签群'})
  await group.waitFor()
  assert.equal(await stage.locator('.gcard').count(),4)
  assert.equal(await stage.locator('.flow .fs').count(),40)
  assert.equal(await stage.locator('.clg').count(),16)
  assert.equal(await stage.locator('.squares i').count(),state.canvas!.active.flatMap(f=>f.items).length)
  assert.match(await stage.locator('.hostbar').innerText(),/第 1 批[\s\S]*宿主测试[\s\S]*2\/4/)
  assert.match(await stage.locator('.gcard[data-item="T-1"] .status').innerText(),/第 1 批.*宿主测试 2\/4/)
  assert.match(await stage.locator('.fs.stuck').innerText(),/卡住 1h2m/)
  assert.match(await page.locator('.home .me').innerText(),/5 件在办[\s\S]*1 件卡住/)
  for(const [width,height] of [[1280,800],[1680,1050],[1920,1080],[2560,1050]]){
    await page.setViewportSize({width,height})
    const overflow=()=>page.locator('.workflow :is(.flow,.fs,.fs>span,.gcard,.clg,.hostbar,.home,.stage,.dl,.dr,.crow,.tiles,.step-tile)').evaluateAll(nodes=>
      nodes.flatMap(el=>el.scrollWidth>el.clientWidth+1?[el.className+' 水平溢出 '+(el.scrollWidth-el.clientWidth)]:[]))
    assert.deepEqual(await overflow(),[],width+' 画布')
    assert.deepEqual(await page.locator('.workflow .stage,.workflow .home').evaluateAll(nodes=>nodes.map(el=>el.scrollHeight-el.clientHeight)),[0,0])
    assert.equal(await stage.locator('.grid').evaluate(el=>getComputedStyle(el).gridTemplateColumns.split(' ').length),width===2560?3:2)
    await page.locator('.gcard').filter({hasText:'中文名称'}).click()
    await stage.locator('.dr').waitFor()
    assert.equal(await stage.locator('.step-tile').count(),10)
    assert.equal(await stage.locator('.cgp').count(),4)
    assert.equal(await page.locator('.mrow .ref.sel[data-item="T-2"]').count(),1)
    assert.match(await stage.locator('.prow').filter({hasText:'en-1'}).innerText(),/已交回/)
    assert.deepEqual(await overflow(),[],width+' 清单')
    assert.equal(await stage.evaluate(el=>el.scrollHeight-el.clientHeight),0,width+' 清单不滚动')
    assert.equal(await stage.locator('.crow').filter({hasText:'截图核对'}).locator('.cm').innerText(),'ve-1 · 3m40s')
    assert.equal(await stage.locator('.step-tile small').filter({hasText:'Touch ID'}).evaluate(el=>{
      const range=document.createRange()
      range.selectNodeContents(el)
      return range.getClientRects().length
    }),1,'Touch ID 不折行')
    await page.keyboard.press('Escape')
    await group.waitFor()
    await stage.locator('.gcard[data-item="T-0"]').click()
    await stage.locator('.dr').waitFor()
    assert.equal(await stage.locator('.prow').count(),7)
    assert.equal(await stage.locator('.step-tile.stuck small').innerText(),'卡住 1h2m')
    assert.deepEqual(await overflow(),[],width+' 阻塞时间')
    assert.equal(await stage.evaluate(el=>el.scrollHeight-el.clientHeight),0,width+' 七人群详情不滚动')
    await page.keyboard.press('Escape')
    await group.waitFor()
  }
})

function improvement(state:View){
  const f=state.canvas!.active[1]
  f.origin='improvement'
  f.goal_id=state.canvas!.active[2].goal_id='e0-self'
  f.title='修复：跟进功能回归'
  f.first_reply_ms=null
  f.items=f.items.filter((item,i)=>item.section==='do'?i===0:item.section!=='deliver'||item.kind==='rollout')
  f.items[0].title=f.title
  f.items.push({id:'tree',section:'clean',title:'工作树',kind:'tree',owner:'host',created_at:f.started_at,reason:'宿主登记'})
  return f
}

test('自我改进群卡和详情显示宿主立项、回复斜纹和四组清单，合并与生效按回执推进',async t=>{
  const {page,state,refresh}=await open(t,true,true)
  const f=improvement(state)
  const group=page.locator('.gcard[data-item="T-1"]')
  const human=page.locator('.gcard[data-item="T-2"]')
  const queued=f.queued_at!
  const checked=f.items.find(i=>i.kind==='independent')!
  const candidate=f.candidate_at
  f.taken_at=f.candidate_at=f.items[0].completed_at=undefined
  f.merge=f.queued_at=checked.completed_at=undefined
  await refresh()
  await group.getByText(f.title).waitFor()
  assert.equal(await group.locator('.fs').count(),10)
  assert.equal(await group.locator('.clg').count(),4)
  assert.match(await group.locator('.fs').first().innerText(),/宿主立项/)
  assert.match(await group.locator('.fs.skip').innerText(),/回复/)
  assert.match(await group.locator('.fs.skip>span').evaluate(el=>getComputedStyle(el).backgroundImage),/repeating-linear-gradient/)
  assert.match(await group.locator('.fs.now').innerText(),/接手/)
  assert.match(await group.locator('.status').innerText(),/等待工程师接手/)
  f.taken_at=f.started_at+60000
  await refresh()
  await group.locator('.fs.now').filter({hasText:'产出'}).waitFor()
  f.candidate_at=f.items[0].completed_at=candidate
  await refresh()
  await group.locator('.fs.now').filter({hasText:'验证'}).waitFor()
  assert.doesNotMatch(await group.locator('.status').innerText(),/回复|协调者|Touch ID/)
  assert.match(await human.locator('.fs').first().innerText(),/收件/)
  assert.equal(await human.locator('.fs.skip').count(),0)
  assert.match(await human.locator('.status').innerText(),/验证通过后回复/)
  checked.completed_at=queued
  f.merge='queued'
  f.queued_at=queued
  await refresh()
  await group.locator('.fs.now').filter({hasText:'合并'}).waitFor()
  assert.doesNotMatch(await group.locator('.status').innerText(),/回复|Touch ID/)
  for(const [width,height] of [[1280,800],[1680,1050],[1920,1080]]){
    await page.setViewportSize({width,height})
    const overflow=(scope:Locator)=>scope.evaluateAll(nodes=>nodes.filter(n=>n.scrollWidth>n.clientWidth+1).map(n=>n.className))
    assert.deepEqual(await overflow(group.locator('.flow,.fs,.clg')),[],width+' 群卡')
    await group.click()
    await page.locator('.detail .dr').waitFor()
    assert.deepEqual(await overflow(page.locator('.detail :is(.tiles,.step-tile,.tn,.dl,.dr,.crow)')),[],width+' 清单')
    assert.equal(await page.locator('.step-tile').count(),10)
    assert.equal(await page.locator('.cgp').count(),4)
    assert.match(await page.locator('.step-tile').first().innerText(),/宿主立项/)
    assert.match(await page.locator('.step-tile.skip').evaluate(el=>getComputedStyle(el).backgroundImage),/repeating-linear-gradient/)
    assert.doesNotMatch(await page.locator('.dr').innerText(),/回复|Touch ID/)
    await page.keyboard.press('Escape')
    await group.waitFor()
  }
  await group.click()
  f.merge='merged'
  f.pushed_at=queued+60000
  f.rollout='awaiting'
  await refresh()
  await page.locator('.nowp').filter({hasText:'确认换版'}).waitFor()
  assert.match(await page.locator('.step-tile.now').innerText(),/生效/)
  assert.match(await page.locator('.step-tile').nth(6).innerText(),/1m/)
  assert.match(await page.locator('.dr').innerText(),/等 Touch ID/)
  f.rollout='ready'
  await refresh()
  await page.locator('.nowp').filter({hasText:'等待换版'}).waitFor()
  assert.doesNotMatch(await page.locator('.detail').innerText(),/Touch ID/)
  f.merge='released'
  f.rollout='loaded'
  for(const item of f.items)if(item.section!=='clean')item.completed_at??=queued+120000
  await refresh()
  await page.locator('.step-tile.now').filter({hasText:'清理'}).waitFor()
})

test('问题卡按问题编号打开回退和已回收的原修复，返回后仍能查看两份清单',async t=>{
  const {page,state,card,refresh}=await open(t,true,true)
  const f=improvement(state)
  const repair=structuredClone(f)
  repair.task_id='old-repair'
  repair.state='done'
  repair.group_ids=['g-5']
  repair.merge='released'
  repair.pushed_at=repair.queued_at!+60000
  repair.completed_ms=20*60000
  repair.finished_at=repair.started_at+repair.completed_ms
  for(const item of repair.items)item.completed_at??=repair.finished_at
  state.canvas!.finished.unshift({...repair,items:[]})
  await page.evaluate(record=>{window.e0.flow=async id=>{
    if(id!==record.task_id)throw Error('清单编号不符')
    return record
  }},repair)
  f.title='回退：跟进功能回归'
  f.mode='code'
  f.assigned_at=f.taken_at=f.merge=f.queued_at=undefined
  f.items[0].title=f.title
  f.items[0].owner='host'
  f.items=f.items.filter(i=>i.kind!=='reproduce')
  f.items.find(i=>i.kind==='independent')!.completed_at=null
  state.problems=[{id:'P-1',code:'regression',reproduce:'交回后跟进',priority:3,frequency:2,state:'open',
    first_signal:'first',last_signal:'last',created_at:at,updated_at:at}]
  state.canvas!.issue_lists=[f,repair].map(item=>({issue_id:'P-1',task_id:item.task_id,title:item.title,state:item.state,created_at:item.started_at}))
  state.canvas!.issue_lists.push({issue_id:'P-2',task_id:'other',title:repair.title,state:'done',created_at:at})
  await refresh()
  await page.locator('.gcard').getByText(f.title).waitFor()
  await page.locator('#cmd').click()
  await page.locator('#pq').fill('交回后跟进')
  await page.locator('#pl .pi').getByText('版本退步',{exact:true}).click()
  const links=card.locator('.sec').filter({hasText:'工作清单'}).locator('.row')
  await links.first().waitFor()
  assert.equal(await links.count(),2)
  await links.filter({hasText:f.title}).click()
  await page.locator('.step-tile.now').filter({hasText:'验证'}).waitFor()
  assert.match(await page.locator('.step-tile.skip').innerText(),/回复/)
  assert.match(await page.locator('.crow').first().innerText(),/宿主/)
  await page.keyboard.press('Escape')
  await links.filter({hasText:repair.title}).click()
  await page.locator('.dtitle').getByText(repair.title).waitFor()
  assert.equal(await page.locator('.cgp').count(),4)
  assert.equal(await page.locator('.step-tile.done').count(),9)
  assert.equal(await page.locator('.dr button').count(),0)
  await page.locator('.dl .nav button').click()
  await links.first().waitFor()
  await page.getByRole('button',{name:'关闭卡片'}).click()
  await page.getByRole('button',{name:/今天已结束/}).click()
  const row=page.locator('.fin .frow').filter({hasText:repair.title})
  await row.waitFor()
  assert.equal(await row.locator('.path i').first().getAttribute('title'),'宿主立项已完成')
  assert.equal(await row.locator('.path i.skip').getAttribute('title'),'回复不经过')
  assert.equal(await row.locator('.cm').innerText(),'共 20m')
})

test('事名悬停联动成员、群和宿主，已结束按原话或回收群名搜索，问答只走四步',async t=>{
  const {page,state,refresh}=await open(t,true,true)
  const flow=state.canvas!.active[0]
  flow.people.push({group_id:'core',id:'en-1',kind:'delegate',state:'running',since:Date.now()})
  await refresh()
  const ref=page.locator('.mrow .ref[data-item="T-0"]')
  for(const area of [ref,page.locator('.gcard[data-item="T-0"]'),page.locator('.hostbar .ref[data-item="T-0"]')]){
    await area.hover()
    assert.equal(await page.locator('[data-item="T-0"].hl').count(),3)
    assert.equal(await page.locator('[data-item="T-1"].hl').count(),0)
  }
  await page.getByRole('button',{name:/今天已结束/}).click()
  assert.equal(await page.locator('.fin .frow').count(),7)
  await page.locator('.fin input').fill('目标怎么删除')
  assert.equal(await page.locator('.fin .path i').count(),10)
  assert.equal(await page.locator('.fin .path .skip').count(),6)
  await page.locator('.fin input').fill('排期群 5')
  assert.equal(await page.locator('.fin .frow').count(),1)
  await page.getByRole('button',{name:'返回',exact:true}).click()
  await ref.click()
  await page.getByText('临时目录不可写',{exact:false}).first().waitFor()
  await page.keyboard.press('Escape')
  await page.locator('.gcard').first().waitFor()
})

test('清单逐项增删和确认同类规则，取消不落库，返回保留左栏',async t=>{
  const {page,controls}=await open(t,true,true)
  const go=(name:string)=>page.getByRole('button',{name,exact:true}).click()
  await page.locator('.gcard').filter({hasText:'中文名称'}).click()
  await go('加一项检查')
  await page.getByPlaceholder(/要查什么/).fill('窄窗口下也截一张')
  await go('加上')
  const row=page.locator('.crow').filter({hasText:'窄窗口下也截一张'})
  await row.getByText('去掉').click()
  await row.waitFor({state:'detached'})
  await go('以后同类改动都查')
  assert.match(await page.locator('.conf').innerText(),/desktop\/src\/renderer[\s\S]*类型检查、群卡测试/)
  await go('先不改')
  assert.deepEqual(controls.map(v=>v.action),['check_add','check_remove'])
  await go('以后同类改动都查')
  await go('确认改规则')
  await page.getByText('新规则',{exact:true}).waitFor()
  assert.deepEqual(controls.map(v=>v.action),['check_add','check_remove','check_rule'])
  assert.equal(await page.getByRole('button',{name:'去掉',exact:true}).count(),0)
  await go('返回')
  await page.locator('.home .core').waitFor()
  assert.equal(await page.locator('.gcard').count(),4)
})
