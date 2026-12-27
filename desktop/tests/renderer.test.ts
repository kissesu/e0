import { before, after, test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { chromium, type Browser, type Locator, type Page } from 'playwright-core'
import type { Catalogue, Config, Control, Event, Media, Member, Message, ModelChoice, Send, View } from '../src/api'

let browser: Browser
before(async () => {
  const mac = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  const executablePath = process.env.CHROME_PATH || (existsSync(mac) ? mac : undefined)
  browser = await chromium.launch({ executablePath, headless: true })
})
after(async () => browser?.close())
const at = Date.now()
const grant = { network: false, overage: false, roots: [] }
const levels = ['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'].map((id, i) => ({
  id, label: ['低', '中', '高', '极高', '最大', '超高', '持续工作'][i], description: '选项说明 ' + id,
}))

function initial(): View {
  const members: Member[] = (['co', 're', 'en', 've', 'ch', 'ch', 'ch'] as const).map((role, i) => ({
    id: role + '-' + (role === 'ch' ? i - 3 : 1), role, name: '', status: '可接手',
    target: ['co-1', 're-1', 'en-1'][i - 4],
  }))
  return {
    dataset: 'isolated', cursor: 1, project_id: '', default_grant: grant, default_rev: 1,
    members, model: { provider: 'codex', model: '', effort: 'low', rev: 2 },
    projects: [], revisions: [], messages: [], follows: [], notices: [], tasks: [],
    artifacts: [], decisions: [], follows_paused: false, handoffs: [], has_more: false,
  }
}

async function start(t: TestContext, state = initial()) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
  const errors: string[] = []
  page.on('pageerror', err => errors.push(err.message))
  t.after(async () => {
    await page.close()
    assert.deepEqual(errors, [])
  })
  page.setDefaultTimeout(3500)
  const log: { method: string; args: unknown }[] = []
  const staged: Media[] = []
  const blocked = new Map<string, Promise<void>>()
  function hold(method: 'stage' | 'discard' | 'send') {
    let release!: () => void
    blocked.set(method, new Promise<void>(resolve => { release = resolve }))
    return () => { blocked.delete(method); release() }
  }
  const calls = {
    sends: [] as Send[], controls: [] as Control[], requested: [] as string[],
    saves: [] as Partial<Config>[], model: [] as ModelChoice[], fail: false, conflict: false,
    catalogue: undefined as Catalogue | undefined,
    config: undefined as Partial<Config> | undefined,
  }
  const profile = (id: string): Config => ({
    member_id: id, text: '已保存的规范 ' + id, default_text: '初始规范 ' + id, rev: 'rev-old',
  })
  await page.exposeFunction('host', async (method: string, value: unknown) => {
    log.push({ method, args: value })
    if (blocked.has(method)) await blocked.get(method)
    switch (method) {
      case 'read': {
        const args = value as { project_id?: string; before?: number; query?: string; message_id?: string; artifact_id?: string }
        const project_id = args.project_id ?? ''
        const target = args.message_id && state.messages.find(m => m.id === args.message_id && m.project_id === project_id)
        if (args.message_id && !target) throw new Error('找不到这条对话消息')
        const filtered = state.messages.filter(m => (args.project_id === undefined || m.project_id === project_id)
          && (!args.before || m.seq < args.before)
          && (!target || m.seq <= target.seq)
          && (!args.query || m.text.toLowerCase().includes(args.query)))
        const messages = filtered.slice(-4)
        if (filtered.length > 4) messages[0] = { ...messages[0], previous_seq: filtered.at(-5)?.seq }
        const artifacts = state.artifacts.map(a => a.id === args.artifact_id ? a : { ...a, trace: undefined })
        return { ...state, project_id, messages, artifacts, has_more: filtered.length > messages.length }
      }
      case 'send': {
        const body = value as Send
        calls.sends.push(body)
        if (calls.fail) { calls.fail = false; throw new Error('消息尚未送达') }
        const seq = ++state.cursor
        const task_id = 'job-' + seq
        const msg: Message = {
          seq, id: 'msg-' + seq, text: body.text, author: 'human', created_at: at, project_id: body.project_id,
          reply_to: body.reply_to, reference: body.reference, references: body.references,
          task_id, media: staged.filter(f => body.media.includes(f.id)),
        }
        state.messages.push(msg)
        state.tasks.push({
          id: task_id, project_id: body.project_id, message_id: msg.id, member_id: 'en-1', rev: 4,
          title: body.text, progress: '正在运行复测', status: '执行中', created_at: at, updated_at: at,
        })
        return { message_id: msg.id, task_id }
      }
      case 'stage': {
        const stored = { ...value as Media, id: 'attachment-' + staged.length, status: '已保存' }
        staged.push(stored)
        return stored
      }
      case 'download': calls.requested.push(String(value)); return null
      case 'openArtifact': calls.requested.push(String(value)); return null
      case 'control': {
        const body = value as Control
        calls.controls.push(body)
        const p = state.projects.find(a => a.id === body.id)
        if (p && body.action === 'pause') p.status = '人工暂停'
        if (p && body.action === 'resume') p.status = '推进中'
        if (p && body.action === 'goal') p.goal = body.text
        if (!body.id && body.action === 'follow.pause') state.follows_paused = true
        if (!body.id && body.action === 'follow.resume') state.follows_paused = false
        if (body.action === 'follow.revoke') state.follows = state.follows.filter(f => f.id !== body.id)
        if (body.action === 'stop') state.tasks.find(task => task.id === body.id)!.status = '已取消'
        const d = state.decisions.find(d => d.id === body.id)
        if (d && body.action === 'approve') {
          d.status = '已批准'
          d.approved_goal = body.goal ?? d.goal
          d.approved_grant = body.grant ?? d.grant
        }
        return null
      }
      case 'chooseDirectory': return '/tmp/只读验证'
      case 'config': return { ...profile(String(value)), ...(calls.config?.member_id === value ? calls.config : {}) }
      case 'saveConfig': {
        const body = value as Config
        calls.saves.push(body)
        if (calls.conflict) {
          calls.conflict = false
          return { ...profile(body.member_id), text: '另一处的新内容', rev: 'rev-new', draft: body.text,
            conflict: true, draft_id: 'draft-local' }
        }
        return { ...body, default_text: '初始规范', rev: 'rev-after-save' }
      }
      case 'models': return calls.catalogue?.provider === value ? calls.catalogue : {
        account: '已登录', provider: 'codex',
        models: [{ id: '', name: '自动选型', efforts: levels },
          { id: 'local-only', name: '隔离模型', efforts: levels.slice(0, 2), default_effort: 'low' }],
      }
      case 'setModel': {
        const choice = value as ModelChoice
        calls.model.push(choice)
        if (choice.rev !== state.model.rev) throw new Error('另一处已经修改模型配置')
        return null
      }
      default: return null
    }
  })
  await page.addInitScript({ content: `
    window.e0 = {
      read: async q => Object.freeze(await window.host('read', q)),
      subscribe: fn => {
        const receive = e => fn(e.detail)
        window.addEventListener('receive', receive)
        return () => window.removeEventListener('receive', receive)
      },
      onNavigate: fn => {
        const nav = e => fn(e.detail)
        window.addEventListener('nav', nav)
        return () => window.removeEventListener('nav', nav)
      },
      stage: ({name,type,bytes}) => window.host('stage', {name,type,size:bytes.byteLength}),
      media: async () => ({
        name: '图片.png', type: 'image/png',
        bytes: Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVQYV2NgYAAAAAMAASsJTYQAAAAASUVORK5CYII='), b=>b.charCodeAt(0)).buffer
      }),
    }
    for(const op of ['control','download','discard','send','chooseDirectory','config','saveConfig','models','setModel','openArtifact','openMonitor'])
      window.e0[op] = value => window.host(op,value)
  ` })
  await page.goto(new URL('../dist/index.html', import.meta.url).href)
  await page.locator('.cv').waitFor()
  const event = async (detail: Event) => page.evaluate(payload =>
    window.dispatchEvent(new CustomEvent('receive', { detail: payload })), detail)
  return { page, state, log, calls, staged, event, hold }
}

function button(node: Page | Locator, name: string) {
  return node.getByRole('button', { name, exact: true })
}

test('空工作区与窄窗口沿用画板尺寸，未接入的模式不可见', async t => {
  const { page } = await start(t)
  assert.equal(await page.locator('.tb').evaluate(n => n.clientHeight), 55)
  assert.equal(await page.locator('.sb').evaluate(n => n.getBoundingClientRect().width), 216)
  assert.equal(await page.locator('.ctx').evaluate(n => n.getBoundingClientRect().width), 336)
  assert.equal(await page.locator('.modes').textContent(), '工作观测')
  await page.getByText('暂无消息', { exact: true }).waitFor()
  assert.equal(await page.locator('.msg').count(), 0)
  await button(page, '全部项目').click()
  await page.getByText('暂无项目').waitFor()
  assert.equal(await page.locator('.w1-in').evaluate(n => n.clientWidth), 1180)
  await button(page, '工作').click()
  await page.setViewportSize({ width: 720, height: 540 })
  await button(page, '对话详情').click()
  await page.locator('.ctx').waitFor()
  await button(page, '对话详情').click()
  assert.equal(await page.locator('.cmp-in').isVisible(), true)
  for (const name of ['目标与授权', '成员与配置', '跟进', '决策记录', '交付成果']) {
    await button(page.locator('.sb'), name).click()
    await page.getByRole('heading', { name, exact: true }).waitFor()
    const overflow = await page.locator('.app').evaluate(n => n.scrollWidth - n.clientWidth)
    assert.equal(overflow, 0)
  }
})

test('消息重试沿用请求号，引用原任务、流式显示与定向停止', async t => {
  const { page, calls, event, log } = await start(t)
  calls.fail = true
  const composer = page.getByLabel('和核心团队沟通')
  await composer.fill('检查输入边界')
  await composer.press('Enter')
  await page.getByRole('alert').waitFor()
  assert.equal(await composer.inputValue(), '检查输入边界')
  await button(page, '发送').click()
  await page.locator('.accepted').waitFor()
  assert.equal(calls.sends.length, 2)
  assert.equal(calls.sends[0].request_id, calls.sends[1].request_id)
  const entry = page.locator('.msg').first()
  assert.match(await entry.innerText(), /工程师 · en-1 接手/)
  assert.match(await entry.innerText(), /正在运行复测/)
  const previous = log.length
  await event({ seq: 3, kind: 'delta', task_id: 'job-2', member_id: 'en-1', project_id: '', data: { delta: '已检查第一项' } })
  await page.getByText('已检查第一项').waitFor()
  assert.equal(log.length, previous)
  await button(entry, '回复').click()
  await composer.fill('加入反例')
  await button(page, '发送').click()
  await page.locator('.accepted').nth(1).waitFor()
  assert.equal(calls.sends[2].reply_to, 'msg-2')
  assert.equal(calls.sends[2].task_id, 'job-2')
  await button(entry, '停止').click()
  await entry.getByText('已取消').waitFor()
  assert.equal(calls.controls[0].id, 'job-2')
  assert.equal(calls.controls[0].rev, 4)
  assert.equal(await page.locator('.msg').getByText('执行中').count(), 1)
})

test('粘贴、拖放、上限、纯附件、下载及切换对话', async t => {
  const { page, staged, calls } = await start(t)
  const input = page.locator('input[type=file]')
  const file = { name: '核对.png', mimeType: 'image/png', buffer: Buffer.alloc(22) }
  await input.setInputFiles(Array(7).fill(file))
  await page.getByText('每条消息最多 6 件媒体').waitFor()
  assert.equal(staged.length, 0)
  await page.evaluate(() => {
    const transfer = new DataTransfer()
    transfer.items.add(new File([new ArrayBuffer(32 * 1024 * 1024 + 1)], '超长.wav', { type: 'audio/wav' }))
    document.querySelector('.cv')!.dispatchEvent(new DragEvent('drop', { bubbles: true, dataTransfer: transfer }))
  })
  await page.getByText(/32 MiB/).waitFor()
  assert.equal(staged.length, 0)
  await input.setInputFiles(file)
  await button(page, '移除 核对.png').waitFor()
  await page.evaluate(() => {
    const data = new DataTransfer()
    data.items.add(new File(['a'], '截屏.png', { type: 'image/png' }))
    document.querySelector('.cmp-in')!.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true }))
  })
  await button(page, '移除 截屏.png').waitFor()
  await page.evaluate(() => {
    const data = new DataTransfer()
    data.items.add(new File(['b'], '界面.mp4', { type: 'video/mp4' }))
    document.querySelector('.cv')!.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true }))
  })
  await button(page, '移除 界面.mp4').click()
  await button(page, '移除 界面.mp4').waitFor({ state: 'detached' })
  await button(page, '跟进').click()
  await button(page, '沟通').click()
  await button(page, '发送').click()
  await page.locator('.msg-b .media-tile').first().waitFor()
  assert.equal(calls.sends[0].text, '')
  assert.equal(calls.sends[0].media.length, 2)
  await button(page, '查看 核对.png').click()
  await button(page, '下载原件').click()
  await button(page, '关闭').click()
  assert.deepEqual(calls.requested, ['attachment-0'])
})

test('附件上传期间切页后继续编辑并回复，移除时收到观测引用，回执只改对应附件', async t => {
  const { page, calls, hold } = await start(t)
  const composer = page.getByLabel('和核心团队沟通')
  await composer.fill('任务原话')
  await button(page, '发送').click()
  await page.locator('.accepted').waitFor()
  await composer.fill('早先输入')
  const upload = hold('stage')
  await page.locator('input[type=file]').setInputFiles({ name:'资料.png', mimeType:'image/png', buffer:Buffer.alloc(22) })
  await button(page, '跟进').click()
  await button(page, '沟通').click()
  await composer.fill('新的核对问题')
  await button(page.locator('.msg').first(), '回复').click()
  assert.equal(await button(page,'发送').isDisabled(),true)
  upload()
  await button(page,'移除 资料.png').waitFor()
  assert.equal(await composer.inputValue(),'新的核对问题')
  assert.equal(await page.locator('.quote-bar .id').innerText(),'job-2')
  const discard = hold('discard')
  await button(page,'移除 资料.png').click()
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav', {
    detail: { project_id:'', draft:'观测补充', references:['新增引用'] },
  })))
  await page.locator('.quote-bar').getByText('新增引用').waitFor()
  discard()
  await page.locator('.cmp .media-tile').waitFor({state:'detached'})
  assert.equal(await composer.inputValue(),'新的核对问题\n观测补充')
  await button(page,'发送').click()
  await page.locator('.accepted').nth(1).waitFor()
  assert.deepEqual(calls.sends[1].references,['新增引用'])
  assert.deepEqual(calls.sends[1].media,[])
  assert.equal(calls.sends[1].task_id,undefined)
})

test('发送等待收件时切页，新的讨论输入和引用不能被旧回执清掉或重复发送', async t => {
  const { page, calls, hold } = await start(t)
  const composer = page.getByLabel('和核心团队沟通')
  await composer.fill('第一条')
  await page.locator('input[type=file]').setInputFiles({ name:'原件.png', mimeType:'image/png', buffer:Buffer.alloc(22) })
  await button(page, '移除 原件.png').waitFor()
  const sent = hold('send')
  await button(page, '发送').click()
  await button(page, '跟进').click()
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav', {
    detail: { project_id:'', draft:'第二条', references:['第二条引用'] },
  })))
  await page.locator('.quote-bar').getByText('第二条引用').waitFor()
  assert.equal(await button(page,'发送').isDisabled(),true)
  sent()
  await page.locator('.accepted').waitFor()
  assert.equal(await composer.inputValue(),'第二条')
  assert.equal(await page.locator('.cmp .media-tile').count(),0)
  await button(page, '跟进').click()
  await button(page, '沟通').click()
  await button(page, '发送').click()
  await page.locator('.accepted').nth(1).waitFor()
  assert.deepEqual(calls.sends.map(item => item.text),['第一条','第二条'])
  assert.deepEqual(calls.sends[0].media,['attachment-0'])
  assert.deepEqual(calls.sends[1].media,[])
  assert.deepEqual(calls.sends[1].references,['第二条引用'])
  assert.notEqual(calls.sends[0].request_id,calls.sends[1].request_id)
})

test('发送失败时保留原文和附件，等待期间追加的讨论与引用只合并一次', async t => {
  const { page, calls, hold } = await start(t)
  const composer = page.getByLabel('和核心团队沟通')
  const discuss = (draft: string, references: string[]) => page.evaluate(detail =>
    window.dispatchEvent(new CustomEvent('nav', { detail })), { project_id: '', draft, references })
  await discuss('原始问题', ['旧引用'])
  await page.locator('.quote-bar').getByText('旧引用').waitFor()
  await page.locator('input[type=file]').setInputFiles({ name: '原件.png', mimeType: 'image/png', buffer: Buffer.alloc(22) })
  await button(page, '移除 原件.png').waitFor()
  calls.fail = true
  const sent = hold('send')
  await button(page, '发送').click()
  await discuss('补充证据', ['新引用', '旧引用'])
  await page.locator('.quote-bar').getByText('新引用').waitFor()
  sent()
  await page.getByRole('alert').waitFor()
  assert.equal(await composer.inputValue(), '原始问题\n补充证据')
  assert.equal(await page.locator('.cmp .media-tile').count(), 1)
  await button(page, '发送').click()
  await page.locator('.accepted').waitFor()
  assert.deepEqual(calls.sends[1].references, ['旧引用', '新引用'])
  assert.deepEqual(calls.sends[1].media, ['attachment-0'])
  assert.equal(calls.sends[1].text, '原始问题\n补充证据')
  assert.notEqual(calls.sends[1].request_id, calls.sends[0].request_id)
})

function projectData() {
  const view = initial()
  const project_id = 'project-a'
  view.projects.push({
    id: project_id, name: '本机验证', status: '推进中', goal: '运行校验', grant,
    rev: 5, goal_rev: 2, origin_id: 'first', origin: '检查这份材料', created_at: at, updated_at: at,
    group_count: 1, member_count: 7,
  })
  view.messages.push(
    { id: 'first', seq: 1, author: 'human', text: '检查这份材料', created_at: at, project_id: '' },
    { id: 'ask', seq: 2, author: 'core', text: '请选择输入', created_at: at, project_id, member_id: 're-1' },
    { id: 'decide', seq: 3, author: 'core', text: '变更', created_at: at, project_id, member_id: 'co-1' },
  )
  view.decisions.push(
    { id: 'card-a', message_id: 'ask', kind: 'question', project_id, rev: 1, status: '待人类决定',
      title: '检查哪一个？', text: '请选择输入', created_at: at, options: ['初稿', '定稿'] },
    { id: 'card-b', message_id: 'decide', kind: 'proposal', project_id, rev: 3, status: '待人类决定',
      title: '扩大范围', text: '变更', created_at: at, grant: { ...grant, network: true },
      changes: [{ label: '联网', before: '不允许', after: '允许' }] },
  )
  view.revisions.push({ project_id, text: '先核对定稿', created_at: at, rev: 1, kind: 'understanding' })
  view.artifacts.push({
    id: 'result-a', project_id, task_id: 'job', name: '检测结果', status: '形成候选',
    created_at: at, evidence: '可重跑', file: true,
  })
  view.notices.push({ project_id, message_id: 'decide', text: '待处理事项', created_at: at, kind: 'decision' })
  view.cursor = 3
  return view
}

test('项目入口关联当前工作，授权和目标编辑指向正确版本，暂停按 F2 保留原因', async t => {
  const { page, calls } = await start(t, projectData())
  await button(page, '全部项目').click()
  await button(page, '正在做的事').click()
  await button(page, '关联项目或任务').click()
  await page.getByRole('dialog').getByText('本机验证').click()
  await page.getByLabel('开始一件事').fill('补充检查')
  await button(page, '交给核心团队').click()
  await page.locator('.msg-t').getByText('补充检查').or(page.locator('.msg-t').filter({ hasText: '补充检查' })).first().waitFor()
  assert.equal(calls.sends.at(-1)?.intent, 'work')
  assert.equal(calls.sends.at(-1)?.project_id, 'project-a')
  assert.equal(calls.sends.at(-1)?.reference, 'project-a')
  await button(page.locator('.sb'), '目标与授权').click()
  await page.getByText('先核对定稿', { exact: true }).waitFor()
  await button(page, '修改').click()
  await page.getByLabel('目标', { exact: true }).fill('检查修订')
  await button(page, '保存').click()
  await page.getByText('检查修订', { exact: true }).waitFor()
  await button(page, '调整授权').click()
  await button(page, '添加目录').click()
  await page.getByText('/tmp/只读验证').waitFor()
  await page.getByRole('checkbox', { name: '联网' }).check()
  await button(page, '保存').click()
  await page.getByRole('dialog').waitFor({ state: 'hidden' })
  const change = calls.controls[1]
  assert.equal(change.action, 'grant')
  assert.equal(change.rev, 5)
  assert.deepEqual(change.grant, { network: true, roots: ['/tmp/只读验证'], overage: false })
  await button(page, '暂停项目').click()
  const dialog = page.getByRole('dialog')
  assert.equal((await dialog.boundingBox())?.width, 640)
  assert.equal((await dialog.locator('textarea').boundingBox())?.height, 45)
  assert.equal(await dialog.locator('.f2-ef li').count(), 3)
  await dialog.locator('textarea').fill('稍后继续')
  await button(dialog, '暂停项目').click()
  await button(page, '恢复项目').waitFor()
  assert.equal(calls.controls[2].action, 'pause')
  assert.equal(calls.controls[2].reason, '稍后继续')
  await button(page, '恢复项目').click()
  await button(page, '暂停项目').waitFor()
  assert.equal(calls.controls[3].action, 'resume')
  await page.getByText('检查这份材料').click()
  await page.locator('#msg-first').waitFor()
})

test('通知定位原消息，提议只在沟通中决定，回答是普通回复，成果打开只使用记录号', async t => {
  const { page, calls } = await start(t, projectData())
  await button(page, '通知').click()
  await page.getByText('待处理事项').click()
  await page.locator('.msg.located .dc').waitFor()
  assert.match(await page.locator('#msg-ask .msg-h').innerText(), /研究者 · re-1/)
  await button(page.locator('.sb'), '决策记录').click()
  assert.equal(await button(page, '批准').count(), 0)
  await page.locator('.records tr').filter({ hasText: '扩大范围' }).getByRole('button').click()
  await button(page, '修改范围').click()
  const dialog = page.getByRole('dialog')
  assert.equal(await dialog.getByLabel('联网').isChecked(), true)
  await dialog.getByLabel('联网').uncheck()
  await button(dialog, '批准').click()
  await page.locator('.dc .chip').filter({ hasText: '已批准' }).waitFor()
  assert.equal(await page.locator('.dc .diff td.now').innerText(), '不允许')
  const decision = calls.controls[0]
  assert.equal(decision.action, 'approve')
  assert.equal(decision.id, 'card-b')
  assert.equal(decision.grant?.network, false)
  await button(page, '定稿').click()
  await button(page.locator('.ask'), '回复').click()
  await page.locator('.msg-t').filter({ hasText: '定稿' }).waitFor()
  assert.equal(calls.sends[0].reply_to, 'ask')
  assert.equal(calls.sends[0].text, '定稿')
  await button(page.locator('.sb'), '交付成果').click()
  await button(page, '打开').click()
  assert.deepEqual(calls.requested, ['result-a'])
})

test('七个成员与群配置分开，编辑冲突保留草稿，思考档位提交原值', async t => {
  const { page, calls } = await start(t)
  await button(page, '成员与配置').click()
  assert.equal(await page.locator('.member-list button').count(), 8)
  assert.equal(await page.locator('.member-list .av.ch').count(), 3)
  await page.locator('.member').filter({ hasText: 'en-1' }).first().click()
  await page.getByText('members/en-1/AGENT.md', { exact: true }).waitFor()
  calls.conflict = true
  const text = page.getByLabel('配置内容')
  await text.fill('人类编辑')
  await button(page, '保存').click()
  await page.getByText('配置已变更，已保留草稿。').waitFor()
  assert.equal(await text.inputValue(), '人类编辑')
  await page.getByText('当前内容', { exact: true }).click()
  await page.getByText('另一处的新内容').waitFor()
  assert.equal(calls.saves[0].rev, 'rev-old')
  await button(page, '保存').click()
  await page.getByText('配置已变更，已保留草稿。').waitFor({ state: 'hidden' })
  assert.equal(calls.saves[1].rev, 'rev-new')
  assert.equal(calls.saves[1].draft_id, 'draft-local')
  await button(page, '模型与思考深度').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('选项说明 low').waitFor()
  const select = dialog.getByLabel('思考深度', { exact: true })
  assert.deepEqual(await select.locator('option').allTextContents(), levels.map(e => e.label + ' · ' + e.id))
  await select.selectOption('ultra')
  await dialog.getByText('选项说明 ultra').waitFor()
  await dialog.getByLabel('模型', { exact: true }).selectOption('local-only')
  assert.equal(await select.locator('option').count(), 2)
  await select.selectOption('medium')
  await button(dialog, '保存').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.deepEqual(calls.model[0], { provider: 'codex', model: 'local-only', effort: 'medium', rev: 2 })
})

test('编辑冲突后切换成员，合并或撤销只能处理本次编辑区展示的草稿', async t => {
  const { page, calls } = await start(t)
  await button(page, '成员与配置').click()
  const editor = page.getByLabel('配置内容')
  const select = async (id: string) => {
    await page.locator('.member').filter({ hasText:id }).first().click()
    await page.getByText('members/' + id + '/AGENT.md',{ exact:true }).waitFor()
    await page.locator('.editor textarea:not([readonly])').waitFor()
  }
  await select('en-1')
  calls.conflict = true
  await editor.fill('本窗口自己的编辑')
  await button(page,'保存').click()
  await page.locator('.conflict').waitFor()
  await select('re-1')
  calls.config = { member_id:'en-1', rev:'updated', text:'再次更新的规范', draft:'另一窗口的输入', draft_id:'foreign' }
  await select('en-1')
  assert.equal(await editor.inputValue(),'本窗口自己的编辑')
  await button(page,'保存').click()
  await page.locator('.conflict').waitFor({state:'hidden'})
  assert.equal(calls.saves[1].rev,'updated')
  assert.equal(calls.saves[1].draft_id,'draft-local')
  calls.config = { member_id:'co-1', rev:'v1', text:'生效版本', draft:'恢复的草稿', draft_id:'visible' }
  await select('co-1')
  assert.equal(await editor.inputValue(),'恢复的草稿')
  await select('re-1')
  calls.config = { member_id:'co-1', rev:'v2', text:'新版本', draft:'未显示的新草稿', draft_id:'unseen' }
  await select('co-1')
  await button(page,'取消').click()
  await page.locator('.conflict').waitFor({state:'hidden'})
  assert.equal(calls.saves[2].draft_id,'visible')
  assert.equal(calls.saves[2].rev,'v2')
  assert.equal(calls.saves[2].text,'新版本')
  await select('ve-1')
  await editor.fill('只在本窗口编辑，尚未保存')
  await select('re-1')
  calls.config = { member_id:'ve-1', rev:'v3', text:'外部改动', draft:'未显示的草稿', draft_id:'other' }
  await select('ve-1')
  assert.equal(await editor.inputValue(),'只在本窗口编辑，尚未保存')
  await button(page,'取消').click()
  await page.locator('.conflict').waitFor({state:'hidden'})
  assert.equal(await editor.inputValue(),'外部改动')
  assert.equal(calls.saves.length,3)
})

test('切换宿主按原生模型读取档位，切回保留草稿，未披露强度时只显示原生默认', async t => {
  const { page, calls, log } = await start(t)
  calls.catalogue = {
    provider: 'claude', account: '已登录 · Claude', available: true,
    models: [
      { id: 'native-model', name: '可选推理模型', default: true, efforts: levels.slice(0, 3), default_effort: 'medium' },
      { id: 'plain-model', name: '通用模型', efforts: [
        { id: 'default', label: '原生默认', description: '由官方客户端选择' },
      ] },
    ],
  }
  await button(page, '成员与配置').click()
  await button(page, '模型与思考深度').click()
  const dialog = page.getByRole('dialog')
  const model = dialog.getByLabel('模型', { exact: true })
  const effort = dialog.getByLabel('思考深度', { exact: true })
  await effort.selectOption('persistent')
  await button(dialog, 'Claude').click()
  await dialog.getByText('已登录 · Claude').waitFor()
  assert.equal(await model.inputValue(), 'native-model')
  assert.equal(await effort.inputValue(), 'medium')
  assert.equal(await model.locator('option:checked').innerText(), '可选推理模型 · native-model')
  assert.equal(await effort.locator('option').count(), 3)
  await model.selectOption('plain-model')
  await dialog.getByText('由官方客户端选择').waitFor()
  assert.deepEqual(await effort.locator('option').allTextContents(), ['原生默认 · default'])
  await button(dialog, 'Codex').click()
  await dialog.getByText('选项说明 persistent').waitFor()
  await button(dialog, 'Claude').click()
  await dialog.getByText('由官方客户端选择').waitFor()
  assert.deepEqual(log.filter(e => e.method === 'models').map(e => e.args), ['codex', 'claude', 'codex', 'claude'])
  assert.deepEqual(calls.model, [])
  await button(dialog, '保存').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.deepEqual(calls.model, [{ provider: 'claude', model: 'plain-model', effort: 'default', rev: 2 }])
})

test('未登录、客户端缺失和设置失效均保留原值，刷新后按原修订号保存', async t => {
  const data = initial()
  data.model = { provider: 'claude', model: 'saved', effort: 'high', rev: 17 }
  const { page, calls } = await start(t, data)
  calls.catalogue = {
    provider: 'claude', account: '未登录', available: false, models: [],
    error: '未找到 Claude Code',
  }
  await button(page, '成员与配置').click()
  await button(page, '模型与思考深度').click()
  const dialog = page.getByRole('dialog')
  const model = dialog.getByLabel('模型', { exact: true })
  const effort = dialog.getByLabel('思考深度', { exact: true })
  const refresh = button(dialog, '刷新模型目录')
  await dialog.getByText('未找到 Claude Code').waitFor()
  await dialog.getByText('未登录').waitFor()
  assert.ok(await button(dialog, '保存').isDisabled())
  assert.equal(await model.inputValue(), 'saved')
  assert.equal(await effort.inputValue(), 'high')
  calls.catalogue = {
    provider: 'claude', account: '已登录', available: true,
    models: [{ id: 'new', name: '新模型', efforts: levels }],
  }
  await refresh.click()
  await dialog.getByText('已选模型当前不可用').waitFor()
  assert.equal(await model.inputValue(), 'saved')
  assert.ok(await button(dialog, '保存').isDisabled())
  calls.catalogue.models = [{ id: 'saved', name: '原模型', efforts: levels.slice(0, 2) }]
  await refresh.click()
  await dialog.getByText('当前模型不再支持已选思考选项').waitFor()
  assert.ok(await button(dialog, '保存').isDisabled())
  assert.equal(await effort.inputValue(), 'high')
  await effort.selectOption('medium')
  await button(dialog, '保存').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.deepEqual(calls.model, [{ ...data.model, effort: 'medium' }])
})

test('编辑时收到其他窗口的模型变更，保留打开时的修订号与未保存的草稿', async t => {
  const { page, calls, event, state } = await start(t)
  await button(page, '成员与配置').click()
  await button(page, '模型与思考深度').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('选项说明 low').waitFor()
  state.model = { provider: 'claude', model: 'changed', effort: 'high', rev: 3 }
  await event({ seq: ++state.cursor, kind: 'model.selected', data: {} })
  await page.locator('.ph-a').getByText('Claude · changed · high').waitFor()
  const model = dialog.getByLabel('模型', { exact: true })
  await model.selectOption('local-only')
  await button(dialog, '保存').click()
  await dialog.getByText(/另一处已经修改模型配置/).waitFor()
  assert.equal(await model.inputValue(), 'local-only')
  assert.equal(calls.model[0].rev, 2)
  await button(dialog, '取消').click()
})

test('成果按版本读取纠正、修复与原例回归证据，保留旧判断并可回到原消息', async t => {
  const data = initial()
  data.messages.push({ id: 'human', seq: 1, author: 'human', project_id: '', text: '请核对', created_at: at })
  data.tasks.push({ id: 'task', message_id: 'human', project_id: '', member_id: 'co-1',
    status: '已完成', created_at: at, updated_at: at, title: '核对', rev: 3 })
  const common = { project_id: '', task_id: 'task', member_id: 'en-1', file: true }
  data.artifacts = [
    { ...common, id: 'r1', name: '原成果', status: '需要修正', created_at: at,
      trace: [{ id: 'v1', member_id: 've-1', kind: 'verification.submitted', created_at: at,
        observed: '旧的判断', stale: true, verdict: 'supported' }] },
    { ...common, id: 'r2', name: '修复成果', status: '已验证', created_at: at + 99, supersedes: 'r1',
      trace: [
        { id: 'c1', member_id: 'ch-3', kind: 'result.correction', created_at: at + 1, category: 'team_error',
          text: '遗漏空值处理', trigger: 'human', trigger_project_id: '', corrects: 'v1' },
        { id: 'r', member_id: 'en-1', kind: 'repair.submitted', created_at: at + 2, cause_type: 'implementation',
          diagnosis: '提前退出', failure_case: '空值', regression_case: '非空值', correction: 'c1' },
        { id: 'v2', member_id: 've-1', kind: 'verification.submitted', created_at: at + 3,
          correction: 'c1', verdict: 'supported', goal_rev: 1, rev: 3, method: '分别运行',
          expected: '两项通过', observed: '符合预期', scope: '当前版本', gaps: '未验其他平台',
          failure_observed: '空值通过', regression_observed: '非空值通过',
          receipts: [{ id: 'action', kind: 'commandExecution', input: 'test', exit_code: 0,
            output: '<img src=x onerror=alert(1)>', failure_case: true, regression_case: true }] },
      ] },
  ]
  const { page, calls, log } = await start(t, data)
  await button(page.locator('.sb'), '交付成果').click()
  await button(page, '查看修复成果的证据').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('独立复测').waitFor()
  for (const text of ['团队误判', '执行缺陷', '空值通过', '非空值通过', '未验其他平台', '目标第 1 版']) {
    await dialog.getByText(text, { exact: true }).waitFor()
  }
  await dialog.getByText(/原例复测 · 回归复测 · 退出码 0/).click()
  assert.equal(await dialog.locator('img').count(), 0)
  assert.match(await dialog.locator('pre').last().innerText(), /onerror=/)
  await button(dialog, '打开原件').click()
  assert.deepEqual(calls.requested, ['r2'])
  await dialog.getByRole('button', { name: /上一版/ }).click()
  await dialog.getByText('旧版本').waitFor()
  await dialog.getByText('旧的判断').waitFor()
  assert.equal(await dialog.getByText('已验证').count(), 0)
  await dialog.getByRole('button', { name: /下一版/ }).click()
  await button(dialog, '在沟通中查看').click()
  await page.locator('#msg-human.located').waitFor()
  const traces = log.filter(e => e.method === 'read').map(e => (e.args as { artifact_id?: string })?.artifact_id)
  assert.deepEqual(traces.filter(Boolean), ['r2', 'r1', 'r2'])
})

test('跟进总开关与单项撤销分开，普通对话持续可用', async t => {
  const data = initial()
  data.follows = [
    { id: 'a', project_id: '', kind: 'watch', text: '关注文件', status: '有效', rev: 5 },
    { id: 'b', project_id: '', kind: 'reminder', text: '到点提醒', status: '有效', rev: 1, due_at: at },
    { id: 'c', project_id: '', kind: 'preference', text: '按要求组织', status: '有效', rev: 2 },
  ]
  const { page, calls } = await start(t, data)
  await button(page, '跟进').click()
  await button(page, '暂停跟进').click()
  await button(page, '恢复跟进').waitFor()
  assert.equal(calls.controls[0].id, '')
  assert.equal(await page.locator('#item-c .chip').textContent(), '有效')
  await button(page.locator('#item-a'), '撤销').click()
  await page.locator('#item-a').waitFor({ state: 'hidden' })
  assert.equal(calls.controls[1].id, 'a')
  assert.equal(calls.controls[1].rev, 5)
  await button(page, '沟通').click()
  await page.getByLabel('和核心团队沟通').fill('继续讨论')
  await button(page, '发送').click()
  await page.locator('.accepted').waitFor()
  assert.equal(calls.sends[0].text, '继续讨论')
})

test('跨页历史搜索与订阅重读不重复消息，富文本输入不执行', async t => {
  const data = initial()
  data.messages = Array.from({ length: 8 }, (_, i) => ({
    id: 'm' + i, project_id: '', created_at: at, seq: i + 1, author: 'core', member_id: 'en-1',
    text: i === 0 ? '<img src=x onerror=alert(1)>' : '测试输入 ' + i,
  }))
  data.cursor = 8
  const { page, event } = await start(t, data)
  assert.equal(await page.locator('.msg').count(), 4)
  await button(page, '查看更早的消息').click()
  await page.locator('#msg-m0').waitFor()
  assert.equal(await page.locator('.msg').count(), 8)
  assert.equal(await page.locator('#msg-m0 img').count(), 0)
  assert.match(await page.locator('#msg-m0 .msg-t').innerText(), /onerror/)
  await page.keyboard.press('Control+k')
  await page.getByLabel('搜索内容').fill('测试输入 2')
  await page.getByRole('dialog').getByText('测试输入 2').click()
  await page.locator('#msg-m2.located').waitFor()
  data.messages.push({ id: 'new', created_at: at, project_id: '', seq: 9, author: 'host', text: '本机提醒' })
  data.cursor++
  for (let i = 0; i < 3; i++) await event({ seq: 9, kind: 'message', data: {} })
  await page.locator('#msg-new').waitFor()
  assert.equal(await page.locator('.msg').count(), 9)
})

test('建项后保留总对话中的起点、提议和答复，授权与交付仍在项目中', async t => {
  const data = projectData()
  const p = data.projects[0]
  for (const message of data.messages) message.project_id = ''
  for (const decision of data.decisions) decision.conversation_id = ''
  data.notices[0].project_id = ''
  data.tasks.push({ id: 'job', project_id: p.id, conversation_id: '', message_id: 'first',
    member_id: 'en-1', status: '执行中', progress: '执行中', title: '校对',
    rev: 1, created_at: at, updated_at: at })
  data.messages[0].task_id = 'job'
  data.messages[1].artifact_id = 'result-a'
  data.messages[1].receipt_count = 6
  data.messages[1].receipts = ['r1', 'r2', 'r3']
  data.artifacts[0].message_id = 'ask'
  data.artifacts[0].conversation_id = ''
  const { page, calls } = await start(t, data)
  await page.getByText('等 6 条回执').waitFor()
  assert.equal(await page.locator('#msg-first').getByText('执行中').count(), 1)
  await button(page.locator('#msg-ask'), '交付成果').click()
  await page.locator('#item-result-a.selected').waitFor()
  await button(page, 'job').click()
  await page.locator('#msg-ask.located').waitFor()
  await button(page, '在目标与授权中查看').click()
  await page.getByText('运行校验', { exact: true }).waitFor()
  await button(page, '去回答').click()
  await page.locator('#msg-ask.located').waitFor()
  await button(page, '定稿').click()
  await button(page.locator('.ask'), '回复').click()
  await page.locator('.msg-t').filter({ hasText: '定稿' }).waitFor()
  assert.equal(calls.sends[0].project_id, '')
  assert.equal(calls.sends[0].reply_to, 'ask')
  await button(page, '全部项目').click()
  await page.locator('.dcard').filter({ hasText: '扩大范围' }).getByRole('button').click()
  await page.locator('#msg-decide.located').waitFor()
  await button(page, '在目标与授权中查看').click()
  await button(page.locator('.sb'), '沟通').click()
  await button(page, '一起处理').click()
  await page.getByLabel('和核心团队沟通').fill('核对原件')
  await button(page, '发送').click()
  await page.locator('.msg-t').filter({ hasText: '核对原件' }).waitFor()
  const followup = calls.sends[1]
  assert.equal(followup.project_id, p.id)
  assert.equal(followup.task_id, 'job')
  assert.equal(followup.reference, 'first')
  assert.equal(followup.reply_to, undefined)
})

test('远程搜索、旧消息定位和断开后的补读都保留分页边界', async t => {
  const data = initial()
  const message = (n: number): Message => ({
    seq: n * 3 + 1, id: 'row-' + n, project_id: '', text: '原始材料 ' + n, created_at: at, author: 'human',
  })
  data.messages = Array.from({ length: 12 }, (_, i) => message(i))
  const { page, event } = await start(t, data)
  await button(page, '搜索对话').click()
  await page.getByLabel('搜索内容').fill('原始材料')
  const dialog = page.getByRole('dialog')
  await button(dialog, '查看更早的消息').click()
  await dialog.getByText('原始材料 4', { exact: true }).waitFor()
  await button(dialog, '查看更早的消息').click()
  await dialog.getByText('原始材料 0', { exact: true }).click()
  await page.locator('#msg-row-0.located').waitFor()
  await page.locator('#msg-row-11').waitFor()
  for (const id of [4, 1]) {
    await button(page, '查看更早的消息').click()
    await page.locator('#msg-row-' + id).waitFor()
  }
  assert.equal(await page.locator('.msg').count(), 12)
  assert.equal(await button(page, '查看更早的消息').count(), 0)
  for (let i = 12; i < 20; i++) data.messages.push(message(i))
  data.cursor = 20
  await event({ seq: 20, kind: 'message', data: {} })
  await page.locator('#msg-row-19').waitFor()
  await button(page, '查看更早的消息').click()
  await page.locator('#msg-row-15').waitFor()
  assert.deepEqual(await page.locator('.msg').evaluateAll(es => es.map(e => e.id)),
    data.messages.map(m => 'msg-' + m.id))
})

test('成员答复排版保留原话，代码、HTML 和远程资源都按文字显示', async t => {
  const data = initial()
  const body = [
    '## 核对结果', '**已通过** `workspace`', '', '- 清单一', '- **清单二**', '',
    '2. 第二项', '3. 第三项', '', '```html', '<img src=x onerror=alert(1)>', '```',
    '<script>alert(1)</script>', '![图片](https://example.invalid/x.png)', '[查看](javascript:alert(1))',
  ].join('\n')
  data.messages.push(
    { id: 'human', seq: 1, project_id: '', text: '**按原话展示**', author: 'human', created_at: at },
    { id: 'answer', seq: 2, project_id: '', text: body, author: 'core', member_id: 'en-1', created_at: at },
  )
  const { page } = await start(t, data)
  const answer = page.locator('#msg-answer .msg-t')
  assert.equal(await page.locator('#msg-human .msg-t').innerText(), '**按原话展示**')
  assert.equal(await answer.locator('strong').count(), 3)
  assert.equal(await answer.locator('ul li').count(), 2)
  assert.equal(await answer.locator('ol').getAttribute('start'), '2')
  assert.equal(await answer.locator('code').first().textContent(), 'workspace')
  assert.equal(await answer.locator('pre code').textContent(), '<img src=x onerror=alert(1)>')
  assert.equal(await answer.locator('script,img,a,iframe,embed').count(), 0)
  assert.match(await answer.innerText(), /<script>alert/)
})

test('答复表格保留列对齐与转义竖线，窄窗口仅表格内部滚动', async t => {
  const data = initial()
  data.messages.push({ id: 'table', seq: 1, project_id: '', author: 'core', member_id: 'en-1', created_at: at,
    text: ['核对结果', '| 条件 | 预期 | 实测 | 范围 | 次数 | 处理 |', '| :--- | :---: | ---: | --- | --- | --- |',
      '| **空值** | a\\|b | `ok` | 本地 | 2 | <img src=x onerror=alert(1)> |',
      '表后文字', '', '项目 | 数量', '--- | ---:', '甲 | 1', '', '```', '| 示例 |', '| --- |', '```'].join('\n') })
  const { page } = await start(t, data)
  await page.setViewportSize({ width: 720, height: 540 })
  const answer = page.locator('#msg-table .msg-t')
  assert.equal(await answer.locator('table').count(), 2)
  const table = answer.locator('.body-table').first()
  assert.deepEqual(await table.locator('td').evaluateAll(cells =>
    cells.slice(0, 3).map(cell => getComputedStyle(cell).textAlign)), ['left', 'center', 'right'])
  assert.equal(await table.locator('td').nth(1).textContent(), 'a|b')
  assert.equal(await table.locator('strong').textContent(), '空值')
  assert.equal(await table.locator('code').textContent(), 'ok')
  assert.equal(await table.locator('img').count(), 0)
  assert.ok(await table.evaluate(e => e.scrollWidth > e.clientWidth))
  assert.ok(await answer.evaluate(e => e.scrollWidth === e.clientWidth))
  assert.match(await answer.locator('pre').innerText(), /\| --- \|/)
})

test('完整项目号、长名称和构建哈希不挤压左栏和进展列', async t => {
  const data = projectData()
  const p = data.projects[0]
  p.id = 'PRJ-0123456789abcdef'
  p.build = 'b'.repeat(64)
  p.name = '核对输入'.repeat(28)
  p.progress = '保留每条消息的顺序和出处'.repeat(35)
  const { page } = await start(t, data)
  await button(page, '全部项目').click()
  const header = await page.locator('.prj-t th').evaluateAll(rows => rows.map(e => Math.round(e.getBoundingClientRect().x)))
  assert.ok(Math.abs(header[3] - 741) <= 2)
  assert.ok(Math.abs(header[4] - 1109) <= 2)
  assert.equal(await page.locator('.prj-t td .id').last().getAttribute('title'), p.build)
  await page.locator('.prj-t tbody .pn').click()
  await page.locator('.sb-h').first().getByText(p.id).waitFor()
  const side = await page.locator('.sb-h').first().boundingBox()
  assert.ok(side && side.height < 20)
  for (const width of [1440, 1024, 720]) {
    await page.setViewportSize({ width, height: 720 })
    for (const part of ['.app', '.tb', '.cv-h', '.tb-l']) {
      assert.equal(await page.locator(part).evaluate(n => n.scrollWidth - n.clientWidth), 0)
    }
  }
})

test('起点用原消息时间，未变更的授权逐项保留提议和总对话来源', async t => {
  const data = projectData()
  const project = data.projects[0]
  const project_id = project.id
  const received = new Date(2026, 7, 2, 8, 45).getTime()
  project.origin_at = received
  data.messages[0].created_at = received
  data.messages[2].project_id = ''
  data.decisions[1].conversation_id = ''
  data.decisions[1].status = '已批准'
  project.grant = { ...grant, network: true, roots: ['/tmp/资料'] }
  data.revisions.push(
    { kind: 'grant', project_id, message_id: 'first', conversation_id: '', rev: 1, created_at: at, text: '', grant },
    { kind: 'grant', project_id, message_id: 'decide', conversation_id: '', rev: 2,
      created_at: at + 1000, text: '', grant: { ...grant, network: true } },
    { kind: 'grant', project_id, rev: 3, created_at: at + 2000, text: '', grant: project.grant },
  )
  const { page } = await start(t, data)
  await button(page, '全部项目').click()
  await page.locator('.pn').click()
  await button(page.locator('.sb'), '目标与授权').click()
  assert.match(await page.locator('.gl-o small').innerText(), /08-02 08:45/)
  const rows = page.locator('.au-t tr')
  assert.match(await rows.filter({ hasText: '/tmp/资料' }).innerText(), /你 · /)
  assert.match(await rows.filter({ hasText: '付费超额' }).innerText(), /核心群默认 · 起点/)
  await rows.filter({ hasText: '联网' }).getByRole('button', { name: /已批准 · card-b/ }).click()
  await page.locator('#msg-decide.located').waitFor()
  await button(page, '在目标与授权中查看').click()
  await rows.filter({ hasText: '付费超额' }).getByRole('button').click()
  await page.locator('#msg-first.located').waitFor()
})

test('观测讨论转到工作区保留已有草稿与引用，兼容旧版单条引用', async t => {
  const state = initial()
  const original = { seq: 1, id: 'old', text: '旧记录', author: 'human' as const, created_at: at, project_id: '' }
  state.messages = [
    { ...original, reference: 'previous' },
    { ...original, id: 'new', seq: 2, reference: 'secondary', references: ['first','second'] },
  ]
  const { page, calls, log } = await start(t, state)
  assert.deepEqual(await page.locator('.msg-ref .id').allTextContents(), ['previous','first','second'])
  const composer = page.getByLabel('和核心团队沟通')
  await composer.fill('此前草稿')
  await button(page,'观测').click()
  assert.ok(log.some(c => c.method === 'openMonitor'))
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav', {
    detail: { project_id: '', draft: '继续核对', references: ['task','action'] },
  })))
  await page.locator('.quote-bar .id').nth(1).waitFor()
  assert.equal(await composer.inputValue(), '此前草稿\n继续核对')
  assert.deepEqual(await page.locator('.quote-bar .id').allTextContents(), ['task','action'])
  await button(page, '发送').click()
  await page.locator('.msg-ref .id').nth(4).waitFor()
  assert.deepEqual(calls.sends[0].references, ['task','action'])
  assert.equal(calls.sends[0].task_id, undefined)
})

test('F1 按项目打开 W2，追加引用只列所属项目，原总对话中的跨项目单引用和附件仍可发送', async t => {
  const data = projectData()
  data.projects.push({ ...data.projects[0], id:'project-b', name:'另一份核对' })
  data.artifacts.push({ ...data.artifacts[0], id:'result-b', project_id:'project-b', name:'其他项目的成果' })
  const { page, calls } = await start(t,data)
  const composer = page.getByLabel('和核心团队沟通')
  await composer.fill('总对话中的草稿')
  await page.locator('input[type=file]').setInputFiles({ name:'原稿.png', mimeType:'image/png', buffer:Buffer.alloc(36) })
  await button(page,'移除 原稿.png').waitFor()
  await button(page,'引用对象').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('另一份核对',{exact:true}).click()
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav',{ detail:{ project_id:'project-a' } })))
  await page.locator('.cv-who').getByText(/project-a/).waitFor()
  await button(page,'引用对象').click()
  await dialog.getByText('检查哪一个？',{exact:true}).click()
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav',{ detail:{
    project_id:'project-a', draft:'复核这项工作', references:['task-a','action-a'],
  }})))
  await page.locator('.quote-bar').getByText('action-a').waitFor()
  assert.equal(await composer.inputValue(),'复核这项工作')
  await button(page,'引用对象').click()
  await dialog.getByText('检测结果',{exact:true}).waitFor()
  assert.doesNotMatch(await dialog.innerText(),/另一份核对|其他项目的成果/)
  await dialog.getByText('检测结果',{exact:true}).click()
  await button(page,'发送').click()
  await page.locator('.accepted').waitFor()
  assert.equal(calls.sends[0].project_id,'project-a')
  assert.deepEqual(calls.sends[0].references,['card-a','task-a','action-a','result-a'])
  assert.deepEqual(calls.sends[0].media,[])
  await button(page.locator('.sb'),'总对话').click()
  await page.locator('.quote-bar').getByText('project-b').waitFor()
  assert.equal(await composer.inputValue(),'总对话中的草稿')
  await button(page,'发送').click()
  await page.locator('.msg-ref').getByText('project-b').waitFor()
  assert.equal(calls.sends[1].project_id,'')
  assert.equal(calls.sends[1].reference,'project-b')
  assert.deepEqual(calls.sends[1].media,['attachment-0'])
})

test('F1 回到总对话保留草稿，普通跨项目引用不混入经过归属校验的引用列表', async t => {
  const data = projectData()
  data.artifacts.push({ ...data.artifacts[0], id:'general', project_id:'', name:'总对话的成果' })
  const { page, calls } = await start(t,data)
  const composer = page.getByLabel('和核心团队沟通')
  const discuss = (draft: string, references: string[]) => page.evaluate(detail =>
    window.dispatchEvent(new CustomEvent('nav', { detail })), { project_id:'', draft, references })
  await composer.fill('原始草稿')
  await page.locator('input[type=file]').setInputFiles({ name:'原件.png', mimeType:'image/png', buffer:Buffer.alloc(36) })
  await button(page,'移除 原件.png').waitFor()
  await button(page,'引用对象').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('本机验证',{exact:true}).click()
  await discuss('只追加正文',[])
  await page.waitForFunction(() => document.querySelector<HTMLTextAreaElement>('.cmp-in')?.value.endsWith('只追加正文'))
  assert.deepEqual(await page.locator('.quote-bar .id').allTextContents(),['project-a'])
  await discuss('补充证据',['action'])
  await page.locator('.quote-bar').getByText('action').waitFor()
  assert.deepEqual(await page.locator('.quote-bar .id').allTextContents(),['action'])
  await button(page,'引用对象').click()
  await dialog.getByText('总对话的成果',{exact:true}).waitFor()
  assert.doesNotMatch(await dialog.innerText(),/本机验证|检测结果/)
  await dialog.getByText('总对话的成果',{exact:true}).click()
  await button(page,'发送').click()
  await page.locator('.msg-ref').getByText('general').waitFor()
  assert.equal(calls.sends[0].text,'原始草稿\n只追加正文\n补充证据')
  assert.equal(calls.sends[0].reference,undefined)
  assert.deepEqual(calls.sends[0].references,['action','general'])
  assert.deepEqual(calls.sends[0].media,['attachment-0'])
})

test('W1 从真实群数进入对应项目的观测窗口，不误进沟通', async t => {
  const data = projectData()
  data.projects[0].group_count = 3
  data.projects[0].member_count = 12
  const { page, log } = await start(t, data)
  await button(page, '全部项目').click()
  await button(page, '3 群 · 12 人').click()
  assert.ok(await page.locator('.w1').isVisible())
  assert.deepEqual(log.find(c => c.method === 'openMonitor')?.args, { page: 'groups', project_id: 'project-a' })
})

test('W1 默认与保留版本来自宿主，与项目上一次实际运行的版本分开', async t => {
  const state = projectData()
  state.version = { current:'v1+'+'c'.repeat(64), retained:['v1+'+'a'.repeat(64),'v1+'+'b'.repeat(64)] }
  state.projects[0].build = state.version.retained[0]
  const { page, log, calls } = await start(t,state)
  await button(page,'全部项目').click()
  assert.equal(await page.locator('.w1-top .ver b').getAttribute('title'), state.version.current)
  assert.equal(await page.locator('.w1-top .ver span[title]').getAttribute('title'), state.version.retained.join('、'))
  assert.equal(await page.locator('.prj-t td > .id').first().getAttribute('title'),state.version.retained[0])
  await page.setViewportSize({ width:780, height:580 })
  assert.ok(await page.locator('.w1-top').evaluate(el => el.scrollWidth <= el.clientWidth))
  await page.locator('.w1-top .ver').click()
  assert.deepEqual(log.find(c => c.method === 'openMonitor')?.args,{ page:'versions' })
  assert.deepEqual(calls.sends,[])
})
