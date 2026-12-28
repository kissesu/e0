import { test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { chmod, mkdir, readFile, realpath, stat, writeFile, readdir } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { _electron, type ElectronApplication, type Page } from 'playwright-core'
import type { ApprovalStatus, View } from '../src/api'

import { begin, button, cleanedCursor, desktop } from './desktop'
async function visit(page:Page,name:string) {
  await page.locator('#cmd').click()
  await page.locator('#pq').fill(name)
  await page.locator('#pl .pi').getByText(name,{exact:true}).first().click()
  await page.locator('#pq').waitFor({state:'hidden'})
}
async function conversation(page:Page) {
  if(!await page.locator('#talk.open').count())await page.locator('#talkTile').click()
  await page.locator('#talk.open #msgs').waitFor()
}
async function fold(page:Page){
  if(await page.locator('#talk.open').count())await page.locator('#fold').click()
  await page.locator('#talkTile').waitFor()
}
async function member(page:Page,id:string){
  await fold(page)
  await page.locator('.nd.core .nh').click()
  await page.locator('#card .mc').filter({hasText:id}).click()
}
async function editMember(page:Page,id='en-1'){
  await member(page,id)
  await button(page.locator('#card'),'编辑 AGENT.md').click()
  await page.getByLabel('规范',{exact:true}).waitFor()
}

async function launch(t:TestContext,fixture='workspace.cjs') {
  const { app, page, service, root, transcript, claude, errors }=await desktop(t,fixture)
  await begin(page)
  const side = page.locator('#card')
  const dialog = page.getByRole('dialog')
  const chat = page.locator('#say')
  const read = (id = '') => page.evaluate(goal_id => window.e0.read({ goal_id }), id)
  async function send(text: string) {
    await conversation(page)
    await chat.fill(text)
    await chat.press('Enter')
    await page.locator('.msg.me').filter({hasText:text}).first().locator('.rc').waitFor()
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
  const { app, page, side, dialog, read, send, settled, transcript } = await launch(t)
  // 附加目录用数据目录之外的临时目录。原生选择框由测试直接返回该目录。
  await mkdir(join(dirname(transcript), '资料'), { recursive: true })
  const shared = await realpath(join(dirname(transcript), '资料'))
  await app.evaluate(({ dialog }, dir) => {
    dialog.showOpenDialog = (async () => ({ canceled: false, filePaths: [dir] })) as typeof dialog.showOpenDialog
  }, shared)
  await page.locator('.nd.me').click()
  await button(page,'登记签名密钥').click()
  await dialog.locator('.primary').click()
  await dialog.locator('.codes').waitFor()
  await dialog.getByRole('checkbox').click()
  await button(dialog,'完成').click()
  const confirmGrant=async(goal:string)=>{
    const modal=page.getByRole('dialog',{name:'确认改动',exact:true})
    await modal.locator('details.sec-d').filter({hasText:'签名详情'}).waitFor()
    const current=await read(goal)
    assert.deepEqual(goal?current.goals.find(g=>g.id===goal)?.grant.roots:current.default_grant.roots,[])
    await modal.locator('.primary').click()
    await modal.waitFor({state:'hidden'})
  }
  await page.locator('.nd.core .nh').click()
  await page.locator('#s-members .mc').nth(6).waitFor()
  assert.equal(await page.locator('#s-members .mc').count(),7)
  assert.match(await page.locator('#s-config').innerText(),/GROUP.md/)
  await editMember(page)
  const editor=page.getByLabel('规范',{exact:true})
  await page.getByText('members/en-1/AGENT.md',{exact:false}).first().waitFor()
  const original=await editor.inputValue()
  assert.ok((await page.evaluate(()=>window.e0.config('en-1'))).text.includes('## 能力'))
  assert.ok(await page.getByLabel('能力',{exact:true}).evaluate(el=>(el as HTMLTextAreaElement).readOnly))
  await editor.fill(original+'\n核对时保留出处。')
  const second=app.waitForEvent('window')
  await app.evaluate(({Menu})=>Menu.getApplicationMenu()!.items[1].submenu!.items[0].click())
  const other=await second
  other.setDefaultTimeout(9_000)
  await editMember(other)
  await other.getByLabel('规范',{exact:true}).fill(original+'\n请注明材料版本。')
  await button(other,'保存').click()
  await other.locator('#panel .cbar button.solid:disabled').waitFor()
  await other.close()
  await button(page,'保存').click()
  const conflict=page.locator('.conf')
  await conflict.waitFor()
  assert.match(await editor.inputValue(),/核对时保留出处/)
  await conflict.getByText('完整原文').click()
  assert.match(await conflict.locator('details pre').first().innerText(),/请注明材料版本/)
  await editor.fill(original+'\n请注明材料版本。\n核对时保留出处。')
  await button(page,'把草稿存为新修订').click()
  await conflict.waitFor({state:'hidden'})
  const merged=await page.evaluate(()=>window.e0.config('en-1'))
  assert.equal(merged.draft,undefined,'人工合并后的草稿已解决')
  assert.match(merged.text,/请注明材料版本。\n核对时保留出处。/)
  await page.keyboard.press('Escape')
  await visit(page,'客户端、模型与思考深度')
  await dialog.locator('[data-model=test]').click()
  const ultra=dialog.locator('[data-effort=ultra]')
  await ultra.click()
  assert.doesNotMatch(await ultra.innerText(),/委派/)
  assert.match(await ultra.innerText(),/[\u4e00-\u9fff]+\s*ultra/)
  await dialog.locator('[data-effort=low]').click()
  await button(dialog,'保存').click()
  await dialog.waitFor({state:'hidden'})
  await button(page,'全部目标').click()
  await button(page,'开始一件事').click()
  await button(page,'正在做的事').click()
  const start=page.getByRole('textbox',{name:'开始一件事'})
  await start.fill('整理一批长期材料')
  const initialScope=button(page,'核心群默认授权')
  const scope=page.getByRole('dialog',{name:'调整授权'})
  await initialScope.click()
  assert.equal(await scope.getByRole('switch').count(),0,'授权只管目录，不再有联网或付费开关')
  await button(scope,'添加目录').click()
  await scope.getByText(shared).waitFor()
  await button(scope,'保存').click()
  await confirmGrant('')
  await initialScope.waitFor()
  assert.deepEqual((await read()).default_grant.roots,[shared])
  await initialScope.click()
  await button(scope,'移除 '+shared).click()
  await button(scope,'保存').click()
  await scope.waitFor({state:'hidden'})
  assert.deepEqual((await read()).default_grant.roots,[])
  assert.equal(await start.inputValue(),'整理一批长期材料')
  await button(page,'交给核心群').click()
  await page.locator('.msg strong').filter({hasText:'已建立目标'}).waitFor()
  const first = await settled('', v => v.goals.some(g => g.id !== 'e0-self'))
  const goal = first.goals.find(g => g.name === '材料核对')!.id
  assert.equal(first.model.model, 'test')
  assert.equal(first.goals.find(g => g.id === goal)!.origin_id, first.messages[0].id)
  assert.equal(first.goals.find(g => g.id === goal)!.origin_at, first.messages[0].created_at)
  assert.equal(first.goals.find(g => g.id === goal)!.intent, 'work')
  assert.equal(first.tasks[0].conversation_id, '')
  const focus=async()=>{
    await fold(page)
    await page.locator('.fl').filter({hasText:'材料核对'}).click()
    await side.locator('.goal-title').getByText('材料核对').or(side.locator('.goal-title').filter({hasText:'材料核对'})).first().waitFor()
    assert.equal(await side.locator('.goal-title').getAttribute('title'),'材料核对 · '+goal)
  }
  await focus()
  await send('说明现有判断')
  await page.locator('.msg').filter({hasText:'理解已记录'}).waitFor()
  await settled(goal)
  await focus()
  await side.locator('.und').filter({hasText:'已有两份材料'}).waitFor()
  assert.match(await side.locator('#s-und').innerText(),/格式可能不同/)
  await side.locator('#s-story').getByText('整理一批长期材料',{exact:true}).click()
  await page.locator('.msg.located .rc').waitFor()
  await focus()
  await send('询问材料版本')
  await page.locator('.msg .dec').waitFor()
  const question=await settled(goal,v=>v.decisions.some(d=>d.kind==='question'))
  assert.equal(question.notices.length,1)
  await member(page,'en-1')
  await visit(page,'通知')
  await dialog.getByText('收到两份原文。').click()
  await page.locator('.msg.located .dec').waitFor()
  await button(page,'第二版').click()
  await button(page.locator('.msg.located .dec'),'回复').click()
  await page.locator('.msg .tx').filter({hasText:'按第二版核对。'}).waitFor()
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
  await button(page.locator('#threads'),'总对话').click()
  await page.locator('#threads .thr.on').filter({hasText:'总对话'}).waitFor()
  await page.locator('#cmd').click()
  await page.locator('#pq').fill(receipt.toLowerCase())
  await page.locator('#pl .pi').filter({hasText:receipt}).first().click()
  await page.locator('.msg.located .ev2').filter({hasText:receipt}).waitFor()
  await send('提议对照线上资料')
  await button(page,'修改范围').waitFor()
  const proposal=await settled(goal,v=>v.decisions.some(d=>d.kind==='proposal'))
  assert.deepEqual(proposal.goals.find(g=>g.id===goal)!.grant.roots,[])
  await focus()
  await side.locator('#s-goal .row').filter({hasText:'核对所有线上记录'}).click()
  await page.locator('.msg.located .dec').waitFor()
  await button(page,'修改范围').click()
  await dialog.getByText(shared).waitFor()
  await dialog.getByLabel('目标',{exact:true}).fill('只核对最新的线上记录')
  await button(dialog,'批准').click()
  await confirmGrant(goal)
  await dialog.waitFor({state:'hidden'})
  await page.locator('.dif b').filter({hasText:'只核对最新的线上记录'}).first().waitFor()
  const approved = await settled(goal, v => v.goals.find(g => g.id === goal)!.grant.roots.includes(shared))
  assert.equal(approved.goals.find(g => g.id === goal)!.goal, '只核对最新的线上记录')
  assert.equal(approved.decisions[0].goal, '核对所有线上记录')
  assert.equal(approved.decisions[0].approved_goal, approved.goals.find(g => g.id === goal)!.goal)
  assert.equal(approved.notices.length, 0)
  assert.deepEqual(approved.default_grant.roots, [])
  await send('继续核对')
  await settled(goal)
  await focus()
  await button(side.locator('#s-auth'),'调整').click()
  await side.locator('.sources summary').click()
  const source=side.locator('.origin').filter({hasText:shared}).getByRole('button')
  assert.match(await source.innerText(),/已批准/)
  await source.click()
  await page.locator('.msg.located .dec .dif b').filter({hasText:'只核对最新的线上记录'}).waitFor()
  await focus()
  await button(side.locator('#s-auth'),'调整').click()
  await side.locator('#s-dirs .dir').filter({hasText:shared}).getByRole('button',{name:'移除'}).click()
  await side.locator('#s-dirs .dir').filter({hasText:shared}).waitFor({state:'detached'})
  assert.deepEqual((await read(goal)).goals.find(g=>g.id===goal)!.grant.roots,[])
  await focus()
  await button(side.locator('#s-goal'),'修改').click()
  await dialog.getByLabel('目标',{exact:true}).fill('补充核对出处')
  await button(dialog,'保存').click()
  await side.locator('.goal').filter({hasText:'补充核对出处'}).waitFor()
  await side.locator('.history summary').click()
  await button(side,'撤回当前版本').click()
  await side.locator('.goal').filter({hasText:'只核对最新的线上记录'}).waitFor()
  const withdrawn = await read(goal)
  assert.equal(withdrawn.goals.find(g => g.id === goal)!.goal_rev, 4)
  assert.ok(withdrawn.revisions.some(r => r.text === '补充核对出处' && r.withdrawn))
  await send('提议增加付费额度')
  await button(page,'拒绝').waitFor()
  await settled(goal)
  await visit(page,'决策记录')
  await side.locator('button.row').filter({hasText:'写入归档目录'}).click()
  await button(page.locator('.msg.located'),'拒绝').click()
  await page.locator('.msg.located .dec .chip').filter({hasText:'已拒绝'}).waitFor()
  const rejected = await read(goal)
  assert.equal(rejected.goals.find(g => g.id === goal)!.rev, withdrawn.goals.find(g => g.id === goal)!.rev)
  assert.deepEqual(rejected.goals.find(g => g.id === goal)!.grant.roots, [])
  assert.equal(rejected.notices.length, 0)

  await send('交接')
  await page.getByText('研究者独立答复', { exact: true }).waitFor()
  const delegated = await settled(goal)
  assert.equal(delegated.messages.at(-1)?.member_id, 're-1')
  assert.ok(delegated.handoffs.some(h => h.sender === 'co-1' && h.recipient === 're-1'))
  await editMember(page)
  assert.match(await editor.inputValue(),/核对时保留出处/)
  await page.keyboard.press('Escape')
  await member(page,'re-1')
  await side.locator('.sec').filter({hasText:'近期交接'}).locator('.row').first().click()
  await page.locator('.msg.located').filter({hasText:'交接'}).waitFor()

  await app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows()[0].setContentSize(720,540))
  await page.waitForFunction(()=>innerWidth===720&&innerHeight===540)
  await visit(page,'全部目标')
  await side.locator('.goal-option').getByTitle('材料核对',{exact:true}).click()
  await button(side,'暂停目标').click()
  await dialog.getByLabel(/原因/).fill('核对进度')
  await button(dialog,'暂停').click()
  await button(side,'恢复目标').waitFor()
  assert.equal((await read(goal)).goals.find(g=>g.id===goal)!.status,'人工暂停')
  await button(page,'全部目标').click()
  const card=side.locator('.goal-option').filter({hasText:'材料核对'})
  await card.locator('.chip').filter({hasText:'暂停'}).waitFor()
  await card.locator('.grow button').first().click()
  await button(side,'恢复目标').click()
  await button(side,'暂停目标').waitFor()
  assert.equal((await read(goal)).goals.find(g=>g.id===goal)!.goal,approved.goals.find(g=>g.id===goal)!.goal)
  await send('挂起长任务')
  const hanging=page.locator('.msg.me').filter({hasText:'挂起长任务'}).first()
  await hanging.locator('.rc').filter({hasText:/[^待]接手/}).waitFor()
  const task=(await read(goal)).tasks.find(t=>t.title==='挂起长任务')!
  await visit(page,'开始一件事')
  await button(page,'正在做的事').click()
  await button(page,'关联目标或任务').click()
  await page.getByLabel('搜索对象或 ID').fill(task.id)
  await page.getByRole('dialog',{name:'关联目标或任务'}).getByText('挂起长任务',{exact:true}).click()
  await button(page,'材料核对授权').click()
  assert.equal(await scope.getByText(shared).count(),0)
  await button(scope,'取消').click()
  await start.fill('只讨论关联材料')
  await button(page,'交给核心群').click()
  await page.locator('.msg.located').filter({hasText:'只讨论关联材料'}).waitFor()
  await page.locator('.msg.located .rc').getByText('已完成').waitFor()
  const linked = await read(goal)
  const discussion = linked.messages.find(m => m.text === '只讨论关联材料')!
  assert.equal(discussion.reference, task.id)
  assert.notEqual(discussion.task_id, task.id)
  assert.equal(linked.tasks.find(t => t.id === task.id)?.rev, task.rev)
  assert.ok(['已接手', '执行中'].includes(linked.tasks.find(t => t.id === task.id)!.status))
  await button(hanging, '停止').click()
  await button(dialog,'停止').click()
  await hanging.getByText('已取消').waitFor()
  await visit(page,'全部目标')
  await card.getByTitle('材料核对',{exact:true}).click()
  await button(side,'终止').click()
  await dialog.getByLabel('原因').fill('保留结论')
  await button(dialog,'终止').click()
  await side.locator('.cons').filter({hasText:'已终止'}).waitFor()
  assert.equal((await read(goal)).goals.find(g => g.id === goal)!.status, '已终止')
  await conversation(page)
  assert.equal(await page.locator('#say').isEditable(),false)
  assert.equal(await page.locator('#clip').isDisabled(),true)
  assert.equal(await page.locator('#msgs .mact .reply').count(),0)
  await page.locator('#threads').getByText('总对话',{exact:true}).click()
  await page.locator('#say:not([readonly])').waitFor()
  assert.equal(await page.locator('#clip').isEnabled(),true)
  assert.equal(await page.locator('.app').evaluate(el => el.scrollWidth - el.clientWidth), 0)

  const requests = (await readFile(transcript, 'utf8')).trim().split('\n').map(line => JSON.parse(line))
  const profiles = requests.filter(r => ['thread/start', 'thread/resume'].includes(r.method))
    .map(r => r.params.config.permissions[r.params.permissions])
  assert.ok(profiles.every(p => p.network.enabled === true), '成员始终可以联网')
  assert.notEqual(profiles[0].filesystem[shared], 'write')
  assert.ok(profiles.some(p => p.filesystem[shared] === 'write'), '扩大授权后的下一回合须使用新权限')
  assert.notEqual(profiles.at(-1).filesystem[shared], 'write')
})

test('Electron 选择 Claude 后使用该模型与档位执行，原生默认和切回 Codex 不串用', { timeout: 60_000 }, async t => {
  const { page, side, dialog, read, send, settled, claude } = await launch(t)
  const model=dialog.locator('[data-model]')
  const effort=dialog.locator('[data-effort]')
  const save=async()=>{
    await button(dialog,'保存').click()
    await dialog.waitFor({state:'hidden'})
    return (await read()).model
  }
  const settings=()=>visit(page,'客户端、模型与思考深度')
  await settings()
  await button(dialog,'Claude').click()
  await dialog.getByText(/Claude/).filter({hasText:/已登录/}).first().waitFor()
  await dialog.locator('[data-model="claude-fixture"]').waitFor()
  assert.deepEqual(await model.evaluateAll(els=>els.map(el=>el.getAttribute('data-model'))),['','claude-fixture','claude-unlisted'])
  assert.match(await model.nth(1).innerText(),/Claude 测试模型/)
  assert.match(await model.nth(2).innerText(),/原生默认模型/)
  await dialog.locator('[data-model="claude-fixture"]').click()
  assert.deepEqual(await effort.evaluateAll(els=>els.map(el=>el.getAttribute('data-effort'))),['low','medium','high'])
  await dialog.locator('[data-effort="medium"]').click()
  assert.deepEqual(await save(), { provider: 'claude', model: 'claude-fixture', effort: 'medium', rev: 2 })
  await send('核对模型切换')
  const first = await settled('')
  assert.equal(first.messages.at(-1)?.text, 'Claude 已接手')
  assert.equal(first.messages.at(-1)?.member_id, 'co-1')

  await settings()
  await dialog.locator('[data-model=claude-unlisted]').click()
  await dialog.getByText('由官方客户端选择').waitFor()
  assert.equal(await effort.count(),1)
  assert.match(await effort.innerText(),/原生默认\s*default/)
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
  await visit(page,'交付成果')
  await side.locator('button.row').filter({hasText:'核对结果'}).first().click()
  await side.getByText(artifact.hash).first().waitFor()
  await side.getByText('提交成果').first().waitFor()
  await side.locator('.artifact-action summary').filter({hasText:'退出码 0'}).first().click()
  await side.getByText('写入并回读 result.txt').first().waitFor()
  await side.getByText('核对通过',{exact:true}).first().waitFor()
  await button(side,'查看原消息').click()
  const origin = page.locator('.msg.located').filter({ hasText: '真实落盘' })
  await origin.waitFor()
  await button(origin, '回复').click()
  await page.locator('#tray .reply').getByText('真实落盘').waitFor()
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
  await dialog.locator('[data-model=test]').click()
  await dialog.locator('[data-effort=low]').click()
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
        if(await wc.executeJavaScript('Boolean(window.discussion && document.querySelector("#wtx"))'))
          return await wc.executeJavaScript(script)
      } catch(e) {
        if(!wc.isDestroyed()) throw e
      }
    }
    return null
  },script)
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
  const goal_id=initial.goals.find(g=>g.name==='材料核对')!.id
  const source=await service.request<{task_id:string;receipt:string}>('message.send',{
    goal_id,request_id:crypto.randomUUID(),media:[],text:'说明现有判断',
  })
  await settled(goal_id, view=>view.tasks.some(task=>task.id===source.task_id))
  const before=await stable()
  const toolLog=await readFile(transcript,'utf8')
  const windowPromise=app.waitForEvent('window')
  await button(page,'在观测区打开协作网络').click()
  const monitor=await windowPromise
  monitor.on('pageerror', e => errors.push(e.message))
  monitor.setDefaultTimeout(15_000)
  await monitor.waitForFunction(()=>!!window.monitor)
  await monitor.locator('.monitor-app').waitFor()
  const inBackground=()=>app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows().every(w=>w.isVisible()&&!w.isFocused()))
  assert(await inBackground(),'观测验收不抢焦点')
  assert.deepEqual(await buttonNames(monitor),{
    workspace:false,monitor:true,discussion:false,node:'undefined',ipc:false,
    api:['annotate','context','onNavigate','openResearch','query','researchLinks','subscribe','toCore']
  })
  assert.equal((await buttonNames(page)).monitor,false)
  const researchWindow=app.waitForEvent('window')
  await visit(monitor,'研究区')
  const research=await researchWindow
  research.on('pageerror',e=>errors.push(e.message))
  await research.locator('.cli').waitFor()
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
  await visit(monitor,'订阅用量')
  await monitor.getByRole('heading',{name:'Token 用量',exact:true}).waitFor()
  await monitor.getByText('账号周额度已用 29%',{exact:true}).waitFor()
  assert.deepEqual(await monitor.locator('.week-account dd').allTextContents(),
    ['12K','3K','3K','300K','213K'])
  const weekly=await monitor.evaluate(()=>window.monitor.query({kind:'weekly'}))
  assert.equal(weekly.accounts[0].current.samples,2)
  assert.equal(weekly.cursor,before)
  assert.equal(weekly.accounts[0].current.subscription,true)
  assert.equal(await monitor.locator('.usage-summary dd').first().textContent(),'订阅内')
  assert.match(await monitor.locator('.quota-spend').innerText(),/周额度花费\s*订阅内/)
  assert.equal(await monitor.locator('.usage-bars.live button').count(),60)
  assert.equal(await monitor.locator('.usage-chart').first().locator('.usage-caption b').textContent(),'12K')
  await button(monitor,'30 天').click()
  await monitor.locator('.usage-days summary').click()
  assert.equal(await monitor.locator('details.usage-days tbody tr').count(),30)
  assert.equal(await monitor.locator('details.usage-days tbody tr').first().locator('td').last().textContent(),'12K')
  assert.equal(JSON.stringify(weekly).includes('不应进入记录'),false)
  await monitor.keyboard.press('Escape')
  await monitor.locator('#usage').waitFor({state:'hidden'})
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
  await monitor.locator('#card .ch').filter({hasText:'材料核对'}).waitFor()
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
    await monitor.locator('#msync.off').waitFor()
    await button(monitor,'去沟通').click()
    await page.locator('#threads .thr.on').filter({hasText:'材料核对'}).waitFor()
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
  await monitor.locator('#msync:not(.off)').waitFor()
  await monitor.locator('.monitor-app[data-cursor="'+recovered+'"]').waitFor()
  assert.equal((await monitor.evaluate(()=>window.monitor.query({kind:'network'}))).cursor,recovered)

  const view = discussionSurface(app)
  const open=async()=>{
    await monitor.evaluate(({goal_id,source})=>window.monitor.toCore({
      goal_id,discuss:true,references:[source.task_id,source.receipt],
    }),{goal_id,source})
    for(let i=0;i<70;i++){
      const n=await view('document.querySelectorAll("#wpop .rf").length')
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
      const field=document.querySelector('#wtx')
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(field,${JSON.stringify(text)})
      field.dispatchEvent(new Event('input',{bubbles:true}))
      return field.value
    })()`),text)
  }
  await input('继续编辑内容')
  assert(await inBackground(),'讨论视图不抢焦点')
  await view('document.querySelector("button[aria-label=移除引用]").click()')
  assert.equal(await view('document.querySelectorAll("#wpop .rf").length'),1)
  await view('document.querySelector("button[aria-label=移除引用]").click()')
  assert.equal(await view('document.querySelectorAll("#wpop .rf").length'),0)
  await view('document.querySelector("#wpop .wf button.ghost").click()')
  await page.waitForFunction(()=>document.querySelector<HTMLTextAreaElement>('#say')?.value==='继续编辑内容')
  assert.equal(await chat.inputValue(),'继续编辑内容')
  assert.equal(await stable(),recovered)
  await open()
  await input('从观测讨论')
  assert.equal(await view('document.querySelector("#wpop .wf button.solid").disabled'),false)
  await view('document.querySelector("#wpop .wf button.solid").click()')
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
  const goal_id = original.goals.find(g=>g.name==='材料复核')!.id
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
  await fold(page)
  await button(page,'全部目标').click()
  const open = app.waitForEvent('window')
  await button(page, goal.group_count + ' 群 · ' + goal.member_count + ' 人').click()
  const monitor = await open
  monitor.setDefaultTimeout(12_000)
  monitor.on('pageerror', err => errors.push(err.message))
  await monitor.locator('#card .row').filter({hasText:'材料调查群'}).first().click()
  assert.ok(await inBackground())
  const graph = await monitor.evaluate(goal_id => window.monitor.query({kind:'network',goal_id}),goal_id)
  const team = graph.groups.find(g => g.name === '材料调查群')!
  assert.ok(team.id && graph.groups.filter(g => g.id === 'core').length === 1)
  assert.equal(team.member_count + graph.groups.find(g => g.id === 'core')!.member_count,goal.member_count)
  await monitor.locator('#def').waitFor()
  assert.equal(await monitor.locator('#card .row[title*=" · '+team.id+'-"]').count(),team.member_count)
  const link = graph.edges.find(e => e.source === team.id || e.target === team.id)!
  assert.deepEqual([link.source,link.target].sort(),[team.id,'core'].sort())
  assert.equal(link.count,3)
  const {source,target} = link
  await monitor.locator('.ehit').and(monitor.getByRole('button',{name:/材料调查群 ⇄ 核心群|核心群 ⇄ 材料调查群/})).press('Enter')
  const edge = await monitor.evaluate(p => window.monitor.query({kind:'edge',...p}),{source,target,goal_id})
  assert.equal(edge.messages.length,3)
  const first = edge.messages.find(m => m.text === '仅交给目标群的核对请求')!
  const reply = edge.messages.find(m => m.reply_to === first.id)!
  assert.equal(reply.source,team.id)
  assert.equal(reply.text,'内部核对已接收')
  await monitor.locator('#card .links .lk').filter({hasText:/原消息|回复的帖子/}).click()
  await monitor.locator('#card .lm.on').filter({hasText:first.text}).waitFor()
  await monitor.locator('#card .links .lk').filter({hasText:'帖子'}).click()
  const detail = monitor.locator('#panel .pgrid')
  await detail.getByText('内部原件标记为静态记录',{exact:true}).waitFor()
  const post = edge.messages.find(m => m.post_id)!.post_id!
  const thread = await monitor.evaluate(p => window.monitor.query({kind:'board',...p}),{goal_id,post_id:post})
  assert.deepEqual(thread.post?.audience?.toSorted(),[team.id,'core'].sort(),'可见范围包含原作者与定向接收群')
  assert.equal(thread.reads?.length,1)
  assert.equal(thread.reads![0].group_id,team.id)
  await detail.locator('.sec').filter({hasText:'读过'}).getByText(/已读取/).waitFor()
  assert.equal((await service.request<{cursor:number}>('status')).cursor,baseline,'查看群间通信和原帖没有写入业务事件')
  assert.equal(await readFile(transcript,'utf8'),journal,'人类查看原帖不产生模型回合')
  const surface = discussionSurface(app)
  async function discuss(id: string, text: string) {
    await button(monitor,id===post?'带着这条帖子讨论':'讨论').click()
    let refs: unknown
    for (let i=0; i<80; ++i) {
      refs = await surface('Array.from(document.querySelectorAll("#wpop .rf"),n=>n.title)')
      if (Array.isArray(refs) && refs.length) break
      await delay(70)
    }
    assert.deepEqual(refs,[id])
    assert.equal(await surface('document.querySelector("#wtx").value'),'')
    assert.ok(await inBackground())
    await surface(`(() => {
      const field = document.querySelector('#wtx')
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(field,${JSON.stringify(text)})
      field.dispatchEvent(new Event('input',{bubbles:true}))
    })()`)
    await surface('document.querySelector("#wpop .wf button.solid").click()')
  }
  await discuss(post,'请说明本次引用')
  const after = await settled(goal_id,v => v.messages.some(m => m.text === '已收到讨论引用'))
  assert.deepEqual(after.messages.map(m => m.text), ['请说明本次引用','已收到讨论引用'])
  assert.deepEqual(after.messages[0].references,[post])
  await button(monitor.locator('#panel'),'关闭').click()
  await monitor.locator('#card .lm').filter({hasText:reply.text}).click()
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
  await side.locator('.goal-option').getByTitle('材料复核',{exact:true}).click()
  await conversation(page)
  await page.locator('.msg-ref span').filter({hasText:post}).waitFor()
  await page.locator('.msg-ref span').filter({hasText:reply.id}).waitFor()
  assert.doesNotMatch(await page.locator('#msgs').innerText(), /内部原件|内部回信|内部核对/)
})

test('离线桌面登记、一次显示、换新密钥恢复、旧钥签名轮换', {timeout:50_000},async t=>{
  const { page,root }=await launch(t)
  const {checkKeys}=await import('./keys')
  await checkKeys(page,root)
})

test('单独核对一次系统验证时只登记一把密钥，不提议授权或轮换', {timeout:30_000},async t=>{
  const {page,root,read}=await launch(t)
  const {checkKeys}=await import('./keys')
  await checkKeys(page,root,'enroll')
  const {approval,default_grant}=await read()
  assert.equal(approval?.key.generation,1)
  assert.equal(approval?.pending.length,0)
  assert.equal(approval?.history?.length??0,0)
  assert.deepEqual(default_grant.roots,[])
  assert.equal((await readdir(join(root,'approval-keys'))).filter(f=>f.endsWith('.test')).length,1)
})

async function waitForKeyFiles(keys:string,check:(files:string[])=>boolean) {
  for(let i=0;i<100;i++) {
    if(check(await readdir(keys).catch(()=>[]))) return
    await delay(40)
  }
  assert.fail('签名程序未进入预期状态')
}

for(const action of ['关闭工作区','退出应用'] as const) {
  test('系统验证期间'+action+'会终止等待并清除未登记的密钥', {timeout:25_000}, async t=>{
    const {app,page,root,service,dialog}=await launch(t)
    const keys=join(root,'approval-keys')
    await writeFile(join(root,'hold-sign'),'')
    await page.locator('.nd.me').click()
    await button(page,'登记签名密钥').click()
    await dialog.locator('.primary').click()
    await waitForKeyFiles(keys,files=>files.includes('waiting')&&files.some(f=>f.endsWith('.test')))
    if(action==='退出应用')await app.close()
    else await page.close()
    await waitForKeyFiles(keys,files=>files.includes('cancelled')&&!files.some(f=>f.endsWith('.test')))
    const {key}=await service.request<ApprovalStatus>('approval.status')
    assert.equal(key.generation,0)
  })
}

test('重载发起验证的工作区会取消签名，已登记密钥和未生效的提议保留', {timeout:35_000}, async t=>{
  const {page,root,dialog,read}=await launch(t)
  await page.locator('.nd.me').click()
  await button(page,'登记签名密钥').click()
  await dialog.locator('.primary').click()
  await dialog.locator('.codes').waitFor()
  await dialog.getByRole('checkbox').click()
  await button(dialog,'完成').click()
  const shared=join(root,'..','资料')
  await mkdir(shared,{recursive:true})
  await page.evaluate(dir=>window.e0.control({action:'grant',id:'',request_id:crypto.randomUUID(),rev:1,grant:{roots:[dir]}}),shared)
  await page.locator('#s-props .lk').click()
  await dialog.locator('details.sec-d').filter({hasText:'签名详情'}).waitFor()
  const initial=(await read()).approval!
  assert.equal(initial.key.generation,1)
  assert.equal(initial.pending.length,1)
  const keys=join(root,'approval-keys')
  await writeFile(join(root,'hold-sign'),'')
  await dialog.locator('.primary').click()
  await waitForKeyFiles(keys,files=>files.includes('waiting'))
  await page.reload()
  await waitForKeyFiles(keys,files=>files.includes('cancelled')&&files.some(f=>f.endsWith('.test')))
  const current=await read()
  assert.equal(current.approval?.key.public_key,initial.key.public_key)
  assert.deepEqual(current.approval?.pending,initial.pending)
  assert.deepEqual(current.default_grant.roots,[])
})
