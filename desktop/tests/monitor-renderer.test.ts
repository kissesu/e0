import { before, after, test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { chromium, type Browser, type Page } from 'playwright-core'
import type { Annotation, CoreNavigate, MonitorEvent, MonitorHead, MonitorQuery, MonitorTask,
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
async function start(t: TestContext) {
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
  return { page, core, notes, calls, update, head, network, canvas }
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
