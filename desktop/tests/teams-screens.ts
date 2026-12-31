// 生成含多个在途目标和独立分工的实屏。收件、编组、问题和提议均走宿主工具。
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdir,readFile } from 'node:fs/promises'
import { dirname,join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { begin,button,cleanedCursor,desktop } from './desktop'
import { capture } from './capture'

test('多个目标与分组并存时的工作区',{timeout:150000},async t=>{
  const {app,page,service,transcript,errors}=await desktop(t,'observer.cjs')
  await mkdir(join(dirname(transcript),'资料'))
  await begin(page)
  const {shot}=await capture(app,page)
  const submit=async(text:string,goal_id='')=>{
    await service.request('message.send',{goal_id,request_id:crypto.randomUUID(),media:[],text})
  }
  const command=async(text:string,goal_id='')=>{
    await submit(text,goal_id)
    await cleanedCursor(service)
    assert(!(await readFile(transcript,'utf8')).includes('"success":false'),'正式成员工具未成功 '+text)
    return page.evaluate(goal_id=>window.e0.read({goal_id}),goal_id)
  }
  await page.emulateMedia({reducedMotion:'no-preference'})
  await page.locator('.home [data-k=core]').waitFor()
  const deliveries=page.evaluate(()=>new Promise<void>(resolve=>{
    let sent=false
    const stop=window.e0.subscribe(({kind,member_id})=>{
      if(kind==='message.received')sent=true
      if(sent&&kind==='message.delivered'&&member_id&&member_id!=='host'){stop();resolve()}
    })
  }))
  const second=(await command('整理一批长期材料')).goals.find(g=>g.name==='材料核对')!
  await deliveries
  await page.emulateMedia({reducedMotion:'reduce'})
  await command('检查导出结果',second.id)
  await page.locator('.workflow .hostbar').waitFor()
  const first=(await command('持续整理复核材料')).goals.find(g=>g.name==='材料复核')!
  await command('分别核对记录和原始凭证',first.id)
  await command('说明现有判断',first.id)
  await submit('询问材料版本',second.id)
  await submit('提议对照线上资料',first.id)
  const card=page.locator('#card')
  await button(page,'实时').click()
  await card.locator('#s-pend').getByText('选用哪一版？').waitFor()
  await card.locator('#s-pend .row').nth(1).waitFor()
  await page.locator('[data-k] .group-entry,.gcard').filter({hasText:'记录复核群'}).waitFor()
  await delay(350)
  await shot('W1')
  await card.locator('#s-pend').getByText('选用哪一版？').click()
  await button(page,'第二版').waitFor()
  await shot('W2-decision')
  await page.locator('#fold').click()
  const frame=card.locator('.goal-option .grow b').filter({hasText:'材料复核'})
  await button(page,'全部目标').click()
  await card.getByPlaceholder('查找目标').waitFor()
  await shot('W27')
  await frame.click()
  await button(page.locator('#brand'),'全部目标').waitFor()
  await card.locator('#s-goal').waitFor()
  await shot('W28')
  await button(page.locator('#brand'),'全部目标').click()
  await page.locator('#talkTile').click()
  await button(page.locator('#threads'),'材料复核').click()
  await page.locator('#msgs').getByText('写入资料目录',{exact:false}).first().waitFor()
  await shot('W2-proposal')
  const input=page.locator('#say')
  await input.fill('核对两份材料上的送达日期')
  await input.press('Enter')
  const original=page.locator('#msgs article').filter({has:page.locator('.tx').filter({hasText:'都是 12 月 26 日'})})
  await original.hover()
  await button(original,'纠正').click()
  await page.locator('#tray').getByText('纠正核心群').waitFor()
  await input.fill('第二份是 12 月 27 日，别把签收日当成送达日。')
  await input.press('Enter')
  await original.locator('.chip.err').waitFor()
  await page.locator('.bub.fix').waitFor()
  await page.locator('.tx').filter({hasText:'已收到更正'}).waitFor()
  const answer=await original.getAttribute('data-message')
  const overturned=await page.evaluate(goal_id=>window.e0.read({goal_id}),first.id)
  const correction=overturned.messages.find(m=>m.id===answer)?.overturned_by
  assert(correction)
  assert.equal(overturned.messages.find(m=>m.id===correction)?.reply_to,answer)
  await original.hover()
  await shot('W2')
  await original.getByRole('button',{name:'查看纠正'}).click()
  await page.locator('.bub.fix.hl').waitFor()
  await page.locator('article.me').filter({has:page.locator('.bub.fix')}).locator('.qt').first().click()
  await original.locator('.tx.hl').waitFor()
  await page.mouse.move(2,2)
  await page.locator('#fold').click()
  await page.locator('.home [data-k=core] .group-entry').click()
  await card.locator('.card-settings summary').click()
  await card.locator('#s-config').waitFor()
  await shot('W11')
  await card.locator('#s-members').click()
  await card.locator('.mc').filter({hasText:'co-1'}).first().click()
  await card.getByText(/会话/).first().waitFor()
  await shot('W12')
  await submit('检查独立验证时的文件名',first.id)
  const node=page.locator('.home .group-entry').filter({hasText:'跨群独立复核与回放组'})
  await node.waitFor()
  await node.click()
  await card.locator('h2').filter({hasText:'跨群独立复核与回放组'}).waitFor()
  await shot('W1-long')
  assert.deepEqual(errors,[])
})
