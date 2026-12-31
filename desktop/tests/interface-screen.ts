import { checkButtons } from './buttons'
// 在两份独立的 HOME 里使用同一组离线客户端。只在 E0_SCREEN_BEFORE=1 时适配改前的入口。
import {test} from 'node:test'
import {desktop,begin,button,observerPage} from './desktop'
import {join,resolve} from 'node:path'
import {mkdir,writeFile} from 'node:fs/promises'
import {captureContent,captureWindow,saveHistory,size} from './screen-kit'
import {setTimeout as wait} from 'node:timers/promises'
import assert from 'node:assert/strict'
import {fileURLToPath} from 'node:url'
import type {Page} from 'playwright-core'
const dir=resolve(process.env.E0_SCREENS||'')
assert(dir.startsWith('/private/tmp/')||dir.startsWith('/tmp/'))
const before=process.env.E0_SCREEN_BEFORE==='1'
const client=fileURLToPath(new URL('./fixtures/appearance.cjs',import.meta.url))

async function seed(tmp:string,rich:boolean) {
 if(rich)await saveHistory(tmp)
 const folder=join(tmp,'.codex/sessions/2026/12/28')
 await mkdir(folder,{recursive:true})
 const time=new Date(Date.now()-15000).toISOString()
 const record=(type:string,payload:object)=>JSON.stringify({timestamp:time,type,payload})+'\n'
 const token=(input:number,cached:number,output:number)=>record('event_msg',{type:'token_count',info:{total_token_usage:{total_tokens:input+output},last_token_usage:{input_tokens:input,cached_input_tokens:cached,output_tokens:output,reasoning_output_tokens:2500,total_tokens:input+output}}})
 const external=record('session_meta',{id:'external-review'})+record('turn_context',{model:'codex-auto-review'})+token(33100000,30253400,41900)
 await writeFile(join(folder,'rollout-ui-test.jsonl'),external)
}
for(const rich of [true,false])for(const [w,h] of [[1280,800],[1600,1000],[1920,1080]]){
 const id=(rich?'history':'empty')+'-'+w
 if(process.env.E0_PICK&&!new RegExp(process.env.E0_PICK).test(id))continue
 test('桌面界面 '+id,{timeout:200000},async t=>{
  const folder=join(dir,id)
  await mkdir(folder,{recursive:true})
  const suite=await desktop(t,client,tmp=>seed(tmp,rich))
  await begin(suite.page)
  const {app,page:p}=await suite.restart(size(w,h))
  const report:Record<string,any>={rich,w,h,before}
  const errors:string[]=[]
  report.ui={}
  const shot=async(name:string,page:Page=p,native=false)=>{
    await wait(420)
    const path=join(folder,name+'.jpg')
    if(native)await captureWindow(app,p,w,h,path)
    else await captureContent(app,page,w,h,path)
    report.ui[name]=await page.evaluate(()=>{
      const active=[...document.querySelectorAll('button,input,textarea,select,[role=button]')].filter(n=>n.getBoundingClientRect().width)
      const problems=active.filter(n=>{
       const s=getComputedStyle(n)
       return parseFloat(s.borderTopWidth)>0||s.textDecorationLine==='underline'||s.scrollbarWidth!=='none'||n.matches('input,textarea,select')&&s.outlineStyle!=='none'
      }).map(el=>[el.tagName,el.id,el.className,el.textContent?.slice(0,20)])
      const overflow=[...document.querySelectorAll<HTMLElement>('#card .in,#brand,.model-picker,.team-directory,.sbox,#usage')].filter(n=>n.scrollWidth>n.clientWidth+2).map(n=>[n.className,n.scrollWidth-n.clientWidth])
      const leaks=document.body.innerText.match(/undefined|NaN|未计全|缺单价|未登记模型标准单价|归属未明/g)
      return {controls:active.length,problems,overflow,leaks}
    })
    if(!before){
      await checkButtons(page,name)
      const {problems,overflow,leaks}=report.ui[name]
      assert.deepEqual(problems,[],name+' 控件样式')
      assert.deepEqual(overflow,[],name+' 横向溢出')
      assert.equal(leaks,null,name+' 显示内容')
    }
  }
  await p.locator(before?'.nd.core':'.home [data-k=core]').waitFor()
  await p.locator('#talkTile').waitFor()
  assert.deepEqual(await (await app.browserWindow(p)).evaluate(win=>win.getContentSize()),[w,h])
  await p.evaluate(()=>document.fonts.ready.then(()=>{}))
  await wait(950)
  const side=p.locator('#card')
  const save=()=>writeFile(join(folder,'checks.json'),JSON.stringify({...report,errors},null,2))
  try{
   await p.mouse.move(13,190)
   await shot('workspace')
   report.goal=await p.locator('#brand').getByRole('button',{name:'新目标'}).count()
   report.large=await p.locator('.new-goal').count()
   report.send=await p.locator('#up').evaluate(el=>{
    const s=getComputedStyle(el),svg=el.querySelector('svg')!
    return {disabled:el.hasAttribute('disabled'),color:s.color,background:s.backgroundColor,size:svg.getBoundingClientRect().width,hit:el.getBoundingClientRect().width}
   })
   if(!before){
    assert.equal(report.goal,1)
    assert.equal(report.large,0)
    assert(report.send.disabled&&report.send.size>=22&&report.send.hit>=34)
   }
   await button(p.locator('#brand'),'新目标').click()
   await p.getByRole('dialog',{name:'新目标'}).waitFor()
   await shot('new-goal')
   await p.keyboard.press('Escape')
   await p.locator(before?'.nd.core .nh':'.home [data-k=core] .group-entry').click()
   await side.locator('#s-model').click()
   await side.getByText('重新核对').waitFor()
   await side.getByText(/9 个模型/).first().waitFor()
   await shot('accounts')
   report.accounts=await side.innerText()
   if(!before)assert.doesNotMatch(report.accounts,/不自动换|已成功运行|计费\n|切换\n|已连接/)
   await button(side,'调整').click()
   const dialog=p.getByRole('dialog',{name:'客户端、模型与思考深度'})
   await dialog.locator('[data-model="gpt-6.3-astra"]').waitFor()
   await shot('model')
   await dialog.locator('[data-model="gpt-6.3-astra"]').click()
   if(!before){
    const track=dialog.getByRole('slider',{name:'思考深度'}),query=dialog.getByPlaceholder('搜索模型')
    await track.press('Home')
    await track.press('ArrowRight')
    await track.press('ArrowRight')
    assert.equal(await dialog.locator('[data-effort].on').getAttribute('data-effort'),'high')
    await query.fill('gpt-6')
    assert.equal(await dialog.locator('[data-model]').count(),2)
    await shot('model-search')
    await query.fill('')
    await track.press('End')
    await dialog.locator('[data-effort="high"]').click()
    report.model=await dialog.evaluate(el=>{
      const box=el.querySelector('.sbox')!,list=el.querySelector('#model-rows')!
      return {h:box.clientHeight,overflow:box.scrollHeight-box.clientHeight,listOverflow:list.scrollHeight-list.clientHeight,scroller:getComputedStyle(list).scrollbarWidth}
    })
    assert.equal(report.model.overflow,0)
    assert.equal(report.model.scroller,'none')
   }else await dialog.locator('[data-effort="high"]').click()
   await p.mouse.move(12,165)
   await shot('effort')
   await button(dialog,'Claude').click()
   await dialog.locator('[data-model]').first().waitFor()
   await shot('claude')
   await button(dialog,'Codex').click()
   await dialog.locator('[data-model="gpt-6.3-astra"]').waitFor()
   assert.equal(await dialog.locator('[data-effort].on').getAttribute('data-effort'),'high')
   await button(dialog,'取消').click()
   await p.locator(before?'.nd.core .nh':'.home [data-k=core] .group-entry').click()
   await side.locator('#s-members').click()
   const search=side.getByPlaceholder('查找成员'),combo=side.locator('select')
   await search.click()
   await p.mouse.move(14,150)
   await shot('members')
   report.people=await side.locator('.mc').evaluateAll(els=>els.map(el=>[getComputedStyle(el).backgroundColor,getComputedStyle(el.querySelector('svg')!).color]))
   report.filters=await search.evaluate(el=>[getComputedStyle(el).outlineStyle,getComputedStyle(el.parentElement!).boxShadow,getComputedStyle(el).borderWidth])
   if(!before){
    assert.equal(new Set(report.people.map((r:any)=>r[0])).size,7)
    assert.equal(new Set(report.people.map((r:any)=>r[1])).size,7)
    assert.deepEqual(report.filters,['none','none','0px'])
    await combo.click()
    await p.waitForFunction(()=>document.querySelector('select:open'))
    report.selector=await combo.evaluate(el=>getComputedStyle(el).appearance)
    assert.equal(report.selector,'base-select')
    await shot('picker')
    await p.keyboard.press('ArrowDown')
    await p.keyboard.press('Enter')
    assert.equal(await side.locator('.mc').count(),1)
    await combo.selectOption('')
   }
   await p.locator('#talkTile').click()
   await p.locator('#talk.open').waitFor()
   if(rich)await button(p.locator('#threads'),'总对话').click()
   await wait(610)
   if(rich)await button(p.locator('#talk'),'全部折叠').click()
   await p.locator('#say').fill('核对本周回访记录')
   await p.mouse.move(15,146)
   await shot('chat')
   report.compose=await p.locator('#say').evaluate(el=>({outline:getComputedStyle(el).outlineStyle,background:getComputedStyle(el).backgroundColor,disabled:document.querySelector('#up')!.hasAttribute('disabled'),color:getComputedStyle(document.querySelector('#up')!).color}))
   if(!before){
    assert.equal(report.compose.outline,'none')
    assert.equal(report.send.color,'rgb(43, 100, 250)')
    assert.equal(report.compose.color,'rgb(43, 100, 250)')
    assert.equal(report.compose.disabled,false)
   }
   if(rich){
    report.replies=await p.locator('.turn-summary small').evaluateAll(els=>els.map(e=>e.getBoundingClientRect().right))
    if(!before){
      assert(report.replies.length>1)
      assert(Math.max(...report.replies)-Math.min(...report.replies)<1)
    }
   }
   const ref=button(p.locator('#talk'),'引用对象')
   await ref.hover()
   if(!before){
    assert(await p.locator('#e0-tip').isVisible())
    assert.equal(await p.locator('#e0-tip').textContent(),'引用对象')
   }
   await shot('tooltip')
   await p.locator('#say').fill('')
   if(!before)await p.evaluate(()=>{
     const el=document.querySelector('.workflow .home')!
     const values:string[]=[]
     const [push]=[()=>{values.push(JSON.stringify(el.getBoundingClientRect()));if(values.length<130)requestAnimationFrame(push)}]
     requestAnimationFrame(push)
     Reflect.set(window,'positions',values)
   })
   await p.locator('#fold').click()
   await wait(890)
   report.leftColumn=await p.evaluate(()=>({frames:Reflect.get(window,'positions')?.length,positions:[...new Set(Reflect.get(window,'positions'))]}))
   if(!before){
     assert(report.leftColumn.frames>1)
     assert.equal(report.leftColumn.positions.length,1,JSON.stringify(report.leftColumn))
   }
   await p.locator('#meter').click()
   await p.locator('#usage .ut.r').filter({hasText:'codex-auto-review'}).waitFor()
   await p.mouse.move(18,175)
   await shot('spend')
   if(!before){
     report.bottom=await p.locator('#usage').evaluate(el=>{
       const limit=el.getBoundingClientRect().bottom
       return Math.floor(limit-el.querySelector('.ut.f')!.getBoundingClientRect().bottom)
     })
     assert(report.bottom>=0)
   }
   await p.locator('#usage .ut.r').filter({hasText:'codex-auto-review'}).click()
   await p.locator('#usage .uexp.open').waitFor()
   await shot('price')
   report.cost=await p.locator('#usage').innerText()
   if(!before){
    assert.doesNotMatch(report.cost,/缺单价|未计全|未上报|归属未明/)
    assert.match(report.cost,/5\.6-luna/)
    assert.match(report.cost,/\$1\.22/)
   }
   await p.keyboard.press('Escape')
   await p.locator('#usage').waitFor({state:'hidden'})
   await button(p,before?'在观测区打开协作网络':'打开团队').click()
   await p.locator('#drawer[data-open=true]').waitFor()
   const m=await observerPage(app)
   m.on('pageerror',e=>errors.push(e.message))
   await m.locator('#stage .nd.core').waitFor()
   await wait(800)
   report.team=await m.evaluate(()=>{
     const side=document.querySelector('#card')!.getBoundingClientRect()
     return {vw:innerWidth,vh:innerHeight,side:side.width,ratio:side.width/innerWidth,sidebar:[side.x,side.y,side.right,side.bottom],dup:document.querySelectorAll('#cmd,#meter,#tr [aria-label="回到核心群"]').length}
   })
   if(!before){
     assert(report.team.ratio>.4&&report.team.ratio<.5)
     assert.equal(report.team.dup,0)
   }
   await m.mouse.move(9,115)
   await shot('team',m,true)
   if(rich){
    const more=m.locator('[data-k="more:plan"]')
    await more.waitFor()
    await more.click()
    if(before)await m.locator('#far').waitFor()
    else await m.locator('#rel').waitFor()
    await wait(450)
    await m.mouse.move(9,115)
    await shot('released',m,true)
    if(!before){
      const list=m.locator('.team-directory')
      assert.equal(await list.locator('.row').count(),10)
      await list.locator('.row').nth(4).click()
      await m.locator('#rel').waitFor()
      await m.mouse.move(9,115)
      await shot('release-record',m,true)
      await m.keyboard.press('Control+[')
      await more.waitFor()
    }
   }
   if(!before){
    await button(m,'目标历史').click()
    await m.locator('.team-directory').waitFor()
    await shot('history',m,true)
    await m.getByRole('tab',{name:'消息板'}).click()
    await shot('board',m,true)
    await m.getByRole('tab',{name:'能力'}).click()
    await shot('abilities',m,true)
    await m.getByRole('tab',{name:'版本记录与成果'}).click()
    await shot('versions',m,true)
   }
   await m.keyboard.press('Escape')
   await p.locator('#drawer').waitFor({state:'hidden'})
   if(!before){
    await p.locator(before?'.nd.core .nh':'.home [data-k=core] .group-entry').click()
    await side.locator('#s-model').click()
    await button(side,'调整').click()
    await dialog.locator('[data-model="gpt-6.3-astra"]').click()
    await dialog.locator('[data-effort="high"]').click()
    await button(dialog,'保存').click()
    await dialog.waitFor({state:'hidden'})
    report.saved=await p.evaluate(async()=>(await window.e0.read({goal_id:''})).model)
    assert.equal(report.saved.model,'gpt-6.3-astra')
    assert.equal(report.saved.effort,'high')
    await shot('saved')
    if(!rich)assert.equal(await p.locator('.release-entry').count(),0)
   }
   assert.deepEqual(errors,[])
   report.ok=true
  }catch(e){
   await p.screenshot({path:join(folder,'debug.png'),scale:'css'}).catch(()=>{})
   console.log((await p.locator('body').innerText().catch(()=>'' )).slice(-830))
   throw e
  }finally{await save()}
 })
}
