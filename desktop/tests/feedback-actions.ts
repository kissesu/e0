// 验收只驱动产品已有的控件，尺寸、关系和时间读自运行中的窗口与隔离宿主。
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import type { ElectronApplication,Locator,Page } from 'playwright-core'
import { button,observerPage } from './desktop'

export type Context={
  app:ElectronApplication;p:Page;w:number;h:number;rich:boolean
  report:Record<string,unknown>
  shot:(name:string,page?:Page,hover?:boolean)=>Promise<void>
}
export async function drag(page:Page,node:Locator,dy:number){
  const r=(await node.boundingBox())!
  const x=r.x+r.width/2,y=r.y+r.height/2
  await page.mouse.move(x,y)
  await page.mouse.down()
  await page.mouse.move(x,y+dy,{steps:8})
  await page.mouse.up()
  await delay(340)
}

async function geometry(page:Page,report:Context['report'],name:string,initial=true){
  await delay(300)
  const result=await page.evaluate(()=>{
    const stage=document.getElementById('stage')!,rect=stage.getBoundingClientRect()
    const mesh=stage.querySelector<HTMLCanvasElement>('canvas.mesh')!
    const css=getComputedStyle(mesh)
    const ink=mesh.getContext('2d')!.getImageData(0,0,mesh.width,mesh.height).data.some((v,i)=>i%4===3&&v>0)
    const frames=[...stage.querySelectorAll<HTMLElement>('.fr')].map(frame=>{
      const outer=frame.getBoundingClientRect()
      const cards=[...frame.querySelectorAll<HTMLElement>('.nd')].map(card=>{
        const r=card.getBoundingClientRect()
        return {id:card.dataset.k,inset:[r.left-outer.left,r.top-outer.top,outer.right-r.right,outer.bottom-r.bottom],
          z:getComputedStyle(card).zIndex,more:card.querySelector('.more')?.getBoundingClientRect().height}
      })
      const columns=getComputedStyle(frame).gridTemplateColumns.split(' ').length
      return {id:frame.dataset.k,w:frame.offsetWidth,h:frame.offsetHeight,columns,cards}
    })
    const live=!!stage.querySelector('.live-world')
    const right=live?innerWidth:document.getElementById('card')?.getBoundingClientRect().left??innerWidth
    const hidden=[...stage.querySelectorAll<HTMLElement>('.nd,.fl,.fr')].filter(el=>{
      const r=el.getBoundingClientRect()
      return r.left<-.5||r.top<55||r.bottom>innerHeight+.5||r.right>right+.5
    }).map(n=>n.getAttribute('data-k')||n.className)
    return {live,viewport:[innerWidth,innerHeight],stage:[rect.x,rect.y,rect.width,rect.height],hidden,
      mask:getComputedStyle(stage).maskImage,mesh:[css.position,css.zIndex,css.pointerEvents],ink,frames}
  })
  report[name+'Layout']=result
  assert(result.stage.every((n,i)=>Math.abs(n-[0,0,...result.viewport][i])<1))
  assert.equal(result.mask,'none')
  assert.deepEqual(result.mesh,['absolute','0','none'])
  assert(result.ink)
  if(initial)assert.deepEqual(result.hidden,[])
  for(const frame of result.frames){
    for(const card of frame.cards){
      assert(card.inset.every(x=>x>=-.4),JSON.stringify({frame:frame.id,card}))
      assert.equal(card.z,'1')
    }
    if(frame.cards.length)assert.equal(frame.w,result.live?frame.columns*328+16:frame.columns*248+24)
  }
  return result.frames
}

async function back(page:Page){
  await page.locator('#card .back').click()
  await page.locator('#card .card-summary').waitFor()
}

export async function workspace(c:Context){
  const {p,w,h,rich,report,shot}=c
  await shot('canvas')
  const side=p.locator('#card')
  const plan=p.locator('.fr[data-k="plan"]')
  const frames=await geometry(p,report,'canvas')
  assert.equal(frames.length,rich?2:1)
  const heading=await p.locator('.fl[data-k="e0-self"]').innerText()
  assert.match(heading,/改进 e0/)
  assert.match(heading,/预设/)
  assert.match(heading,/用日常使用中发现的问题修复 e0/)
  assert.equal(await p.locator('.nd.past').count(),0)
  if(rich){
    assert.equal(await plan.locator('.nd').count(),2)
    assert.match(await plan.locator('.fl').innerText(),/2 个工作群 \+ 核心群/)
    assert.equal(await plan.locator('.release-entry').count(),1)
    await plan.locator('.release-entry').filter({hasText:'已释放 10 个群'}).click()
    const rows=side.locator('.group-record')
    await rows.nth(11).waitFor()
    assert.equal(await rows.count(),12)
    assert.match(await rows.first().innerText(),/修复工作区布局|交付复核群/)
    assert.match(await rows.nth(2).innerText(),/交付.*留存.*释放.*核对/)
    await shot('released')
    await rows.nth(2).click()
    await side.getByText('释放记录',{exact:false}).first().waitFor()
    await shot('release-record')
    await side.locator('.back').click()
    await rows.nth(11).waitFor()
  }else assert.equal(await p.locator('.release-entry').count(),0)
  await p.locator('#talkTile').click()
  const talk=p.locator('#talk.open')
  const expanded=()=>talk.evaluate(async el=>{await Promise.all(el.getAnimations().map(a=>a.finished))})
  if(rich){
    await button(p.locator('#threads'),'总对话').click()
    await talk.locator('.turn-summary').first().waitFor()
  }
  await expanded()
  await shot('conversation')
  const box=(await talk.boundingBox())!
  assert(Math.abs(box.y-60)<1&&Math.abs(box.height-(h-80))<1,JSON.stringify(box))
  const msg=p.locator('#msgs')
  if(rich){
    const initial=await msg.evaluate(el=>({folded:el.querySelectorAll('.turn-summary').length,open:el.querySelectorAll('.process').length,
      remaining:el.scrollHeight-el.scrollTop-el.clientHeight,latest:el.textContent?.includes('第 81 份交付清单')}))
    report.turns=initial
    assert(initial.folded>0&&initial.open===3&&initial.remaining<3&&initial.latest,JSON.stringify(initial))
    assert.doesNotMatch(await msg.innerText(),/\*\*|^#\s/m)
    await msg.locator('.process').last().click()
    await msg.locator('.rc').last().waitFor()
    await shot('process')
    await button(talk,'全部展开').click()
    assert.equal(await msg.locator('.turn-summary').count(),0)
    await button(talk,'全部折叠').click()
    const old=await msg.locator('.turn-summary').count()
    assert(old>0)
    if(await msg.evaluate(el=>el.scrollHeight<=el.clientHeight||el.scrollTop===0)){
      await msg.getByText('查看更早的消息').click()
    }else await msg.evaluate(el=>{el.scrollTop=0})
    await p.waitForFunction(n=>document.querySelectorAll('#msgs .turn-summary').length>n,old)
    await shot('earlier')
  }
  await drag(p,p.locator('.talk-resize'),h-390)
  const small=(await talk.boundingBox())!
  assert(Math.abs(small.height-320)<.02,JSON.stringify(small))
  assert.equal(small.width,box.width)
  await p.locator('#fold').click()
  await p.locator('#talkTile').click()
  await expanded()
  await shot('short')
  assert(Math.abs((await talk.boundingBox())!.height-320)<.02)
  report.talk={box,small}
  await drag(p,p.locator('.talk-resize'),400-h)
  await p.locator('#fold').click()
  await p.locator('.nd.core .vhd').click()
  await side.locator('#s-now').waitFor()
  await shot('core')
  const summary=side.locator('.card-summary')
  const menu=await summary.locator('.card-menu button').allInnerTexts()
  assert(menu.length>=9)
  report.coreSummary={menu,overflow:await side.locator('.in').evaluate(el=>el.scrollHeight-el.clientHeight)}
  assert.equal((report.coreSummary as {overflow:number}).overflow,0)
  assert.doesNotMatch(await side.innerText(),/\*\*|\{".*":|(?:ISS|EV)-[0-9a-f]+/)
  await side.locator('#s-handoffs').click()
  if(rich){
    await side.locator('.handoff').first().waitFor()
    assert.doesNotMatch(await side.innerText(),/\*\*|\{".*":/)
    await shot('handoffs')
    await button(side,'下一页').first().click()
    await side.locator('input').first().fill('标题栏')
    await side.locator('.handoff').first().waitFor()
  }
  await back(p)
  await p.locator('.nd.me').click()
  await shot('personal')
  assert.doesNotMatch(await side.innerText(),/设计规范|design\.css|kit\.tsx/)
  await button(p,'全部目标').first().click()
  await shot('goals')
  assert.equal(await button(p,'新目标').count(),1)
  await p.locator('#cmd').click()
  await shot('search')
  const rows=p.locator('#pl .pi')
  const total=await rows.count()
  assert(total>0&&total<=16,String(total))
  assert((await p.locator('#pl [data-section]').evaluateAll(els=>els.map(el=>el.getAttribute('data-section')))).every(x=>['最近','前往'].includes(x!)))
  await p.locator('#pq').fill('修复')
  await shot('results')
  const groups=await p.locator('#pl [data-section]').evaluateAll(els=>els.map(el=>({name:el.getAttribute('data-section'),
    titles:[...el.querySelectorAll('.pi')].map(r=>r.textContent),total:el.querySelector('.pg small')?.textContent})))
  report.searchGroups={total,groups}
  for(const g of groups){
    assert(g.titles.length<=5)
    assert.equal(new Set(g.titles).size,g.titles.length)
  }
  if(rich){
    assert(groups.some(g=>g.name==='群')&&groups.some(g=>g.name==='对话'))
    const dup=p.locator('#pl [data-section="群"] .pi').filter({hasText:'×3'})
    await dup.click()
    assert.equal(await p.locator('#pl .duplicate').count(),3)
    await p.locator('#pl .duplicate').last().scrollIntoViewIfNeeded()
    await shot('duplicate')
    const more=p.locator('#pl [data-section="对话"] .more2')
    await more.click()
    assert(await p.locator('#pl [data-section="对话"] .pi').count()>5)
  }
  await p.keyboard.press('Escape')
  await p.locator('#meter').click()
  await p.locator('#usage').waitFor()
  await shot('usage')
  if(rich){
    await p.locator('#usage .ut.r').filter({hasText:'gpt-6.3-astra'}).getByText('$65.84').waitFor()
    assert.doesNotMatch(await p.locator('#usage').innerText(),/订阅内/)
    report.spend=await p.locator('#usage .meter-cost').innerText()
  }
  await p.keyboard.press('Escape')
  await p.locator('.fl[data-k="e0-self"]').click()
  await shot('improve')
  assert.equal(await side.locator('.in').evaluate(el=>el.scrollHeight-el.clientHeight),0)
  if(rich){
    await plan.locator('.fl').dblclick()
    await p.locator('.fr.expanded').waitFor()
    await shot('zoom')
    assert.equal(await p.locator('#brand .wn').evaluate(el=>el.scrollHeight-el.clientHeight),0)
    const zoom=await geometry(p,report,'zoom',false)
    assert(zoom.find(f=>f.id==='plan')?.cards.every(r=>r.more&&r.more>0))
    await p.locator('.nd[data-k="unit-0"] .vhd').click()
    await side.locator('#s-now').waitFor()
    await shot('group')
    assert.equal(await side.locator('.in').evaluate(el=>el.scrollHeight-el.clientHeight),0)
    assert.match(await side.innerText(),/cargo test/)
    assert.match(await side.innerText(),/群内交流/)
    await button(side.locator('#s-discussion'),'群内交流').click()
    await side.getByText('请复核右侧摘要与列表层级。',{exact:false}).first().waitFor()
    await shot('members')
    await back(p)
    await side.locator('#s-now').waitFor()
    await button(p.locator('#brand'),'全部目标').click()
  }
  // 等待成员行收起、视角适配和目标框的入场过渡同时结束后再测起点。
  await delay(1000)
  const node=p.locator('.nd[data-k="scope:e0-self"]')
  const r=(await node.boundingBox())!
  const dx=w-5-r.width-r.x,dy=h-5-r.height-r.y
  await p.mouse.move(16,110)
  await p.mouse.down()
  await p.mouse.move(16+dx,110+dy,{steps:9})
  await delay(80)
  await p.mouse.up()
  await shot('corner')
  const after=(await node.boundingBox())!
  report.cornerRect=after
  assert(Math.abs(after.x+after.width-w+5)<2&&Math.abs(after.y+after.height-h+5)<2,JSON.stringify(after))
  assert(await node.evaluate(el=>{
    const r=el.getBoundingClientRect()
    return el.contains(document.elementFromPoint(r.right-15,r.bottom-15))
  }))
}


export async function drawer(c:Context){
  const {app,p,w,h,rich,report,shot}=c
  const start=async()=>{
    await button(p,'打开团队').click()
    await p.locator('#drawer[data-open=true]').waitFor()
  }
  const pane=p.locator('#drawer'),handle=p.locator('#drawer-grip')
  const closed=async()=>{await pane.waitFor({state:'hidden'})}
  await p.evaluate(()=>{
    const rows:number[][]=[]
    ;(window as any).samples=rows
    const observer=new MutationObserver(()=>{
      const shell=document.getElementById('drawer')
      if(!shell)return
      observer.disconnect()
      const timer=window.setInterval(()=>{
        const r=shell.getBoundingClientRect()
        rows.push([performance.now(),r.top,r.bottom])
        if(shell.dataset.open==='true'||!shell.isConnected)clearInterval(timer)
      },10)
    })
    observer.observe(document.body,{childList:true,subtree:true})
  })
  await start()
  const monitor=await observerPage(app)
  await monitor.locator('.roster-list').waitFor()
  await shot('member-list',monitor)
  await button(monitor,'关系图').click()
  await monitor.locator('#stage .nd.core').waitFor()
  const boundary=await monitor.evaluate(()=>({workspace:'e0' in window,node:'require' in window,
    write:['send','confirm','stage','control','saveConfig'].filter(k=>k in window.monitor),
    tabs:[...document.querySelectorAll('[role=tab]')].map(n=>n.textContent)}))
  assert.deepEqual(boundary,{workspace:false,node:false,write:[],tabs:['群与成员','消息板','能力','版本记录与成果']})
  const count=()=>app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows().length)
  assert.equal(await count(),1)
  report.boundary=boundary
  const samples:number[][]=await p.evaluate(()=>(window as any).samples)
  assert(samples.length&&samples.every(r=>r[2]>=h-1),JSON.stringify(samples))
  report.openAnimation=samples
  const sizes:number[]=[]
  async function shape(size:number){
    const box=(await pane.boundingBox())!
    const wanted=Math.round(size)
    const expected=[0,h-wanted,w,wanted]
    assert([box.x,box.y,box.width,box.height].every((n,i)=>Math.abs(n-expected[i])<1))
    const {child,scale}=await (await app.browserWindow(p)).evaluate(win=>({
      child:win.contentView.children[0].getBounds(),scale:win.webContents.getZoomFactor()
    }))
    const y=Math.round((h-wanted+20)*scale)
    assert.deepEqual(child,{x:0,y,width:Math.round(w*scale),height:Math.round(h*scale)-y})
    sizes.push(wanted)
  }
  await shape(.78*h)
  assert.equal(await pane.evaluate(el=>getComputedStyle(el).borderTopLeftRadius),'22px')
  await shot('network',monitor)
  await geometry(monitor,report,'network')
  if(rich){
    const cards=await monitor.locator('.nd[data-k="board:plan"],.nd[data-k="more:plan"]').evaluateAll(els=>els.map(el=>{
      const title=el.querySelector('.tl b')!,label=el.querySelector('.st,.tl>svg')!,sub=el.querySelector('small')!
      const tile=el.querySelector<HTMLElement>('.tile')!
      const box=el.getBoundingClientRect()
      return {text:el.textContent,indent:Math.round((title.getBoundingClientRect().left-box.left)*el.clientWidth/box.width),
        aligned:Math.abs(title.getBoundingClientRect().top-label.getBoundingClientRect().top)<4,
        full:sub.getBoundingClientRect().bottom<=box.bottom&&sub.scrollHeight<=sub.clientHeight,
        icon:[tile.offsetWidth,tile.offsetHeight],h:el.clientHeight}
    }))
    report.templates=cards
    assert.equal(cards.length,2)
    assert(cards.some(card=>card.text?.includes('已释放的群 · 10 个')))
    for(const card of cards){
      assert(card.full&&card.aligned&&card.indent===68&&card.h>=72,JSON.stringify(card))
      assert.deepEqual(card.icon,[40,40])
    }
  }
  await monitor.locator('#card button.row').filter({hasText:'按原任务汇总'}).click()
  await monitor.locator('#usage').waitFor()
  await shot('resources',monitor)
  await button(monitor,'按模型').click()
  await shot('models',monitor)
  if(rich){
    await monitor.locator('#usage .ut.r').filter({hasText:'gpt-6.3-astra'}).getByText('$65.84').waitFor()
    assert.doesNotMatch(await monitor.locator('#usage').innerText(),/订阅内/)
    report.monitorSpend=await monitor.locator('#usage .meter-cost').innerText()
  }
  await monitor.keyboard.press('Escape')
  await monitor.locator('#usage').waitFor({state:'hidden'})
  await pane.waitFor()
  if(rich){
    await monitor.locator('[data-k="more:plan"] .nh').click()
    await monitor.locator('#rel').waitFor()
    assert.equal(await monitor.locator('.team-directory .row').count(),10)
    await shot('release-list',monitor)
    await monitor.getByRole('tab',{name:'群与成员'}).click()
    await button(monitor,'关系图').click()
    await monitor.locator('#stage .nd.core').waitFor()
    await monitor.locator('.fl[data-k="plan"]').dblclick()
    await monitor.locator('.fr.expanded').waitFor()
    await shot('network-zoom',monitor)
    await geometry(monitor,report,'networkZoom',false)
    await monitor.getByRole('tab',{name:'群与成员'}).click()
  }
  const tab=(name:string)=>monitor.getByRole('tab',{name,exact:true,selected:true})
  for(const [name,file] of [['消息板','board'],['能力','abilities'],['版本记录与成果','versions']]){
    await monitor.getByRole('tab',{name,exact:true}).click()
    await tab(name).waitFor()
    await shot(file,monitor)
  }
  await drag(p,handle,.28*h+6)
  await shape(.5*h)
  await shot('half',monitor)
  await monitor.keyboard.press('Escape')
  await closed()
  await start()
  await tab('版本记录与成果').waitFor()
  await shape(.5*h)
  await drag(p,handle,.13*h)
  await shape(.4*h)
  await shot('low',monitor)
  await drag(p,handle,-.38*h+6)
  await shape(.78*h)
  await drag(p,handle,60-.22*h+5)
  await shape(h-60)
  await shot('tall',monitor)
  await drag(p,handle,.22*h-60)
  await shape(.78*h)
  report.heights=sizes
  await handle.click()
  await closed()
  for(const [query,expected] of [['消息板','消息板'],['能力','能力'],['版本记录与成果','版本记录与成果'],['团队','群与成员']]){
    await p.locator('#cmd').click()
    await p.locator('#pq').fill(query)
    await p.locator('#pl [data-section="前往"] .pi').getByText(query,{exact:true}).first().click()
    await p.locator('#drawer[data-open=true]').waitFor()
    await tab(expected).waitFor()
    assert.equal(await count(),1)
    await p.mouse.click(40,90)
    await closed()
  }
  if(rich){
    await p.locator('.nd[data-k="unit-0"] .vhd').click()
    await p.locator('#card').getByRole('button',{name:/在团队中查看/}).first().click()
    await p.locator('#drawer[data-open=true]').waitFor()
    await monitor.locator('#card').getByText('修复工作区布局',{exact:false}).first().waitFor()
    await shot('locate',monitor)
    await handle.click()
    await closed()
  }
  await start()
  await monitor.getByRole('tab',{name:'群与成员'}).click()
  await button(monitor,'关系图').click()
  await monitor.locator('.fl[data-k="e0-self"]').click()
  await button(monitor.locator('#card'),'讨论').click()
  await p.locator('.drawer-preview').waitFor()
  const attached=p.locator('#tray .att.ref').first()
  await attached.waitFor()
  assert.equal(await attached.getAttribute('title'),'e0-self')
  await shot('discussion')
  await p.locator('.continue-discussion').click()
  await closed()
  await p.locator('#fold').click()
  await p.locator('#cmd').click()
  await p.locator('#pq').fill('研究')
  await p.locator('#pl .pi').getByText('研究',{exact:true}).first().click()
  const research=await observerPage(app,'research')
  await p.locator('#drawer[aria-label=研究][data-open=true]').waitFor()
  await shot('research',research)
  assert.equal(await count(),1)
  await button(research,'返回工作区').click()
  await closed()
  await button(p,'打开团队').click()
  await p.locator('#drawer[data-open=true]').waitFor()
  await tab('群与成员').waitFor()
  await shot('return',monitor)
  assert.equal(await count(),1)
  await p.evaluate(()=>window.e0.openResearch())
  await p.locator('#drawer[aria-label=研究]').waitFor()
  research.evaluate(()=>window.research.toCore({goal_id:''}))
  await closed()
  await p.locator('#talk.open').waitFor()
  await p.locator('#fold').click()
  assert.equal(await count(),1)
}


export async function crossing({app,p,w,h,report,shot}:Context,before:boolean){
  await shot('canvas')
  const opening=before?app.waitForEvent('window'):undefined
  await button(p,'打开团队').click()
  if(!before)await p.locator('#drawer[data-open=true]').waitFor()
  const monitor=opening?await opening:await observerPage(app)
  if(before)await (await app.browserWindow(monitor)).evaluate((win,[w,h])=>win.setContentSize(w,h),[w,h])
  if(!before)await button(monitor,'关系图').click()
  await monitor.locator('#stage .nd[data-k="unit-4"]').waitFor()
  await delay(650)
  await shot('network',monitor)
  if(before)return
  await geometry(monitor,report,'crossing')
  const edge=monitor.locator('#edges .ehit[data-from="unit-0"][data-to="unit-4"]')
  const point=await edge.evaluate(el=>{
    const path=el as SVGPathElement
    const pt=path.getPointAtLength(path.getTotalLength()/2).matrixTransform(path.getScreenCTM()!)
    const card=document.elementFromPoint(pt.x,pt.y)?.closest('.nd')
    const layer=document.querySelector('#stage canvas')!
    const rect=card?.getBoundingClientRect()
    return {x:pt.x,y:pt.y,hit:card?.getAttribute('data-k'),card:rect&&[rect.x,rect.y,rect.width,rect.height],
      cardZ:card&&getComputedStyle(card).zIndex,canvasZ:getComputedStyle(layer).zIndex,pointerEvents:getComputedStyle(layer).pointerEvents}
  })
  assert.equal(point.hit,'unit-2',JSON.stringify(point))
  assert.deepEqual([point.cardZ,point.canvasZ,point.pointerEvents],['1','0','none'])
  await monitor.mouse.move(point.x,point.y)
  const tip=monitor.locator('#hov b')
  await tip.waitFor()
  const title=await tip.innerText()
  assert.equal(title,'修复：标题栏间距')
  await shot('cross-hover',monitor,true)
  await monitor.mouse.click(point.x,point.y)
  await monitor.locator('#def').waitFor()
  assert.match(await monitor.locator('#card h2').first().innerText(),/修复：标题栏间距/)
  const selected=await monitor.locator('#def details').filter({hasText:'unit-2'}).count()
  assert(selected>=1)
  report.crossing={...point,hover:title,opened:'unit-2'}
  await shot('cross-click',monitor)
}
