import { test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { cp, symlink, chmod, mkdir, mkdtemp, readFile, rm, stat, writeFile } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { _electron, type ElectronApplication, type Locator, type Page } from 'playwright-core'
import type { Event, View } from '../src/api'
import { Service } from '../src/client'

const host = resolve('../e0d/target/debug/e0d')
function button(page: Page | Locator, name: string) {
  return page.getByRole('button', { name, exact: true })
}

async function launch(t: TestContext, fixture = 'workspace.cjs') {
  const scratch = await mkdtemp('/tmp/e0-workspace-')
  const root = join(scratch, 'data')
  const account = join(scratch, 'empty-account')
  const transcript = join(scratch, 'fixture.jsonl')
  const claude = join(scratch, 'claude.jsonl')
  // 沿用本次启动时的构建标识。并行编译替换文件后仍能按原握手停止本测试实例。
  const service = new Service(root, host)
  let app: ElectronApplication | undefined
  const errors: string[] = []
  t.after(async () => {
    await app?.close().catch(() => undefined)
    const running = () => readFile(join(root, 'instance.json')).then(() => true, () => false)
    if (await running()) {
      await service.request('shutdown')
      for (let i = 0; i < 120 && await running(); i++) await delay(75)
    }
    assert.equal(await running(), false, '临时后台退出后才能清理目录')
    service.close()
    await rm(scratch, { recursive: true, force: true })
    assert.deepEqual(errors, [])
  })
  await mkdir(account)
  const binary = await readFile(host)
  assert.ok(binary.includes('E0_CODEX_BIN') && binary.includes('E0_CLAUDE_BRIDGE'),
    '集成测试需要同时启用两种替身入口的调试构建')
  const dist=join(scratch,'desktop/dist')
  await cp(resolve('dist'),dist,{recursive:true})
  await mkdir(join(scratch,'e0d/target/debug'),{recursive:true})
  await symlink(host,join(scratch,'e0d/target/debug/e0d'))
  const software=(await readFile(resolve('tests/fixtures/presence.cjs'),'utf8')).replace('#!/usr/bin/env node','#!'+process.execPath)
  await writeFile(join(dist,'e0-presence'),software)
  await chmod(join(dist,'e0-presence'),0o700)
  app = await _electron.launch({ args: [join(dist,'main.cjs')], timeout: 25_000, env: {
    PATH: process.env.PATH ?? '/usr/bin:/bin',
    HOME: scratch, CODEX_HOME: account, E0_BACKGROUND_TEST:'1',E0_DATA_DIR: root,
    E0_CODEX_BIN: resolve('../e0d/tests/fixtures/codex.cjs'),
    E0_CLAUDE_BRIDGE: resolve('../e0d/tests/fixtures/claude.cjs'), E0_CLAUDE_LOG: claude,
    E0_FIXTURE_MODULE: resolve('tests/fixtures', fixture), E0_FIXTURE_LOG: transcript,
  } })
  const page = await app.firstWindow()
  page.setDefaultTimeout(9_000)
  page.on('pageerror', err => errors.push(err.message))
  await page.locator('.app').waitFor()
  const side = page.locator('.sb')
  const dialog = page.getByRole('dialog')
  const chat = page.getByLabel('和核心团队沟通')
  const read = (id = '') => page.evaluate(goal_id => window.e0.read({ goal_id }), id)
  async function send(text: string) {
    await chat.fill(text)
    await button(page, '发送').click()
    await page.locator('.msg').filter({ hasText: text }).first().locator('.accepted').waitFor()
  }
  async function settled(goal: string, check: (snapshot: View) => boolean = () => true) {
    for (let i = 0; i < 120; i++) {
      const snapshot = await read(goal)
      if (snapshot.tasks.every(row => ['已完成', '已取消'].includes(row.status)) && check(snapshot)) return snapshot
      if (snapshot.tasks.some(row => ['确认失败', '结果未知'].includes(row.status))) break
      await delay(65)
    }
    const latest = await read(goal)
    const info = latest.tasks.map(task => [task.title, task.status, task.progress])
    assert.fail('未等到提交结果 ' + JSON.stringify(info) + '，' + latest.messages.at(-1)?.text)
  }

  return { app, page, side, dialog, chat, read, send, settled, transcript, claude, service, root, errors }
}

test('离线工作区通过原生工具建项、答疑、决定、调整授权、暂停和恢复', { timeout: 90_000 }, async t => {
  const { app, page, side, dialog, chat, read, send, settled, transcript } = await launch(t)
  await button(page,'本机确认').click()
  await button(dialog,'登记本机密钥').click()
  await button(dialog,'我已保存恢复码').or(dialog.getByRole('alert')).waitFor()
  if(await dialog.getByRole('alert').isVisible()) throw new Error(await dialog.getByRole('alert').innerText())
  await button(dialog,'我已保存恢复码').click()
  await button(dialog,'关闭').click()
  const confirmGrant=async (goal:string)=>{
    const modal=page.getByRole('dialog',{name:'本机确认'})
    await button(modal,'查看差异').click()
    const current=await read(goal)
    assert.equal(goal?current.goals.find(g=>g.id===goal)?.grant.network:current.default_grant.network,false)
    await button(modal,'确认并签名').click()
    await modal.getByText('暂无待确认提议。').waitFor()
    await button(modal,'关闭').click()
  }
  await button(side, '成员与配置').click()
  assert.equal(await page.locator('.member-list .member').count(), 8)
  await page.locator('.member').filter({ hasText: '工程师' }).first().click()
  const editor = page.getByLabel('配置内容')
  await page.getByText('members/en-1/AGENT.md').waitFor()
  const original = await editor.inputValue()
  assert.ok(original.includes('## 能力'))
  await editor.fill(original + '\n核对时保留出处。')
  const second = app.waitForEvent('window')
  await app.evaluate(({ Menu }) => Menu.getApplicationMenu()!.items[1].submenu!.items[0].click())
  const other = await second
  other.setDefaultTimeout(9_000)
  await button(other.locator('.sb'), '成员与配置').click()
  await other.locator('.member').filter({ hasText: '工程师' }).first().click()
  await other.getByText('members/en-1/AGENT.md').waitFor()
  await other.getByLabel('配置内容').fill(original + '\n请注明材料版本。')
  await button(other, '保存').click()
  await other.locator('.editor:has(textarea:not([readonly])) .editor-buttons button.pri:disabled').waitFor()
  await other.close()
  await button(page, '保存').click()
  const conflict = page.locator('.conflict')
  await conflict.waitFor()
  assert.match(await editor.inputValue(), /核对时保留出处/)
  await conflict.getByText('当前内容').click()
  assert.match(await conflict.locator('pre').first().innerText(), /请注明材料版本/)
  await editor.fill(original + '\n请注明材料版本。\n核对时保留出处。')
  await button(page, '保存').click()
  await conflict.waitFor({ state: 'hidden' })
  const merged = await page.evaluate(() => window.e0.config('en-1'))
  assert.equal(merged.draft, undefined, '人工合并后的草稿已解决')
  assert.match(merged.text, /请注明材料版本。\n核对时保留出处。/)
  await button(page, '模型与思考深度').click()
  const effort = dialog.getByLabel('思考深度', { exact: true })
  await effort.selectOption('ultra')
  assert.doesNotMatch(await dialog.locator('.effort-desc').innerText(), /委派/)
  assert.match(await effort.locator('option:checked').innerText(), /[\u4e00-\u9fff]+ · ultra/)
  await effort.selectOption('low')
  await dialog.getByLabel('模型', { exact: true }).selectOption('test')
  await button(dialog, '保存').click()
  await dialog.waitFor({ state: 'hidden' })

  await button(side, '全部目标').click()
  await button(page, '正在做的事').click()
  await page.getByLabel('开始一件事').fill('整理一批长期材料')
  const initialScope = page.locator('.intent .fsel').filter({ hasText: '核心群默认' })
  await initialScope.click()
  assert.equal(await dialog.getByLabel('联网').isChecked(), false)
  await dialog.getByLabel('联网').check()
  await button(dialog, '保存').click()
  await confirmGrant('')
  await dialog.waitFor({ state: 'hidden' })
  assert.equal((await read()).default_grant.network, true)
  await initialScope.click()
  assert.equal(await dialog.getByLabel('联网').isChecked(), true)
  await dialog.getByLabel('联网').uncheck()
  await button(dialog, '保存').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.equal((await read()).default_grant.network, false)
  assert.equal(await page.getByLabel('开始一件事').inputValue(), '整理一批长期材料')
  await button(page, '交给核心团队').click()
  await page.locator('.msg-t strong').filter({ hasText: '已建立目标' }).waitFor()
  const first = await settled('', v => v.goals.some(g => g.id !== 'e0-self'))
  const goal = first.goals.find(g => g.name === '材料核对')!.id
  assert.equal(first.model.model, 'test')
  assert.equal(first.goals.find(g => g.id === goal)!.origin_id, first.messages[0].id)
  assert.equal(first.goals.find(g => g.id === goal)!.origin_at, first.messages[0].created_at)
  assert.equal(first.goals.find(g => g.id === goal)!.intent, 'work')
  assert.equal(first.tasks[0].conversation_id, '')
  await button(side, '全部目标').click()
  await page.locator('.pn').filter({ hasText: '材料核对' }).click()
  await page.locator('.cv-who').getByText(new RegExp(goal)).waitFor()
  await send('说明现有判断')
  await page.getByText('理解已记录', { exact: true }).waitFor()
  await settled(goal)
  await button(side, '目标与授权').click()
  await page.locator('.ud-c .body-heading').filter({ hasText: '已知事实' }).waitFor()
  assert.match(await page.locator('.ud-c').innerText(), /格式可能不同/)
  await page.getByText('整理一批长期材料', { exact: true }).click()
  await page.locator('.msg.located .accepted').waitFor()
  await button(side, '全部目标').click()
  await page.locator('.pn').filter({hasText:'材料核对'}).click()

  await send('询问材料版本')
  await page.locator('.ask').waitFor()
  const question = await settled(goal, v => v.decisions.some(d => d.kind === 'question'))
  assert.equal(question.notices.length, 1)
  await button(side, '成员与配置').click()
  await button(page, '通知').click()
  await dialog.getByText('收到两份原文。').click()
  await page.locator('.msg.located .ask').waitFor()
  await button(page, '第二版').click()
  await button(page.locator('.ask'), '回复').click()
  await page.getByText('按第二版核对。', { exact: true }).waitFor()
  const answer = await settled(goal)
  assert.equal(answer.notices.length, 0)
  assert.equal(answer.decisions[0].answer, '第二版')
  assert.equal(answer.messages.find(m => m.text === '第二版')?.reply_to, question.decisions[0].message_id)
  assert.equal(answer.goals.find(g => g.id === goal)!.rev, first.goals.find(g => g.id === goal)!.rev)

  await send('写入原文')
  const report = await settled(goal, v => v.messages.some(m => m.text === '条目已写入'))
  const receipt = report.messages.find(m => m.text === '条目已写入')?.receipts?.[0]
  assert.ok(receipt)
  // 从总对话入口搜目标内的回执，确保结果确实来自宿主而非当前已加载的消息。
  await button(side, '全部目标').click()
  await button(page, '搜索对象、ID 或消息').click()
  await dialog.getByLabel('搜索内容').fill(receipt.toLowerCase())
  await dialog.locator('.result-row').filter({ hasText: receipt }).first().click()
  await page.locator('.msg.located .rc').filter({ hasText: receipt }).waitFor()
  await send('提议对照线上资料')
  await page.locator('.dc').waitFor()
  const proposal = await settled(goal, v => v.decisions.some(d => d.kind === 'proposal'))
  assert.equal(proposal.goals.find(g => g.id === goal)!.grant.network, false)
  await button(side, '目标与授权').click()
  await page.locator('.gl-p').getByText('核对所有线上记录').waitFor()
  await page.locator('.gl-p .lnk').click()
  await page.locator('.msg.located .dc').waitFor()
  await button(page, '修改范围').click()
  assert.equal(await dialog.getByLabel('联网').isChecked(), true)
  await dialog.getByLabel('目标', { exact: true }).fill('只核对最新的线上记录')
  await button(dialog, '批准').click()
  await confirmGrant(goal)
  await dialog.waitFor({ state: 'hidden' })
  await page.locator('.diff td.now').filter({ hasText: '只核对最新的线上记录' }).waitFor()
  const approved = await settled(goal, v => v.goals.find(g => g.id === goal)!.grant.network)
  assert.equal(approved.goals.find(g => g.id === goal)!.goal, '只核对最新的线上记录')
  assert.equal(approved.decisions[0].goal, '核对所有线上记录')
  assert.equal(approved.decisions[0].approved_goal, approved.goals.find(g => g.id === goal)!.goal)
  assert.equal(approved.notices.length, 0)
  assert.equal(approved.default_grant.network, false)
  await send('继续核对')
  await settled(goal)
  await button(side, '目标与授权').click()
  const source = page.locator('.au-t tr').filter({ hasText: '联网' }).getByRole('button')
  assert.match(await source.innerText(), /已批准/)
  await source.click()
  await page.locator('.msg.located .dc td.now').filter({ hasText: '只核对最新的线上记录' }).waitFor()
  await button(side, '目标与授权').click()
  await button(page, '调整授权').click()
  await dialog.getByLabel('联网').uncheck()
  await button(dialog, '保存').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.equal((await read(goal)).goals.find(g => g.id === goal)!.grant.network, false)
  await button(page, '修改').click()
  await dialog.getByLabel('目标', { exact: true }).fill('补充核对出处')
  await button(dialog, '保存').click()
  await page.getByText('补充核对出处', { exact: true }).first().waitFor()
  await button(page, '撤回').click()
  await page.locator('.gl-cur').getByText('只核对最新的线上记录', { exact: true }).waitFor()
  const withdrawn = await read(goal)
  assert.equal(withdrawn.goals.find(g => g.id === goal)!.goal_rev, 4)
  assert.ok(withdrawn.revisions.some(r => r.text === '补充核对出处' && r.withdrawn))
  await button(side, '沟通').click()
  await send('提议增加付费额度')
  await button(page, '拒绝').waitFor()
  await settled(goal)
  await button(side, '决策记录').click()
  const payment = page.locator('.records tr').filter({ hasText: '付费超额' })
  await button(payment, '在沟通中查看').click()
  await button(page.locator('.msg.located'), '拒绝').click()
  await page.locator('.msg.located .dc .chip').filter({ hasText: '已拒绝' }).waitFor()
  const rejected = await read(goal)
  assert.equal(rejected.goals.find(g => g.id === goal)!.rev, withdrawn.goals.find(g => g.id === goal)!.rev)
  assert.equal(rejected.goals.find(g => g.id === goal)!.grant.overage, false)
  assert.equal(rejected.notices.length, 0)

  await send('交接')
  await page.getByText('研究者独立答复', { exact: true }).waitFor()
  const delegated = await settled(goal)
  assert.equal(delegated.messages.at(-1)?.member_id, 're-1')
  assert.ok(delegated.handoffs.some(h => h.sender === 'co-1' && h.recipient === 're-1'))
  await button(side, '成员与配置').click()
  await page.locator('.member').filter({ hasText: '工程师' }).first().click()
  await page.getByText('members/en-1/AGENT.md').waitFor()
  assert.match(await editor.inputValue(), /核对时保留出处/)
  await page.locator('.member').filter({ hasText: '研究者' }).first().click()
  await page.locator('.handoff').first().click()
  await page.locator('.msg.located .msg-t').filter({ hasText: '交接' }).waitFor()

  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].setContentSize(720, 540))
  await page.waitForFunction(() => innerWidth === 720 && innerHeight === 540)
  await button(page, '对话详情').click()
  await page.locator('.ctx').waitFor()
  await button(page, '对话详情').click()
  await button(side, '目标与授权').click()
  await button(page, '暂停目标').click()
  await dialog.getByLabel(/原因/).fill('核对进度')
  await button(dialog, '暂停目标').click()
  await button(page, '恢复目标').waitFor()
  assert.equal((await read(goal)).goals.find(g => g.id === goal)!.status, '人工暂停')
  await button(side, '全部目标').click()
  await button(page, '恢复').click()
  await page.locator('.prj-t tbody tr').filter({hasText:'材料核对'}).locator('.chip').filter({ hasText: '推进中' }).waitFor()
  assert.equal((await read(goal)).goals.find(g => g.id === goal)!.goal, approved.goals.find(g => g.id === goal)!.goal)
  await page.locator('.pn').filter({hasText:'材料核对'}).click()
  await send('挂起长任务')
  const hanging = page.locator('.msg').filter({ hasText: '挂起长任务' }).first()
  await hanging.locator('.issue-line').filter({ hasText: '接手' }).waitFor()
  const task = (await read(goal)).tasks.find(t => t.title === '挂起长任务')!
  await button(side, '全部目标').click()
  await button(page, '正在做的事').click()
  await button(page, '关联目标或任务').click()
  await dialog.getByLabel('搜索对象').fill(task.id)
  await dialog.getByText('挂起长任务', { exact: true }).click()
  await page.locator('.intent .fsel').filter({ hasText: goal }).click()
  assert.equal(await dialog.getByLabel('联网').isChecked(), false)
  await button(dialog, '取消').click()
  await page.getByLabel('开始一件事').fill('只讨论关联材料')
  await button(page, '交给核心团队').click()
  await page.locator('.msg.located .msg-t').filter({ hasText: '只讨论关联材料' }).waitFor()
  await page.locator('.msg.located').getByText('已完成').waitFor()
  const linked = await read(goal)
  const discussion = linked.messages.find(m => m.text === '只讨论关联材料')!
  assert.equal(discussion.reference, task.id)
  assert.notEqual(discussion.task_id, task.id)
  assert.equal(linked.tasks.find(t => t.id === task.id)?.rev, task.rev)
  assert.ok(['已接手', '执行中'].includes(linked.tasks.find(t => t.id === task.id)!.status))
  await button(hanging, '停止').click()
  await hanging.getByText('已取消').waitFor()
  await button(side, '目标与授权').click()
  await button(page, '终止目标').click()
  await page.locator('.ph .chip').filter({ hasText: '已终止' }).waitFor()
  assert.equal((await read(goal)).goals.find(g => g.id === goal)!.status, '已终止')
  assert.equal(await page.locator('.app').evaluate(el => el.scrollWidth - el.clientWidth), 0)

  const requests = (await readFile(transcript, 'utf8')).trim().split('\n').map(line => JSON.parse(line))
  const network = requests.filter(r => ['thread/start', 'thread/resume'].includes(r.method))
    .map(r => r.params.config.permissions[r.params.permissions].network.enabled)
  assert.equal(network[0], false)
  assert.ok(network.includes(true), '扩大授权后的下一回合须使用新权限')
  assert.equal(network.at(-1), false)
})

test('Electron 选择 Claude 后使用该模型与档位执行，原生默认和切回 Codex 不串用', { timeout: 60_000 }, async t => {
  const { page, side, dialog, read, send, settled, claude } = await launch(t)
  const model = dialog.getByLabel('模型', { exact: true })
  const effort = dialog.getByLabel('思考深度', { exact: true })
  const save = async () => {
    await button(dialog, '保存').click()
    await dialog.waitFor({ state: 'hidden' })
    await button(side, '沟通').click()
    return (await read()).model
  }
  const settings = async () => {
    await button(side, '成员与配置').click()
    await button(page, '模型与思考深度').click()
  }
  await settings()
  await button(dialog, 'Claude').click()
  await dialog.getByText(/已登录 · Claude/).waitFor()
  assert.deepEqual(await model.locator('option').allTextContents(), [
    '自动选型', 'Claude 测试模型 · claude-fixture', '原生默认模型 · claude-unlisted',
  ])
  await model.selectOption('claude-fixture')
  assert.deepEqual(await effort.locator('option').allTextContents(), ['低 · low', '中 · medium', '高 · high'])
  await effort.selectOption('medium')
  assert.deepEqual(await save(), { provider: 'claude', model: 'claude-fixture', effort: 'medium', rev: 2 })
  await send('核对模型切换')
  const first = await settled('')
  assert.equal(first.messages.at(-1)?.text, 'Claude 已接手')
  assert.equal(first.messages.at(-1)?.member_id, 'co-1')

  await settings()
  await model.selectOption('claude-unlisted')
  await dialog.getByText('由官方客户端选择').waitFor()
  assert.deepEqual(await effort.locator('option').allTextContents(), ['原生默认 · default'])
  assert.deepEqual(await save(), { provider: 'claude', model: 'claude-unlisted', effort: 'default', rev: 3 })
  await send('核对原生默认')
  assert.equal((await settled('')).messages.at(-1)?.text, 'Claude 已接手')
  const runs = (await readFile(claude, 'utf8')).trim().split('\n').map(line => JSON.parse(line))
    .filter(r => r.op === 'run')
  assert.deepEqual(runs.map(r => [r.model, r.effort]), [
    ['claude-fixture', 'medium'], ['claude-unlisted', 'default'],
  ])
  assert.ok(runs.every(r => r.tools.length > 0), '两个档位均提供协作工具')

  await send('真实落盘')
  const delivery = await settled('', snapshot => snapshot.artifacts.length > 0)
  const artifact = delivery.artifacts[0]
  assert.equal(artifact.name, '核对结果')
  assert.ok(artifact.file && artifact.hash)
  assert.equal(artifact.trace, undefined)
  assert.equal('path' in artifact, false)
  await button(side, '交付成果').click()
  await button(page, '查看核对结果的证据').click()
  await dialog.getByText(artifact.hash).waitFor()
  await dialog.getByText('提交成果').waitFor()
  await dialog.locator('.artifact-action summary').filter({ hasText: '退出码 0' }).click()
  await dialog.getByText('写入并回读 result.txt').waitFor()
  await dialog.getByText('核对通过', { exact: true }).waitFor()
  await button(dialog, '查看原消息').click()
  const origin = page.locator('.msg.located').filter({ hasText: '真实落盘' })
  await origin.waitFor()
  await button(origin, '回复').click()
  await page.locator('.quote-bar').getByText(artifact.task_id).waitFor()
  await send('补充核对原条件')
  const result = await settled('')
  const extra = result.messages.find(m => m.text === '补充核对原条件')!
  assert.equal(extra.reply_to, delivery.tasks.find(t => t.id === artifact.task_id)?.message_id)
  assert.notEqual(extra.task_id, artifact.task_id)
  const old = result.tasks.find(t => t.id === artifact.task_id)!
  assert.equal(old.status, '已完成')
  assert.equal(old.rev, delivery.tasks.find(t => t.id === artifact.task_id)?.rev)
  const last = (await readFile(claude, 'utf8')).trim().split('\n').map(line => JSON.parse(line))
    .filter(r => r.op === 'run').at(-1)
  assert.ok(last.prompt.includes('关联工作 ' + artifact.task_id))

  await settings()
  await button(dialog, 'Codex').click()
  await model.selectOption('test')
  await effort.selectOption('low')
  assert.deepEqual(await save(), { provider: 'codex', model: 'test', effort: 'low', rev: 4 })
  await send('检查切回后的答复')
  const after = await settled('')
  assert.equal(after.messages.at(-1)?.author, 'core')
  assert.notEqual(after.messages.at(-1)?.text, 'Claude 已接手')
})

// 从主进程创建的独立讨论视图读取，不向监控页面注入任何工作区接口。
function discussionSurface(app: ElectronApplication) {
  return async (script:string): Promise<unknown> => app.evaluate(async ({webContents},script)=>{
    for(const wc of webContents.getAllWebContents()){
      if(wc.isDestroyed())continue
      try {
        if(await wc.executeJavaScript('Boolean(window.discussion && document.querySelector(".f1-ta"))'))
          return await wc.executeJavaScript(script)
      } catch(e) {
        if(!wc.isDestroyed()) throw e
      }
    }
    return null
  },script)
}

// 队列归零后宿主还要清理每个任务的工作环境。等到对应回执落盘再记录只读核对的起点。
async function cleanedCursor(service: Service) {
  const pending = new Set<string>()
  let cursor = 0
  for (let i=0; i<100; i++) {
    const batch = await service.request<{cursor:number; events:Event[]}>('events.subscribe',{cursor})
    for (const event of batch.events) {
      if (!event.task_id) continue
      if (event.kind === 'task.claimed') pending.add(event.task_id)
      if (event.kind === 'resources.cleaned' && event.member_id === 'host') pending.delete(event.task_id)
    }
    cursor = batch.cursor
    await delay(180)
    const current = await service.request<{cursor:number; running:number; queued:number}>('status')
    if (!pending.size && current.running === 0 && current.queued === 0 && current.cursor === cursor) return cursor
  }
  assert.fail('业务未稳定，等待清理的任务 ' + [...pending].join('、'))
}

test('监控只读、标注隔离、真实断线补读与工作区讨论弹层', {timeout:100_000}, async t => {
  const {app,page,chat,root,service,transcript,send,settled,errors} = await launch(t)
  const buttonNames = (p: Page) => p.evaluate(() => ({
    workspace:!!window.e0, monitor:!!window.monitor, discussion:!!window.discussion,
    api:Object.keys(window.monitor ?? {}).sort(),
    node:typeof window.require, ipc:'ipcRenderer' in window,
  }))
  const stable = () => cleanedCursor(service)
  await send('整理一批长期材料')
  const initial=await settled('',v=>v.goals.some(g=>g.id!=='e0-self'))
  const goal_id=initial.goals[0].id
  const source=await service.request<{task_id:string;receipt:string}>('message.send',{
    goal_id,request_id:crypto.randomUUID(),media:[],text:'说明现有判断',
  })
  await settled(goal_id, view=>view.tasks.some(task=>task.id===source.task_id))
  const before=await stable()
  const toolLog=await readFile(transcript,'utf8')
  const windowPromise=app.waitForEvent('window')
  await button(page,'观测').click()
  const monitor=await windowPromise
  monitor.on('pageerror', e => errors.push(e.message))
  monitor.setDefaultTimeout(15_000)
  await monitor.waitForFunction(()=>!!window.monitor)
  await monitor.locator('.monitor-app').waitFor()
  const inBackground=()=>app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows().every(w=>w.isVisible()&&!w.isFocused()))
  assert(await inBackground(),'观测验收不抢焦点')
  assert.deepEqual(await buttonNames(monitor),{
    workspace:false,monitor:true,discussion:false,node:'undefined',ipc:false,
    api:['annotate','onNavigate','openResearch','query','researchLinks','subscribe','toCore']
  })
  assert.equal((await buttonNames(page)).monitor,false)
  const researchWindow=app.waitForEvent('window')
  await button(monitor,'研究').click()
  const research=await researchWindow
  research.on('pageerror',e=>errors.push(e.message))
  await research.locator('aside[aria-label="研究区"]').waitFor()
  assert(await inBackground(),'研究区验收不抢焦点')
  const readOnly=await research.evaluate(async()=>({
    operations:Object.keys(window.research).sort(),others:!!(window.e0||window.monitor||window.discussion),
    node:typeof window.require,ipc:'ipcRenderer' in window,studies:(await window.research.query()).studies,
  }))
  assert.deepEqual(readOnly,{operations:['onNavigate','openMonitor','query','toCore'],others:false,
    node:'undefined',ipc:false,studies:[]})
  assert.deepEqual(await monitor.evaluate(()=>window.monitor.researchLinks()),[])
  await page.evaluate(()=>window.e0.openResearch({page:'domains'}))
  await research.getByRole('heading',{name:'领域迁移',level:1}).waitFor()
  assert.equal(app.windows().length,3,'重复导航复用已打开的研究窗口')
  assert.equal(await stable(),before,'研究区查询没有写入业务事件')
  await research.close()
  const head=await monitor.evaluate(()=>window.monitor.query({kind:'network'}))
  assert.equal(head.groups.filter(x=>x.id==='core').length,1)
  assert.equal(head.cursor,before)
  await button(monitor,'Token 用量').click()
  await monitor.getByRole('heading',{name:'Token 用量',exact:true}).waitFor()
  await monitor.getByText('账号周额度已用 29%',{exact:true}).waitFor()
  assert.deepEqual(await monitor.locator('.week-account dd').allTextContents(),
    ['12K','3K','3K','300K','213K'])
  const weekly=await monitor.evaluate(()=>window.monitor.query({kind:'weekly'}))
  assert.equal(weekly.accounts[0].current.samples,2)
  assert.equal(weekly.cursor,before)
  assert.equal(await monitor.locator('.usage-summary dd').first().textContent(),'未计全')
  assert.match(await monitor.locator('.quota-spend').innerText(),/周额度花费\s*未计全/)
  assert.equal(await monitor.locator('.usage-bars.live button').count(),60)
  assert.equal(await monitor.locator('.usage-chart').first().locator('.usage-caption b').textContent(),'12K')
  await button(monitor,'30 天').click()
  await monitor.locator('.usage-days summary').click()
  assert.equal(await monitor.locator('details.usage-days tbody tr').count(),30)
  assert.equal(await monitor.locator('details.usage-days tbody tr').first().locator('td').last().textContent(),'12K')
  assert.equal(JSON.stringify(weekly).includes('不应进入记录'),false)
  await button(monitor,'协作网络').click()
  const note={request_id:crypto.randomUUID(),event_id:source.receipt,kind:'correction' as const,text:'只保存在观察侧的补充-327'}
  const saved=await monitor.evaluate(note=>window.monitor.annotate(note),note)
  assert.deepEqual(await monitor.evaluate(note=>window.monitor.annotate(note),note),saved)
  await assert.rejects(()=>monitor.evaluate(note=>window.monitor.annotate({...note,text:'替代正文'}),note))
  await assert.rejects(()=>monitor.evaluate(({source,goal_id,note})=>window.monitor.toCore({
    goal_id,discuss:true,references:[source.task_id,note],
  }),{source,goal_id,note:saved.id}))
  await assert.rejects(()=>monitor.evaluate(()=>window.monitor.query({kind:'message.send' as never})))
  const original=await monitor.evaluate(event_id=>window.monitor.query({kind:'detail',event_id}),source.receipt)
  assert.equal(original.annotations?.[0].text,note.text)
  assert.equal(before,await stable())
  assert.equal(await readFile(transcript,'utf8'),toolLog)
  // 只让独立监控索引暂时不可用。业务主库、所有者和套接字均保持原样。
  await page.evaluate(id=>window.e0.openMonitor({goal_id:id}),goal_id)
  await monitor.locator('.prj').filter({hasText:'材料核对'}).waitFor()
  const index=join(root,'observer')
  const mode=(await stat(index)).mode & 0o777
  await monitor.evaluate(head=>{
    const seen = (window as unknown as {heard:unknown[]}).heard = [] as unknown[]
    window.monitor.subscribe(head, update=>seen.push(update))
  },{dataset:head.dataset,cursor:head.cursor,note_cursor:original.note_cursor})
  await delay(450)
  await chmod(index,0)
  try {
    await monitor.waitForFunction(()=> (window as unknown as {heard:{disconnected_since?:number}[]}).heard.some(h=>!!h.disconnected_since))
    await monitor.locator('.mon.off').waitFor()
    await button(monitor,'去沟通').click()
    await page.locator('.prj').filter({hasText:'材料核对'}).waitFor()
    await send('独立核对恢复行为')
    const during=await settled(goal_id,v=>v.messages.some(m=>m.text==='独立核对恢复行为'))
    assert(during.messages.some(m=>m.author==='core'&&m.text==='处理完成'))
    assert(await stable()>before)
  } finally {
    await chmod(index,mode)
  }
  const recovered=await stable()
  await monitor.waitForFunction(cursor=>
    (window as unknown as {heard:{cursor:number;gaps?:{recovered:number}[]}[]}).heard
      .some(h=>h.cursor===cursor&&h.gaps?.some(g=>g.recovered>0)),recovered)
  await monitor.locator('.mon:not(.off)').waitFor()
  await monitor.locator('.monitor-app[data-cursor="'+recovered+'"]').waitFor()
  assert.equal((await monitor.evaluate(()=>window.monitor.query({kind:'network'}))).cursor,recovered)

  const view = discussionSurface(app)
  const open=async()=>{
    await monitor.evaluate(({goal_id,source})=>window.monitor.toCore({
      goal_id,discuss:true,references:[source.task_id,source.receipt],
    }),{goal_id,source})
    for(let i=0;i<70;i++){
      const n=await view('document.querySelectorAll(".pop-ref .id").length')
      if(n===2)return
      await delay(100)
    }
    assert.fail('未找到独立工作区弹层')
  }
  await open()
  assert.deepEqual(await view('[typeof window.e0,typeof window.monitor,Object.keys(window.discussion).sort()]'),
    ['undefined','undefined',['close','continue','init','send']])
  assert.equal(await view('window.discussion.send({request_id:"错误引用",references:["core"],text:"拒绝"}).then(()=>false,()=>true)'),true)
  assert.equal(await view('window.discussion.send({request_id:"错误引用",references:[],text:""}).then(()=>false,()=>true)'),true)
  const input = async (text:string) => {
    assert.equal(await view(`(() => {
      const field=document.querySelector('.f1-ta')
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(field,${JSON.stringify(text)})
      field.dispatchEvent(new Event('input',{bubbles:true}))
      return field.value
    })()`),text)
  }
  await input('继续编辑内容')
  assert(await inBackground(),'讨论视图不抢焦点')
  await view('document.querySelector("button[aria-label=移除引用]").click()')
  assert.equal(await view('document.querySelectorAll(".pop-ref .id").length'),0)
  await view('document.querySelector(".pop-f button.lnk").click()')
  await page.waitForFunction(()=>document.querySelector<HTMLTextAreaElement>('.cmp-in')?.value==='继续编辑内容')
  assert.equal(await chat.inputValue(),'继续编辑内容')
  assert.equal(await stable(),recovered)
  await open()
  await input('从观测讨论')
  assert.equal(await view('document.querySelector(".pop-f button.pri").disabled'),false)
  await view('document.querySelector(".pop-f button.pri").click()')
  const v=await settled(goal_id,v=>v.messages.some(m=>m.text==='从观测讨论'))
  const m=v.messages.find(m=>m.text==='从观测讨论')!
  assert.deepEqual(m.references,[source.task_id,source.receipt])
  assert.notEqual(m.task_id,source.task_id)
  assert.equal(v.tasks.find(t=>t.id===source.task_id)?.rev,1)
  const raw=await readFile(transcript,'utf8')
  assert(raw.includes(source.receipt))
  assert(!raw.includes(note.text))
  assert(!JSON.stringify(v).includes(note.text))
  await monitor.close()
  assert.equal(await chat.inputValue(),'继续编辑内容')
})

test('群间通信和定向消息板贯通 W1、O2、F1，内部文字不进入人类对话', {timeout:90_000}, async t => {
  const {app,page,side,read,send,service,settled,transcript,errors} = await launch(t, 'social.cjs')
  const inBackground = () => app.evaluate(({BrowserWindow}) =>
    BrowserWindow.getAllWindows().every(w => w.isVisible() && !w.isFocused()))
  assert.ok(await inBackground())
  await send('持续整理复核材料')
  const original = await settled('', v => v.goals.some(g => g.id !== 'e0-self') && v.messages.some(m => m.text === '已建立材料复核目标'))
  const goal_id = original.goals[0].id
  const baseline = await cleanedCursor(service)
  const before = await read(goal_id)
  const goal = before.goals.find(p => p.id === goal_id)!
  assert.equal(goal.group_count,2)
  assert.ok(goal.member_count > 7)
  assert.deepEqual((await read()).messages.map(m => m.text), ['持续整理复核材料','已建立材料复核目标'])
  assert.deepEqual(before.messages,[])
  const journal = await readFile(transcript, 'utf8')
  assert.doesNotMatch(journal, /"success":false/)
  assert.ok(journal.includes('收到目标消息板通知') && journal.includes('内部核对已接收'))
  await button(side, '全部目标').click()
  const open = app.waitForEvent('window')
  await button(page, goal.group_count + ' 群 · ' + goal.member_count + ' 人').click()
  const monitor = await open
  monitor.setDefaultTimeout(12_000)
  monitor.on('pageerror', err => errors.push(err.message))
  await monitor.locator('.o2 .gx').filter({hasText:'材料调查群'}).waitFor()
  assert.ok(await inBackground())
  const graph = await monitor.evaluate(goal_id => window.monitor.query({kind:'network',goal_id}),goal_id)
  const team = graph.groups.find(g => g.name === '材料调查群')!
  assert.ok(team.id && graph.groups.filter(g => g.id === 'core').length === 1)
  assert.equal(team.member_count + graph.groups.find(g => g.id === 'core')!.member_count,goal.member_count)
  assert.equal(await monitor.locator('.gx-m li').count(),team.member_count)
  const link = graph.edges.find(e => e.source === team.id || e.target === team.id)!
  assert.deepEqual([link.source,link.target].sort(),[team.id,'core'].sort())
  assert.equal(link.count,3)
  const {source,target} = link
  await monitor.locator('.elab[data-source="'+source+'"][data-target="'+target+'"]').click()
  const edge = await monitor.evaluate(p => window.monitor.query({kind:'edge',...p}),{source,target,goal_id})
  assert.equal(edge.messages.length,3)
  const first = edge.messages.find(m => m.text === '仅交给目标群的核对请求')!
  const reply = edge.messages.find(m => m.reply_to === first.id)!
  assert.equal(reply.source,team.id)
  assert.equal(reply.text,'内部核对已接收')
  await monitor.locator('.eml .lnk').filter({hasText:'回复'}).click()
  await monitor.locator('.eml .highlight').filter({hasText:first.text}).waitFor()
  await monitor.locator('.eml .lnk').filter({hasText:'帖子'}).click()
  const detail = monitor.locator('.post-detail')
  await detail.getByText('内部原件标记为静态记录',{exact:true}).waitFor()
  const post = edge.messages.find(m => m.post_id)!.post_id!
  const thread = await monitor.evaluate(p => window.monitor.query({kind:'board',...p}),{goal_id,post_id:post})
  assert.deepEqual(thread.post?.audience?.toSorted(),[team.id,'core'].sort(),'可见范围包含原作者与定向接收群')
  assert.equal(thread.reads?.length,1)
  assert.equal(thread.reads![0].group_id,team.id)
  await detail.locator('.tabs button').filter({hasText:'读取'}).click()
  await detail.locator('.post-actions').getByText('已读取').waitFor()
  assert.equal((await service.request<{cursor:number}>('status')).cursor,baseline,'查看群间通信和原帖没有写入业务事件')
  assert.equal(await readFile(transcript,'utf8'),journal,'人类查看原帖不产生模型回合')
  const surface = discussionSurface(app)
  async function discuss(id: string, text: string) {
    await button(monitor,'与核心团队讨论').click()
    let refs: unknown
    for (let i=0; i<80; ++i) {
      refs = await surface('Array.from(document.querySelectorAll(".pop-ref .id"),n=>n.title)')
      if (Array.isArray(refs) && refs.length) break
      await delay(70)
    }
    assert.deepEqual(refs,[id])
    assert.equal(await surface('document.querySelector(".f1-ta").value'),'')
    assert.ok(await inBackground())
    await surface(`(() => {
      const field = document.querySelector('.f1-ta')
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(field,${JSON.stringify(text)})
      field.dispatchEvent(new Event('input',{bubbles:true}))
    })()`)
    await surface('document.querySelector(".pop-f button.pri").click()')
  }
  await discuss(post,'请说明本次引用')
  const after = await settled(goal_id,v => v.messages.some(m => m.text === '已收到讨论引用'))
  assert.deepEqual(after.messages.map(m => m.text), ['请说明本次引用','已收到讨论引用'])
  assert.deepEqual(after.messages[0].references,[post])
  await button(monitor,'群与连线').click()
  await monitor.locator('.eml .edge-message').filter({hasText:reply.text}).click()
  await discuss(reply.id,'请核实这条回复')
  const last = await settled(goal_id,v => v.messages.some(m => m.text === '已核对回复编号'))
  assert.deepEqual(last.messages.map(m => m.text), ['请说明本次引用','已收到讨论引用','请核实这条回复','已核对回复编号'])
  assert.deepEqual(last.messages[2].references,[reply.id])
  const log = (await readFile(transcript,'utf8')).trim().split('\n').map(line => JSON.parse(line))
  const prompts = log.filter(r => r.method === 'turn/start').map(r => r.params.input[0].text) as string[]
  for (const [text,id] of [['请说明本次引用',post], ['请核实这条回复',reply.id]]) {
    const prompt = prompts.find(s => s.endsWith('\n本次输入\n' + text))
    assert.ok(prompt && prompt.includes(id))
    assert.doesNotMatch(prompt, /内部原件标记|内部核对已接收|仅交给目标群的核对请求/)
  }
  assert.equal((await monitor.evaluate(p => window.monitor.query({kind:'board',...p}),
    {goal_id,post_id:post})).reads?.length,1)
  await monitor.close()
  await page.locator('.pn').filter({hasText:'材料复核'}).click()
  await page.locator('.msg-ref .id').filter({hasText:post}).waitFor()
  await page.locator('.msg-ref .id').filter({hasText:reply.id}).waitFor()
  assert.doesNotMatch(await page.locator('.cv').innerText(), /内部原件|内部回信|内部核对/)
})

test('离线桌面登记、一次显示、换新密钥恢复、旧钥签名轮换', {timeout:50_000},async t=>{
  const { page,root }=await launch(t)
  const {checkKeys}=await import('./keys')
  await checkKeys(page,root)
})
