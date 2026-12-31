import { before, after, test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { checkButtons,checkTone } from './buttons'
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
const grant = { roots: [] as string[] }
const levels = ['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'].map((id, i) => ({
  id, label: ['低', '中', '高', '极高', '最大', '超高', '持续工作'][i], description: '选项说明 ' + id,
}))

function initial(): View {
  const members: Member[] = (['co', 're', 'en', 've', 'ch', 'ch', 'ch'] as const).map((role, i) => ({
    id: role + '-' + (role === 'ch' ? i - 3 : 1), role, name: '', status: '可接手',
    target: ['co-1', 're-1', 'en-1'][i - 4],
  }))
  return {
    dataset: 'isolated', human_name:'清禾', cursor: 1, goal_id: '', default_grant: grant, default_rev: 1,
    members, model: { provider: 'codex', model: '', effort: 'low', rev: 2 },
    model_choices: { codex: { provider: 'codex', model: '', effort: 'low', rev: 2 } },
    goals: [], revisions: [], messages: [], follows: [], notices: [], tasks: [],
    artifacts: [], decisions: [], follows_paused: false, handoffs: [], has_more: false,
  }
}

async function start(t: TestContext, state = initial(), hours:unknown[]=[], minutes:number[]=[]) {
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
  function hold(method: 'read' | 'stage' | 'discard' | 'send') {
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
        const args = value as { goal_id?: string; before?: number; query?: string; message_id?: string; artifact_id?: string }
        const goal_id = args.goal_id ?? ''
        const target = args.message_id && state.messages.find(m => m.id === args.message_id && m.goal_id === goal_id)
        if (args.message_id && !target) throw new Error('找不到这条对话消息')
        const filtered = state.messages.filter(m => (args.goal_id === undefined || m.goal_id === goal_id)
          && (!args.before || m.seq < args.before)
          && (!target || m.seq <= target.seq)
          && (!args.query || m.text.toLowerCase().includes(args.query)))
        const size=args.query&&state.message_count!=null?60:4
        const messages = filtered.slice(-size)
        if (filtered.length > size) messages[0] = { ...messages[0], previous_seq: filtered.at(-size-1)?.seq }
        const artifacts = state.artifacts.map(a => a.id === args.artifact_id ? a : { ...a, trace: undefined })
        const collaboration=state.collaboration??{groups:[],roster:[],sessions:[],health:[],runs:[],assignments:[],changes:[]}
        const cards=[{id:'core',kind:'core',goal_id:'',name:'核心群',members:state.members.map(m=>({...m,group_id:'core'}))},
          ...collaboration.groups.filter(g=>g.status!=='released').map(g=>({...g,members:collaboration.roster.filter(m=>m.group_id===g.id)}))]
          .map(g=>({tools:0,tokens:0,usd:0,total:0,...g}))
        return { ...state,collaboration:{...collaboration,cards}, goal_id, messages, artifacts, has_more: filtered.length > messages.length }
      }
      case 'send': {
        const body = value as Send
        calls.sends.push(body)
        if (calls.fail) { calls.fail = false; throw new Error('消息尚未送达') }
        const seq = ++state.cursor
        const task_id = 'job-' + seq
        const goal_id = body.new_goal ? 'direct-' + seq : body.goal_id
        if (body.new_goal) state.goals.push({ id:goal_id, name:body.new_goal.name||body.text, goal:body.text,
          goal_rev:1, rev:1, grant, status:'在做', created_at:at, updated_at:at, group_count:0, member_count:0 })
        const msg: Message = {
          seq, id: 'msg-' + seq, text: body.text, author: 'human', created_at: at, goal_id,
          reply_to: body.reply_to, reference: body.reference, references: body.references,
          task_id, media: staged.filter(f => body.media.includes(f.id)),
        }
        state.messages.push(msg)
        state.tasks.push({
          id: task_id, goal_id, message_id: msg.id, member_id: 'en-1', rev: 4,
          title: body.text, progress: '正在运行复测', status: '执行中', created_at: at, updated_at: at,
        })
        return { message_id: msg.id, task_id, goal_id }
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
        if(body.action==='profile'){
          if(!body.initial||!state.human_name)state.human_name=body.name
          state.cursor++
          return {name:state.human_name}
        }
        const p = state.goals.find(a => a.id === body.id)
        if (p && body.action === 'terminate' && body.rev !== p.rev) throw new Error('目标已更新')
        if (p && body.action === 'pause') p.status = '人工暂停'
        if (p && body.action === 'resume') p.status = '推进中'
        if (p && body.action === 'goal') p.goal = body.text
        if (p && body.action === 'grant') p.grant = body.grant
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
    localStorage.setItem('e0.profile',JSON.stringify({name:'清禾',color:0}))
    window.e0 = {
      conversation:async()=>{}, loginItem:async()=>'development',
      system: async()=>({status:'active',build:'test-local',key:{registered:false,available:false}}),
      attempts: async()=>[],activity:async()=>({entries:[]}),
      phone:async()=>({host:'',devices:[],enabled:false}),
      meter: async()=>({as_of:Date.now(),minutes:${JSON.stringify(minutes)},hours:${JSON.stringify(hours)},limits:[],lifetime:null}),
      read: async q => Object.freeze(await window.host('read', q)),
      subscribe: fn => {
        const receive = e => fn(e.detail)
        window.addEventListener('receive', receive)
        return () => window.removeEventListener('receive', receive)
      },
      onDrawer: fn => {
        const change=e=>fn(e.detail)
        window.addEventListener('drawer',change)
        return ()=>window.removeEventListener('drawer',change)
      },
      drawerFrame:async()=>{},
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
  await page.locator('#say').waitFor()
  const event = async (detail: Event) => page.evaluate(payload =>
    window.dispatchEvent(new CustomEvent('receive', { detail: payload })), detail)
  return { page, state, log, calls, staged, event, hold }
}

function button(node: Page | Locator, name: string) {
  return node.getByRole('button', { name, exact: true })
}

async function receipt(page:Page,which=0) {
  const message=page.locator('.msg.me').nth(which)
  const process=message.locator('.process')
  await process.waitFor()
  if(await process.getAttribute('aria-expanded')!=='true')await process.click()
  await message.locator('.rc').waitFor()
}

async function visit(page:Page,name:string) {
  await page.locator('#cmd').click()
  await page.locator('#pq').fill(name)
  await page.locator('#pl .pi').getByText(name,{exact:true}).first().click()
  await page.locator('#pq').waitFor({state:'hidden'})
}

test('旧称呼首次迁入宿主，编辑称呼后重新开窗仍采用宿主值',async t=>{
  const initialView=initial()
  initialView.human_name=''
  const {page,calls}=await start(t,initialView)
  assert.equal(initialView.human_name,'清禾')
  await visit(page,'称呼与头像')
  assert.equal(await page.locator('#sname').inputValue(),'清禾')
  await page.locator('#sname').fill('星遥')
  await page.locator('#sgo').click()
  await page.locator('#sname').waitFor({state:'hidden'})
  assert.equal(initialView.human_name,'星遥')
  assert.deepEqual(await page.evaluate(()=>JSON.parse(localStorage.getItem('e0.profile')!)),{color:0})
  await page.reload()
  await visit(page,'称呼与头像')
  assert.equal(await page.locator('#sname').inputValue(),'星遥')
  assert.equal(calls.controls.filter(a=>a.action==='profile').length,2)
})

async function conversation(page:Page) {
  if(!await page.locator('#talk.open').count())await page.locator('#talkTile').click()
  await page.locator('#talk.open #msgs').waitFor()
}

test('空工作区与窄窗口使用真实画板尺寸，卡片、输入和跳转均可达', async t => {
  const {page}=await start(t)
  // 首次加载受 GPU 编译影响。先验证页面实际成帧，再计量控件响应。
  assert.ok((await page.screenshot({timeout:15000})).length>0)
  assert.equal(await page.locator('#frame').evaluate(n=>n.getBoundingClientRect().width),1440)
  assert.equal(await page.locator('#card').count(),0)
  await button(page,'实时').click()
  assert.equal(await page.locator('#card').evaluate(n=>n.getBoundingClientRect().width),480)
  assert.equal(await page.locator('#talk').evaluate(n=>n.getBoundingClientRect().width),560)
  assert.equal(await page.locator('#brand .wn').textContent(),'工作区')
  await conversation(page)
  await page.getByText('暂无消息', {exact:true}).waitFor()
  assert.equal(await page.locator('.msg').count(),0)
  await page.locator('#fold').click()
  await button(page,'全部目标').click()
  await page.getByPlaceholder('查找目标').waitFor()
  assert.equal(await button(page,'新目标').count(),1)
  await button(page.locator('#brand'),'新目标').click()
  await page.locator('#sheet').waitFor()
  await page.keyboard.press('Escape')
  await page.setViewportSize({width:720,height:540})
  await conversation(page)
  await page.locator('#fold').click()
  assert.equal(await page.locator('#say').isVisible(),true)
  for(const name of ['目标与授权','跟进与记忆','决策记录','交付成果']){
    await visit(page,name)
    assert.equal(await page.locator('#card .in').evaluate(n=>n.scrollWidth-n.clientWidth),0)
    assert.equal(await page.locator('#card').evaluate(n=>n.getBoundingClientRect().right<=innerWidth),true)
  }
  await visit(page,'规范与配置')
  await page.locator('#panel').waitFor()
})

test('搜索和对话输入有内边距，失焦后保留浅底，核心群和实时使用浅底图标',async t=>{
  const {page}=await start(t)
  const say=page.locator('#say')
  await say.blur()
  const field=(el:Locator)=>el.evaluate(n=>{
    const s=getComputedStyle(n)
    return {inset:Math.min(parseFloat(s.paddingLeft),parseFloat(s.paddingRight)),
      bg:s.backgroundColor,border:s.borderStyle,outline:s.outlineStyle}
  })
  const idle=await field(say)
  assert.ok(idle.inset>=10&&idle.bg!=='rgba(0, 0, 0, 0)')
  await say.focus()
  await say.evaluate(async n=>{await Promise.all(n.getAnimations().map(a=>a.finished))})
  const active=await field(say)
  assert.notEqual(active.bg,idle.bg)
  assert.equal(active.outline,'none')
  assert.equal(active.border,'none')
  assert.equal(await page.locator('#card').count(),0)
  await button(page,'实时').click()
  const tiles=page.locator('.home [data-k=core] .group-entry .gt,#card .ch .tile')
  assert.equal(await tiles.count(),2)
  assert.ok(await tiles.evaluateAll(nodes=>nodes.every(n=>{
    const s=getComputedStyle(n)
    return s.backgroundImage==='none'&&s.color!=='rgb(255, 255, 255)'&&s.boxShadow==='none'
  })))
  await conversation(page)
  await button(page,'搜索对话').click()
  const query=await field(page.locator('#pq'))
  assert.ok(query.inset>=10)
  assert.equal(query.border,'none')
  assert.equal(query.outline,'none')
})

test('消息重试沿用请求号，引用原任务、流式显示与定向停止', async t => {
  const { page, calls, event, log } = await start(t)
  calls.fail = true
  const composer = page.getByLabel('发给核心群',{exact:true})
  await composer.fill('检查输入边界')
  await composer.press('Enter')
  await page.getByRole('alert').waitFor()
  assert.equal(await composer.inputValue(), '检查输入边界')
  await button(page, '发送').click()
  await receipt(page)
  assert.equal(calls.sends.length, 2)
  assert.equal(calls.sends[0].request_id, calls.sends[1].request_id)
  const entry = page.locator('.msg').first()
  assert.match(await entry.innerText(), /工程师 · en-1 接手/)
  await entry.locator('.rc').getByText('执行中', { exact: true }).waitFor()
  assert.doesNotMatch(await entry.innerHTML(), /正在运行复测/)
  const previous = log.length
  await event({ seq: 3, kind: 'delta', task_id: 'job-2', member_id: 'en-1', goal_id: '', data: { delta: '已检查第一项' } })
  await page.locator('#msgs').getByText('正在整理回复', { exact: true }).waitFor()
  assert.doesNotMatch(await page.locator('#msgs').innerText(), /已检查第一项/)
  assert.equal(log.length, previous)
  await button(entry, '回复').click()
  await composer.fill('加入反例')
  await button(page, '发送').click()
  await receipt(page,1)
  assert.equal(calls.sends[2].reply_to, 'msg-2')
  assert.equal(calls.sends[2].task_id, 'job-2')
  await button(entry, '停止').click()
  const confirm=page.getByRole('dialog')
  await confirm.getByText(/分出去的子任务/).waitFor()
  assert.equal(calls.controls.length,0)
  await button(confirm,'取消').click()
  await button(entry, '停止').click()
  await button(confirm,'停止').click()
  await entry.getByText('已取消').waitFor()
  assert.equal(calls.controls[0].id, 'job-2')
  assert.equal(calls.controls[0].rev, 4)
  assert.equal(await page.locator('#msgs').getByText('正在整理回复').count(), 0)
  assert.equal(await page.locator('.msg.me .rc').getByText('执行中', { exact: true }).count(), 1)
  assert.ok(await button(page.locator('.msg.me').nth(1), '停止').isVisible())
})

test('逐件暂存，超限时保留已选附件，标出未接收的文件并可用 Esc 清空',async t=>{
  const {page,staged}=await start(t)
  const files=Array.from({length:7},(_,i)=>({name:'样本'+(i+1)+'.png',mimeType:'image/png',buffer:Buffer.alloc(22)}))
  await page.locator('input[type=file]').setInputFiles(files)
  await page.getByRole('alert').filter({hasText:'样本7.png · 每条消息最多 6 件媒体'}).waitFor()
  assert.equal(staged.length,6)
  await page.locator('#say').press('Escape')
  await page.locator('#tray').waitFor({state:'hidden'})
})

test('粘贴、拖放、上限、纯附件、下载及切换对话', async t => {
  const { page, staged, calls } = await start(t)
  const input = page.locator('input[type=file]')
  const file = { name: '核对.png', mimeType: 'image/png', buffer: Buffer.alloc(22) }
  await page.evaluate(() => {
    const transfer = new DataTransfer()
    transfer.items.add(new File([new ArrayBuffer(32 * 1024 * 1024 + 1)], '超长.wav', { type: 'audio/wav' }))
    document.querySelector('#talk')!.dispatchEvent(new DragEvent('drop', { bubbles: true, dataTransfer: transfer }))
  })
  await page.getByRole('alert').filter({hasText:'32 MiB'}).waitFor()
  assert.equal(staged.length, 0)
  await input.setInputFiles(file)
  await button(page, '移除 核对.png').waitFor()
  await page.evaluate(() => {
    const data = new DataTransfer()
    data.items.add(new File(['a'], '截屏.png', { type: 'image/png' }))
    document.querySelector('#say')!.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true }))
  })
  await button(page, '移除 截屏.png').waitFor()
  await page.evaluate(() => {
    const data = new DataTransfer()
    data.items.add(new File(['b'], '界面.mp4', { type: 'video/mp4' }))
    document.querySelector('#talk')!.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true }))
  })
  await button(page, '移除 界面.mp4').click()
  await button(page, '移除 界面.mp4').waitFor({ state: 'detached' })
  await visit(page,'跟进与记忆')
  await conversation(page)
  await button(page, '发送').click()
  await page.locator('.msg .media-tile').first().waitFor()
  assert.equal(calls.sends[0].text, '')
  assert.equal(calls.sends[0].media.length, 2)
  await button(page, '查看 核对.png').click()
  await button(page, '下载原件').click()
  await page.keyboard.press('Escape')
  assert.deepEqual(calls.requested, ['attachment-0'])
})

test('附件上传期间切页后继续编辑并回复，移除时收到观测引用，回执只改对应附件', async t => {
  const { page, calls, hold } = await start(t)
  const composer = page.getByLabel('发给核心群',{exact:true})
  await composer.fill('任务原话')
  await button(page, '发送').click()
  await receipt(page)
  await composer.fill('早先输入')
  const upload = hold('stage')
  await page.locator('input[type=file]').setInputFiles({ name:'资料.png', mimeType:'image/png', buffer:Buffer.alloc(22) })
  await visit(page,'跟进与记忆')
  await conversation(page)
  await composer.fill('新的核对问题')
  await button(page.locator('.msg').first(), '回复').click()
  assert.equal(await button(page,'发送').isDisabled(),true)
  upload()
  await button(page,'移除 资料.png').waitFor()
  assert.equal(await composer.inputValue(),'新的核对问题')
  assert.equal(await page.locator('#tray .reply small').innerText(),'任务原话')
  const discard = hold('discard')
  await button(page,'移除 资料.png').click()
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav', {
    detail: { goal_id:'', draft:'观测补充', references:['新增引用'] },
  })))
  await page.locator('#tray [title="新增引用"]').waitFor()
  discard()
  await page.locator('#tray .att:not(.ref,.reply)').waitFor({state:'detached'})
  assert.equal(await composer.inputValue(),'新的核对问题\n观测补充')
  await button(page,'发送').click()
  await receipt(page,1)
  assert.deepEqual(calls.sends[1].references,['新增引用'])
  assert.deepEqual(calls.sends[1].media,[])
  assert.equal(calls.sends[1].task_id,undefined)
})

test('发送等待收件时切页，新的讨论输入和引用不能被旧回执清掉或重复发送', async t => {
  const { page, calls, hold } = await start(t)
  const composer = page.getByLabel('发给核心群',{exact:true})
  await composer.fill('第一条')
  await page.locator('input[type=file]').setInputFiles({ name:'原件.png', mimeType:'image/png', buffer:Buffer.alloc(22) })
  await button(page, '移除 原件.png').waitFor()
  const sent = hold('send')
  await button(page, '发送').click()
  await visit(page,'跟进与记忆')
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav', {
    detail: { goal_id:'', draft:'第二条', references:['第二条引用'] },
  })))
  await page.locator('#tray [title="第二条引用"]').waitFor()
  assert.equal(await button(page,'发送').isDisabled(),true)
  sent()
  await receipt(page)
  assert.equal(await composer.inputValue(),'第二条')
  assert.equal(await page.locator('#tray .att:not(.ref,.reply)').count(),0)
  await visit(page,'跟进与记忆')
  await conversation(page)
  await button(page, '发送').click()
  await receipt(page,1)
  assert.deepEqual(calls.sends.map(item => item.text),['第一条','第二条'])
  assert.deepEqual(calls.sends[0].media,['attachment-0'])
  assert.deepEqual(calls.sends[1].media,[])
  assert.deepEqual(calls.sends[1].references,['第二条引用'])
  assert.notEqual(calls.sends[0].request_id,calls.sends[1].request_id)
})

test('发送失败时保留原文和附件，等待期间追加的讨论与引用只合并一次', async t => {
  const { page, calls, hold } = await start(t)
  const composer = page.getByLabel('发给核心群',{exact:true})
  const discuss = (draft: string, references: string[]) => page.evaluate(detail =>
    window.dispatchEvent(new CustomEvent('nav', { detail })), { goal_id: '', draft, references })
  await discuss('原始问题', ['旧引用'])
  await page.locator('#tray [title="旧引用"]').waitFor()
  await page.locator('input[type=file]').setInputFiles({ name: '原件.png', mimeType: 'image/png', buffer: Buffer.alloc(22) })
  await button(page, '移除 原件.png').waitFor()
  calls.fail = true
  const sent = hold('send')
  await button(page, '发送').click()
  await discuss('补充证据', ['新引用', '旧引用'])
  await page.locator('#tray [title="新引用"]').waitFor()
  sent()
  await page.getByRole('alert').waitFor()
  assert.equal(await composer.inputValue(), '原始问题\n补充证据')
  assert.equal(await page.locator('#tray .att:not(.ref,.reply)').count(), 1)
  await button(page, '发送').click()
  await receipt(page)
  assert.deepEqual(calls.sends[1].references, ['旧引用', '新引用'])
  assert.deepEqual(calls.sends[1].media, ['attachment-0'])
  assert.equal(calls.sends[1].text, '原始问题\n补充证据')
  assert.notEqual(calls.sends[1].request_id, calls.sends[0].request_id)
})

function goalData() {
  const view = initial()
  const goal_id = 'goal-a'
  view.goals.push({
    id: goal_id, name: '本机验证', status: '推进中', goal: '运行校验', grant,
    rev: 5, goal_rev: 2, origin_id: 'first', origin: '检查这份材料', created_at: at, updated_at: at,
    group_count: 1, member_count: 7,
  })
  view.messages.push(
    { id: 'first', seq: 1, author: 'human', text: '检查这份材料', created_at: at, goal_id: '' },
    { id: 'ask', seq: 2, author: 'core', text: '请选择输入', created_at: at, goal_id, member_id: 're-1' },
    { id: 'decide', seq: 3, author: 'core', text: '变更', created_at: at, goal_id, member_id: 'co-1' },
  )
  view.decisions.push(
    { id: 'card-a', message_id: 'ask', kind: 'question', goal_id, rev: 1, status: '待决定',
      title: '检查哪一个？', text: '请选择输入', created_at: at, options: ['初稿', '定稿'] },
    { id: 'card-b', message_id: 'decide', kind: 'proposal', goal_id, rev: 3, status: '待决定',
      title: '扩大范围', text: '变更', created_at: at, grant: { ...grant, roots: ['/tmp/资料'] },
      changes: [{ label: '可写目录', before: '无', after: '/tmp/资料' }] },
  )
  view.revisions.push({ goal_id, text: '先核对定稿', created_at: at, rev: 1, kind: 'understanding' })
  view.artifacts.push({
    id: 'result-a', goal_id, task_id: 'job', name: '检测结果', status: '形成候选',
    created_at: at, evidence: '可重跑', file: true,
  })
  view.notices.push({ goal_id, message_id: 'decide', text: '待处理事项', created_at: at, kind: 'decision' })
  view.cursor = 3
  return view
}

function addGroup(data:View,name='本机验证群'){
  const goal=data.goals[0]
  data.canvas={active:[{task_id:'job',rev:1,mode:'code',title:goal.origin!,goal_id:goal.id,goal:goal.name,
    group_ids:['validation'],people:[],items:[],started_at:at,member_ms:0}],finished:[]}
  data.collaboration={groups:[{id:'validation',kind:'work',goal_id:data.goals[0].id,name,
    created_at:at,total:1,done:0,active:0,waiting:0,mission:'核对',exit_when:'已交付',creator:'co-1',
    temporary:1,status:'active'}],roster:[],runs:[],assignments:[],sessions:[],health:[],changes:[],
    signals:{received:0,clusters:0,opened:0,today:0}}
}

async function openValidationGoal(page:Page){
  await page.locator('.gcard[data-k=validation]').click()
  await page.locator('.dl .dmeta .ref').click()
}

test('点画布或关闭目标卡不改变发送对象，输入条和顶部用同一套对话草稿',async t=>{
  const data=goalData()
  addGroup(data)
  for(let i=1;i<=3;i++)data.goals.push({...data.goals[0],id:'g-'+i,name:'另一目标 '+i})
  const {page,calls,log}=await start(t,data)
  await page.setViewportSize({width:2560,height:1050})
  const text=page.locator('#say'),destination=page.locator('#destination')
  await text.fill('总对话草稿')
  await openValidationGoal(page)
  await page.locator('#card .goal-title').waitFor()
  const read=log.filter(row=>row.method==='read').at(-1)?.args as {goal_id:string;detail_goal_id:string}
  assert.equal(read.goal_id,'')
  assert.equal(read.detail_goal_id,'goal-a')
  await page.locator('#cmd').click()
  await page.locator('#pq').fill('授权')
  const grant=page.locator('#pl').getByTitle('目标与授权',{exact:true})
  assert.match(await grant.innerText(),/本机验证/)
  await grant.click()
  await page.locator('#card .ch').getByText('本机验证',{exact:true}).waitFor()
  await button(page,'关闭卡片').click()
  assert.equal(await destination.innerText(),'总对话')
  assert.equal(await text.inputValue(),'总对话草稿')
  await text.press('Enter')
  await page.locator('.msg.me').filter({hasText:'总对话草稿'}).waitFor()
  await destination.click()
  await page.locator('#thread-list [data-goal="goal-a"]').click()
  await page.locator('#threads .on[data-goal="goal-a"]').waitFor()
  assert.equal(await destination.innerText(),'本机验证')
  await text.fill('目标草稿')
  await button(page.locator('#threads'),'总对话').click()
  await page.locator('#destination span').getByText('总对话').waitFor()
  assert.equal(await text.inputValue(),'')
  await page.locator('#threads .more').click()
  await page.locator('#thread-list [data-goal="goal-a"]').click()
  await page.waitForFunction(()=>document.querySelector<HTMLTextAreaElement>('#say')?.value==='目标草稿')
  await text.press('Enter')
  await page.locator('.msg.me').filter({hasText:'目标草稿'}).waitFor()
  assert.deepEqual(calls.sends.map(s=>[s.goal_id,s.text]),[['','总对话草稿'],['goal-a','目标草稿']])
})

test('待决定把提问和确认分组，签名提议与对应的对话决定只计一次',async t=>{
  const data=goalData()
  data.approval={key:{generation:1,public_key:'test',retry_at:0},policies:{source:{rev:1,value:{directory:''}}},
    pending:[{id:'review',decision_id:'card-b',goal_id:'goal-a',author:'co-1',kind:'grant',reason:'扩大范围',created_at:at,digest:'test'}]}
  const {page,event}=await start(t,data)
  const ask=page.locator('#askchip'),nav=page.locator('.now-entry .cnt'),list=page.locator('#s-pend')
  assert.equal(await ask.innerText(),'待决定 2')
  assert.equal(await nav.innerText(),'2')
  await ask.click()
  assert.deepEqual(await list.locator('h4').allTextContents(),['要回答','要清禾确认'])
  assert.equal(await list.locator('.row').count(),2)
  assert.equal(await list.getByText('扩大范围',{exact:true}).count(),1)
  data.decisions[0].status='已完成'
  data.cursor++
  await event({kind:'receipt',data:{}} as Event)
  await ask.filter({hasText:'待决定 1'}).waitFor()
  assert.equal(await nav.innerText(),'1')
  assert.equal(await list.locator('.row').count(),1)
  await page.locator('.home .me .face').click()
  await page.locator('#card').getByText('待决定 1',{exact:true}).click()
  await list.getByText('要清禾确认').waitFor()
  data.approval.pending=[]
  data.decisions[1].status='已批准'
  data.cursor++
  await event({kind:'receipt',data:{}} as Event)
  await ask.waitFor({state:'detached'})
  assert.equal(await nav.count(),0)
  await list.getByText('没有待决定的事').waitFor()
})

test('设置从顶栏、⌘, 和 ⌘K 直达，六个二级页都能返回且不与画布详情共存',async t=>{
  const {page}=await start(t)
  const titles=['外观','手机访问','模型账号','签名密钥','宿主与版本','登录时启动']
  await page.locator('.home .me .face').click()
  await page.locator('#card .profile-line').waitFor()
  await page.keyboard.press('Meta+,')
  const rows=page.locator('#s-settings .row')
  await rows.first().waitFor()
  assert.equal(await page.locator('#card').count(),1)
  assert.equal(await page.locator('#card .profile-line').count(),0)
  assert.equal(await rows.count(),titles.length)
  const targets=['#appearance','.phone-access','#s-accounts','#s-key','#s-host','#card .row']
  for(const [i,title] of titles.entries()){
    const row=rows.nth(i)
    await row.getByText(title,{exact:true}).waitFor()
    assert.ok((await row.locator('small').innerText()).length>0)
    for(const search of [false,true]){
      if(search){
        await page.keyboard.press('Meta+k')
        await page.locator('#pq').fill(title)
        await page.locator('#pl [data-section="前往"]').getByTitle(title,{exact:true}).click()
      }else await row.click()
      await page.locator(targets[i]).first().waitFor()
      await button(page,'返回设置').click()
      await rows.first().waitFor()
    }
  }
  await page.locator('.home [data-k=core] .group-entry').click()
  await page.locator('#card #s-now').waitFor()
  assert.equal(await rows.count(),0)
  await button(page,'设置').click()
  await rows.first().waitFor()
  assert.equal(await page.locator('#card').count(),1)
  assert.equal(await page.locator('#card #s-now').count(),0)
})

test('搜索覆盖工作区和团队入口，空结果不会直接发消息',async t=>{
  const {page,calls}=await start(t,goalData())
  await page.locator('#cmd').click()
  const field=page.locator('#pq'),links=page.locator('#pl [data-section="前往"]')
  for(const [term,title] of Object.entries({手机:'手机访问',iPhone:'手机访问',扫码:'手机访问',待确认:'待决定',待决定:'待决定',
    设置:'设置',主题:'外观',深色:'外观',背景:'外观',全部成果:'交付成果',签名密钥:'签名密钥',宿主:'宿主与版本',
    登录时启动:'登录时启动',全部群:'群与连线',目标历史:'目标历史',按原任务汇总:'资源',研究区:'研究',
    版本与换版:'版本与换版',版本记录与成果:'版本记录与成果',实时:'实时'})){
    await field.fill(term)
    await links.getByTitle(title,{exact:true}).waitFor()
  }
  for(const term of ['开始一件事','观测区','此刻']){
    await field.fill(term)
    await page.locator('#pl').getByText('没有找到').waitFor()
    assert.equal(await links.count(),0)
    assert(await button(page,'发给核心群').isVisible())
  }
  assert.equal(calls.sends.length,0)
  await field.fill('设置')
  await field.press('Enter')
  await page.locator('#s-settings').waitFor()
  assert.equal(await page.locator('#card .back').count(),0)
})

test('全部目标按状态和活动时间排序，摘要和名称进入同一页，返回保留查找内容和位置',async t=>{
  const data=goalData()
  const first=data.goals[0]
  data.goals.unshift(...Array.from({length:13},(_,i)=>({...first,name:'记录 '+i,id:'item-'+i,updated_at:at+i,
    status:i<10?'已终止':i===12?'人工暂停':'推进中',progress:'已完成'})))
  const {page}=await start(t,data)
  await button(page,'全部目标').click()
  const rows=page.locator('.goal-option')
  assert.deepEqual((await rows.locator('.grow b').allTextContents()).slice(0,4),['本机验证','记录 11','记录 10','记录 12'])
  assert.match(await rows.nth(1).innerText(),/上次任务已完成/)
  const filter=page.locator('#card input').first()
  await filter.fill('记录')
  const target=rows.nth(5)
  const sub=target.locator('small').first()
  const name=await target.locator('b').first().innerText()
  await sub.scrollIntoViewIfNeeded()
  const scroll=()=>page.locator('#card .in').evaluate(n=>n.scrollTop)
  const before=await scroll()
  await sub.click()
  await page.locator('#card .goal-title').filter({hasText:name}).waitFor()
  await button(page,'返回全部目标').click()
  await filter.waitFor()
  assert.equal(await filter.inputValue(),'记录')
  assert.equal(await scroll(),before)
})

test('右卡高度不随内容变化，对话展开、调节高度和收起时底边始终对齐',async t=>{
  const {page}=await start(t)
  const check=async()=>{
    const bounds=await page.locator('#card').evaluate(el=>{
      const card=el.getBoundingClientRect(),talk=document.querySelector('#talk')!.getBoundingClientRect()
      return [card.top,innerHeight-card.bottom,card.bottom-talk.bottom]
    })
    assert.deepEqual(bounds,[60,20,0])
  }
  await button(page,'实时').click()
  await check()
  await button(page,'设置').click()
  const content=page.locator('#card .in')
  await content.locator('#s-settings').waitFor()
  await check()
  await content.getByText('外观',{exact:true}).click()
  await content.locator('#appearance').waitFor()
  await check()
  await conversation(page)
  await check()
  await page.locator('.talk-resize').press('End')
  await check()
  await page.locator('#fold').click()
  await page.setViewportSize({width:1280,height:800})
  await check()
})

test('改进 e0 只列一份环境阻塞，问题卡给出恢复操作',async t=>{
  const state=goalData()
  state.goals[0].id='e0-self'
  const action='请检查磁盘剩余空间和系统临时目录 /private/tmp 的写入权限，恢复可写后宿主会自动继续。'
  state.improvement={problems:[{id:'issue-temp',code:'environment',reproduce:'临时目录无法写入',priority:3,
    frequency:1,state:'blocked',action,first_signal:'temp',last_signal:'temp',created_at:at,updated_at:at}],signals:[],runs:[],checks:[]}
  const {page}=await start(t,state)
  await visit(page,'问题信号')
  const card=page.locator('#card')
  await card.getByText('环境阻塞',{exact:true}).waitFor()
  const issue=card.locator('.row').filter({hasText:'临时目录无法写入'})
  assert.equal(await issue.count(),1)
  await issue.click()
  await card.getByText('需要清禾处理',{exact:true}).waitFor()
  await card.getByText(action,{exact:true}).waitFor()
})

test('改进 e0 未指定源码目录时左栏保留目录入口，可从个人卡直接切到目录设置',async t=>{
  const state=goalData()
  state.goals[0].id='e0-self'
  const {page}=await start(t,state)
  const hint=page.locator('.home .source-entry')
  assert.match(await hint.innerText(),/改进 e0 · 未指定目录/)
  await page.locator('.home .me .face').click()
  await page.locator('#card .profile-line').waitFor()
  await hint.click()
  await page.locator('#card #s-src').waitFor()
})

test('空画布能建立目标，实时和个人详情的打开及返回保持左栏原位',async t=>{
  const {page}=await start(t)
  const home=()=>page.locator('.workflow .home').boundingBox()
  const initialBox=await home()
  assert(initialBox)
  await button(page.locator('.no-groups'),'建立新目标').click()
  await page.locator('#sheet').waitFor()
  await page.keyboard.press('Escape')
  await button(page,'实时').click()
  await page.locator('#card').waitFor()
  assert.deepEqual(await home(),initialBox)
  await page.keyboard.press('Escape')
  await page.locator('#card').waitFor({state:'detached'})
  // 个人卡和群卡浮在画布上，画布照常显示，关掉后左栏和画布都不动。
  await page.locator('.home .me .face').click()
  await page.locator('#card .profile-line').waitFor()
  assert.ok(await page.locator('.no-groups').isVisible())
  assert.deepEqual(await home(),initialBox)
  await page.keyboard.press('Escape')
  await page.locator('#card').waitFor({state:'detached'})
  assert.deepEqual(await home(),initialBox)
  await page.locator('.home [data-k=core] .group-entry').click()
  await page.locator('#card #s-now').waitFor()
  assert.ok(await page.locator('.no-groups').isVisible())
  await page.keyboard.press('Escape')
  await page.locator('#card').waitFor({state:'detached'})
  assert.deepEqual(await home(),initialBox)
})

test('慢读和连续切换对话时保留两侧面板、画布和各自的草稿',async t=>{
  const data=goalData()
  data.goals.push({...data.goals[0],id:'goal-b',name:'另一份核对'})
  const {page,hold,calls}=await start(t,data)
  await page.locator('.now-entry').click()
  await page.locator('#card .in').waitFor()
  await conversation(page)
  const tabs=page.locator('#threads'),input=page.locator('#say')
  await input.fill('总对话草稿')
  const panels=await page.locator('#talk,#card .in,#say').elementHandles()
  const leftBox=()=>page.locator('.workflow .home').evaluate(el=>JSON.stringify(el.getBoundingClientRect()))
  const startAt=await leftBox()
  const resume=hold('read')
  await button(tabs,'本机验证').click()
  await page.locator('#talk[aria-busy=true]').waitFor()
  await page.locator('#msgs #msg-first').waitFor()
  assert.equal(await input.inputValue(),'总对话草稿')
  assert(await page.locator('#up').isDisabled())
  assert.equal(await leftBox(),startAt)
  await button(tabs,'总对话').click()
  await input.fill('继续原来的草稿')
  await button(tabs,'另一份核对').click()
  resume()
  await tabs.locator('[data-goal="goal-b"].on').waitFor()
  assert.equal(await input.inputValue(),'')
  await input.fill('单独的目标草稿')
  await button(tabs,'本机验证').click()
  await page.locator('#msgs #msg-ask').waitFor()
  assert.equal(await input.inputValue(),'')
  // 右卡内容增减与切换对话都不应挪动左栏。
  await page.locator('#card').evaluate(el=>el.style.height='250px')
  await page.evaluate(()=>new Promise<void>(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))))
  assert.equal(await leftBox(),startAt)
  await button(tabs,'总对话').click()
  await tabs.locator('[data-goal=""].on').waitFor()
  assert.equal(await input.inputValue(),'继续原来的草稿')
  assert.equal(await leftBox(),startAt)
  for(const panel of panels)assert(await panel.evaluate(el=>el.isConnected))
  await button(tabs,'另一份核对').click()
  await tabs.locator('[data-goal="goal-b"].on').waitFor()
  assert.equal(await input.inputValue(),'单独的目标草稿')
  await page.locator('#up').click()
  await page.locator('.msg.me').first().waitFor()
  assert.deepEqual(calls.sends.map(s=>[s.goal_id,s.text]),[['goal-b','单独的目标草稿']])
})

test('跨目标定位失败后保留原对话，重试时恢复目标内容',async t=>{
  const {page}=await start(t,goalData())
  await conversation(page)
  await page.locator('#say').fill('原对话')
  await page.evaluate(()=>window.dispatchEvent(new CustomEvent('nav',{
    detail:{goal_id:'goal-a',message_id:'missing'},
  })))
  await page.getByRole('alert').filter({hasText:'找不到这条对话消息'}).waitFor()
  await page.locator('#threads [data-goal=""].on').waitFor()
  assert.equal(await page.locator('#say').inputValue(),'原对话')
  assert(await page.locator('#up').isEnabled())
  await button(page.locator('#threads'),'本机验证').click()
  await page.locator('#msgs #msg-ask').waitFor()
  assert.equal(await page.locator('#say').inputValue(),'')
})

test('待拟名目标的画布、对话和卡片标题保留可读原意，编辑仍读原文',async t=>{
  const data=goalData()
  const g=data.goals[0]
  g.name='**催款清单**'
  addGroup(data)
  g.goal='## 明日提交\n找出缺项'
  const {page}=await start(t,data)
  const scene=page.locator('.workflow .stage')
  assert.match(await scene.innerText(),/催款清单/)
  assert.doesNotMatch(await scene.innerText(),/\*\*|## /)
  await openValidationGoal(page)
  await page.locator('#card .goal-title').waitFor()
  assert.doesNotMatch(await page.locator('#card').innerText(),/\*\*|## /)
  assert.equal(await page.locator('#threads [data-goal="goal-a"]').textContent(),'催款清单')
  await page.locator('#s-goal').click()
  await button(page.locator('#s-goal'),'修改').click()
  const editor=page.getByRole('dialog')
  assert.equal(await editor.locator('textarea').inputValue(),g.goal)
  assert.doesNotMatch(await editor.innerText(),/\*\*|## /)
})

test('通知和决策摘要保留可读内容，正文不出现 Markdown、编号和原始字段',async t=>{
  const data=goalData()
  data.notices[0].text='## 等待核定 EV-001122334455'
  Object.assign(data.decisions[0],{title:'**选择终稿**',text:'## 两版冲突 ISS-001122334455',
    answer:JSON.stringify({answer:'使用二稿',task_id:'T-123456789abc'})})
  const {page}=await start(t,data)
  await visit(page,'通知')
  const dialog=page.getByRole('dialog')
  assert.match(await dialog.innerText(),/等待核定/)
  assert.doesNotMatch(await dialog.innerText(),/## |EV-/)
  await page.keyboard.press('Escape')
  await visit(page,'决策记录')
  const record=page.locator('#card .row').filter({hasText:'选择终稿'})
  assert.match(await record.innerText(),/两版冲突.*使用二稿/)
  assert.doesNotMatch(await record.innerText(),/\*\*|## |ISS-|T-|task_id|\{/)
})

test('交付和复核保留正文，编号进详情，命令与路径保持原样',async t=>{
  const data=goalData()
  const a=data.artifacts[0]
  a.name='**核定成果**'
  a.task_id='T-123456789abc'
  a.hash='fedcba'.repeat(10)
  a.evidence='## 已逐条核对 EV-123456789abc'
  a.trace=[{id:'EV-654321000000',kind:'verification.submitted',member_id:'ve-1',created_at:at,
    method:'**逐条复查**',observed:JSON.stringify({result:'全部通过',id:'EV-000123456789'}),
    attempt_id:'A-234567890123',receipts:[{id:'EV-333333333333',kind:'commandExecution',
      directory:'/tmp/abc1234567',input:'echo "**原样保留**"'}]}]
  const {page}=await start(t,data)
  await visit(page,'交付成果')
  const card=page.locator('#card')
  const row=card.locator('button.row').filter({hasText:'核定成果'})
  assert.match(await row.innerText(),/已逐条核对/)
  const marks=/\*\*|## |EV-|T-123|A-234|fedcba|result-a|\{/
  assert.doesNotMatch(await row.innerText(),marks)
  await row.click()
  await card.locator('.artifact-event').waitFor()
  assert.match(await card.innerText(),/逐条复查/)
  assert.match(await card.innerText(),/全部通过/)
  assert.doesNotMatch(await card.innerText(),marks)
  await card.locator('.body-details summary').first().click()
  assert.match(await card.innerText(),/T-123456789abc/)
  await card.locator('.artifact-action summary').click()
  assert.match(await card.innerText(),/\/tmp\/abc1234567/)
  assert.match(await card.innerText(),/echo "\*\*原样保留\*\*"/)
})

test('目标入口关联当前工作，授权和目标编辑指向正确版本，暂停保留原因', async t => {
  const { page, calls } = await start(t, goalData())
  await button(page, '全部目标').click()
  await page.locator('#destination').click()
  await page.locator('#thread-list button[data-goal="goal-a"]').click()
  await page.locator('#destination span').getByText('本机验证',{exact:true}).waitFor()
  await page.locator('#say').fill('补充检查')
  await page.locator('#say').press('Enter')
  await page.locator('.msg.me .bub').filter({hasText:'补充检查'}).waitFor()
  assert.equal(calls.sends.at(-1)?.goal_id,'goal-a')
  assert.equal(calls.sends.at(-1)?.reference,undefined)
  await page.locator('#fold').click()
  await visit(page,'本机验证')
  await page.locator('#s-und').click()
  await page.getByText('先核对定稿', { exact: true }).waitFor()
  await page.locator('#card .back').click()
  await page.locator('#s-goal').click()
  await button(page, '修改').click()
  await page.getByLabel('目标', { exact: true }).fill('检查修订')
  await button(page, '保存').click()
  await page.locator('#s-goal').getByText('检查修订', { exact: true }).waitFor()
  await page.locator('#card .back').click()
  await page.locator('#s-auth').click()
  await button(page, '添加目录').click()
  await page.getByText('/tmp/只读验证').waitFor()
  const change = calls.controls[1]
  assert.equal(change.action, 'grant')
  assert.equal(change.rev, 5)
  assert.deepEqual(change.grant, { roots: ['/tmp/只读验证'] })
  await visit(page,'本机验证')
  await button(page, '暂停目标').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText(/在途工作在安全步骤收束/).waitFor()
  assert.equal((await dialog.locator('#confirm').boundingBox())!.width,340)
  assert.ok((await dialog.locator('input').boundingBox())!.height>=34)
  await dialog.getByLabel('原因').fill('稍后继续')
  await button(dialog, '暂停').click()
  await button(page, '恢复目标').waitFor()
  assert.equal(calls.controls[2].action, 'pause')
  assert.equal(calls.controls[2].reason, '稍后继续')
  await button(page, '恢复目标').click()
  await button(page, '暂停目标').waitFor()
  assert.equal(calls.controls[3].action, 'resume')
  await page.locator('#s-story').click()
  await page.locator('.story').getByText('检查这份材料').click()
  await page.locator('#msg-first').waitFor()
})

test('通知定位原消息，提议只在沟通中决定，回答是普通回复，成果打开只使用记录号', async t => {
  const { page, calls } = await start(t, goalData())
  await visit(page,'通知')
  await page.getByText('待处理事项').click()
  await page.locator('.msg.located .dec').waitFor()
  assert.match(await page.locator('#msg-ask .mh').innerText(), /研究者\s*re-1/)
  await page.locator('#fold').click()
  await visit(page,'决策记录')
  assert.equal(await button(page.locator('#card'),'批准').count(),0)
  assert.equal(await page.locator('#msgs').evaluate(n=>n.hasAttribute('inert')),true)
  await page.locator('#card button.row').filter({ hasText: '扩大范围' }).click()
  await button(page, '修改范围').click()
  const dialog = page.getByRole('dialog')
  await button(dialog, '移除 /tmp/资料').click()
  await button(dialog, '批准').click()
  await page.locator('.dec .chip').filter({ hasText: '已批准' }).waitFor()
  assert.match(await page.locator('.dec .dif b').innerText(), /批准后 无/)
  const decision = calls.controls[0]
  assert.equal(decision.action, 'approve')
  assert.equal(decision.id, 'card-b')
  assert.deepEqual(decision.grant?.roots, [])
  await button(page, '定稿').click()
  await button(page.locator('#msg-ask .dec'), '回复').click()
  await page.locator('.msg.me .bub').filter({ hasText: '定稿' }).waitFor()
  assert.equal(calls.sends[0].reply_to, 'ask')
  assert.equal(calls.sends[0].text, '定稿')
  await visit(page,'交付成果')
  await page.locator('#card button.row').filter({hasText:'检测结果'}).click()
  await button(page,'打开原件').click()
  assert.deepEqual(calls.requested, ['result-a'])
})

test('七个成员与群配置分开，编辑冲突保留草稿，思考档位提交原值', async t => {
  const { page, calls } = await start(t)
  await visit(page,'规范与配置')
  assert.equal(await page.locator('.cfl button').count(), 8)
  assert.equal(await page.locator('.cfl button').filter({hasText:/ch-[123]/}).count(), 3)
  await page.locator('.cfl button').filter({ hasText: 'en-1' }).first().click()
  await page.getByText('groups/core/members/en-1/AGENT.md', { exact: true }).waitFor()
  calls.conflict = true
  const text = page.getByLabel('配置内容')
  await text.fill('人类编辑')
  await button(page, '保存').click()
  await page.locator('.conf').waitFor()
  assert.equal(await text.inputValue(), '人类编辑')
  await page.getByText('完整原文', { exact: true }).click()
  await page.locator('.conf details pre').getByText('另一处的新内容').or(page.locator('.conf details pre').filter({hasText:'另一处的新内容'})).waitFor()
  assert.equal(calls.saves[0].rev, 'rev-old')
  await button(page,'把草稿存为新修订').click()
  await page.locator('.conf').waitFor({ state: 'hidden' })
  assert.equal(calls.saves[1].rev, 'rev-new')
  assert.equal(calls.saves[1].draft_id, 'draft-local')
  await button(page.locator('#panel'),'关闭').click()
  await visit(page,'客户端、模型与思考深度')
  const dialog = page.getByRole('dialog')
  await dialog.getByText('选项说明 low').waitFor()
  const select = dialog.locator('[data-effort]')
  assert.deepEqual(await select.locator('b').allTextContents(), levels.map(e => e.label))
  await dialog.locator('[data-effort="ultra"]').click()
  await dialog.getByText('选项说明 ultra').waitFor()
  await dialog.locator('[data-model="local-only"]').click()
  assert.equal(await select.count(), 2)
  await dialog.locator('[data-effort="medium"]').click()
  await button(dialog, '保存').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.deepEqual(calls.model[0], { provider: 'codex', model: 'local-only', effort: 'medium', rev: 2 })
})

test('选模型可以搜索、按键选择和滑动档位，退出持续工作恢复上次深度',async t=>{
  const {page,calls}=await start(t)
  await visit(page,'客户端、模型与思考深度')
  const dialog=page.getByRole('dialog')
  const search=dialog.getByRole('textbox',{name:'搜索模型'})
  const depth=dialog.getByRole('slider',{name:'思考深度'})
  await dialog.locator('[data-model="local-only"]').waitFor()
  assert.ok(await search.evaluate(el=>el===document.activeElement))
  await search.fill('没有这个模型')
  await dialog.getByText('没有匹配的模型').waitFor()
  await search.press('Escape')
  assert.equal(await search.inputValue(),'')
  assert.ok(await dialog.isVisible())
  await search.fill('隔离')
  assert.equal(await dialog.locator('[data-model]').count(),1)
  await search.press('Enter')
  assert.equal(await search.inputValue(),'')
  assert.equal(await dialog.locator('[data-model].on').getAttribute('data-model'),'local-only')
  assert.equal(await depth.getAttribute('max'),'1')
  await search.press('ArrowUp')
  await search.press('Enter')
  assert.equal(await dialog.locator('[data-model].on').getAttribute('data-model'),'')
  await depth.press('End')
  assert.equal(await depth.getAttribute('aria-valuetext'),'超高')
  await depth.press('ArrowLeft')
  assert.equal(await depth.getAttribute('aria-valuetext'),'最大')
  const mode=dialog.getByRole('switch',{name:'持续工作'})
  await mode.click()
  assert.equal(await mode.getAttribute('aria-checked'),'true')
  await mode.click()
  assert.equal(await dialog.locator('[data-effort].on').getAttribute('data-effort'),'max')
  await button(dialog,'保存').click()
  await dialog.waitFor({state:'hidden'})
  assert.deepEqual(calls.model,[{provider:'codex',model:'',effort:'max',rev:2}])
})

test('编辑冲突后切换成员，合并或撤销只能处理本次编辑区展示的草稿', async t => {
  const { page, calls } = await start(t)
  await visit(page,'规范与配置')
  const editor = page.getByLabel('配置内容')
  const select = async (id: string) => {
    await page.locator('.cfl button').filter({ hasText:id }).first().click()
    await page.getByText('groups/core/members/' + id + '/AGENT.md',{ exact:true }).waitFor()
    await page.locator('.secc textarea:not([readonly])').waitFor()
  }
  await select('en-1')
  calls.conflict = true
  await editor.fill('本窗口自己的编辑')
  await button(page,'保存').click()
  await page.locator('.conf').waitFor()
  await select('re-1')
  calls.config = { member_id:'en-1', rev:'updated', text:'再次更新的规范', draft:'另一窗口的输入', draft_id:'foreign' }
  await select('en-1')
  assert.equal(await editor.inputValue(),'本窗口自己的编辑')
  await button(page,'把草稿存为新修订').click()
  await page.locator('.conf').waitFor({state:'hidden'})
  assert.equal(calls.saves[1].rev,'updated')
  assert.equal(calls.saves[1].draft_id,'draft-local')
  calls.config = { member_id:'co-1', rev:'v1', text:'生效版本', draft:'恢复的草稿', draft_id:'visible' }
  await select('co-1')
  assert.equal(await editor.inputValue(),'恢复的草稿')
  await select('re-1')
  calls.config = { member_id:'co-1', rev:'v2', text:'新版本', draft:'未显示的新草稿', draft_id:'unseen' }
  await select('co-1')
  await button(page,'放弃修改').click()
  await page.locator('.conf').waitFor({state:'hidden'})
  assert.equal(calls.saves[2].draft_id,'visible')
  assert.equal(calls.saves[2].rev,'v2')
  assert.equal(calls.saves[2].text,'新版本')
  await select('ve-1')
  await editor.fill('只在本窗口编辑，尚未保存')
  await select('re-1')
  calls.config = { member_id:'ve-1', rev:'v3', text:'外部改动', draft:'未显示的草稿', draft_id:'other' }
  await select('ve-1')
  assert.equal(await editor.inputValue(),'只在本窗口编辑，尚未保存')
  await button(page,'放弃修改').click()
  await page.locator('.conf').waitFor({state:'hidden'})
  assert.equal(await editor.inputValue(),'外部改动')
  assert.equal(calls.saves.length,3)
})

test('从未保存过的 Codex 自动选型使用目录的默认思考深度', async t => {
  const data = initial()
  data.model = { provider:'codex',model:'',effort:'low',rev:1 }
  data.model_choices = {}
  const { page, calls } = await start(t, data)
  calls.catalogue = {provider:'codex',account:'已登录',models:[
    {id:'',name:'自动选型',efforts:levels,default_effort:'medium'},
  ]}
  await visit(page,'客户端、模型与思考深度')
  const dialog = page.getByRole('dialog')
  await button(dialog,'重新读取模型列表').click()
  await dialog.getByText('选项说明 medium').waitFor()
  assert.equal(await dialog.locator('[data-effort].on').getAttribute('data-effort'),'medium')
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
  await visit(page,'客户端、模型与思考深度')
  const dialog = page.getByRole('dialog')
  const model = dialog.locator('[data-model].on')
  const effort = dialog.locator('[data-effort].on')
  await dialog.locator('[data-effort="persistent"]').click()
  await button(dialog, 'Claude').click()
  await dialog.getByText('已登录 · Claude').waitFor()
  assert.equal(await model.getAttribute('data-model'), 'native-model')
  assert.equal(await effort.getAttribute('data-effort'), 'medium')
  assert.match(await model.innerText(),/native-model[\s\S]*可选推理模型/)
  assert.equal(await dialog.locator('[data-effort]').count(), 3)
  await dialog.locator('[data-model="plain-model"]').click()
  await dialog.getByText('由官方客户端选择').waitFor()
  assert.deepEqual(await dialog.locator('[data-effort] b').allTextContents(), ['原生默认'])
  await button(dialog, 'Codex').click()
  await dialog.getByText('选项说明 persistent').waitFor()
  await button(dialog, 'Claude').click()
  await dialog.getByText('由官方客户端选择').waitFor()
  assert.deepEqual(log.filter(e => e.method === 'models').map(e => e.args), [
    'codex','claude', // 实时卡片核对两个模型账号
    'codex','claude','codex','claude',
  ])
  assert.deepEqual(calls.model, [])
  await button(dialog, '保存').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.deepEqual(calls.model, [{ provider: 'claude', model: 'plain-model', effort: 'default', rev: 2 }])
})

test('未登录、客户端缺失和设置失效均保留原值，刷新后按原修订号保存', async t => {
  const data = initial()
  data.model = { provider: 'claude', model: 'saved', effort: 'high', rev: 17 }
  data.model_choices = {claude:data.model}
  const { page, calls } = await start(t, data)
  calls.catalogue = {
    provider: 'claude', account: '未登录', available: false, models: [],
    error: '未找到 Claude Code',
  }
  await visit(page,'客户端、模型与思考深度')
  const dialog = page.getByRole('dialog')
  const model = dialog.locator('[data-model].on')
  const effort = dialog.locator('[data-effort].on')
  const refresh = button(dialog, '重新读取模型列表')
  await dialog.getByText('未找到 Claude Code').waitFor()
  await dialog.getByText('未登录').waitFor()
  assert.ok(await button(dialog, '保存').isDisabled())
  assert.equal(await model.getAttribute('data-model'), 'saved')
  assert.equal(await dialog.locator('.rq b').first().innerText(),'Claude · saved · 高')
  calls.catalogue = {
    provider: 'claude', account: '已登录', available: true,
    models: [{ id: 'new', name: '新模型', efforts: levels }],
  }
  await refresh.click()
  await dialog.getByText('已选模型当前不可用').waitFor()
  assert.equal(await model.getAttribute('data-model'), 'saved')
  assert.ok(await button(dialog, '保存').isDisabled())
  calls.catalogue.models = [{ id: 'saved', name: '原模型', efforts: levels.slice(0, 2) }]
  await refresh.click()
  await dialog.getByText('当前模型不再支持已选思考选项').waitFor()
  assert.ok(await button(dialog, '保存').isDisabled())
  assert.equal(await effort.getAttribute('data-effort'), 'high')
  await dialog.locator('[data-effort="medium"]').click()
  await button(dialog, '保存').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.deepEqual(calls.model, [{ ...data.model, effort: 'medium' }])
})

test('模型保存后等待读回再关闭，立即重开沿用新档位和修订号', async t => {
  const {page,hold,calls,state}=await start(t)
  const settings=()=>visit(page,'客户端、模型与思考深度')
  const dialog=page.getByRole('dialog')
  await settings()
  await dialog.locator('[data-effort="high"]').click()
  await page.evaluate(()=>{
    const read=window.e0.read
    window.e0.read=params=>{
      performance.mark('保存后刷新工作区')
      return read(params)
    }
  })
  const resume=hold('read')
  try {
    await button(dialog,'保存').click()
    await page.waitForFunction(()=>performance.getEntriesByName('保存后刷新工作区').length>0)
    assert.deepEqual(calls.model,[{provider:'codex',model:'',effort:'high',rev:2}])
    assert.ok(await dialog.isVisible(),'新配置还没读回就能重开旧页签')
    assert.ok(await button(dialog,'保存').isDisabled())
    state.model={...calls.model[0],rev:state.model.rev+1}
    state.model_choices={codex:state.model}
    state.cursor++
  } finally { resume() }
  await dialog.waitFor({state:'hidden'})
  await settings()
  assert.equal(await dialog.locator('[data-effort].on').getAttribute('data-effort'),'high')
  await button(dialog,'保存').click()
  await dialog.waitFor({state:'hidden'})
  assert.deepEqual(calls.model[1],{provider:'codex',model:'',effort:'high',rev:3})
})

test('编辑时收到其他窗口的模型变更，保留打开时的修订号与未保存的草稿', async t => {
  const { page, calls, event, state } = await start(t)
  await visit(page,'客户端、模型与思考深度')
  const dialog = page.getByRole('dialog')
  await dialog.getByText('选项说明 low').waitFor()
  state.model = { provider: 'claude', model: 'changed', effort: 'high', rev: 3 }
  await event({ seq: ++state.cursor, kind: 'model.selected', data: {} })
  await dialog.getByText('Claude · changed · high').waitFor()
  const model = dialog.locator('[data-model].on')
  await dialog.locator('[data-model="local-only"]').click()
  await button(dialog, '保存').click()
  await dialog.locator('.feedback').filter({hasText:'另一处已经修改模型配置'}).waitFor()
  assert.equal(await model.getAttribute('data-model'), 'local-only')
  assert.equal(calls.model[0].rev, 2)
  await button(dialog, '取消').click()
})

test('成果按版本读取纠正、修复与原例回归证据，保留旧判断并可回到原消息', async t => {
  const data = initial()
  data.messages.push({ id: 'human', seq: 1, author: 'human', goal_id: '', text: '请核对', created_at: at })
  data.tasks.push({ id: 'task', message_id: 'human', goal_id: '', member_id: 'co-1',
    status: '已完成', created_at: at, updated_at: at, title: '核对', rev: 3 })
  const common = { goal_id: '', task_id: 'task', member_id: 'en-1', file: true }
  data.artifacts = [
    { ...common, id: 'r1', name: '原成果', status: '需要修正', created_at: at,
      trace: [{ id: 'v1', member_id: 've-1', kind: 'verification.submitted', created_at: at,
        observed: '旧的判断', stale: true, verdict: 'supported' }] },
    { ...common, id: 'r2', name: '修复成果', status: '已验证', created_at: at + 99, supersedes: 'r1',
      trace: [
        { id: 'c1', member_id: 'ch-3', kind: 'result.correction', created_at: at + 1, category: 'team_error',
          text: '遗漏空值处理', trigger: 'human', trigger_goal_id: '', corrects: 'v1' },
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
  await visit(page,'交付成果')
  await page.locator('#card button.row').filter({hasText:'修复成果'}).click()
  const dialog = page.locator('#card')
  const proof=dialog.locator('.artifact-event')
  await proof.getByText('独立复测').waitFor()
  for (const text of ['团队误判', '执行缺陷', '空值通过', '非空值通过', '未验其他平台', '目标第 1 版']) {
    await proof.getByText(text, { exact: true }).waitFor()
  }
  await dialog.getByText(/原例复测 · 回归复测 · 退出码 0/).click()
  assert.equal(await dialog.locator('img').count(), 0)
  assert.match(await dialog.locator('pre').last().innerText(), /onerror=/)
  await button(dialog, '打开原件').click()
  assert.deepEqual(calls.requested, ['r2'])
  await dialog.getByRole('button', { name: /上一版/ }).click()
  await dialog.getByText('旧版本').waitFor()
  await dialog.getByText('旧的判断').waitFor()
  assert.equal(await proof.getByText('已验证').count(),0)
  assert.equal(await dialog.getByRole('button',{name:/下一版.*已验证/}).count(),1)
  await dialog.getByRole('button', { name: /下一版/ }).click()
  await button(dialog,'查看原消息').click()
  await page.locator('#msg-human.located').waitFor()
  const traces = log.filter(e => e.method === 'read').map(e => (e.args as { artifact_id?: string })?.artifact_id)
  assert.deepEqual(traces.filter(Boolean), ['r2', 'r1', 'r2'])
})

test('跟进总开关与单项撤销分开，普通对话持续可用', async t => {
  const data = initial()
  data.follows = [
    { id: 'a', goal_id: '', kind: 'watch', text: '关注文件', status: '有效', rev: 5 },
    { id: 'b', goal_id: '', kind: 'reminder', text: '到点提醒', status: '有效', rev: 1, due_at: at },
    { id: 'c', goal_id: '', kind: 'preference', text: '按要求组织', status: '有效', rev: 2 },
  ]
  const { page, calls } = await start(t, data)
  await visit(page,'跟进与记忆')
  await page.getByRole('switch',{name:'暂停全部跟进'}).click()
  await page.locator('#card [role=switch][aria-checked=true]').waitFor()
  assert.equal(calls.controls[0].id, '')
  assert.match(await page.locator('#item-c').innerText(),/长期有效/)
  await button(page.locator('#item-a'), '撤销').click()
  await page.locator('#item-a').waitFor({ state: 'hidden' })
  assert.equal(calls.controls[1].id, 'a')
  assert.equal(calls.controls[1].rev, 5)
  await conversation(page)
  await page.getByLabel('发给核心群',{exact:true}).fill('继续讨论')
  await button(page, '发送').click()
  await receipt(page)
  assert.equal(calls.sends[0].text, '继续讨论')
})

test('跨页历史搜索与订阅重读不重复消息，富文本输入不执行', async t => {
  const data = initial()
  data.messages = Array.from({ length: 8 }, (_, i) => ({
    id: 'm' + i, goal_id: '', created_at: at, seq: i + 1, author: 'core', member_id: 'en-1',
    text: i === 0 ? '<img src=x onerror=alert(1)>' : '测试输入 ' + i,
  }))
  data.cursor = 8
  const { page, event } = await start(t, data)
  await conversation(page)
  assert.equal(await page.locator('.msg').count(), 4)
  await button(page, '查看更早的消息').click()
  await page.locator('#msg-m0').waitFor()
  assert.equal(await page.locator('.msg').count(), 8)
  assert.equal(await page.locator('#msg-m0 img').count(), 0)
  assert.match(await page.locator('#msg-m0 .tx').innerText(), /onerror/)
  await page.keyboard.press('Control+k')
  await page.getByLabel('搜索内容').fill('测试输入 2')
  await page.getByRole('dialog').getByText('测试输入 2').click()
  await page.locator('#msg-m2.located').waitFor()
  data.messages.push({ id: 'new', created_at: at, goal_id: '', seq: 9, author: 'host', text: '本机提醒' })
  data.cursor++
  for (let i = 0; i < 3; i++) await event({ seq: 9, kind: 'message', data: {} })
  await page.locator('#msg-new').waitFor()
  assert.equal(await page.locator('.msg').count(), 9)
})

test('建立目标后保留总对话中的起点、提议和答复，授权与交付仍在目标中', async t => {
  const data = goalData()
  const p = data.goals[0]
  for (const message of data.messages) message.goal_id = ''
  for (const decision of data.decisions) decision.conversation_id = ''
  data.notices[0].goal_id = ''
  data.tasks.push({ id: 'job', goal_id: p.id, conversation_id: '', message_id: 'first',
    member_id: 'en-1', status: '执行中', progress: '执行中', title: '校对',
    rev: 1, created_at: at, updated_at: at })
  data.messages[0].task_id = 'job'
  data.messages[1].artifact_id = 'result-a'
  data.messages[1].receipt_count = 6
  data.messages[1].receipts = ['r1', 'r2', 'r3']
  data.artifacts[0].message_id = 'ask'
  data.artifacts[0].conversation_id = ''
  const { page, calls } = await start(t, data)
  await conversation(page)
  await button(page,'全部 6 条记录').waitFor()
  await receipt(page)
  assert.equal(await page.locator('#msg-first').getByText('执行中').count(), 1)
  await button(page.locator('#msg-ask'), '交付成果').click()
  await page.locator('#card').getByText('检测结果',{exact:true}).first().waitFor()
  await button(page, '查看交付消息').click()
  await page.locator('#msg-ask.located').waitFor()
  await button(page, '在目标与授权中查看').click()
  await button(page.locator('#card'),'本机验证').click()
  await page.locator('#s-goal').click()
  await page.locator('#s-goal').getByText('运行校验', { exact: true }).waitFor()
  await page.locator('#card .back').click()
  await page.locator('#s-und').click()
  await page.locator('#s-und').getByText('去回答').click()
  await page.locator('#msg-ask.located').waitFor()
  await button(page, '定稿').click()
  await button(page.locator('#msg-ask .dec'),'回复').click()
  await page.locator('.msg.me .bub').filter({ hasText: '定稿' }).waitFor()
  assert.equal(calls.sends[0].goal_id, '')
  assert.equal(calls.sends[0].reply_to, 'ask')
  await visit(page,'决策记录')
  await page.locator('#card button.row').filter({hasText:'扩大范围'}).click()
  await page.locator('#msg-decide.located').waitFor()
  await button(page, '在目标与授权中查看').click()
  await button(page.locator('#card'),'本机验证').click()
  await page.locator('#s-task').click()
  await page.locator('#s-task button.row').filter({hasText:'校对'}).click()
  await button(page, '一起处理').click()
  await page.getByLabel('发给核心群',{exact:true}).fill('核对原件')
  await button(page, '发送').click()
  await page.locator('.msg.me .bub').filter({ hasText: '核对原件' }).waitFor()
  const followup = calls.sends[1]
  assert.equal(followup.goal_id, p.id)
  assert.equal(followup.task_id, 'job')
  assert.equal(followup.reference, 'first')
  assert.equal(followup.reply_to, undefined)
})

test('远程搜索、旧消息定位和断开后的补读都保留分页边界', async t => {
  const data = initial()
  const message = (n: number): Message => ({
    seq: n * 3 + 1, id: 'row-' + n, goal_id: '', text: '原始材料 ' + n, created_at: at, author: 'human',
  })
  data.messages = Array.from({ length: 12 }, (_, i) => message(i))
  const { page, event } = await start(t, data)
  await conversation(page)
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
    await page.locator('#turn-row-' + id).waitFor()
  }
  assert.equal(await page.locator('.talk-turn').count(), 12)
  await button(page,'全部展开').click()
  assert.equal(await page.locator('.msg').count(), 12)
  assert.equal(await button(page, '查看更早的消息').count(), 0)
  for (let i = 12; i < 20; i++) data.messages.push(message(i))
  data.cursor = 20
  await event({ seq: 20, kind: 'message', data: {} })
  await page.locator('#msg-row-19').waitFor()
  await button(page, '查看更早的消息').click()
  await page.locator('#turn-row-15').waitFor()
  await button(page,'全部展开').click()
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
    { id: 'human', seq: 1, goal_id: '', text: '**按原话展示**', author: 'human', created_at: at },
    { id: 'answer', seq: 2, goal_id: '', text: body, author: 'core', member_id: 'en-1', created_at: at },
  )
  const { page } = await start(t, data)
  await conversation(page)
  const answer = page.locator('#msg-answer .tx')
  assert.equal(await page.locator('#msg-human .bub').innerText(), '按原话展示')
  assert.equal(await page.locator('#msg-human .bub strong').innerText(), '按原话展示')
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
  data.messages.push({ id: 'table', seq: 1, goal_id: '', author: 'core', member_id: 'en-1', created_at: at,
    text: ['核对结果', '| 条件 | 预期 | 实测 | 范围 | 次数 | 处理 |', '| :--- | :---: | ---: | --- | --- | --- |',
      '| **空值** | a\\|b | `ok` | 本地 | 2 | <img src=x onerror=alert(1)> |',
      '表后文字', '', '目标 | 数量', '--- | ---:', '甲 | 1', '', '```', '| 示例 |', '| --- |', '```'].join('\n') })
  const { page } = await start(t, data)
  await page.setViewportSize({ width: 720, height: 540 })
  await conversation(page)
  const answer = page.locator('#msg-table .tx')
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

test('完整目标号、长名称和构建哈希保留全文，不挤压场景与工作卡', async t => {
  const data = goalData()
  const p = data.goals[0]
  p.id = 'GOAL-0123456789abcdef'
  p.build = 'b'.repeat(64)
  p.name = '核对输入'.repeat(28)
  p.progress = '保留每条消息的顺序和出处'.repeat(35)
  const { page } = await start(t, data)
  await button(page, '全部目标').click()
  const row=page.locator('.goal-option')
  assert.equal(await row.locator('.mono').getAttribute('title'),p.build)
  assert.equal(await row.locator('small').first().getAttribute('title'),p.progress)
  assert.ok(await row.evaluate(n=>n.scrollWidth===n.clientWidth))
  assert.ok(await row.locator('.grow button b').evaluate(n=>getComputedStyle(n).whiteSpace==='normal'))
  await row.locator('.grow button').first().click()
  await page.locator('.goal-title').waitFor()
  assert.doesNotMatch(await page.locator('#card').innerText(),new RegExp(p.id))
  await page.locator('#s-goal').click()
  await page.locator('#s-goal .body-details summary').click()
  assert.match(await page.locator('#s-goal').innerText(),new RegExp(p.id))
  await page.locator('#card .back').click()
  assert.equal(await page.locator('.goal-title').textContent(),p.name)
  for(const width of [1440,1024,720]){
    await page.setViewportSize({width,height:720})
    for(const part of ['#card .in','#brand','#tr','#talk .bar2']){
      assert.equal(await page.locator(part).evaluate(n=>n.scrollWidth-n.clientWidth),0,part)
    }
    assert.ok(await page.locator('.goal-title').evaluate(n=>n.clientHeight<60))
  }
})

test('起点用原消息时间，未变更的授权逐项保留提议和总对话来源', async t => {
  const data = goalData()
  const goal = data.goals[0]
  const goal_id = goal.id
  const received = new Date(2026, 7, 2, 8, 45).getTime()
  goal.origin_at = received
  data.messages[0].created_at = received
  data.messages[2].goal_id = ''
  data.decisions[1].conversation_id = ''
  data.decisions[1].status = '已批准'
  goal.grant = { roots: ['/tmp/资料', '/tmp/归档'] }
  data.revisions.push(
    { kind: 'grant', goal_id, message_id: 'first', conversation_id: '', rev: 1, created_at: at, text: '', grant },
    { kind: 'grant', goal_id, message_id: 'decide', conversation_id: '', rev: 2,
      created_at: at + 1000, text: '', grant: { roots: ['/tmp/资料'] } },
    { kind: 'grant', goal_id, rev: 3, created_at: at + 2000, text: '', grant: goal.grant },
  )
  const { page } = await start(t, data)
  await button(page, '全部目标').click()
  await page.locator('.goal-option .grow button').first().click()
  await page.locator('#s-story').click()
  assert.match(await page.locator('.story .sn small').first().innerText(), /08-02 08:45/)
  await page.locator('#card .back').click()
  await page.locator('#s-auth').click()
  await page.locator('.sources>summary').click()
  const rows=page.locator('.sources p.origin')
  assert.match(await rows.filter({ hasText: '/tmp/归档' }).innerText(), /清禾 · /)
  await rows.filter({ hasText: '/tmp/资料' }).getByRole('button', { name: /已批准 · 扩大范围/ }).click()
  await page.locator('#msg-decide.located').waitFor()
})

test('观测讨论转到工作区保留已有草稿与引用，兼容旧版单条引用', async t => {
  const state = initial()
  const original = { seq: 1, id: 'old', text: '旧记录', author: 'human' as const, created_at: at, goal_id: '' }
  state.messages = [
    { ...original, reference: 'previous' },
    { ...original, id: 'new', seq: 2, reference: 'secondary', references: ['first','second'] },
  ]
  const { page, calls, log } = await start(t, state)
  assert.deepEqual(await page.locator('.ref-details .msg-ref span').allTextContents(), ['previous','secondary','first','second'])
  assert.doesNotMatch(await page.locator('#msgs').innerText(),/previous|secondary|first|second/)
  const composer = page.getByLabel('发给核心群',{exact:true})
  await composer.fill('此前草稿')
  await button(page,'打开团队').click()
  assert.ok(log.some(c => c.method === 'openMonitor'))
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav', {
    detail: { goal_id: '', draft: '继续核对', references: ['task','action'] },
  })))
  await page.locator('#tray .ref').nth(1).waitFor()
  assert.equal(await composer.inputValue(), '此前草稿\n继续核对')
  assert.deepEqual(await page.locator('#tray .ref').evaluateAll(es=>es.map(e=>e.getAttribute('title'))), ['task','action'])
  await button(page, '发送').click()
  await page.locator('.ref-details .msg-ref span').nth(5).waitFor({state:'attached'})
  assert.deepEqual(calls.sends[0].references, ['task','action'])
  assert.equal(calls.sends[0].task_id, undefined)
})

test('F1 按目标打开 W2，追加引用只列所属目标，原总对话中的跨目标单引用和附件仍可发送', async t => {
  const data = goalData()
  data.goals.push({ ...data.goals[0], id:'goal-b', name:'另一份核对' })
  data.artifacts.push({ ...data.artifacts[0], id:'result-b', goal_id:'goal-b', name:'其他目标的成果' })
  const { page, calls } = await start(t,data)
  const composer = page.getByLabel('发给核心群',{exact:true})
  await composer.fill('总对话中的草稿')
  await page.locator('input[type=file]').setInputFiles({ name:'原稿.png', mimeType:'image/png', buffer:Buffer.alloc(36) })
  await button(page,'移除 原稿.png').waitFor()
  await button(page,'引用对象').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('另一份核对',{exact:true}).click()
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav',{ detail:{ goal_id:'goal-a' } })))
  await page.locator('#threads .thr.on[data-goal="goal-a"]').waitFor()
  await button(page,'引用对象').click()
  await dialog.getByPlaceholder('搜索对象或 ID').fill('card-a')
  await dialog.getByText('检查哪一个？',{exact:true}).click()
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('nav',{ detail:{
    goal_id:'goal-a', draft:'复核这项工作', references:['task-a','action-a'],
  }})))
  await page.locator('#tray [title="action-a"]').waitFor()
  assert.equal(await composer.inputValue(),'复核这项工作')
  await button(page,'引用对象').click()
  await dialog.getByRole('button',{name:/再显示/}).click()
  await dialog.getByText('检测结果',{exact:true}).waitFor()
  assert.doesNotMatch(await dialog.innerText(),/另一份核对|其他目标的成果/)
  await dialog.getByText('检测结果',{exact:true}).click()
  await button(page,'发送').click()
  await page.locator('.msg.me .process').last().click()
  await page.locator('.msg.me .rc').last().waitFor()
  assert.equal(calls.sends[0].goal_id,'goal-a')
  assert.deepEqual(calls.sends[0].references,['card-a','task-a','action-a','result-a'])
  assert.deepEqual(calls.sends[0].media,[])
  await button(page.locator('#threads'),'总对话').click()
  await page.locator('#tray [title="goal-b"]').waitFor()
  assert.equal(await composer.inputValue(),'总对话中的草稿')
  await button(page,'发送').click()
  await page.locator('.ref-details .msg-ref').getByText('goal-b').waitFor({state:'attached'})
  assert.equal(calls.sends[1].goal_id,'')
  assert.equal(calls.sends[1].reference,'goal-b')
  assert.deepEqual(calls.sends[1].media,['attachment-0'])
})

test('F1 回到总对话保留草稿，普通跨目标引用不混入经过归属校验的引用列表', async t => {
  const data = goalData()
  data.artifacts.push({ ...data.artifacts[0], id:'general', goal_id:'', name:'总对话的成果' })
  const { page, calls } = await start(t,data)
  const composer = page.getByLabel('发给核心群',{exact:true})
  const discuss = (draft: string, references: string[]) => page.evaluate(detail =>
    window.dispatchEvent(new CustomEvent('nav', { detail })), { goal_id:'', draft, references })
  await composer.fill('原始草稿')
  await page.locator('input[type=file]').setInputFiles({ name:'原件.png', mimeType:'image/png', buffer:Buffer.alloc(36) })
  await button(page,'移除 原件.png').waitFor()
  await button(page,'引用对象').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('本机验证',{exact:true}).click()
  await discuss('只追加正文',[])
  await page.waitForFunction(() => document.querySelector<HTMLTextAreaElement>('#say')?.value.endsWith('只追加正文'))
  assert.deepEqual(await page.locator('#tray .ref').evaluateAll(es=>es.map(e=>e.getAttribute('title'))),['goal-a'])
  await discuss('补充证据',['action'])
  await page.locator('#tray [title="action"]').waitFor()
  assert.deepEqual(await page.locator('#tray .ref').evaluateAll(es=>es.map(e=>e.getAttribute('title'))),['goal-a','action'])
  await button(page,'引用对象').click()
  await dialog.getByText('总对话的成果',{exact:true}).waitFor()
  assert.doesNotMatch(await dialog.innerText(),/本机验证|检测结果/)
  await dialog.getByText('总对话的成果',{exact:true}).click()
  await button(page,'发送').click()
  await page.locator('.ref-details .msg-ref').getByText('general').waitFor({state:'attached'})
  assert.equal(calls.sends[0].text,'原始草稿\n只追加正文\n补充证据')
  assert.equal(calls.sends[0].reference,'goal-a')
  assert.deepEqual(calls.sends[0].references,['action','general'])
  assert.deepEqual(calls.sends[0].media,['attachment-0'])
})

test('W1 从真实群数进入对应目标的观测窗口，不误进沟通', async t => {
  const data = goalData()
  data.goals[0].group_count = 3
  data.goals[0].member_count = 12
  const { page, log } = await start(t, data)
  await button(page, '全部目标').click()
  await button(page, '3 个工作群 + 核心群 · 12 人').click()
  assert.ok(await page.locator('.goal-option').isVisible())
  assert.deepEqual(log.find(c => c.method === 'openMonitor')?.args, { page: 'groups', goal_id: 'goal-a' })
})

test('W1 默认与保留版本来自宿主，与目标上一次实际运行的版本分开', async t => {
  const state = goalData()
  state.version = { current:'v1+'+'c'.repeat(64), retained:['v1+'+'a'.repeat(64),'v1+'+'b'.repeat(64)] }
  state.goals[0].build = state.version.retained[0]
  const { page, log, calls } = await start(t,state)
  await button(page,'全部目标').click()
  assert.equal(await page.locator('#versions').count(),0)
  assert.equal(await page.locator('.goal-option .mono').first().getAttribute('title'),state.version.retained[0])
  await page.setViewportSize({ width:780, height:580 })
  assert.ok(await page.locator('#card .in').evaluate(el => el.scrollWidth <= el.clientWidth))
  await visit(page,'版本与换版')
  await page.locator('#s-run').waitFor()
  assert.equal(await page.locator('.facts .fact').count(),6)
  assert.equal(await page.locator('.build-summary .mono').first().getAttribute('title'),state.version.current)
  await page.locator('#card .body-details summary').first().click()
  assert.ok((await page.locator('#card .body-details').first().innerText()).includes(state.version.retained.join('、')))
  await button(page,'查看版本记录与成果').click()
  assert.deepEqual(log.find(c => c.method === 'openMonitor')?.args,{ page:'versions' })
  assert.deepEqual(calls.sends,[])
})

test('已完成目标可查记录，归档任务和数百目标每次多显示三十条',async t=>{
  const state=goalData()
  const original=state.goals[0]
  original.status='已完成'
  for(let i=1;i<=200;i++){
    state.goals.push({...original,id:'g-'+i,name:'归档目标 '+i})
    state.tasks.push({id:'t-'+i,title:'核查内容 '+i,status:'已完成',rev:1,goal_id:original.id,
      message_id:'ask',member_id:'co-1',created_at:at,updated_at:at+i})
  }
  const {page}=await start(t,state)
  await button(page,'全部目标').click()
  const list=page.locator('#card .goal-option')
  await list.nth(7).waitFor()
  assert.equal(await list.count(),8)
  await page.getByRole('button',{name:/再显示 30 条 · 共 201 条/}).click()
  assert.equal(await list.count(),38)
  await page.getByPlaceholder('查找目标').fill('本机验证')
  await list.getByTitle(original.name).click()
  const panel=page.locator('#card')
  await panel.getByText(/成果和记录都已保留/).waitFor()
  assert.equal(await button(panel,'修改').count(),0)
  assert.equal(await button(panel,'暂停目标').count(),0)
  await page.locator('#s-task').click()
  const tasks=panel.locator('#s-task')
  assert.equal(await tasks.locator('.row').count(),5)
  await tasks.getByRole('button',{name:/再显示 30 条/}).click()
  assert.equal(await tasks.locator('.row').count(),35)
  await tasks.getByPlaceholder('查找任务').fill('核查内容 100')
  assert.equal(await tasks.locator('.row').count(),1)
  assert.equal(await page.locator('#say').isEditable(),true)
  await page.locator('#destination').click()
  await page.locator('#thread-list button[data-goal="'+original.id+'"]').click()
  await conversation(page)
  assert.equal(await page.locator('#say').isEditable(),false)
  assert.equal(await page.locator('#msgs .ops .op,#msgs .mact .reply').count(),0)
  await page.locator('#fold').click()
  await panel.locator('.back').click()
  await panel.locator('#s-auth').click()
  await panel.getByText('添加目录').waitFor()
  assert.equal(await panel.getByText('添加目录').isDisabled(),true)
})

test('观测和研究在抽屉内定位，不显示跨窗标志，键盘可选择',async t=>{
  const {page}=await start(t,goalData())
  await page.locator('#cmd').click()
  const query=page.locator('#pq')
  await query.fill('团队')
  await page.locator('#pl .pi.on').getByText('团队').waitFor()
  assert.equal(await page.locator('#pl .pi.on .external').count(),0)
  await query.fill('研究')
  await page.locator('#pl .pi.on').getByText('研究',{exact:true}).waitFor()
  assert.equal(await page.locator('#pl .pi.on .external').count(),0)
  await query.fill('定期检查')
  await page.locator('#pl .pi.on').getByText('定期检查').waitFor()
  assert.equal(await page.locator('#pl .pi.on .external').count(),0)
  await query.press('Enter')
  await page.locator('#pq').waitFor({state:'hidden'})
  await page.locator('#card').getByText('定期检查',{exact:true}).first().waitFor()
})

test('变更目标修订时保留正在确认的原版本，窄窗重排后仍能核对和取消', async t=>{
  const {page,state,calls,event}=await start(t,goalData())
  await button(page,'全部目标').click()
  await page.locator('.goal-option').getByTitle('本机验证',{exact:true}).click()
  await button(page,'终止').click()
  const panel=page.locator('#confirm')
  await panel.getByLabel('原因').fill('保留旧版')
  await page.setViewportSize({width:720,height:540})
  await page.waitForFunction(()=>{
    const box=document.querySelector('#confirm')?.getBoundingClientRect()
    return box&&box.left>=16&&box.right<=innerWidth-16&&box.top>=16&&box.bottom<=innerHeight-16
  })
  state.goals[0].rev++
  state.goals[0].name='核对更新版'
  await event({seq:++state.cursor,kind:'goal.changed',data:{}})
  await page.locator('.goal-title').filter({hasText:'核对更新版'}).waitFor()
  assert.match(await panel.innerText(),/本机验证/)
  assert.equal(calls.controls.length,0)
  await button(panel,'终止').click()
  await panel.getByRole('alert').filter({hasText:'目标已更新'}).waitFor()
  assert.equal(calls.controls[0].rev,5)
  assert.equal(await panel.getByLabel('原因').inputValue(),'保留旧版')
  await page.keyboard.press('Escape')
  await panel.waitFor({state:'hidden'})
  await button(page,'终止').click()
  await panel.getByText(/核对更新版/).waitFor()
  assert.equal(await panel.getByLabel('原因').inputValue(),'')
  await button(panel,'取消').click()
  assert.equal(calls.controls.length,1)
})

test('新目标直接建立并携带原话、名称与附件，失败重试不会重复建立',async t=>{
  const {page,calls}=await start(t)
  await button(page.locator('#brand'),'新目标').click()
  const form=page.getByRole('dialog',{name:'新目标'})
  const submit=button(form,'建立目标')
  assert.equal(await submit.isDisabled(),true)
  assert.doesNotMatch(await form.innerText(),/授权|指纹/)
  await form.getByLabel('想做成什么').fill('核对样本\n保留原始材料')
  await form.getByLabel('名称',{exact:true}).fill('材料核对')
  await form.locator('input[type=file]').setInputFiles({name:'样本.json',mimeType:'application/json',buffer:Buffer.from('{}')})
  await form.getByText('样本.json').waitFor()
  calls.fail=true
  await submit.click()
  await form.getByRole('alert').waitFor()
  await submit.click()
  await form.waitFor({state:'hidden'})
  await page.locator('#talk.open').getByText('核对样本',{exact:false}).first().waitFor()
  assert.equal(calls.sends.length,2)
  assert.deepEqual(calls.sends[0],calls.sends[1])
  assert.deepEqual(calls.sends[0].new_goal,{name:'材料核对'})
  assert.equal(calls.sends[0].text,'核对样本\n保留原始材料')
  assert.deepEqual(calls.sends[0].media,['attachment-0'])
  assert.equal(calls.controls.length,0)
  await page.locator('#card').getByText('材料核对',{exact:true}).first().waitFor()
  await visit(page,'新目标')
  await button(form,'取消').click()
})
async function checkHeader(page:Page){
  const bar=page.locator('.workspace-bar')
  assert.equal(await bar.locator('#brand .wn').evaluate(el=>getComputedStyle(el).backgroundColor),'rgba(0, 0, 0, 0)')
  assert.equal(await bar.locator('#brand .wn').evaluate(el=>getComputedStyle(el).boxShadow),'none')
  await checkTone(button(bar,'全部目标'),'normal',30)
  await checkTone(button(bar,'新目标'),'primary',30)
  const pills=await bar.locator('button.pill').all()
  assert.equal(pills.length,5)
  for(const pill of pills){
    await checkTone(pill,await pill.getAttribute('id')==='cmd'?'command':'glass',38)
    assert.match(await pill.evaluate(el=>getComputedStyle(el).backdropFilter),/blur\(18px\)/)
  }
}

test('启动、换版和连接失败沿用正式顶栏，暂不可用的按钮禁用，失败可重试',async t=>{
  const {page,hold,event}=await start(t)
  const release=hold('read')
  await page.emulateMedia({reducedMotion:'reduce'})
  await page.reload()
  async function verify(label:string){
    await button(page,label).waitFor()
    await checkHeader(page)
    await checkButtons(page,label)
    const enabled=page.locator('.workspace-bar button:enabled')
    assert.deepEqual(await enabled.allInnerTexts(),label==='无法连接宿主'?['重新连接']:[])
    for(const width of [720,981,1121,1141,1280]){
      await page.setViewportSize({width,height:800})
      const gaps=await page.evaluate(()=>{
        const [brand,center,tr,cmd,label]=['#brand','.connection','#tr','#cmd','#cmd span']
          .map(sel=>document.querySelector(sel)!.getBoundingClientRect())
        const text=document.querySelector('#cmd span')!
        return [center.left-brand.right,tr.left-center.right,cmd.right-label.right,text.clientWidth-text.scrollWidth]
      })
      assert(gaps.every(x=>x>=0),JSON.stringify({label,width,gaps}))
    }
    if(process.env.E0_SCREENS)await page.screenshot({path:process.env.E0_SCREENS+'/'+label+'.png'})
  }
  await verify('正在连接宿主')
  await page.evaluate(()=>{window.e0.system=async()=>({directory:'',build:'test',status:'upgrading'})})
  await event({kind:'desktop.background',seq:1,data:{}})
  await verify('正在换版')
  await page.evaluate(()=>{window.e0.system=async()=>{throw new Error('隔离测试断开连接')}})
  await event({kind:'desktop.background',seq:2,data:{}})
  await verify('无法连接宿主')
  const retry=button(page,'重新连接')
  await checkTone(retry,'primary',32)
  await page.evaluate(()=>{window.e0.system=async()=>({directory:'',build:'test',status:'active'})})
  await retry.click()
  release()
  await button(page,'搜索或前往').waitFor()
  await page.mouse.move(2,2)
  await checkHeader(page)
  assert.equal(await page.locator('.workspace-bar button:disabled').count(),0)
})

test('按钮按用途着色，个人外观、选中项、目标跳转与顶栏符合第 33 条',async t=>{
  const {page}=await start(t,goalData())
  await page.emulateMedia({reducedMotion:'reduce'})
  await checkButtons(page,'工作区')
  await checkHeader(page)
  await visit(page,'宿主与版本')
  await checkTone(button(page,'停止宿主'),'danger')
  await visit(page,'外观')
  const prefs=page.locator('#appearance')
  const pick=button(prefs,'选择图片…'),remove=button(prefs,'不使用图片')
  await checkTone(pick,'primary',32)
  await checkTone(remove,'normal',32)
  await checkTone(button(prefs,'恢复默认'),'normal',22)
  await checkButtons(page,'设置与外观')
  await pick.hover()
  await checkTone(pick,'primaryHover')
  await remove.hover()
  await checkTone(remove,'hover')
  await page.keyboard.press('Tab')
  await pick.focus()
  assert.equal(await pick.evaluate(el=>getComputedStyle(el).outlineStyle),'solid')
  const goals=button(page,'全部目标')
  await goals.click()
  await page.mouse.move(2,2)
  await checkTone(goals,'primary')
  const row=page.locator('.goal-option').first()
  const color=await row.locator('.tile').evaluate(el=>getComputedStyle(el).getPropertyValue('--c'))
  assert.match(color,/^#\w{6}$/)
  const jump=button(row,'本机验证'),text='color-mix(in srgb,'+color+' 80%,#15243e)'
  await checkTone(jump,['color-mix(in srgb,'+color+' 11%,transparent)',text])
  await jump.hover()
  await checkTone(jump,['color-mix(in srgb,'+color+' 18%,transparent)',text])
  await checkButtons(page,'目标列表')
})

test('个人卡片不向使用者提供设计规范页',async t=>{
  const {page}=await start(t)
  await page.locator('.home .me .face').click()
  await page.locator('#card .profile-line').waitFor()
  assert.doesNotMatch(await page.locator('#card').innerText(),/外观|手机访问|模型账号|签名密钥|宿主与版本|登录时启动|设计规范/)
  await visit(page,'宿主与版本')
  await page.locator('#card').getByText('版本与换版',{exact:true}).waitFor()
  assert.equal(await page.getByText('设计规范',{exact:true}).count(),0)
})

function searchData(){
  const data=initial()
  data.messages=Array.from({length:80},(_,i)=>({id:'match-'+i,seq:i+1,goal_id:'',text:'建立材料记录 '+i,
    author:'human',created_at:at+i}))
  data.message_count=80
  data.cursor=80
  data.collaboration={groups:[],roster:[],runs:[],assignments:[],sessions:[],health:[],
    signals:{received:0,clusters:0,opened:0,today:0},
    changes:['goal.created','group.created'].map((kind,i)=>({kind,id:'change-'+i,at:at+i,
      goal_id:'',group_id:'core',group_name:'核心群',member_id:'co-1',task_id:''}))}
  return data
}

test('工作区搜索以唯一加载行加未加载消息计数，翻页后八十二条不变',async t=>{
  const {page}=await start(t,searchData())
  await page.locator('#cmd').click()
  await page.locator('#pq').fill('建立')
  const section=page.locator('#pl [data-section="对话"]')
  await section.locator('.pg small').getByText(/^8[02]$/).waitFor()
  assert.equal(await section.locator('.pg small').innerText(),'82')
  assert.equal(await section.locator('.pi').count(),5)
  await section.getByText('查看全部 82 条 ›',{exact:true}).click()
  for(let step=0;step<8&&!await section.getByText('建立材料记录 0',{exact:true}).count();step++){
    await section.locator('.more2').first().click()
  }
  await section.getByText('建立材料记录 0',{exact:true}).waitFor()
  assert.equal(await section.locator('.pg small').innerText(),'82')
  assert.equal(await section.locator('.pi').count(),82)
  assert.equal(await section.getByText('建立群 · 核心群 · co-1',{exact:true}).count(),1)
})

test('对话搜索仅列当前目标实际打开过的消息，输入后先五条再展开',async t=>{
  const {page,log}=await start(t,searchData())
  await conversation(page)
  await button(page,'搜索对话').click()
  const list=page.locator('#pl')
  await list.waitFor()
  assert.equal(await list.locator('.pi').count(),0)
  await page.locator('#pq').fill('建立')
  await list.locator('.pg small').getByText('80',{exact:true}).waitFor()
  assert.equal(await list.locator('.pi').count(),5)
  await list.getByText('查看全部 80 条 ›',{exact:true}).click()
  assert.equal(await list.locator('.pi').count(),20)
  await list.getByText('建立材料记录 62',{exact:true}).click()
  await page.locator('#msg-match-62.located').waitFor()
  await button(page,'搜索对话').click()
  await list.getByText('建立材料记录 62',{exact:true}).waitFor()
  assert.equal(await list.locator('.pi').count(),1)
  const reads=log.filter(x=>x.method==='read'&&(x.args as {query?:string}).query==='建立')
  assert.ok(reads.length&&reads.every(x=>(x.args as {goal_id:string}).goal_id===''))
})

test('工作区搜索分开同名目标，成员编号仅用于查找，复跑群用验证图标',async t=>{
  const data=searchData()
  const base=goalData().goals[0]
  data.goals.push({...base,id:'e0-self',name:'交付复核'},{...base,id:'elsewhere',name:'交付复核'})
  data.collaboration!.groups.push({id:'retest',goal_id:'e0-self',kind:'work',name:'复跑：原始样例',
    created_at:at,total:1,done:0,active:0,waiting:0,mission:'核对',exit_when:'已验证',creator:'co-1',temporary:1,status:'active'})
  const {page}=await start(t,data)
  await page.locator('#cmd').click()
  const q=page.locator('#pq'),list=page.locator('#pl')
  await q.fill('复跑：')
  const shield=list.locator('[data-section="群"] .pi .tile svg').first()
  assert.equal(await shield.getAttribute('data-icon'),'shieldok')
  assert.equal(await shield.locator('path').count(),2)
  await q.fill('交付复核')
  assert.equal(await list.locator('[data-section="目标"] .pi').count(),2)
  await q.fill('co-1')
  const member=list.locator('[data-section="成员"] .pi').first()
  assert.equal(await member.getAttribute('title'),'协调者')
})

test('搜索超过 176 条时空态仅最近和前往，按目标合并同名，已释放仅直接命中且末列',async t=>{
  const view=goalData()
  view.collaboration={
    groups:Array.from({length:176},(_,i)=>({
      id:'group-search-'+i,goal_id:'goal-a',kind:'work',name:i<3?'修复：标题栏间距':i===175?'核对材料':'修复进度 '+i,
      created_at:at+i,total:1,done:0,active:0,waiting:0,mission:'修复',exit_when:'已交付',creator:'co-1',
      temporary:1,status:i>=172?'released':'active',
    })),assignments:[],roster:[],sessions:[],runs:[],health:[],changes:[],
    signals:{received:0,clusters:0,opened:0,today:0},
  }
  const {page}=await start(t,view)
  await page.locator('.home .me .face').click()
  await page.locator('#cmd').click()
  const pl=page.locator('#pl')
  const q=page.locator('#pq')
  assert.ok(await pl.locator('.pi').count()<=16)
  assert.equal(await pl.getByText('修复：标题栏间距',{exact:true}).count(),0)
  await q.fill('修复')
  const section=pl.locator('[data-section="群"]')
  await section.waitFor()
  assert.equal(await section.locator('.pi').count(),5)
  const merged=section.locator('.pi').filter({hasText:'标题栏间距'})
  assert.equal(await merged.count(),1)
  assert.match(await merged.innerText(),/×3/)
  await merged.click()
  assert.equal(await section.locator('.duplicate').count(),3)
  await merged.first().click()
  await section.getByText('查看全部 175 条 ›',{exact:true}).click()
  assert.ok(await section.locator('.pi').count()>5)
  assert.equal(await section.getByText('本机验证',{exact:true}).count(),1)
  await q.fill('已释放')
  assert.equal(await section.locator('.pi').count(),4)
  await q.fill('核对材料')
  await section.getByText('核对材料',{exact:true}).click()
  await page.locator('#cmd').click()
  assert.equal(await pl.getByText('核对材料',{exact:true}).count(),0)
  await q.fill('修复进度 102')
  await section.locator('.pi').first().click()
  await page.locator('#cmd').click()
  await pl.locator('[data-section="最近"]').getByText('修复进度 102',{exact:true}).waitFor()
  assert.ok(await pl.locator('.pi').count()<=16)
})

async function startDiscussion(page:Page){
  await page.evaluate(()=>{
    window.dispatchEvent(new CustomEvent('drawer',{detail:{kind:'show'}}))
    window.dispatchEvent(new CustomEvent('drawer',{detail:{kind:'discuss',image:'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVQYV2NgYAAAAAMAASsJTYQAAAAASUVORK5CYII=',destination:{
      goal_id:'',references:['task','receipt'],labels:{task:'核对任务',receipt:'来自成员的回执'}}}}))
  })
  await page.locator('.drawer-preview').waitFor()
  await page.locator('#tray .att.ref').nth(1).waitFor()
}

for(const mode of ['待决定','跨目标引用'])test('抽屉讨论通过'+mode+'跳转后不串用引用，返回保留原稿与附件',async t=>{
  const state=goalData()
  state.messages[0].reference='goal-a'
  const {page,log,calls}=await start(t,state)
  const input=page.locator('#say')
  await input.fill('原草稿')
  await startDiscussion(page)
  await input.fill('讨论草稿')
  await page.locator('#talk input[type=file]').setInputFiles({name:'核对.png',mimeType:'image/png',buffer:Buffer.alloc(22)})
  await button(page,'移除 核对.png').waitFor()
  if(mode==='待决定'){
    await page.locator('#askchip').click()
    await page.locator('#s-pend .row').first().click()
  }else{
    await page.locator('#msg-first .qt.msg-ref').click()
    await page.locator('#s-task').waitFor()
    assert.equal(await page.locator('#destination span').innerText(),'总对话')
    await conversation(page)
    await page.locator('#threads [data-goal="goal-a"]').click()
  }
  await page.locator('#msg-ask').waitFor({state:'attached'})
  assert.equal(await page.locator('.drawer-preview').count(),0)
  assert.equal(await page.locator('#tray .att.ref').count(),0)
  assert.equal(await input.inputValue(),'')
  assert.equal(log.filter(x=>x.method==='discard').length,0)
  await page.evaluate(()=>window.dispatchEvent(new CustomEvent('nav',{detail:{goal_id:''}})))
  await page.locator('#msg-first').waitFor()
  assert.equal(await input.inputValue(),'原草稿\n讨论草稿')
  assert.equal(await button(page,'移除 核对.png').count(),1)
  assert.equal(await page.locator('#tray .att.ref').count(),2)
  await input.press('Enter')
  await page.locator('.msg.me .bub').filter({hasText:'讨论草稿'}).waitFor()
  assert.equal(calls.sends.length,1)
  assert.deepEqual(calls.sends[0].references,['task','receipt'])
  assert.deepEqual(calls.sends[0].media,['attachment-0'])
  assert.equal(calls.sends[0].goal_id,'')
})

test('抽屉讨论上传中或合并超限时原地保留，允许修正后再切目标',async t=>{
  const {page,hold,log}=await start(t,goalData())
  const input=page.locator('#say')
  const files=page.locator('#talk input[type=file]')
  const file=(n:number)=>({name:'附件'+n+'.png',mimeType:'image/png',buffer:Buffer.alloc(20)})
  await files.setInputFiles(Array.from({length:6},(_,i)=>file(i)))
  await button(page,'移除 附件5.png').waitFor()
  await startDiscussion(page)
  await input.fill('原目标讨论')
  const release=hold('stage')
  await files.setInputFiles(file(6))
  await page.locator('#talk[aria-busy=true]').waitFor()
  await page.locator('#askchip').click()
  await page.getByText('讨论正在发送或添加附件，请稍候').waitFor()
  assert(await page.locator('.drawer-preview').isVisible())
  release()
  await button(page,'移除 附件6.png').waitFor()
  await page.locator('#askchip').click()
  await page.getByText('合并后的附件超过每条消息的上限').waitFor()
  assert.equal(await input.inputValue(),'原目标讨论')
  assert.equal(await page.locator('#tray .att.ref').count(),2)
  assert.equal(await button(page,'移除 附件6.png').count(),1)
  assert(!log.some(x=>x.method==='discard'))
  await button(page,'移除 附件6.png').click()
  await page.locator('#askchip').click()
  await page.locator('#s-pend .row').first().click()
  await page.locator('#msg-ask').waitFor()
  assert.equal(await page.locator('.drawer-preview').count(),0)
})

test('抽屉讨论使用工作区，重试复用同号、取消复原，继续编辑保留原回复和纠错意图', async t=>{
  const state=initial()
  state.messages=[{id:'origin',goal_id:'',seq:1,created_at:at,author:'core',member_id:'co-1',
    text:'旧判断',task_id:'ingress'}]
  state.tasks=[{id:'ingress',goal_id:'',message_id:'origin',title:'核对材料',member_id:'co-1',status:'已完成',
    created_at:at,updated_at:at,rev:1}]
  state.cursor=1
  const {page,calls,hold}=await start(t,state)
  const begin=()=>startDiscussion(page)
  await conversation(page)
  await page.locator('#msg-origin').hover()
  await button(page,'纠正').click()
  const input=page.locator('#say')
  await input.fill('原有草稿')
  await begin()
  assert.equal(await input.inputValue(),'')
  assert.match(await page.locator('#tray').innerText(),/来自成员的回执/)
  assert.equal((await page.locator('#talk').boundingBox())!.width,480)
  await input.fill('尚未发送')
  await input.press('Escape')
  await page.locator('.drawer-preview').waitFor({state:'hidden'})
  assert.equal(await input.inputValue(),'原有草稿')
  await begin()
  await input.fill('核对这条回执')
  calls.fail=true
  const release=hold('send')
  await input.press('Enter')
  assert(await page.locator('#talkTile').isDisabled())
  await input.press('Escape')
  assert(await page.locator('.drawer-preview').isVisible())
  release()
  await page.locator('.compose-error').waitFor()
  assert.equal(await input.inputValue(),'核对这条回执')
  await page.locator('#up').click()
  await page.locator('.drawer-preview').waitFor({state:'hidden'})
  assert.equal(calls.sends.length,2)
  assert.deepEqual(calls.sends[0],calls.sends[1])
  assert.deepEqual(calls.sends[0].references,['task','receipt'])
  await begin()
  await page.locator('#tray .att.ref .x').first().click()
  await input.fill('继续复核')
  await button(page,'在工作区继续').click()
  await page.locator('#drawer').waitFor({state:'hidden'})
  assert.equal(await input.inputValue(),'原有草稿\n继续复核')
  assert.equal(calls.sends.length,2)
  await page.locator('#up').click()
  await page.locator('.bub').filter({hasText:'继续复核'}).waitFor()
  assert.equal(calls.sends[2].reply_to,'origin')
  assert.equal(calls.sends[2].intent,'team_error')
  assert.equal(calls.sends[2].task_id,'ingress')
  assert.deepEqual(calls.sends[2].references,['receipt'])
})


test('同一任务收新补充时，清除旧修订流，只显示最新尝试的成员和状态',async t=>{
  const {page,event,state}=await start(t)
  await page.locator('#say').fill('首轮处理')
  await page.locator('#say').press('Enter')
  await receipt(page)
  const task=state.tasks[0]
  const delta=(attempt_id:string,member_id:string,delta:string,task_rev=task.rev)=>event({
    seq:0,kind:'delta',goal_id:'',task_id:task.id,member_id,attempt_id,task_rev,data:{delta}})
  const messages=page.locator('#msgs')
  const stream=messages.locator('.fold-children .msg').filter({hasText:'正在整理回复'})
  await delta('first','en-1','前一轮的临时进度')
  await stream.getByText('工程师 · en-1',{exact:true}).waitFor()
  assert.doesNotMatch(await messages.innerText(),/前一轮的临时进度/)
  task.rev++
  task.message_id='supplement'
  state.messages.push({id:'supplement',seq:++state.cursor,goal_id:'',task_id:task.id,
    author:'human',created_at:Date.now(),text:'补充要求'})
  await event({seq:state.cursor,kind:'message',task_id:task.id,data:{}})
  await receipt(page,1)
  assert.equal(await stream.count(),0)
  await delta('second','re-1','被替代的一次尝试')
  await stream.getByText(/re-1/).waitFor()
  await delta('third','ve-1','新尝试')
  await delta('third','ve-1','已完成')
  await stream.getByText(/ve-1/).waitFor()
  await delta('first','en-1','迟到的进度',task.rev-1)
  assert.equal(await stream.count(),1)
  assert.match(await messages.locator('.talk-turn').nth(1).innerText(),/验证者 · ve-1[\s\S]*正在整理回复/)
  assert.doesNotMatch(await messages.innerText(),/前一轮的临时进度|被替代的一次尝试|新尝试|已完成|迟到的进度/)
})

test('已选中的改进 e0 能查看确认过的内容，与其他目标隔开',async t=>{
  const state=goalData()
  state.goals[0].name='修复排期与多端交付核对'
  state.goals.push({...state.goals[0],id:'e0-self',name:'改进 e0',group_count:0})
  const result={kind:'grant',author:'human',digest:'摘要',state:'applied',created_at:at,resolved_at:at}
  state.approval={key:{generation:1,public_key:'',retry_at:0},policies:{source:{rev:1,value:{directory:''}}},pending:[],
    history:[{...result,id:'ios',goal_id:'e0-self',reason:'开启运行环境：iOS 模拟器'},
      {...result,id:'other',goal_id:'goal-a',reason:'另一个目标的设置'},
      {...result,id:'update',kind:'kernel',reason:'修复画布标题的可读性'}]}
  const {page}=await start(t,state)
  await page.setViewportSize({width:1440,height:900})
  await page.evaluate(()=>document.documentElement.style.setProperty('--page-scale',String(1600/1440)))
  await conversation(page)
  await page.locator('.turn-actions').waitFor()
  const tab=page.locator('#threads [data-goal="e0-self"]')
  assert.ok(await tab.evaluate(el=>el.getBoundingClientRect().right<=el.parentElement!.getBoundingClientRect().right+1))
  await tab.click()
  await page.locator('#threads .on[data-tip="查看目标"]').waitFor()
  await page.locator('#say').fill('待发的改进建议')
  await tab.click()
  const card=page.locator('#card')
  await card.getByRole('button',{name:'暂停目标'}).waitFor()
  await card.getByText('自我改进',{exact:true}).click()
  await card.getByText('改进内容',{exact:true}).waitFor()
  await card.getByRole('button',{name:'返回改进 e0'}).waitFor()
  assert.match(await card.innerText(),/开启运行环境：iOS 模拟器/)
  assert.match(await card.innerText(),/修复画布标题的可读性/)
  assert.doesNotMatch(await card.innerText(),/另一个目标的设置/)
  assert.equal(await page.locator('#say').inputValue(),'待发的改进建议')
})

test('用量按客户端显示花费，账号与用量共享匹配身份的周和五小时读数',async t=>{
  const hours=['codex','claude'].map((provider,i)=>({provider,model:provider+'-fixture',at:Date.now(),
    input:100,output:20,cached:0,requests:1,usd:i+1,subscription_usd:i+1,extra_usd:0,unassigned_usd:0,tokens:120}))
  const {page,event}=await start(t,initial(),hours)
  await page.locator('#meter').click()
  const pop=page.locator('#usage'),claude=pop.locator('[data-provider="claude"]'),codex=pop.locator('[data-provider="codex"]')
  await claude.getByText('花费 $2.00',{exact:true}).waitFor()
  assert.equal(await claude.locator('.qm').count(),0)
  await codex.getByText('花费 $1.00',{exact:true}).waitFor()
  const bounds=await pop.evaluate(node=>{
    const rows=node.querySelectorAll('.ut.r')
    return {bottom:innerHeight-node.getBoundingClientRect().bottom,top:node.getBoundingClientRect().top,
      gap:rows[1].getBoundingClientRect().top-rows[0].getBoundingClientRect().bottom}
  })
  assert.ok(Math.abs(bounds.bottom-20)<1&&Math.abs(bounds.top-60)<1&&bounds.gap>=4,JSON.stringify(bounds))
  await page.evaluate(()=>{
    const meter=window.e0.meter,now=Date.now(),reset=now+3600000
    window.e0.models=async provider=>({provider,models:[],account:'已登录',logged_in:true,account_tag:'当前',checked_at:now,
      limits:{primary:{usedPercent:provider==='codex'?13:14,windowDurationMins:300,resetsAt:Math.floor(reset/1000)},
        secondary:{usedPercent:72,resetsAt:Math.floor(reset/1000)}}})
    window.e0.meter=async()=>({...await meter(),limits:[
      {at:now-10,provider:'codex',account:'当前',duration:10080,used:45,reset,name:'secondary'},
      {at:now-10,provider:'claude',account:'当前',duration:10080,used:46,reset,name:'primary'},
      {at:now,provider:'claude',account:'旧',duration:10080,used:98,reset,name:'primary'},
      {at:now,provider:'codex',account:'当前',duration:10080,used:99,reset:now-1,name:'primary'},
    ]})
  })
  await event({kind:'models.updated',seq:2,data:{provider:'codex'}})
  await event({kind:'models.updated',seq:3,data:{provider:'claude'}})
  await event({kind:'meter.updated',seq:4,data:{}})
  await claude.getByText('46%',{exact:true}).waitFor()
  assert.match(await codex.innerText(),/5h\s*13%[\s\S]+本周\s*45%/)
  assert.match(await claude.innerText(),/5h\s*14%[\s\S]+本周\s*46%/)
  assert.equal(await pop.locator('.qm').count(),4)
  await page.keyboard.press('Escape')
  await visit(page,'模型账号')
  const rows=page.locator('#s-accounts .row')
  await rows.first().waitFor()
  assert.match(await rows.nth(0).innerText(),/5h已用 13% · 本周已用 45%/)
  assert.match(await rows.nth(1).innerText(),/5h已用 14% · 本周已用 46%/)
})

test('从配置进入用量时展开第十行之后的实际模型',async t=>{
  const data=initial()
  data.model={provider:'claude',model:'default',effort:'default',rev:2}
  const hours=Array.from({length:14},(_,i)=>({provider:'claude',model:'模型'+String(i).padStart(2,'0'),
    at:Date.now(),selected_model:i?'另外':'default',input:100,output:20,cached:0,requests:1,
    usd:.1,subscription_usd:.1,extra_usd:0,unassigned_usd:0,tokens:120,rates:[5,.5,25],member_id:'co-1',group_id:'core'}))
  const {page}=await start(t,data,hours)
  await page.locator('.home [data-k=core] .group-entry').click()
  await page.locator('#card .card-settings>summary').click()
  await page.locator('#card #s-model').click()
  await page.locator('#s-model button.lk.mono').click()
  await page.locator('#usage .ut.r[aria-expanded=true]').filter({hasText:'模型00'}).waitFor()
  assert.equal(await page.locator('#usage .uexp.open .price').count(),2)
  assert.match(await page.locator('#usage .uexp.open').innerText(),/输入 \$5 · 缓存读取 \$0\.5 · 输出 \$25/)
  assert.doesNotMatch(await page.locator('#usage .uexp.open').innerText(),/使用者|co-1|核心群/)
  assert.equal(await page.locator('#usage').getByText(/还没有用量/).count(),0)
})

test('等待恢复登录时状态提示避开加高后的对话和侧卡',async t=>{
  const data=initial()
  data.login_waits=[{provider:'codex',total:1}]
  const {page}=await start(t,data)
  await page.locator('#state.show').waitFor()
  await button(page,'实时').click()
  await page.locator('#talkTile').click()
  await page.locator('#talk.open').waitFor()
  for(const [width,height] of [[1600,1000],[1280,800],[1440,900],[1920,1080],[2560,1050],[3840,1080]]){
    await page.setViewportSize({width,height})
    await page.waitForTimeout(610)
    const boxes=await page.evaluate(()=>{
      const [panel,talk,card,fold]=['#state','#talk','#card','#fold'].map(s=>document.querySelector(s)!.getBoundingClientRect())
      const cmd=document.getElementById('cmd')!.getBoundingClientRect()
      return {left:panel.left,right:panel.right,min:talk.right,max:card.left,offset:(panel.left+panel.right-cmd.left-cmd.right)/2,
        hit:!!document.elementFromPoint(fold.x+fold.width/2,fold.y+fold.height/2)?.closest('#fold')}
    })
    assert(boxes.hit&&boxes.left>=boxes.min&&boxes.right<=boxes.max,JSON.stringify(boxes))
    assert(Math.abs(boxes.offset)<1,JSON.stringify(boxes))
  }
  await page.locator('#fold').click()
  await page.locator('#talk.open').waitFor({state:'hidden'})
})

test('顶栏按实时用量和长目标名分配空间，搜索两侧的操作不遮挡',async t=>{
  const data=goalData()
  data.goals[0].name='修复排期与多端交付核对 · 本周桌面工作区实际体验回访'.repeat(4)
  addGroup(data,data.goals[0].name)
  const {page}=await start(t,data,[{at,usd:240.98}],[230000,894000])
  await page.locator('#mday').filter({hasText:'240.98'}).waitFor()
  assert.match(await page.locator('#mrt').innerText(),/894K/)
  await check()
  await page.locator('.gcard[data-k=validation]').click()
  await page.locator('.dl .dmeta .ref').waitFor()
  await check()
  async function check(){
    for(const width of [720,980,981,1024,1061,1141,1151,1200,1280,1321,1600,1920]){
      await page.setViewportSize({width,height:800})
      const metrics=await page.evaluate(()=>{
        const label=document.querySelector<HTMLElement>('#brand .wn')!
        const brand=document.querySelector('#brand')!
        const right=document.querySelector('#tr')!
        const search=document.querySelector('#cmd')!
        const groups=[...document.querySelectorAll('.workspace-bar .pill')]
        const underlay=groups.filter(el=>!getComputedStyle(el).backdropFilter.includes('blur(18px)'))
        const buttons=[...document.querySelectorAll('.workspace-bar button')]
        const clipped=buttons.filter(el=>el.clientHeight<28||el.scrollWidth>el.clientWidth+1)
        return [underlay.length,clipped.length,label.scrollHeight-label.clientHeight,brand.scrollWidth-brand.clientWidth,
          brand.getBoundingClientRect().right+10-search.getBoundingClientRect().left,
          search.getBoundingClientRect().right+10-right.getBoundingClientRect().left,
          right.getBoundingClientRect().right-innerWidth]
      })
      assert(metrics.every(n=>n<=0),JSON.stringify({width,metrics}))
    }
  }
})

test('已有目标的运行环境默认关闭，独立开关保留可写目录和另一项', async t => {
  const view=goalData()
  const roots=['/tmp/核对材料']
  view.goals[0].grant={roots}
  const {page,calls}=await start(t,view)
  await visit(page,'本机验证')
  await page.locator('#s-auth').click()
  const panel=page.locator('#s-runtimes')
  const ios=panel.getByRole('switch',{name:'iOS 模拟器'})
  const docker=panel.getByRole('switch',{name:'Docker'})
  assert.equal(await ios.getAttribute('aria-checked'),'false')
  assert.equal(await docker.getAttribute('aria-checked'),'false')
  assert.match(await panel.innerText(),/在容器里运行任意程序/)
  assert.ok((await page.locator('#s-dirs').boundingBox())!.y<(await panel.boundingBox())!.y)
  await docker.click()
  await panel.locator('[aria-label="Docker"][aria-checked="true"]').waitFor()
  await ios.click()
  await panel.locator('[aria-label="iOS 模拟器"][aria-checked="true"]').waitFor()
  await docker.click()
  await panel.locator('[aria-label="Docker"][aria-checked="false"]').waitFor()
  const controls=calls.controls.filter(v=>v.action==='grant')
  assert.deepEqual(controls.map(v=>v.id),['goal-a','goal-a','goal-a'])
  assert.deepEqual(controls[0].grant,{roots,runtimes:{docker:true,ios_simulator:false}})
  assert.deepEqual(controls[1].grant,{roots,runtimes:{docker:true,ios_simulator:true}})
  assert.deepEqual(controls[2].grant,{roots,runtimes:{docker:false,ios_simulator:true}})
})

test('修改成员的运行环境提议时可拒绝 Docker 并保留模拟器',async t=>{
  const view=goalData()
  const card=view.decisions[1]
  card.grant={roots:[],runtimes:{docker:true,ios_simulator:true}}
  card.changes=[{label:'运行环境',before:'全部关闭',after:'iOS 模拟器、Docker'}]
  const {page,calls}=await start(t,view)
  await visit(page,'通知')
  await page.getByText('待处理事项').click()
  await page.locator('.msg.located .dec').waitFor()
  await page.locator('#msg-decide .dif').getByText(/iOS 模拟器、Docker/).waitFor()
  await button(page,'修改范围').click()
  const dialog=page.getByRole('dialog')
  await dialog.getByRole('switch',{name:'Docker'}).click()
  await button(dialog,'批准').click()
  await page.locator('.dec .chip').filter({hasText:'已批准'}).waitFor()
  assert.equal(calls.controls[0].action,'approve')
  assert.deepEqual(calls.controls[0].grant?.runtimes,{ios_simulator:true,docker:false})
  assert.match(await page.locator('#msg-decide .dif').innerText(),/批准后 iOS 模拟器/)
})
