import { before, after, test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { chromium, type Browser, type Page } from 'playwright-core'
import type { Annotation, BoardPost, CoreNavigate, EdgeMessage, MonitorEvent, MonitorHead, MonitorQuery, MonitorTask,
  MonitorUpdate, Network, Note } from '../src/monitor-api'

let browser: Browser
before(async () => {
  const mac = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  const executablePath = process.env.CHROME_PATH || (existsSync(mac) ? mac : undefined)
  browser = await chromium.launch({ executablePath, headless: true, args: ['--enable-unsafe-swiftshader'] })
})
after(async () => browser?.close())

async function open(t: TestContext, viewport = { width: 1440, height: 900 }) {
  const page = await browser.newPage({ viewport })
  const errors: string[] = []
  page.on('pageerror', err => errors.push(err.message))
  page.setDefaultTimeout(4500)
  t.after(async () => { await page.close(); assert.deepEqual(errors, []) })
  return page
}
const url = new URL('../dist/index.html', import.meta.url).href
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true })
const at = Date.now() - 240_000
const project = 'project-test'
const task: MonitorTask = {
  id: 't-isolated', project_id: project, title: '核对投影记录与实际回执的对应关系'.repeat(12),
  group_id: 'core', member_id: 'co-1', parent_id: '', flow_id: 'flow-test', status: '已完成', created_at: at,
  updated_at: at + 180_000, rev: 1, goal_rev: 1, source: 'message', action_count: 1, receipt_count: 1,
}
const events: MonitorEvent[] = Array.from({ length: 180 }, (_, index) => {
  const seq = index + 1
  const receipt = seq === 128
  return {
    seq, id: 'event-' + seq, at: at + seq * 1000, kind: receipt ? 'receipt' : seq === 1 ? 'message.received' : 'plan.submitted',
    project_id: project, task_id: task.id, flow_id: task.flow_id, group_id: 'core', member_id: seq === 1 ? 'human' : 'co-1',
    action_id: receipt ? 'run-test' : '', attempt_id: 'at-test', hash: 'hash-' + seq, corrects: '', cause: '',
    title: receipt ? '运行命令' : '计划 ' + seq, source: receipt ? '操作回执' : '宿主消息', category: '计划',
    status: receipt ? '确认成功' : '已完成',
  }
})
const original = '<script>throw Error()</script>' + '长原文'.repeat(250)
const other = 'g-branch-012345678901234567'
const thread: BoardPost = { id:'post-1', project_id:project, group_id:other, member_id:other + '-co-2', kind:'待接手的工作',
  text:'请复核隔离记录', status:'待接手', audience:[other], public_task_id:task.id, at }
const posts: BoardPost[] = [thread, { ...thread, id:'post-2', status:'已接手', text:'检查读取记录' },
  { ...thread, id:'post-3', status:'有结果', text:'结果待核对' },
  { ...thread, id:'post-4', status:'已验证', text:'已核对原始证据' },
  { ...thread, id:'post-5', kind:'发现', text:'发现消息边界', status:undefined, audience:[] }]
async function start(t: TestContext, multi = false) {
  const page = await open(t)
  const calls: MonitorQuery[] = []
  const core: CoreNavigate[] = []
  const notes: Note[] = []
  const head: MonitorHead = { dataset: 'isolated', cursor: 180, synced_at: Date.now(), backlog: 0, note_cursor: 0, gaps: [] }
  const network: Network = {
    projects: [{ id: project, name: '验收组', status: '推进中', group_count: 0, member_count: 0, active_count: 0 }],
    groups: [{ id: 'core', name: '核心群', project_id: '', project_ids: [project], member_count: 7, task_count: 6, status: '协作中',
      members: [{ id: 'co-1', name: '协调者', role: 'co', status: '可接手' }] }],
    edges: [{ source: 'human', target: 'core', count: 3 }], task_count: 6,
  }
  const edgeRows: EdgeMessage[] = [
    { id:'reply', seq:3, at:at + 20, project_id:project, source:other, target:'core', kind:'直接消息',
      text:'已回复原文', task_id:task.id, reply_to:'first' },
    { id:'notice', seq:2, at:at + 10, project_id:project, source:other, target:'core', kind:'消息板',
      text:thread.text, task_id:task.id, post_id:thread.id },
    { id:'first', seq:1, at, project_id:project, source:'core', target:other, kind:'直接消息',
      text:'原消息', event_id:'event-2' },
  ]
  if (multi) {
    Object.assign(network.projects[0], { group_count: 1, member_count: 3, active_count: 1 })
    network.groups[0].roles = ['co','re','en','ve','ch']
    network.groups.push(
      { id:other, project_id:project, name:'记录回放群', roles:['co','ve','ch'], member_count:3, task_count:2,
        status:'协作中', members:[
          { id:other+'-co-2', name:'协调者', role:'co', status:'工作中' },
          { id:other+'-ve-2', name:'验证者', role:'ve', status:'等待新证据' },
          { id:other+'-ch-5', name:'检查者', role:'ch', status:'已暂停', target:other+'-co-2' },
        ] },
      { id:'retired', project_id:project, name:'已交接的群', member_count:0, task_count:1, status:'已解散', merged_into:other },
    )
    network.edges.push({ source:'core', target:other, count:edgeRows.length })
  }
  const update = async (detail: MonitorUpdate) => page.evaluate(payload =>
    window.dispatchEvent(new CustomEvent('monitor-update', { detail: payload })), detail)
  await page.exposeFunction('toCore', (to: CoreNavigate) => { core.push(to) })
  await page.exposeFunction('annotate', (body: Annotation) => {
    const note = { ...body, author: '我', at: Date.now(), id: 'note-' + notes.length }
    notes.push(note)
    return note
  })
  await page.exposeFunction('query', (q: MonitorQuery) => {
    calls.push(q)
    switch (q.kind) {
      case 'group': return { ...head, group:network.groups.find(g => g.id === q.group_id),
        workspace:'/private/tmp/隔离测试', events:['创建新群','委派复核任务','移交任务','解散旧群'].map((title,i) =>
          ({ ...events[i], title, category:'组织' })) }
      case 'edge': {
        const rows = edgeRows.filter(m => !q.before || m.seq < q.before)
        return { ...head, messages:rows.slice(0,2), total:edgeRows.length, has_more:rows.length > 2 }
      }
      case 'board': {
        const post = q.post_id === 'corrected' ? { ...thread, id:'corrected', text:original, corrects:thread.id }
          : posts.find(p => p.id === q.post_id)
        const action = { group_id:other, member_id:other+'-en-1', id:'action', at, task_id:task.id, event_id:'event-4' }
        return { ...head, posts:multi ? posts.filter(p => q.project_id === p.project_id && (!q.query || p.text.includes(q.query))) : [],
          total:multi ? 5 : 0, has_more:false, post,
          replies:post?.id === 'corrected' ? [thread] : post ? [{ ...post, id:'corrected', text:original, corrects:post.id }] : [],
          claims:[{ ...action, status:'已接手' }], reads:[{ ...action, status:'已读取', post_id:thread.id }],
          verifications:[{ ...action, status:'已验证', references:['receipt-4'] }] }
      }
      case 'network': return { ...head, ...network, groups: q.to ?
        network.groups.map(g => ({ ...g, status: '未知', task_count: 1 })) : network.groups }
      case 'notices': return { ...head, notices: [
        { message_id: 'notice', project_id: project, text: '待处理的提醒', kind: 'reminder', created_at: at },
      ] }
      case 'tasks': return { ...head, tasks: [task], total: 1, has_more: false, children: [], artifacts: [],
        attempts: [{ id: 'at-test', member_id: task.member_id, created_at: at + 100, completed_at: at + 155_000,
          state: 'complete', provider: 'codex' }] }
      case 'events': {
        const rows = events.filter(e => (!q.before || e.seq < q.before) && (!q.communication || e.member_id === 'human') &&
          (!q.category || e.category === q.category) && (!q.query || e.id === q.query)).reverse()
        const shown = rows.slice(0, q.limit)
        return { ...head, events: shown, total: rows.length, has_more: shown.length < rows.length, annotations: notes }
      }
      case 'detail': {
        const event = events.find(e => e.id === q.event_id)!
        return { ...head, event, raw: { id: event.id, data: { item: { command: original, type: 'command' } } },
          related: [event], annotations: notes, independent_hash: event.hash }
      }
      case 'verify': return { ...head, matched: 180, different: 0, missing: 0, unverified: 0, checked_at: Date.now() }
    }
  })
  await page.addInitScript({ content: `
    function listen(name, handler) {
      const on = e => handler(e.detail)
      window.addEventListener(name, on)
      return () => window.removeEventListener(name, on)
    }
    window.monitor = { query: async q => Object.freeze(await query(q)), annotate, toCore,
      subscribe: (scope, handler) => listen('monitor-update', handler),
      onNavigate: handler => listen('nav', handler) }
  ` })
  await page.goto(url)
  const canvas = page.locator('canvas[data-network][data-ready=true]')
  await canvas.waitFor()
  return { page, core, notes, calls, update, head, network, canvas, edgeRows }
}

test('单一核心群用 WebGL2 展示，命中成员和真实通信，缩放后可复位', async t => {
  const { page, canvas, calls } = await start(t)
  assert.equal(await page.evaluate(() => [window.e0, window.discussion].every(x => !x)), true)
  assert.deepEqual(await canvas.evaluate(n => [(n as HTMLCanvasElement).getContext('webgl2') != null,
    n.getAttribute('data-nodes'), n.getAttribute('data-edges')]), [true, '2', '1'])
  assert.equal(await page.locator('.network-label').count(), 1)
  const box = (await canvas.boundingBox())!
  assert.equal(Math.round(box.width), 774)
  assert.equal(Math.round((await page.locator('.gnet').boundingBox())!.height), 559)
  assert.equal(Math.round(box.height), 558)
  const x = box.x + box.width / 2
  // 拖回起点后松开仍是平移，不能当成节点点击并跳页。
  const y = box.y + box.height * .56
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move(x + 54, y + 18, { steps: 3 })
  await page.mouse.move(x, y, { steps: 3 })
  await page.mouse.up()
  assert.equal(await page.locator('.team-dialog, .o2').count(), 0)
  assert.ok(await canvas.isVisible())
  await page.mouse.click(x, box.y + box.height * .56)
  await page.locator('.team-dialog .net-members').waitFor()
  assert.match(await page.locator('.net-members').innerText(), /协调者/)
  await page.keyboard.press('Escape')
  await page.mouse.click(x, box.y + box.height * .4)
  await page.locator('.team-dialog .result-row').waitFor()
  assert.ok(calls.some(q => q.kind === 'events' && q.communication))
  await page.keyboard.press('Escape')
  const before = (await page.locator('.pf').boundingBox())!
  await button(page, '放大').click()
  assert.ok((await page.locator('.pf').boundingBox())!.width > before.width)
  await button(page, '还原视图').click()
  assert.equal((await page.locator('.pf').boundingBox())!.width, before.width)
})

test('监控断开保留上一帧，恢复按游标补读，铃铛和去沟通只跳转工作区', async t => {
  const { page, update, network, head, calls, core, canvas } = await start(t)
  await update({ disconnected_since: Date.now() - 10_500 })
  await page.locator('.mon.off').waitFor()
  assert.equal(await page.locator('.stale').count(), 2)
  assert.ok(await canvas.isVisible())
  assert.match(await page.locator('.network-label').innerText(), /6 项任务/)
  await button(page,'去沟通').click()
  assert.deepEqual(core, [{ project_id: '' }])
  network.groups[0].task_count++
  head.cursor++
  await update(head)
  await page.locator('.mon.off').waitFor({ state: 'hidden' })
  await page.locator('.network-label').filter({ hasText: '7 项任务' }).waitFor()
  assert.ok(calls.some(q => q.kind === 'network' && q.after === 180))
  head.cursor++
  network.groups[0].task_count++
  await update(head)
  await page.locator('.network-label').filter({ hasText: '8 项任务' }).waitFor()
  assert.equal(await page.getByRole('alert').count(), 0)
  await button(page,'通知').click()
  await page.getByText('待处理的提醒').click()
  assert.deepEqual(core.at(-1), { project_id: project, message_id: 'notice' })
})

test('按时间查看会筛选群、消息和任务，无法还原的活动状态显示未知', async t => {
  const { page, calls, canvas } = await start(t)
  await button(page, '筛选时间').click()
  const startAt = Date.now() - 600_000
  const local = new Date(startAt - new Date(startAt).getTimezoneOffset() * 60_000).toISOString().slice(0,16)
  await page.locator('input[type=datetime-local]').first().fill(local)
  await button(page,'确定').click()
  await page.locator('.network-label').filter({ hasText: '1 项任务' }).waitFor()
  assert.match(await page.locator('.ph .meta').innerText(), /协作中 未知/)
  const box = (await canvas.boundingBox())!
  await page.mouse.click(box.x + box.width / 2, box.y + box.height * .56)
  await page.locator('.team-dialog .result-row').waitFor()
  assert.ok(calls.some(q => q.kind === 'tasks' && q.group_id === 'core' && q.from && q.to))
  await page.keyboard.press('Escape')
  await page.mouse.click(box.x + box.width / 2, box.y + box.height * .4)
  await page.locator('.team-dialog .result-row').waitFor()
  assert.ok(calls.some(q => q.kind === 'events' && q.communication && q.from && q.to))
})

async function taskDetail(page: Page) {
  await button(page,'任务').click()
  await page.locator('.task-picker-row').click()
  await page.locator('.rcpt pre').waitFor()
}

test('长标题、长原文和长列表保留选中行，讨论只转交引用号，标注只发到监控侧', async t => {
  const { page, core, notes, calls } = await start(t)
  await taskDetail(page)
  await page.locator('.ev.sel').waitFor()
  assert.equal(await page.locator('.ev.sel').innerText().then(s => s.includes('运行命令')), true)
  assert.ok(await page.locator('.evl').evaluate(n => n.scrollTop > 0))
  const title = (await page.locator('h1').boundingBox())!
  const actions = (await page.locator('.ph-a').boundingBox())!
  assert.ok(title.x + title.width <= actions.x && title.y <= actions.y + actions.height)
  assert.ok(await page.locator('.rcpt pre').evaluate(n => n.scrollHeight > n.clientHeight))
  await button(page,'与核心团队讨论').click()
  assert.deepEqual(core, [{ project_id: project, references: [task.id, 'run-test'], discuss: true }])
  await page.locator('.ph-a').getByText('变更日志').click()
  await page.locator('.raw .k').first().waitFor()
  await page.locator('.lgt tbody tr').nth(119).waitFor()
  assert.equal(await page.locator('pre script').count(), 0)
  assert.ok(await page.locator('.raw').evaluate(n => n.scrollHeight > n.clientHeight))
  assert.ok(await page.locator('.log-scroll').evaluate(n => n.scrollTop > 0))
  assert.equal(await page.locator('.lgt tr.sel .n').innerText(), '128')
  assert.equal(await page.locator('.objl button').count(), 4)
  await page.getByText('与独立留存副本一致').waitFor()
  await button(page,'重新核对').click()
  await page.getByLabel('监控标注').fill('复核确认')
  await button(page,'追加到监控侧').click()
  await page.locator('.lgt .note').waitFor()
  assert.equal(notes[0].event_id, 'event-128')
  await button(page,'更正').click()
  await page.getByLabel('监控标注').fill('补充原因')
  await button(page,'追加到监控侧').click()
  await page.locator('.lgt .note').nth(1).waitFor()
  assert.deepEqual(notes.map(n => n.kind), ['note','correction'])
  assert.ok(calls.filter(c => c.kind === 'verify').length >= 2)
  assert.ok(calls.every(c => !JSON.stringify(c).includes('补充原因')))
  await page.locator('.objl button').last().click()
  await page.locator('h1').filter({ hasText: 'run-test' }).waitFor()
  assert.ok(calls.some(q => q.object_type === 'action' && q.attempt_id === 'at-test'))
})

test('从搜索定位较早事件，窄窗在任务、日志和网络之间切换', async t => {
  const { page } = await start(t)
  await page.setViewportSize({ width: 720, height: 540 })
  await button(page,'搜索对象、ID 或消息').click()
  await page.getByLabel('搜索内容').fill('event-15')
  await page.locator('.result-row').filter({ hasText: 'event-15' }).click()
  await page.locator('.ev.sel').filter({ hasText: '计划 15' }).waitFor()
  await page.locator('.evl .cv-fold').click()
  await page.locator('.ev').nth(179).waitFor()
  assert.equal(await page.locator('.ev.sel').count(), 1)
  await page.locator('.ph-a').getByText('变更日志').click()
  await page.locator('.lgt tr.sel .n').filter({ hasText: '15' }).waitFor()
  await page.getByLabel('监控标注').fill('核对')
  await button(page,'追加到监控侧').click()
  await page.locator('.lgt .note').waitFor()
  await button(page,'协作网络').click()
  await page.locator('canvas[data-ready=true]').waitFor()
  assert.ok(await page.locator('.app-m').evaluate(n => n.scrollWidth <= n.clientWidth))
})

test('F1 独立工作视图发送重试复用同号，转到沟通保留未发草稿', async t => {
  const page = await open(t, { width: 504, height: 308 })
  const sent: { request_id: string; text: string; references: string[] }[] = []
  const drafts: { text: string; references: string[] }[] = []
  await page.exposeFunction('send', (body: typeof sent[number]) => {
    sent.push(body)
    if (sent.length === 1) throw new Error('发送失败')
    return { message_id: 'message', task_id: 'task' }
  })
  await page.exposeFunction('transfer', (body: typeof drafts[number]) => { drafts.push(body) })
  await page.addInitScript({ content: `
    window.discussion = { init: () => Promise.resolve({ project_id:'project',references:['task','receipt'] }),
      send, continue: transfer, close: async () => document.body.dataset.closed = 'yes' }
  ` })
  await page.goto(url)
  await page.locator('.pop-ref .id').nth(1).waitFor()
  assert.equal(await page.evaluate(() => !window.monitor && !window.e0), true)
  const rect = (await page.locator('.f1p').boundingBox())!
  assert.deepEqual([rect.x, rect.y, rect.width], [32, 32, 440])
  const input = page.getByLabel('讨论内容')
  await input.fill('核对这条回执')
  await input.press('Enter')
  await page.getByRole('alert').waitFor()
  assert.equal(await input.inputValue(), '核对这条回执')
  await button(page,'发送').click()
  await page.locator('body[data-closed=yes]').waitFor()
  assert.equal(sent.length, 2)
  assert.deepEqual(sent[0], sent[1])
  assert.deepEqual(sent[0].references, ['task','receipt'])
  await page.reload()
  await button(page,'移除引用').click()
  await input.fill('继续复核')
  await button(page,'在工作与沟通中继续').click()
  assert.deepEqual(drafts, [{ text: '继续复核', references: [] }])
  assert.equal(sent.length, 2)
})

test('多群只画实际通信，保留解散身份，组织时间线与成员跟进分开展示', async t => {
  const { page, calls, core } = await start(t, true)
  await page.locator('.pf button').click()
  await page.locator('.gx-m .st.p').waitFor()
  assert.equal(await page.locator('.gn.core').count(), 1)
  assert.equal(await page.locator('.gn.end').count(), 1)
  assert.match(await page.locator('.gx-m').innerText(), /→ co-2/)
  assert.deepEqual(await page.locator('.gx-m b').allTextContents(), ['co-2','ve-2','ch-5'])
  assert.equal(await page.locator('.gx-m b').last().getAttribute('title'), other+'-ch-5')
  assert.equal(await page.locator('.gx-m small').getAttribute('title'), other+'-co-2')
  assert.ok(await page.locator('.gx-m li :is(b,small,.st)').evaluateAll(items =>
    items.every(el => el.scrollWidth <= el.clientWidth)))
  assert.match(await page.locator('.ph .meta').innerText(), /3 个群 · 当前 2 · 已结束 1/)
  assert.equal(await page.locator('button.elab').count(), 2)
  assert.equal(await page.locator('.org-events button').count(), 4)
  assert.equal(await page.locator('.net canvas').evaluate(el => !!(el as HTMLCanvasElement).getContext('webgl2')), true)
  await page.getByText('工作环境').click()
  await page.getByText('/private/tmp/隔离测试').waitFor()
  await page.locator('.eml .lnk').filter({ hasText:'回复' }).click()
  await page.locator('.eml .highlight').filter({ hasText:'原消息' }).waitFor()
  assert.equal(await page.locator('.drw-f button[title]').count(), 0, '原消息没有任务，不借用其他消息的任务')
  assert.ok(calls.some(q => q.kind === 'edge' && q.before === 2 && q.source === 'core' &&
    q.target === other && q.project_id === project))
  await page.locator('.edge-message').filter({ hasText:'已回复原文' }).click()
  await button(page, '与核心团队讨论').click()
  assert.deepEqual(core, [{ project_id: project, discuss:true, references:['reply'] }])
  await button(page,'关闭连线').click()
  await page.locator('.gn.core').click()
  await page.locator('.gx[data-group=core]').waitFor()
  await page.locator('.elab[data-source=core]').click()
  await page.getByText('已回复原文').waitFor()
  await page.locator('.eml .lnk').filter({ hasText:'帖子' }).click()
  await page.locator('.post-detail').getByText(thread.text).waitFor()
})

test('连线上的消息板回复按帖子编号打开原帖和更正，讨论引用当前查看的帖子', async t => {
  const { page, edgeRows, calls, core } = await start(t, true)
  Object.assign(edgeRows[1], { kind:'回复', reply_to:thread.id, post_id:'corrected', text:original })
  await button(page, '群与连线').click()
  await page.locator('#edge-notice .lnk').filter({ hasText:'回复' }).click()
  const detail = page.locator('.post-detail')
  await detail.getByText(thread.text).waitFor()
  assert.ok(!calls.some(q => q.kind === 'edge' && q.before), '帖子不在群间消息分页里查找')
  assert.ok(calls.some(q => q.kind === 'board' && q.post_id === thread.id && q.project_id === project))
  await detail.getByRole('button', { name:'corrected', exact:true }).click()
  await detail.locator('.post-message').first().getByText(original).waitFor()
  await button(page, '与核心团队讨论').click()
  assert.deepEqual(core, [{ project_id:project, discuss:true, references:['corrected'] }])
  await detail.locator('.tabs button').filter({ hasText:'读取' }).click()
  await detail.getByRole('button', { name:thread.id, exact:true }).click()
  await detail.locator('.post-message').first().getByText(thread.text).waitFor()
})

test('直接消息的原件不在范围内时保留选中项，补读后遇到新消息不丢掉已有行', async t => {
  const { page, edgeRows, head, update, core } = await start(t, true)
  edgeRows[0].reply_to = 'missing'
  await button(page, '群与连线').click()
  await page.locator('#edge-reply .edge-message').click()
  await page.locator('#edge-reply .lnk').click()
  await page.getByRole('alert').filter({ hasText:'当前范围内找不到原消息' }).waitFor()
  await button(page,'关闭提示').click()
  edgeRows.unshift({ ...edgeRows[1], id:'later', seq:4, text:'稍后到达' })
  head.cursor++
  await update(head)
  await page.locator('#edge-later').waitFor()
  assert.deepEqual(await page.locator('.eml li[id]').evaluateAll(els => els.map(el => el.id)),
    ['edge-first','edge-notice','edge-reply','edge-later'])
  await button(page, '与核心团队讨论').click()
  assert.deepEqual(core, [{ project_id:project, discuss:true, references:['reply'] }])
})

test('多个项目时由人类从全部项目或总对话选择群与连线、消息板的项目', async t => {
  const { page, calls, network, head, update } = await start(t, true)
  network.projects.push({ ...network.projects[0], id:'another', name:'另一项目' })
  head.cursor++
  await update(head)
  await page.locator('.pf button').nth(1).waitFor()
  await button(page,'群与连线').click()
  const picker = page.getByRole('dialog')
  await picker.getByText('验收组', { exact:true }).click()
  await page.locator('.o2 .gx').waitFor()
  assert.ok(calls.some(q => q.kind === 'group' && q.project_id === project))
  await page.locator('.tb .prj').click()
  await picker.getByText('总对话', { exact:true }).click()
  await page.locator('.tb .prj').getByText('总对话').waitFor()
  await button(page,'消息板').click()
  await picker.getByText('验收组', { exact:true }).click()
  await page.locator('.board-card').first().waitFor()
  assert.ok(calls.filter(q => q.kind === 'board' || q.kind === 'group').every(q => q.project_id === project))
})

test('消息板四栏、原文、更正与读取回执只读，定向正文不转交给核心群', async t => {
  const { page, notes, calls, core } = await start(t,true)
  await button(page,'消息板').click()
  await page.locator('.board-card').nth(3).waitFor()
  assert.deepEqual(await page.locator('.board-stages section').evaluateAll(rows =>
    rows.map(row => row.getAttribute('data-stage'))), ['待接手','已接手','有结果','已验证'])
  await page.locator('[data-post=post-4]').click()
  const drawer = page.locator('.post-detail')
  await drawer.getByText('已核对原始证据').waitFor()
  assert.ok(await drawer.getByText('指定群').count())
  assert.equal(await drawer.locator('.post-message').count(), 2)
  assert.equal(await drawer.locator('.post-message .member-id').first().innerText(), 'co-2')
  assert.equal(await drawer.locator('script').count(), 0)
  for (const [tab,state] of [['接手','已接手'],['读取','已读取'],['验证','已验证']]) {
    await drawer.locator('.tabs button').filter({ hasText:tab }).click()
    await drawer.locator('.post-actions').getByText(state).waitFor()
    const member = drawer.locator('.post-actions .member-id')
    assert.equal(await member.innerText(),'en-1')
    assert.equal(await member.getAttribute('title'),other+'-en-1')
    assert.ok(await member.evaluate(el => el.scrollWidth <= el.clientWidth))
  }
  await drawer.getByText('receipt-4').waitFor()
  await button(page,'与核心团队讨论').click()
  assert.deepEqual(core, [{ project_id:project, discuss:true, references:['post-4'] }])
  assert.deepEqual(notes, [])
  assert.ok(calls.filter(q => q.kind === 'board').every(q => q.project_id === project))
  await button(page,'关闭帖子').click()
  await page.getByLabel('搜索帖子').fill('边界')
  await page.getByText('发现消息边界').waitFor()
  await page.locator('.board-card').click()
  await drawer.getByText('全项目').waitFor()
})

test('小窗口可查看群列表和消息，空消息板不渲染帖子', async t => {
  const { page } = await start(t)
  await page.setViewportSize({ width:720, height:540 })
  await button(page,'群与连线').click()
  await page.locator('.elab').first().click()
  await button(page,'关闭连线').click()
  await button(page,'列表').click()
  await page.locator('.group-list .gn.core').click()
  await page.locator('.gx-t .id').first().click()
  await page.locator('.rcpt').waitFor()
  await button(page,'消息板').click()
  await page.getByText('暂无帖子').waitFor()
  assert.equal(await page.locator('.board-card').count(), 0)
  assert.ok(await page.locator('.app-m').evaluate(n => n.scrollWidth <= n.clientWidth))
})

test('放大项目后选中的通信绕开中间群卡，图形上下文丢失仍能读消息', async t => {
  const { page, head, network, update } = await start(t,true)
  for (let i=2; i<=6; i++) {
    network.groups.push({ ...network.groups[1], name:'工作群 ' + i, id:'stage-' + i })
    network.edges.push({ source:i%2 ? 'core' : other, target:'stage-' + i, count:i * 12 })
  }
  head.cursor++
  await update(head)
  await page.locator('canvas[data-nodes="9"]').waitFor()
  await button(page,'群与连线').click()
  await page.locator('.gx-m .st.p').waitFor()
  const link = page.locator('.group-line').filter({ has:page.locator('.elab.on') }).locator('polyline')
  const overlap = await link.evaluate(el => {
    const obstacle = document.querySelector('.gn[data-group="stage-4"]')!.getBoundingClientRect()
    const path = el as SVGPolylineElement
    return Array.from(path.points).some(p => {
      const world = p.matrixTransform(path.getScreenCTM()!)
      return world.x > obstacle.left && world.x < obstacle.right &&
        world.y > obstacle.top && world.y < obstacle.bottom
    })
  })
  assert.equal(overlap,false)
  const canvas = page.locator('.net canvas')
  const extension = await canvas.evaluateHandle(node =>
    (node as HTMLCanvasElement).getContext('webgl2')!.getExtension('WEBGL_lose_context')!)
  await extension.evaluate(e => e.loseContext())
  await page.getByText('图形已断开').waitFor()
  assert.ok(await page.getByText('已回复原文').isVisible())
  await extension.evaluate(e => e.restoreContext())
  await page.locator('.elab.on').waitFor()
  assert.equal(await page.locator('.elab').count(), 7)
  await extension.dispose()
})

test('切换项目时清除消息板选择，不向新项目发送旧帖编号', async t => {
  const { page, head, network, update, calls, core } = await start(t,true)
  await button(page,'消息板').click()
  await page.locator('[data-post=post-4]').click()
  await page.locator('.post-detail').getByText('已核对原始证据').waitFor()
  network.projects.push({ ...network.projects[0], id:'another', name:'另一个项目' })
  head.cursor++
  await update(head)
  await page.locator('.tb .prj').click()
  await page.getByText('另一个项目',{ exact:true }).click()
  await page.getByText('暂无帖子').waitFor()
  assert.equal(await page.locator('.post-detail').count(),0)
  assert.equal(await page.locator('.board-card').count(),0)
  assert.ok(!calls.some(q => q.kind === 'board' && q.project_id === 'another' && q.post_id))
  assert.deepEqual(core,[])
})
