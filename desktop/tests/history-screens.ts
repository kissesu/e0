// 第一个目标的能力由真实成员工具登记。已终止目标和已释放群是临时库中的历史负载。
import { test,type TestContext } from 'node:test'
import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'
import { writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { desktop,button,begin } from './desktop'
import { capture } from './capture'

const fixture={capabilities:'desktop_history_fixture',board:'desktop_board_fixture',observer:'desktop_meter_fixture'}
async function prepare(t:TestContext,suite:keyof typeof fixture) {
  return desktop(t,'workspace.cjs',async scratch=>{
    const key=crypto.randomUUID()
    await writeFile(join(scratch,'.history'),key,{mode:0o600})
    execFileSync('cargo',['test','--offline','--locked','--test',suite,'desktop::'+fixture[suite],'--','--ignored','--exact'],
      {cwd:'../e0d',env:{...process.env,E0_HISTORY_DIR:scratch,E0_HISTORY_KEY:key},stdio:'inherit'})
  })
}

async function launch(t:TestContext,suite:'capabilities'|'board'){
  const {page,app,errors}=await prepare(t,suite)
  await begin(page)
  const {observer,shot:record}=await capture(app,page)
  await button(page,'打开团队').click()
  const p=await observer()
  await button(p,'关系图').click()
  p.on('pageerror',e=>errors.push(e.message))
  const shot=(id:string)=>record(id,p)
  p.setDefaultTimeout(12000)
  return {page,p,shot,errors}
}

test('全部历史、历史钻取和已复核能力',{timeout:120000},async t=>{
  const {page,p,shot,errors}=await launch(t,'capabilities')
  const card=p.locator('#card')
  try{
    await p.locator('#stage').dispatchEvent('wheel',{deltaY:2000,metaKey:true,clientX:380,clientY:305})
    await p.locator('#far[data-ready="true"][data-nodes="1006"]').waitFor()
    await card.locator('.cons').first().waitFor()
    await p.mouse.move(2,2)
    await delay(200)
    await shot('O2')
    await p.locator('.far-item[aria-label="远程同步原型"]').click()
    await card.locator('.row').filter({hasText:'回收'}).first().waitFor()
    await shot('O3')
    assert.equal(await card.locator('.row').count(),8)
    await card.locator('.more2').first().click()
    assert.equal(await card.locator('.row').count(),38)
    await card.getByRole('button',{name:/再显示 30 条/}).click()
    assert.equal(await card.locator('.row').count(),68)
    await card.getByPlaceholder('查找群').fill('不存在的群')
    await card.getByText('没有找到符合条件的记录').waitFor()
    await card.getByPlaceholder('查找群').clear()
    assert.equal(await card.locator('.row').count(),8)
    await page.evaluate(()=>window.e0.openMonitor({page:'abilities'}))
    await card.locator('.steps4').waitFor()
    assert.equal(await card.locator('.steps4>div.on').count()>=2,true)
    await p.mouse.move(2,2)
    await shot('O12')
    assert.deepEqual(errors,[])
  }catch(e){
    console.log('历史现场',(await p.locator('body').innerText()).slice(0,580))
    throw e
  }
})


test('消息板各阶段与回复回执',{timeout:90000},async t=>{
  const {p,shot,errors}=await launch(t,'board')
  const card=p.locator('#card'),panel=p.locator('#panel')
  await p.locator('.nd.board[aria-label="跨群复现消息板"]').click()
  await p.getByRole('tab',{name:'消息板',selected:true}).waitFor()
  const kan=panel.locator('.kan .kc')
  // 四列独立查询，末列可能先返回。
  const expected=[2,1,1,5]
  await Promise.all(expected.map((count,i)=>kan.nth(i).locator('.post').nth(count-1).waitFor()))
  assert.deepEqual(await kan.evaluateAll(els=>els.map(el=>el.querySelectorAll('.post').length)),expected)
  const original=panel.locator('.plist .post').filter({hasText:'旧记录的序号存在间隔'})
  await original.waitFor()
  await p.mouse.move(2,2)
  await shot('O8')
  await original.click()
  await panel.locator('.thd .post').nth(2).waitFor()
  await panel.locator('.thd .slink').nth(1).waitFor()
  await panel.locator('.sec').filter({hasText:'读过'}).getByText(/已读取/).nth(1).waitFor()
  await p.mouse.move(2,2)
  await shot('O9')
  await card.locator('.back').click()
  await kan.last().locator('.post').first().click()
  await panel.locator('.pgrid').getByText(/已验证 ·/).waitFor()
  await panel.locator('.pgrid').getByText(/已接手 ·/).waitFor()
  await p.mouse.move(2,2)
  await shot('O9-verified')
  assert.deepEqual(errors,[])
})

test('用量切换日期后保持模型配色，按完整的前三十天比较估算金额',{timeout:90000},async t=>{
  const {page,app,errors}=await prepare(t,'observer')
  await begin(page)
  const {shot}=await capture(app,page)
  await button(page,'用量与花费').click()
  const pop=page.locator('#usage')
  const row=pop.locator('.ut.r').filter({hasText:'gpt-6.3-astra'})
  await row.waitFor()
  const color=()=>row.evaluate(e=>getComputedStyle(e).getPropertyValue('--c'))
  await pop.getByText(/^缓存读取省下约 \$/).waitFor()
  await pop.getByText(/^昨天此时 /).waitFor()
  const initial=await color()
  assert(initial)
  const period=async (days:string)=>{
    await button(pop,days+' 天').click()
    await pop.locator('.ut.r').filter({hasText:'claude-opus-4-6'}).waitFor()
    await page.mouse.move(2,2)
    assert.equal(await color(),initial)
  }
  await period('7')
  assert.equal(await pop.locator('.ut.r').count(),5)
  assert.deepEqual(await pop.locator('#ulegend .lgd').evaluateAll(nodes=>nodes.map(n=>getComputedStyle(n).getPropertyValue('--c'))),
    ['#0072B2','#56B4E9','#009E73','#0B4F6C','#D97757'])
  assert.equal(await pop.locator('.quota .qm b').count(),4)
  assert.deepEqual((await pop.locator('.quota .qm b').allTextContents()).sort(),['23%','31%','46%','57%'])
  assert.equal(await pop.locator('#uchart g .segment').count(),34)
  await pop.locator('.ut.r').filter({hasText:'gpt-6-luna'}).getByText('<$0.01').waitFor()
  await shot('W26-week')
  const legend=pop.locator('#ulegend .lgd').first()
  await legend.hover()
  await pop.locator('.ut.r.hot').filter({hasText:'gpt-6.3-astra'}).waitFor()
  await legend.click()
  await pop.locator('.uexp.open .price').filter({hasText:'每百万 Token'}).waitFor()
  assert.equal(await pop.locator('.uexp.open .uu').count(),0)
  await pop.locator('.ut.r').nth(1).click()
  assert.equal(await pop.locator('.uexp.open').count(),1)
  await pop.locator('.ut.r').nth(1).click()
  const slots=pop.locator('#uchart g > rect:last-child')
  for(const index of [5,2]){
    const slot=slots.nth(index)
    await slot.hover()
    await pop.locator('.chart-tip .sum').filter({hasText:'合计'}).waitFor()
    const tip=await pop.locator('.chart-tip').boundingBox()
    const bar=await slot.boundingBox()
    assert(tip&&bar&&(tip.x+tip.width<=bar.x||tip.x>=bar.x+bar.width),'提示层不得挡住选中的柱形')
  }
  await shot('W26-detail')
  assert.equal(await pop.locator('.chart-tip .sum').count(),1)
  await period('30')
  await pop.getByText(/^上期 \$1\.25 · ↑\d+%$/).waitFor()
  assert.equal(await pop.locator('#uchart path.segment').count(),30)
  await shot('W26-month')
  await button(pop.locator('#umetric'),'Token').click()
  assert.equal(await pop.locator('#uchart g .segment').count(),149)
  await button(pop.locator('#umetric'),'请求').click()
  assert.equal(await pop.locator('.kpi').nth(2).locator('b').innerText(),'149')
  assert.deepEqual(errors,[])
})
