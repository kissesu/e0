import { elapsed } from '../src/duration'
import { after, before, test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { copyFileSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { join, resolve, dirname } from 'node:path'
import { tmpdir } from 'node:os'
import { setTimeout as delay } from 'node:timers/promises'
import { Service } from '../src/client'
import { fileURLToPath } from 'node:url'
import { build } from 'esbuild'
import { chromium, type Browser, type Page } from 'playwright-core'
import type { ActivityEntry, Message, Task, View } from '../src/api'
import { plainLine } from '../src/renderer/body'

// 直接打包当前源码到内存。浏览器的请求全由本地夹具接管，不接触应用安装和个人数据。
let browser: Browser, css: string, script: string
before(async () => {
  const dir = fileURLToPath(new URL('../src/renderer/', import.meta.url))
  const bundle = await build({ write: false, bundle: true, outfile: 'turns.js', jsx: 'automatic', target: 'es2023',
    external: ['*.jpg'], define: { 'process.env.NODE_ENV': '"production"' },
    stdin: { resolveDir: dir, loader: 'tsx', contents: `
      import { createRoot } from 'react-dom/client'
      import { Chat } from './chat'
      import { Conversation } from '../phone/chat'
      import { Store, decisionsForUser } from './common'
      import { ActivityFeed } from './turn-feed'
      import { Body } from './body'
      import './design.css'
      import './workspace.css'
      import './appearance.css'
      const root = createRoot(document.querySelector('#frame'))
      const members = ['co','en','ve','ch'].map(role => ({role,id:role+'-1',name:'',status:'可接手'}))
      const view = {dataset:'test',goal_id:'',cursor:1,messages:[],goals:[],members,tasks:[],decisions:[],artifacts:[]}
      const store = {view,profile:{name:'清禾'},route:{page:'canvas',goal_id:''},thread:{goal_id:''},talking:true,streams:new Map(),
        chat:route=>window.show({route}),talk:talking=>window.show({talking}),
        control:action=>{window.lastAction=action;return window.controlled=window.controlHost?.(action)},report:reason=>{throw reason},loadEarlier:async before=>{
          if (window.hold) await new Promise(resolve=>{window.release=resolve})
          const earlier=window.older.filter(m=>m.seq<before)
          window.show({messages:[...earlier,...view.messages],has_more:false})
        }}
      window.e0 = {openMonitor:async q=>document.body.dataset.opened=q.event_id}
      window.show = ({route,talking,older,activity,feed,body,streams,phone,...patch})=>{
        if (route) store.thread=route
        if (talking!==undefined) store.talking=talking
        if (older) window.older=older
        if (streams) store.streams=new Map(streams)
        if (activity) window.e0.activity=async q=>q.before?.id==='cut'?{entries:activity.older}:
          {entries:activity.entries.filter((e,i)=>!q.before||e.at<q.before.at||
            e.at===q.before.at&&i+1<(q.before.position??Number.MAX_SAFE_INTEGER)),before:activity.older&&{id:'cut',at:100}}
        Object.assign(view,patch)
        if(phone)return root.render(<Conversation actions={{view:{roles:{},approval:{pending:[]},...view},run:f=>f()}}/>)
        root.render(<Store.Provider value={{...store,inbox:decisionsForUser(view),view:{...view}}}>
          <Chat/>{feed&&<section id="group"><ActivityFeed query={feed}/></section>}
          {body&&<section id="preview" style={{width:300}}><Body text={body} lines={3}/></section>}
        </Store.Provider>)
      }
    ` } })
  css = bundle.outputFiles.find(f => f.path.endsWith('.css'))!.text
  script = bundle.outputFiles.find(f => f.path.endsWith('.js'))!.text
  const mac = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  browser = await chromium.launch({ executablePath: process.env.CHROME_PATH || (existsSync(mac) ? mac : undefined), headless: true })
})
after(async () => browser?.close())

async function show(page: Page, input: Record<string, unknown>) {
  await page.evaluate(data => (window as any).show(data), input)
  await page.evaluate(() => new Promise<void>(done => requestAnimationFrame(() => requestAnimationFrame(() => done()))))
}
async function open(t: TestContext, messages: Message[], extra: Record<string, unknown> = {}) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, reducedMotion: 'reduce' })
  const errors: string[] = []
  page.on('pageerror', e => errors.push(e.message))
  page.setDefaultTimeout(3000)
  t.after(async () => { await page.close(); assert.deepEqual(errors, []) })
  await page.route('**/*', r => r.request().resourceType() === 'document'
    ? r.fulfill({ contentType: 'text/html', body: '<!doctype html><meta name="csrf" content="local-test"><body class="work"><div id="frame"></div>' }) : r.abort())
  await page.goto('https://fixture.invalid/')
  await page.addStyleTag({ content: css })
  await page.addScriptTag({ content: script })
  await show(page, { messages, ...extra })
  await page.locator(extra.phone?'.feed':'#say').waitFor()
  return page
}

const at = Date.now() - 3600000
const row = (n: number, author: Message['author'], text: string, kind?: string): Message => ({
  id: 'm' + n, seq: n, created_at: at + n * 60000, goal_id: '', author, kind, text,
  member_id: author === 'core' ? 'co-1' : undefined,
})
const batch = (from: number, count: number) => Array.from({ length: count }, (_, i) => {
  const n = from + i
  const question=row(n * 4, 'human', '第 ' + n + ' 轮\n具体要求')
  return [question, ...[
    row(n * 4 + 1, 'core', '初步核对', 'update'), row(n * 4 + 2, 'host', '已安排检查', 'progress'),
    row(n * 4 + 3, 'core', '## **交付 ' + n + '**', 'answer')].map(m=>({...m,reply_to:question.id}))]
}).flat()
const task = (status: string, n = 0): Task => ({
  id: 't' + n, goal_id: '', status, created_at: at + n * 60000, updated_at: at + (n + 8) * 60000,
  message_id: 'm' + n, title: '核对排版', member_id: 'co-1', rev: 1,
})

test('320 条记录首次只展开最近三轮，全部展开和折叠后可以单独打开首轮', async t => {
  const page = await open(t, batch(1, 80), { talking: false })
  await page.locator('#talkTile').click()
  await page.locator('#msg-m323').waitFor()
  assert.equal(await page.locator('.msg.me').count(), 3)
  assert.equal(await page.locator('#msgs').evaluate(e => e.scrollHeight - e.clientHeight - e.scrollTop < 2), true)
  assert.equal(await page.locator('#msg-m323 strong').last().innerText(), '交付 80')
  assert.doesNotMatch(await page.locator('#msgs').innerText(), /\*\*|##|初步核对/)
  await page.getByRole('button', { name: '全部展开' }).click()
  assert.equal(await page.locator('.msg.me').count(), 80)
  await page.getByRole('button', { name: '全部折叠' }).click()
  assert.equal(await page.locator('.msg.me').count(), 0)
  await page.getByRole('button', { name: /第 1 轮.*3 条回复.*已回复/ }).click()
  assert.equal(await page.locator('#msg-m4 .bub').innerText(), '第 1 轮\n具体要求')
  const close = page.locator('#msg-m4').getByRole('button', { name: '收起本轮' })
  await page.mouse.move(1, 1)
  assert.ok(await close.evaluate(el => {
    const box = el.getBoundingClientRect()
    const bubble = el.closest('.msg')!.querySelector('.bub')!.getBoundingClientRect()
    const time = el.parentElement!.querySelector('time')!.getBoundingClientRect()
    return Math.abs(box.right - bubble.right) < 1 && box.top >= bubble.bottom && box.height >= 24 &&
      time.right < box.left && time.top >= box.top && time.bottom <= box.bottom && !el.closest('.mact')
  }))
  await close.click()
  await page.getByRole('button', { name: /第 1 轮.*3 条回复.*已回复/ }).waitFor()
  assert.equal(await page.locator('.msg.me').count(), 0)
})

test('最新实质答复、待决定和提醒留在外面，过程和连续更新分两层展开，点击位置稳定', async t => {
  const messages = [...batch(1, 5), {...row(25, 'core', '最后答复', 'answer'),reply_to:'m20'}, row(27, 'host', '日程有变', 'reminder')]
  messages[17].member_id = 'en-1'
  messages[18].member_id = 've-1'
  messages[14] = {...row(18, 'core', '采用哪一版', 'decision'),reply_to:'m16'}
  const page = await open(t, messages, { decisions: [{ id: 'd', message_id: 'm18', title: '采用哪一版',
    kind: 'question', status: '待决定', options: ['原版'] }] })
  assert.equal(await page.locator('#msg-m19').count(), 1)
  assert.equal(await page.locator('#msg-m23').count(), 1)
  assert.equal(await page.locator('#msg-m25').innerText().then(s => s.includes('最后答复')), true)
  assert.equal(await page.locator('#msg-m18 .dec').count(), 1)
  assert.equal(await page.locator('#msg-m27').count(), 1)
  const process = page.getByRole('button', { name: /3 名成员.*用时 3m.*已回复/ })
  assert.equal(await process.locator('.turn-role').count(), 3)
  const y = (await process.boundingBox())!.y
  await process.click()
  assert.ok(Math.abs((await process.boundingBox())!.y - y) < 2)
  await page.getByRole('button', { name: /2 条更新.*更新进展/ }).click()
  assert.equal(await page.locator('#msg-m21').count(), 1)
  assert.equal(await page.locator('#msg-m23').count(), 1)
  await process.click()
  assert.equal(await page.locator('#msg-m21').count(), 0)
})

test('上滚补载保持锚点，旧轮中的状态消息可由搜索直接定位', async t => {
  const page = await open(t, batch(20, 30), { has_more: true, older: batch(1, 19) })
  await page.locator('#msgs').evaluate(n => { n.scrollTop = 0 })
  await page.getByRole('button', { name: /第 1 轮.*3 条回复/ }).waitFor()
  assert.ok(await page.locator('#msgs').evaluate(n => n.scrollTop > 450))
  await show(page, { route: { goal_id: '', message_id: 'm5' } })
  await page.locator('#msg-m5.located').waitFor()
  assert.equal(await page.locator('#msg-m5').evaluate(n => {
    const bounds = document.querySelector('#msgs')!.getBoundingClientRect()
    return n.getBoundingClientRect().top >= bounds.top && n.getBoundingClientRect().bottom <= bounds.bottom
  }), true)
})

test('进行中、失败、中断分别显示，只显示工具步骤，不混用消息正文', async t => {
  const entry = (kind: string, text: string, n: number): ActivityEntry => ({
    kind, text, at: at + n, id: 'event' + n, task_id: 't20', sender: 'co-1', recipient: '',
  })
  const page = await open(t, [row(0, 'human', '中断任务'), row(10, 'human', '失败任务'),
    row(20, 'human', '当前任务')], {
    tasks: [task('已取消'), task('确认失败', 10), task('执行中', 20)],
    activity: { entries: [entry('tool', '正在运行编译', 2), entry('reasoning', '已公开的摘要', 3)],
      older: [entry('message', '此前的交接', 1)] },
  })
  const text = await page.locator('#msgs').innerText()
  assert.match(text, /8m后中断/)
  assert.match(text, /8m后失败/)
  assert.match(text, /在做.*已 \d+m(?:\d+s)?/)
  await page.getByRole('button', { name: /在做.*已/ }).click()
  await page.getByText('正在运行编译').waitFor()
  assert.doesNotMatch(await page.locator('#msgs').innerText(), /已公开的摘要/)
  assert.equal(await page.getByRole('button', { name: /思路/ }).count(), 0)
  await page.getByRole('button', { name: '查看更早的活动' }).click()
  await page.getByText('此前的交接').waitFor()
  assert.match(await page.locator('#msgs').innerText(), /此前的交接[\s\S]*正在运行编译/)
})

test('长文按渲染行数截断，结构化答复和回执编号进入详情，保留原始定位能力', async t => {
  const id = 'EV-abcd12345678ef90', hash = 'a'.repeat(64)
  const page = await open(t, [row(1, 'human', '**请看**\n' + '很长的一段话'.repeat(100)),
    { ...row(2, 'core', JSON.stringify({ conclusion: '**通过**', evidence: ['复核完成'], hash, event_id: id }), 'answer'),
      receipts: [id], receipt_count: 1 }])
  assert.doesNotMatch(await page.locator('#msgs').innerText(), /\*\*|EV-|a{64}|\{"|event_id/)
  assert.match(await page.locator('#msg-m2').innerText(), /结论[\s\S]*通过[\s\S]*证据[\s\S]*复核完成/)
  const long = page.locator('#msg-m1 .bub')
  const height = (await long.boundingBox())!.height
  await long.getByRole('button', { name: '展开全文' }).click()
  assert.ok((await long.boundingBox())!.height > height)
  await page.locator('#msg-m2').getByText('详情', { exact: true }).first().click()
  assert.match(await page.locator('#msg-m2').innerText(), /EV-abcd12345678ef90/)
  await page.locator('#msg-m2 .ev2 summary').click()
  await page.locator('#msg-m2 .ev2').getByText(id).click()
  assert.equal(await page.locator('body').getAttribute('data-opened'), id)
})

test('上边缘调高保留自适应宽度，下限 320，重建组件沿用高度，收起回到原输入条', async t => {
  const page = await open(t, [])
  const box = page.locator('#talk')
  const size = async () => (await box.boundingBox())!
  assert.deepEqual(await size(), { x: 30, y: 60, width: 480, height: 720 })
  const grip = page.getByRole('separator', { name: '调整对话高度' })
  const start = (await grip.boundingBox())!
  await page.mouse.move(start.x + start.width / 2, start.y + start.height / 2)
  await page.mouse.down()
  await page.mouse.move(310, 700)
  await page.mouse.up()
  assert.equal((await size()).height, 320)
  assert.equal((await size()).width, 480)
  await page.locator('#fold').click()
  assert.equal((await size()).height, 60)
  assert.equal((await size()).width, 560)
  await page.reload()
  await page.addStyleTag({ content: css })
  await page.addScriptTag({ content: script })
  await show(page, {})
  assert.equal((await size()).height, 320)
  await grip.press('Home')
  assert.equal((await size()).height, 720)
})

test('带搜索缺口的首段不并入前轮，已展开过程中的更新可以重复定位', async t => {
  const prefix = [row(6, 'human', '较早的问题'), row(7, 'core', '较早的结论', 'answer')]
  const tail = [{ ...row(60, 'core', '暂未读到起点的答复', 'answer'), previous_seq: 59 }, ...batch(20, 30)]
  const page = await open(t, [...prefix, ...tail])
  assert.equal(await page.getByRole('button', { name: '查看更早的消息' }).count(), 1)
  assert.equal(await page.locator('#msg-m60').count(), 1)
  await page.locator('#msg-m196 .process').click()
  const target = { route: { goal_id: '', message_id: 'm197' } }
  await show(page, target)
  await page.locator('#msg-m197.located').waitFor()
  await page.locator('#turn-m196 .updates').click()
  assert.equal(await page.locator('#msg-m197').count(), 0)
  await show(page, target)
  await page.locator('#msg-m197.located').waitFor()
})

test('群内交流从旧到新，不泄露编号，尾页更新替换已结束的工具动作', async t => {
  const feed = { goal_id: 'test', group_id: 'core' }
  const item = (id: string, kind: string, text: string, at: number) =>
    ({ id, kind, text, at, sender: 'co-1', recipient: 'en-1', task_id: 't' })
  const message = item('e1', 'request', '**请核对** EV-abcdef123456abcd', 1)
  const page = await open(t, [], { feed, activity: { entries: [message, item('e2', 'tool', '正在运行检查', 2)] } })
  const group = page.locator('#group')
  await group.getByText('正在运行检查').waitFor()
  assert.doesNotMatch(await group.innerText(), /EV-|\*\*/)
  await show(page, { feed, cursor: 2, activity: { entries: [message, item('e3', 'tool', '检查已完成', 3),
    item('e4', 'check', '已核实', 4), item('e5', 'result', '可交付', 5)] } })
  await group.getByText('已核实').waitFor()
  assert.match(await group.innerText(), /请核对[\s\S]*检查已完成[\s\S]*已核实[\s\S]*可交付/)
  assert.doesNotMatch(await group.innerText(), /正在运行检查/)
})

test('三行预览及十二行边界按渲染高度计算，内嵌 JSON 拆成字段，链接只作为文字', async t => {
  const lines = Array.from({ length: 12 }, (_, i) => '第 ' + i + ' 行')
  const answer = ['## 复核', '结论：{"evidence":"**已复测**","next_step":"按计划交付"}',
    '[核对](https://example.invalid/x.png)', '<iframe src=x></iframe>'].join('\n')
  const page = await open(t, [row(1, 'human', lines.join('\n')), row(2, 'core', answer, 'answer')],
    { body: lines.slice(0, 4).join('\n') })
  assert.equal(await page.locator('#msg-m1 .body-more').count(), 0)
  const preview = page.locator('#preview')
  await preview.getByRole('button', { name: '展开全文' }).click()
  assert.match(await preview.innerText(), /第 3 行/)
  const text = await page.locator('#msg-m2').innerText()
  assert.doesNotMatch(text, /\*\*|##|\{"|next_step|example\.invalid/)
  assert.match(text, /已复测[\s\S]*下一步[\s\S]*按计划交付/)
  assert.equal(await page.locator('#msgs iframe,#msgs img,#msgs a').count(), 0)
})

test('展开对话按窗口宽度取三成并贴合上下边界，最新轮自动跟随', async t => {
  const page = await open(t, batch(1, 80))
  for (const [width, height, expected] of [[1280, 800, 480], [1440, 900, 480], [1600, 1000, 480],
    [1920, 1080, 576], [2560, 1050, 720], [3840, 1080, 720]]) {
    await page.setViewportSize({ width, height })
    // 尺寸变化后，消息列表在 ResizeObserver 回调里跟到最底部。
    await page.waitForFunction(h => {
      const list = document.querySelector('#msgs')!
      return document.querySelector('#talk')?.clientHeight === h - 80 &&
        list.scrollHeight - list.scrollTop - list.clientHeight < 1
    }, height)
    const box = (await page.locator('#talk').boundingBox())!
    assert.equal(box.y, 60)
    assert.equal(box.width, expected)
    assert.ok(await page.locator('#msgs').evaluate(n => n.scrollWidth <= n.clientWidth))
    assert.ok(await page.locator('#msg-m323').evaluate(n =>
      n.getBoundingClientRect().bottom <= document.querySelector('.bar2')!.getBoundingClientRect().top))
  }
})

test('同一在途任务收到补充要求，前后两轮各自保留过程，实时进度随最新一轮', async t => {
  const shared = (seq: number, text: string) => ({ ...row(seq, 'human', text), task_id: 't0' })
  const entry = (seq: number, text: string) => ({ id: 'e' + seq, kind: 'message', at: at + seq * 60000,
    sender: 'co-1', recipient: 'en-1', text, task_id: 't0' })
  const page = await open(t, [shared(0, '请核对'), shared(3, '补充条件')], {
    handoffs: [{ task_id:'t0',sender:'co-1',recipient:'en-1',created_at:at+60000 },
      { task_id:'t0',sender:'co-1',recipient:'ve-1',created_at:at+240000 },
      { task_id:'t0',sender:'ve-1',recipient:'ch-1',created_at:at+270000 }],
    tasks: [task('执行中')], streams: [['t0', { text: 'private streaming commentary', member_id: 'en-1' }]],
    activity: { entries: [entry(1, '最初的委派'), entry(3,'同毫秒的工具回执'), entry(4, '补充后的交接')] },
  })
  await page.locator('#msg-m0 .process').click()
  await page.locator('#msg-m3 .process').click()
  await page.getByText('补充后的交接').last().waitFor()
  const first = await page.locator('#turn-m0').innerText()
  const second = await page.locator('#turn-m3').innerText()
  assert.match(first, /最初的委派/)
  assert.match(first, /2 名成员[\s\S]*工作了 3m · 已补充/)
  assert.doesNotMatch(first, /在做|执行中|中断本次|停止/)
  assert.match(second, /3 名成员[\s\S]*在做/)
  assert.doesNotMatch(first, /同毫秒的工具回执|补充后的交接|正在整理回复/)
  assert.match(second, /同毫秒的工具回执/)
  assert.doesNotMatch(second, /最初的委派/)
  assert.match(second, /补充后的交接[\s\S]*正在整理回复/)
  assert.doesNotMatch(first+second,/private streaming commentary/)
})

test('摘要选择首个可读字段，保留角色号和日期，去掉引用编号和悬空分隔符', () => {
  assert.equal(plainLine('{"event_id":"EV-11334455","conclusion":"**已核对**","evidence":["清单"]}'), '已核对')
  assert.equal(plainLine('## [检查结果](https://example.invalid/x) · ISS-b11e…'), '检查结果')
  assert.equal(plainLine('co-1 已复测 20261228 · 9cd42efe'), 'co-1 已复测 20261228')
  assert.equal(plainLine('### EV-deadbeef\n***请核对订单 123456789012***'), '请核对订单 123456789012')
})

test('从半轮开始的历史页补齐后，下面第一条完整轮次留在原位', async t => {
  const tail = batch(20, 30)
  const page = await open(t, tail.slice(2), { has_more: true, older: [...batch(1, 19), ...tail.slice(0, 2)] })
  const top = await page.locator('#msgs').evaluate(element => {
    element.scrollTop = 0
    return document.querySelector('#turn-m84')!.getBoundingClientRect().top
  })
  await page.locator('#turn-m4').waitFor()
  assert.ok(Math.abs((await page.locator('#turn-m84').boundingBox())!.y - top) < 2)
})

test('保留目标页签和全部入口的可读名称，过程只显示前三个角色图标', async t => {
  const goals = ['改进 e0', '审核账单', '项目复核', '还有其他'].map((name, i) => ({ id: 'g' + i, name, status: '推进中' }))
  const page = await open(t, batch(1, 1), { goals, handoffs: [
    { task_id: 't4', sender: 'co-1', recipient: 'en-1' }, { task_id: 't4', sender: 've-1', recipient: 'ch-1' },
  ], tasks: [task('已完成', 4)] })
  assert.equal(await page.locator('.process .turn-role').count(), 3)
  assert.match(await page.locator('.process').innerText(), /4 名成员/)
  assert.ok(await page.locator('#threads .thr').evaluateAll(nodes => nodes.every(n => n.scrollWidth <= n.clientWidth)))
})

test('夹在正文之间的结构化字段、换行和组合强调都不露出原文标记',async t=>{
  const text='请看 {"conclusion":"通过","evidence":["花括号 } 和引号 \\""]} 后再决定。\n### EV-deadbeef\n***再核对***\n材料\n{\n "next":"请提交",\n "event_id":"EV-1"\n}\n订单 123456789012'
  const page=await open(t,[row(1,'core',text)])
  const visible=await page.locator('.body-text').innerText()
  assert.doesNotMatch(visible,/conclusion|evidence|event_id|EV-|###|\*|"\s*:/)
  assert.match(visible,/请看[\s\S]+结论[\s\S]+通过[\s\S]+证据[\s\S]+花括号 } 和引号 "[\s\S]+后再决定[\s\S]+再核对[\s\S]+下一步[\s\S]+请提交[\s\S]+123456789012/)
  assert.equal(await page.locator('.body-text strong em').innerText(),'再核对')
  assert.match(await page.locator('.body-details').textContent()||'',/EV-1/)
})

test('搜索命中半轮后，在等待翻页时有增量流，补页仍能看到原回复且不跳动',async t=>{
  const tail=batch(20,30)
  const page=await open(t,tail.slice(2),{route:{message_id:'m82'},has_more:true,older:[...batch(1,19),...tail.slice(0,2)]})
  await page.locator('#msg-m82.located').waitFor()
  await page.evaluate(()=>{(window as any).hold=true})
  const top=(await page.locator('#turn-m84').boundingBox())!.y
  await page.getByText('查看更早的消息').click()
  await page.waitForFunction(()=>typeof (window as any).release==='function')
  await show(page,{streams:[['in-flight',{text:'校验进度'}]]})
  await page.evaluate(()=>(window as any).release())
  await page.locator('#turn-m4').waitFor()
  assert.ok(await page.locator('#msg-m82.located').isVisible())
  assert.ok(Math.abs((await page.locator('#turn-m84').boundingBox())!.y-top)<2)
})


test('同一任务换人后，早先的接手者与工作时段不被当前的成员覆盖',async t=>{
  const human=(n:number)=>({...row(n,'human','按清单第 '+n+' 项处理'),task_id:'t0'})
  const page=await open(t,[human(0),human(4)],{
    tasks:[{...task('执行中'),member_id:'ve-1',message_id:'m4'}],
    collaboration:{roster:[],groups:[],assignments:[],runs:[{task_id:'t0',member_id:'ve-1',created_at:at+251000},{task_id:'t0',member_id:'co-1',created_at:at+1000}]}
  })
  await page.locator('#msg-m0 .process').click()
  await page.locator('#msg-m4 .process').click()
  assert.match(await page.locator('#msg-m0 .rc').innerText(),/co-1 接手/)
  assert.doesNotMatch(await page.locator('#turn-m0').innerText(),/ve-1/)
  assert.match(await page.locator('#msg-m4 .rc').innerText(),/ve-1 接手/)
})

test('数组下标与代码示例照原文呈现，序列化的嵌套结果按字段呈现',async t=>{
  const text=['用 `items[0]` 读取第一行','```ts','const first = items[0]','```',
    JSON.stringify({evidence:JSON.stringify({observed:'复核通过',event_id:'EV-7788'})})].join('\n')
  const page=await open(t,[row(1,'core',text)])
  assert.deepEqual(await page.locator('.body-text code').allTextContents(),['items[0]','const first = items[0]'])
  const display=await page.locator('.body-text').innerText()
  assert.doesNotMatch(display,/observed|event_id|EV-/)
  assert.match(display,/证据[\s\S]*观察[\s\S]*复核通过/)
})

test('两个问题交替回复按原话和任务归轮，已回复的时间不受后续工作影响', async t => {
  const messages = [
    {...row(1, 'human', '问题甲'), task_id:'t1'},
    {...row(2, 'human', '问题乙'), task_id:'t2'},
    {...row(3, 'core', '甲初次答复', 'answer'), task_id:'t1', reply_to:'m1'},
    {...row(4, 'core', '乙的答复', 'answer'), task_id:'t2',reply_to:'m2'},
    {...row(5, 'core', '甲最新答复', 'answer'), task_id:'t1', reply_to:'m1'},
  ]
  const page = await open(t, messages, {tasks:[{...task('等待资源',1),work_remaining:2},
    {...task('已完成',2),work_mode:'question',work_remaining:0,can_require_work:1}]})
  const first = page.locator('.talk-turn').first(), second = page.locator('.talk-turn').last()
  assert.match(await first.innerText(), /用时 2m · 已回复 · 还在跟进[\s\S]*甲最新答复[\s\S]*甲初次答复/)
  assert.doesNotMatch(await first.innerText(), /乙的答复/)
  assert.match(await second.innerText(), /已回复[\s\S]*乙的答复/)
  assert.doesNotMatch(await second.innerText(), /甲初次答复|甲最新答复|还在跟进/)
  assert.equal(await first.getByRole('button',{name:'要动手处理'}).count(),0)
  await second.locator('#msg-m4').getByRole('button',{name:'要动手处理'}).click()
  assert.deepEqual(await page.evaluate(()=>(window as any).lastAction),{action:'require_work',id:'m4'})
})

test('页外原话按回复归轮，补页从真实消息开始，缺少归属的回复不算邻题已交付', async t=>{
  const a={...row(1,'human','第一份材料'),task_id:'t1'}
  const b={...row(2,'human','第二份材料'),task_id:'t2'}
  const patch={...row(30,'human','补载的中间问题'),task_id:'t30'}
  const messages=[
    {...row(51,'core','第二份结论','answer'),reply_to:b.id,task_id:b.task_id,question:b},
    {...row(52,'core','第一份结论','answer'),reply_to:a.id,task_id:a.task_id,question:a},
    {...row(53,'core','第一份新结论','answer'),task_id:a.task_id},
  ]
  const page=await open(t,messages,{has_more:true,older:[a,b,patch],tasks:[task('已完成',1),task('执行中',2)]})
  const first=page.locator('#turn-m1'),second=page.locator('#turn-m2')
  assert.match(await first.innerText(),/第一份材料[\s\S]*第一份新结论[\s\S]*第一份结论/)
  assert.doesNotMatch(await first.innerText(),/第二份/)
  assert.match(await second.innerText(),/第二份材料[\s\S]*第二份结论/)
  await page.getByRole('button',{name:'查看更早的消息'}).click()
  await page.locator('#msg-m30').waitFor()
  assert.equal(await page.locator('#msg-m1,#msg-m2').count(),2)
  assert.equal(await first.locator('#msg-m52').count(),1)
  await show(page,{messages:[row(60,'human','旧的提问'),row(61,'human','另一件事'),
    row(62,'core','来历不明的答复','answer'),{...row(63,'core','缺少原话','answer'),reply_to:'missing'}]})
  assert.doesNotMatch(await page.locator('#turn-m61').innerText(),/已回复|来历不明|缺少原话/)
  assert.equal(await page.locator('#msg-m62,#msg-m63').count(),2)
})

test('改口后明确的旧回复归原话，只有当前普通问答可以转成工作', async t=>{
  const human=(n:number)=>({...row(n,'human','修改条件'+n),task_id:'t1'})
  const answer=(n:number)=>({...row(n,'core','答复'+n,'answer'),task_id:'t1'})
  const latest={...task('已完成',1),message_id:'m3',work_mode:'question',can_require_work:1,work_remaining:0}
  const messages=[human(1),human(2),human(3),{...answer(4),reply_to:'m1'},answer(5),
    {...answer(6),reply_to:'m2'},{...answer(7),reply_to:'m3',overturned_by:'m8'},
    {...answer(9),reply_to:'m3',correction_event:'更正'},{...answer(10),reply_to:'m3'}]
  const page=await open(t,messages,{tasks:[latest]})
  assert.equal(await page.locator('#turn-m1 #msg-m4,#turn-m2 #msg-m6,#turn-m3 #msg-m5').count(),3)
  const button=page.getByRole('button',{name:'要动手处理'})
  assert.equal(await button.count(),1)
  assert.equal(await page.locator('#msg-m10').getByRole('button',{name:'要动手处理'}).count(),1)
  for(const patch of [{status:'已取消'},{status:'已终止'},{can_require_work:0},{work_mode:'material'}]){
    await show(page,{tasks:[{...latest,...patch}]})
    assert.equal(await button.count(),0)
  }
  await show(page,{tasks:[{...latest,status:'执行中',work_remaining:0}]})
  assert.doesNotMatch(await page.locator('#turn-m3').innerText(),/还在跟进/)
})

test('手机按原话显示答复和清单进度，隐藏旧思路并用回复号提交动手请求', async t=>{
  const a={...row(1,'human','页外问题'),task_id:'t1'}
  const b={...row(2,'human','最新问题'),task_id:'t2'}
  const tasks=[{...task('等待资源',1),work_remaining:1},
    {...task('已完成',2),work_remaining:0,work_mode:'question',can_require_work:1}]
  const messages=[b,{...row(3,'core','原来的结论','answer'),task_id:'t1',reply_to:a.id,question:a},
    ...['update','progress','reasoning','thinking'].map((kind,i)=>({...row(4+i,'core','private '+kind,kind),task_id:'t2'})),
    {...row(8,'core','现在的结论','answer'),task_id:'t2',reply_to:b.id}]
  const page=await open(t,messages,{phone:true,tasks})
  await page.setViewportSize({width:390,height:860})
  await page.locator('[data-round=m1] .round').click()
  assert.match(await page.locator('[data-round=m1]').innerText(),/已回复 · 还在跟进[\s\S]*原来的结论/)
  await page.locator('[data-round=m2] .proc').click()
  assert.match(await page.locator('[data-round=m2]').innerText(),/更新进展[\s\S]*现在的结论/)
  assert.doesNotMatch(await page.locator('.feed').innerText(),/private|思路/)
  await page.route('**/api/control',r=>r.fulfill({json:{}}))
  const request=page.waitForRequest('**/api/control')
  await page.getByRole('button',{name:'要动手处理'}).click()
  const sent=await request
  const {request_id,...body}=sent.postDataJSON()
  assert.ok(request_id)
  assert.deepEqual(body,{id:'m8',action:'require_work'})
  assert.equal(sent.method(),'POST')
})

async function checklistHost(t:TestContext){
  const temp=realpathSync(mkdtempSync(join(tmpdir(),'e0-click-')))
  const root=join(temp,'state'),host=join(temp,'e0d'),fixtures=resolve('../e0d/tests/fixtures')
  copyFileSync(resolve('../e0d/target/debug/e0d'),host)
  const code=readFileSync(host)
  assert(code.includes('E0_CODEX_BIN')&&code.includes('E0_CLAUDE_BRIDGE'),'需要替身调试程序')
  const calls=join(temp,'calls')
  const env={HOME:temp,PATH:dirname(process.execPath)+':/usr/bin:/bin',CODEX_HOME:join(temp,'account'),
    E0_CODEX_BIN:join(fixtures,'codex.cjs'),E0_CLAUDE_BRIDGE:join(fixtures,'claude.cjs'),
    E0_FIXTURE_MODULE:resolve('tests/fixtures/observer.cjs'),E0_FIXTURE_LOG:calls}
  const service=new Service(root,host)
  const child=spawn(host,['serve','--data',root],{env,cwd:temp,stdio:'ignore'})
  const exit=once(child,'exit')
  t.after(async()=>{
    try {
      if(child.exitCode===null&&child.signalCode===null){
        await service.request('shutdown').catch(()=>child.kill())
        await exit
      }
    } finally {
      service.close()
      rmSync(temp,{recursive:true,force:true})
    }
  })
  for(let i=0;i<200;i++){
    assert.equal(child.exitCode,null,'隔离后台未能启动')
    if(await service.request('status').then(()=>true,()=>false))break
    await delay(40)
  }
  const send=(text:string,goal_id='')=>service.request<{task_id:string}>('message.send',{request_id:text,goal_id,text,media:[]})
  async function completed(id:string,mode:string,goal_id=''){
    let last:Task|undefined
    for(let i=0;i<400;i++){
      const view=await service.request<View>('view.read',{goal_id})
      last=view.tasks.find(t=>t.id===id)
      if(last?.work_mode===mode&&last.status==='已完成')return view
      if(last&&['确认失败','结果未知','已取消'].includes(last.status))break
      await delay(50)
    }
    assert.fail('未完成'+mode+'，'+last?.status+'，'+last?.progress)
  }
  const inputs=()=>readFileSync(calls,'utf8').trim().split('\n').map(l=>JSON.parse(l))
    .filter(c=>c.method==='turn/start').map(c=>c.params.input[0].text.split('\n本次输入\n').at(-1) as string)
  return {service,send,completed,inputs}
}

test('桌面从问答转为实际宿主清单，重复请求只派一次并在回收后结束',{timeout:60000},async t=>{
  const {service,send,completed,inputs}=await checklistHost(t)
  const origin=await send('替我核对资料')
  const before=await completed(origin.task_id,'question')
  await service.request('work.control',{request_id:'设置称呼',action:'profile',id:'human',name:'清禾'})
  const page=await open(t,before.messages,{tasks:before.tasks})
  await page.exposeFunction('controlHost',async(action:object)=>{
    for(const request_id of ['甲','乙'])await service.request('work.control',{...action,request_id})
  })
  await page.getByRole('button',{name:'要动手处理'}).click()
  await page.evaluate(()=>(window as any).controlled)
  const after=await completed(origin.task_id,'material')
  await show(page,{messages:after.messages,tasks:after.tasks})
  assert.equal(await page.getByRole('button',{name:'要动手处理'}).count(),0)
  assert.match(await page.locator('.talk-turn').innerText(),/研究者独立答复[\s\S]*处理完成/)
  const list=await service.request<{groups:{done:number;total:number}[]}>('view.read',{kind:'checklist',task_id:origin.task_id})
  assert.equal(list.groups.length,4)
  assert.ok(list.groups.every(g=>g.total>0&&g.done===g.total))
  const turns=inputs()
  const plans=turns.filter(text=>text.includes('指定这件事要动手处理'))
  assert.equal(plans.length,1)
  assert.match(plans[0],/^清禾指定这件事要动手处理。/)
  assert.equal(turns.filter(text=>text.startsWith('接手所委派')).length,1)
})

test('离线工作群按两个清单项依次接手，各自只唤醒一次，建项原话不能再转派',{timeout:60000},async t=>{
  const {service,send,completed,inputs}=await checklistHost(t)
  const init=await send('整理一批长期材料')
  const first=await completed(init.task_id,'question')
  assert.equal(first.tasks.find(t=>t.id===init.task_id)!.can_require_work,0)
  const answer=first.messages.find(m=>m.task_id===init.task_id&&m.kind==='answer')!
  await assert.rejects(service.request('work.control',{request_id:'拒绝重复转派',action:'require_work',id:answer.id}))
  const goal=first.goals.find(g=>g.name==='材料核对')!.id
  const job=await send('分别核对记录和原始凭证',goal)
  const done=await completed(job.task_id,'material',goal)
  assert.equal(done.messages.filter(m=>m.task_id===job.task_id&&m.kind==='answer').length,1)
  const turns=inputs()
  assert.equal(turns.filter(text=>text.startsWith('核对委派 ')).length,2)
  assert.equal(turns.filter(text=>text.startsWith('核对返回的成果')).length,2)
})

test('手机和桌面的时长使用相邻的 s、m、h 单位',()=>{
  assert.deepEqual([0,800,20000,840000,220000,6480000,3600000].map(elapsed),['0s','<1s','20s','14m','3m40s','1h48m','1h'])
})
