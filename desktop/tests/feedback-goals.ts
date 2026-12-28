import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { button } from './desktop'
import type { Context } from './feedback-actions'

export async function goals({p,w,h,report,shot}:Context){
  const top=p.locator('#brand')
  const sidebar=p.locator('#card')
  const all=button(top,'全部目标')
  const talk=p.locator('#talk.open')
  const created:unknown[]=[]
  const initial=await p.evaluate(async()=>(await window.e0.read({goal_id:''})).goals.length)
  const routes=[['canvas','','请按清单逐项核对材料'],['brand','原件比对','对照收件清单和原件'],
    ['list','整理说明','补齐材料的来源说明'],['search','核对附件','逐件检查附件能否打开']]
  for(const [from,title,text] of routes){
    if(from==='canvas'){
      await shot('goal-entries')
      await p.locator('.new-goal').click()
    }else if(from==='brand')await button(top,'新目标').click()
    else if(from==='list'){
      await all.click()
      await shot('goal-list')
      await button(sidebar,'新目标').click()
    }else{
      await p.locator('#cmd').click()
      await p.locator('#pq').fill('新目标')
      await shot('goal-search')
      await p.locator('#pl [data-section="前往"] .pi').filter({hasText:'新目标'}).first().click()
    }
    const form=p.getByRole('dialog',{name:'新目标'})
    const submit=button(form,'建立目标')
    await form.waitFor()
    assert(await submit.isDisabled())
    assert.doesNotMatch(await form.innerText(),/授权|指纹|可写目录/)
    await form.getByLabel('想做成什么').fill(text)
    await form.getByLabel('名称',{exact:true}).fill(title)
    if(!title){
      await form.locator('input[type=file]').setInputFiles({name:'清单.json',mimeType:'application/json',buffer:Buffer.from('{}')})
      await form.getByText('清单.json').first().waitFor()
    }
    await shot('create-'+from)
    const started=Date.now()
    await submit.click()
    await form.waitFor({state:'hidden'})
    await talk.getByText(text,{exact:false}).first().waitFor()
    const elapsed=Date.now()-started
    const entries=await p.evaluate(async()=>(await window.e0.read({goal_id:''})).goals)
    assert.equal(entries.length,initial+created.length+1)
    const [entry]=entries.filter(g=>g.goal===text)
    assert(entry)
    const read=()=>p.evaluate(goal_id=>window.e0.read({goal_id}),entry.id)
    let state=await read()
    for(let i=0;i<120&&!state.revisions.some(r=>r.goal_id===entry.id&&r.kind==='understanding');i++){
      await delay(80)
      state=await read()
    }
    const goal=state.goals.find(g=>g.id===entry.id)!
    const name=title||'材料复核'
    assert.equal(goal.name,name)
    assert.equal(goal.goal_rev,1)
    assert.deepEqual(goal.grant.roots,[])
    assert.equal(state.messages[0].text,text)
    assert.equal(state.messages[0].author,'human')
    assert.equal(state.messages[0].id,goal.origin_id)
    if(!title)assert.equal(state.messages[0].media?.[0]?.name,'清单.json')
    const understanding=state.revisions.filter(r=>r.goal_id===entry.id&&r.kind==='understanding')
    assert.equal(understanding.length,1)
    assert.match(understanding[0].text,/已知事实[\s\S]*收到了清单[\s\S]*假设[\s\S]*格式可能不同[\s\S]*待确认问题[\s\S]*需要逐行核对吗/)
    const frame=p.locator('.fr[data-k="'+goal.id+'"]')
    await frame.locator('.fl').filter({hasText:name}).waitFor()
    await talk.locator('.process').first().waitFor()
    if(!await talk.locator('.rc').count())await talk.locator('.process').first().click()
    await talk.locator('.rc').filter({hasText:'接手'}).first().waitFor()
    assert.equal(await p.getByRole('dialog').count(),0)
    await shot('created-'+from)
    const bounds=(await frame.boundingBox())!
    assert(bounds.x+bounds.width>0&&bounds.x<w&&bounds.y+bounds.height>0&&bounds.y<h,JSON.stringify(bounds))
    created.push({from,title:name,text,milliseconds:elapsed,revision:goal.goal_rev,origin:goal.origin_id,
      understanding:understanding[0].text,receipt:await talk.locator('.rc').first().innerText(),bounds})
    await p.locator('#fold').click()
    await all.click()
    const row=sidebar.locator('.goal-option').getByText(name,{exact:true})
    await row.waitFor()
    if(!title){
      await row.click()
      await button(sidebar,'改名').click()
      const change=p.getByRole('dialog',{name:'修改名称'})
      await change.getByLabel('名称').fill('清单复核')
      await button(change,'保存').click()
      await change.waitFor({state:'hidden'})
      await frame.locator('.fl').filter({hasText:'清单复核'}).waitFor()
      assert.equal((await read()).goals.find(g=>g.id===goal.id)?.name,'清单复核')
      await shot('goal-renamed')
    }
  }
  report.created=created
  await p.locator('#cmd').click()
  await p.locator('#pq').fill('开始一件事')
  await p.locator('#pl [data-section="前往"] .pi').filter({hasText:'开始一件事'}).first().click()
  const old=p.getByRole('dialog',{name:'开始一件事'})
  await button(old,'交给核心群').waitFor()
  await shot('start-unchanged')
  await button(old,'取消').click()
}
