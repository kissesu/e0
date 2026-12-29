import {test} from 'node:test'
import assert from 'node:assert/strict'
import {setTimeout as delay} from 'node:timers/promises'
import {begin,button,desktop,observerPage} from './desktop'

test('通过工作区直接建立目标，协调者记录理解，只为没有名称的目标拟名',{timeout:45000},async t=>{
  const {page}=await desktop(t,'workspace.cjs')
  await begin(page)
  for(const [name,file] of [['',true],['原名不可覆盖',true],['',false]] as const){
    await button(page.locator('#brand'),'新目标').click()
    const form=page.getByRole('dialog',{name:'新目标'})
    const text=!file?'记住：每周核对材料':'请按清单逐项核对'+(name?'第二份':'第一份')+'材料'
    await form.getByLabel('想做成什么').fill(text)
    await form.getByLabel('名称',{exact:true}).fill(name)
    if(file) {
      await form.locator('input[type=file]').setInputFiles({name:'清单.json',mimeType:'application/json',buffer:Buffer.from('{}')})
      await form.getByText('清单.json').first().waitFor()
    }
    await button(form,'建立目标').click()
    await form.waitFor({state:'hidden'})
    await page.locator('#talk.open').getByText(text,{exact:false}).first().waitFor()
    const goals=await page.evaluate(async()=>(await window.e0.read({goal_id:''})).goals)
    const rows=goals.filter(g=>g.goal===text)
    assert.equal(rows.length,1)
    const {id}=rows[0]
    const read=()=>page.evaluate(goal_id=>window.e0.read({goal_id}),id)
    let view=await read()
    for(let i=0;i<95&&!view.revisions.some(r=>r.goal_id===id&&r.kind==='understanding');i++){
      await delay(90)
      view=await read()
    }
    const goal=view.goals.find(g=>g.id===id)!
    assert.equal(view.messages[0].author,'human')
    assert.equal(view.messages[0].media?.[0]?.name,file?'清单.json':undefined)
    assert.equal(view.messages[0].text,text)
    assert.equal(view.messages[0].id,goal.origin_id)
    assert.equal(goal.goal_rev,1)
    assert.deepEqual(goal.grant.roots,[])
    const understanding=view.revisions.find(r=>r.goal_id===id&&r.kind==='understanding')
    assert.match(understanding?.text??'',/已知事实[\s\S]*收到了清单[\s\S]*假设[\s\S]*格式可能不同[\s\S]*待确认问题[\s\S]*需要逐行核对吗/)
    assert.equal(goal.name,name||'材料复核')
    assert.equal(await page.getByRole('dialog').count(),0)
    await button(page.locator('#brand'),'全部目标').click()
    await page.locator('#card').getByText(goal.name,{exact:true}).first().waitFor()
  }
})

test('真实观测抽屉使用只读隔离视图，收起重开记住页签，研究复用同一抽屉并保留独立权限',{timeout:45000},async t=>{
  const {app,page}=await desktop(t,'observer.cjs')
  await begin(page)
  await button(page,'打开团队').click()
  await page.locator('#drawer[data-open=true]').waitFor()
  const monitor=await observerPage(app)
  const boundary=await monitor.evaluate(()=>({
    workspace:'e0' in window,discussion:'discussion' in window,node:'require' in window,
    writes:['send','control','stage','saveConfig','confirm'].filter(key=>key in window.monitor),
    tabs:[...document.querySelectorAll('[role=tab]')].map(el=>el.textContent)
  }))
  assert.deepEqual(boundary,{workspace:false,discussion:false,node:false,writes:[],tabs:['群与成员','消息板','能力','版本']})
  assert.equal(await app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows().length),1)
  const child=await app.evaluate(({BrowserWindow})=>{
    const w=BrowserWindow.getAllWindows()[0]
    return {views:w.contentView.children.length,child:w.contentView.children[0]?.getBounds(),size:w.getContentSize()}
  })
  assert.equal(child.views,1)
  assert.equal(child.child.x,0)
  assert.equal(child.child.width,child.size[0])
  assert.equal(child.child.y+child.child.height,child.size[1])
  await monitor.getByRole('tab',{name:'版本'}).click()
  await monitor.getByRole('tab',{name:'版本',selected:true}).waitFor()
  await monitor.keyboard.press('Escape')
  await page.locator('#drawer').waitFor({state:'hidden'})
  await button(page,'打开团队').click()
  await page.locator('#drawer[data-open=true]').waitFor()
  await monitor.getByRole('tab',{name:'版本',selected:true}).waitFor()
  await button(page,'收起观测区').click()
  await page.locator('#drawer').waitFor({state:'hidden'})
  await page.locator('#cmd').click()
  await page.locator('#pq').fill('研究')
  await page.locator('#pl .pi').getByText('研究',{exact:true}).first().click()
  const research=await observerPage(app,'research')
  await page.locator('#drawer[aria-label=研究][data-open=true]').waitFor()
  assert.equal(await app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows().length),1)
  await research.keyboard.press('Escape')
  await page.locator('#drawer').waitFor({state:'hidden'})
  await page.evaluate(()=>window.e0.openResearch({}))
  await page.locator('#drawer[aria-label=研究][data-open=true]').waitFor()
  await button(research,'观测区').click()
  await page.locator('#drawer[data-open=true]').waitFor()
  await monitor.getByRole('tab',{name:'能力',selected:true}).waitFor()
  await page.locator('#drawer[aria-label=观测区]').waitFor()
  assert.equal(await app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows().length),1)
  const main=await app.browserWindow(page)
  const scales=()=>main.evaluate(owner=>[owner.webContents,...owner.contentView.children.map((view:Electron.WebContentsView)=>view.webContents)].map(c=>c.getZoomFactor()))
  const [width,height]=await main.evaluate(w=>w.getContentSize())
  const initial=Math.max(.9,Math.min(1.5,width/1440,height/900))
  assert.deepEqual(await scales(),[initial,initial,initial])
  const checkTitle=async(scale:number)=>{
    const lights=await main.evaluate(w=>w.getWindowButtonPosition())
    const boxes=await page.locator('.workspace-bar :is(#brand img.logo,.wn,#crumb button,#cmd,#tr .pill):visible').evaluateAll(nodes=>
      nodes.map(n=>{const r=n.getBoundingClientRect();return {left:r.left,center:(r.top+r.bottom)/2}}))
    assert.ok(Math.abs(boxes[0].left*scale-106)<1)
    assert.ok(boxes.every(box=>Math.abs(box.center*scale-(lights!.y+7))<1))
  }
  await checkTitle(initial)
  await main.evaluate(w=>w.setContentSize(1280,720))
  await page.waitForFunction(()=>Math.abs(innerWidth-1280/.9)<1)
  await monitor.waitForFunction(()=>Math.abs(innerWidth-1280/.9)<1)
  assert.deepEqual(await scales(),[.9,.9,.9])
  await checkTitle(.9)
  const bounds=await main.evaluate(w=>w.contentView.children[0].getBounds())
  assert.equal(bounds.width,1280)
  assert.equal(bounds.y+bounds.height,720)
  await page.evaluate(()=>window.e0.openResearch())
  await page.locator('#drawer[aria-label=研究]').waitFor()
  await button(research,'工作区').click()
  await page.locator('#drawer').waitFor({state:'hidden'})
  await page.locator('#talk.open').waitFor()
})

test('工作区首帧、个人外观、观测及研究只读共享，重启恢复',{timeout:55000},async t=>{
  const {app,page,restart,root}=await desktop(t,'observer.cjs')
  await begin(page)
  assert.equal(await page.locator('.starting').count(),0)
  assert.equal(await page.locator('#backdrop').count(),1)
  await page.locator('.nd.me').click()
  const prefs=page.locator('#appearance')
  await prefs.getByRole('button',{name:'不使用图片'}).click()
  await prefs.getByLabel('背景色',{exact:true}).fill('#93d1e7')
  await prefs.getByLabel('背景模糊').fill('12')
  await button(prefs,'深色').click()
  await page.waitForFunction(()=>document.documentElement.dataset.theme==='dark')
  assert.equal(await page.locator('.workspace-bar').evaluate(el=>getComputedStyle(el,'::before').content),'none')
  assert.equal(await page.locator('#backdrop').evaluate(el=>getComputedStyle(el).filter),'none')
  const account=page.locator('#s-accounts .cmark[data-client=codex]')
  await account.waitFor()
  assert.equal(await account.evaluate(el=>getComputedStyle(el).fill),'rgb(245, 248, 254)')
  assert.equal(await page.locator('#card').evaluate(el=>getComputedStyle(el).colorScheme),'dark')
  const swatches=prefs.locator('.look-panel button')
  const tones=await swatches.locator('i').evaluateAll(items=>items.map(el=>getComputedStyle(el).backgroundColor))
  assert.equal(new Set(tones).size,6)
  for(const [index,tone] of tones.entries()){
    assert.ok(tone.match(/\d+/g)!.every(value=>Number(value)<128))
    await swatches.nth(index).click()
    await page.waitForFunction(expected=>{
      const color=document.createElement('i').style
      color.backgroundColor=getComputedStyle(document.querySelector('#card')!).getPropertyValue('--surface-tone')
      return color.backgroundColor===expected
    },tone)
  }
  await button(prefs,'恢复默认').click()
  await page.waitForFunction(()=>document.documentElement.dataset.theme==='light')
  assert.equal(await account.evaluate(el=>getComputedStyle(el).fill),'rgb(13, 13, 13)')
  assert.deepEqual(await page.evaluate(async()=>{const v=await window.e0.appearance();return [v.picture,v.bgColor,v.bgBlur]}),['none','#93d1e7',30])
  await prefs.getByLabel('背景模糊').fill('12')
  await button(prefs,'深色').click()
  await prefs.getByLabel('自定义弹层背景色').fill('#d6e6ff')
  await prefs.getByLabel('弹层不透明度').fill('89')
  await prefs.getByLabel('弹层模糊').fill('8')
  const current=()=>['--bg-color','--bg-image','--bg-blur','--panel-color','--panel-alpha','--panel-blur']
    .map(k=>getComputedStyle(document.documentElement).getPropertyValue(k).trim())
  const expected=['#93d1e7','none','12px','#d6e6ff','0.89','8px']
  await page.evaluate(()=>window.e0.openResearch({}))
  const study=await observerPage(app,'research')
  await button(page,'收起研究').click()
  await page.locator('#drawer').waitFor({state:'hidden'})
  await button(page,'打开团队').click()
  await page.locator('#drawer[data-open=true]').waitFor()
  const monitor=await observerPage(app)
  for(const target of [page,study,monitor]){
    await target.waitForFunction(()=>document.documentElement.dataset.theme==='dark')
    assert.deepEqual(await target.evaluate(current),expected)
    if(target!==page)assert.equal(await target.evaluate(()=>typeof window.e0),'undefined')
  }
  await button(page,'收起观测区').click()
  await page.locator('#drawer').waitFor({state:'hidden'})
  await prefs.getByLabel('弹层模糊').fill('18')
  for(const target of [page,study,monitor]){
    await target.waitForFunction(()=>getComputedStyle(document.documentElement).getPropertyValue('--panel-blur').trim()==='18px')
  }
  const {join}=await import('node:path')
  const {readFile,writeFile}=await import('node:fs/promises')
  // JPEG 的注释段让第二张图转成文本时超过 CSS 变量上限，不必提交一份大图。
  const image=join(root,'第二张.jpg')
  const lake=await readFile(join(process.cwd(),'src/renderer/ice-lake.jpg'))
  const note=Buffer.alloc(65537)
  note.set([0xff,0xfe,0xff,0xff])
  const large=Buffer.concat([lake.subarray(0,2),...Array(28).fill(note),lake.subarray(2)])
  assert.ok(Math.ceil(large.length/3)*4>2*1024*1024)
  await writeFile(image,large)
  const surfaces=[page,study,monitor]
  const painted=()=>{
    const layer=document.getElementById('backdrop')
    return layer?getComputedStyle(layer).backgroundImage:getComputedStyle(document.documentElement).getPropertyValue('--bg-image')
  }
  for(const file of [join(process.cwd(),'../assets/metr-agent-ensemble.png'),image]){
    const previous=await Promise.all(surfaces.map(p=>p.evaluate(painted)))
    await app.evaluate(({dialog},file)=>{
      dialog.showOpenDialog=async()=>({canceled:false,filePaths:[file]})
    },file)
    await button(prefs,'选择图片…').click()
    await prefs.getByText('自选图片',{exact:true}).waitFor()
    await Promise.all(surfaces.map((p,i)=>p.waitForFunction(old=>{
      const layer=document.getElementById('backdrop')
      const value=layer?getComputedStyle(layer).backgroundImage:getComputedStyle(document.documentElement).getPropertyValue('--bg-image')
      return value.includes('blob:')&&value!==old
    },previous[i])))
    assert.equal(await prefs.locator('.look-preview').evaluate(el=>getComputedStyle(el).backgroundImage),await page.evaluate(painted))
  }
  assert.ok(!(await readFile(join(root,'appearance','profile.json'),'utf8')).includes(image))
  const again=await restart()
  await again.page.locator('.nd.me').click()
  await again.page.locator('#appearance').getByText('自选图片',{exact:true}).waitFor()
  const reloaded=await again.page.evaluate(current)
  await again.page.waitForFunction(()=>getComputedStyle(document.getElementById('backdrop')!).backgroundImage.includes('blob:'))
  assert.equal(await again.page.evaluate(painted),await again.page.locator('.look-preview').evaluate(el=>getComputedStyle(el).backgroundImage))
  assert.deepEqual(await readFile(join(root,'appearance',JSON.parse(await readFile(join(root,'appearance','profile.json'),'utf8')).file)),large)
  assert.deepEqual(reloaded.slice(2),['12px','#d6e6ff','0.89','18px'])
  assert.equal(await again.page.evaluate(()=>document.documentElement.dataset.theme),'dark')
  const before=await again.page.evaluate(painted)
  await button(again.page,'恢复默认').click()
  await again.page.waitForFunction(()=>document.documentElement.dataset.theme==='light')
  assert.equal(await again.page.evaluate(painted),before)
  assert.deepEqual((await again.page.evaluate(current)).slice(2),['30px','#ffffff','0.82','26px'])
  assert.deepEqual(await readFile(join(root,'appearance',JSON.parse(await readFile(join(root,'appearance','profile.json'),'utf8')).file)),large)
  await button(again.page,'恢复冰湖').click()
  await again.page.locator('#appearance').getByText('冰湖',{exact:true}).waitFor()
  assert.match((await again.page.evaluate(current))[1],/ice-lake.jpg/)
})


test('主窗口关窗重开和退出重启都还原位置，屏幕变化后窗口仍可见',{timeout:75000},async t=>{
  const {app,page,root,restart}=await desktop(t)
  await begin(page)
  const original=await app.evaluate(({BrowserWindow,screen})=>{
    const w=BrowserWindow.getAllWindows()[0]
    const area=screen.getPrimaryDisplay().workArea
    w.setBounds({x:area.x+22,y:area.y+31,width:Math.min(943,area.width-90),height:Math.min(653,area.height-90)})
    return w.getNormalBounds()
  })
  const closed=page.waitForEvent('close')
  await app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows()[0].close())
  await closed
  const opened=app.waitForEvent('window')
  await app.evaluate(({app})=>app.emit('activate'))
  const again=await opened
  await again.locator('.nd.core').waitFor()
  const main=await app.browserWindow(again)
  assert.deepEqual(await main.evaluate(w=>w.getBounds()),original)
  const moved=await main.evaluate(w=>{
    const {x,y}=w.getBounds()
    w.setPosition(x+27,y+13)
    return w.getNormalBounds()
  })
  assert.notDeepEqual(moved,original)
  const cold=await restart()
  assert.deepEqual(await cold.app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows()[0].getBounds()),moved)
  const close=cold.page.waitForEvent('close')
  await cold.app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows()[0].close())
  await close
  const {writeFile}=await import('node:fs/promises')
  await writeFile(root+'/desktop/window.json',JSON.stringify({x:-50000,y:35000,width:9000,height:6000}))
  const next=cold.app.waitForEvent('window')
  await cold.app.evaluate(({app})=>app.emit('activate'))
  await (await next).locator('.nd.core').waitFor()
  const {area,bounds}=await cold.app.evaluate(({BrowserWindow,screen})=>{
    const bounds=BrowserWindow.getAllWindows()[0].getBounds()
    return {bounds,area:screen.getDisplayMatching(bounds).workArea}
  })
  assert.deepEqual(bounds,area)
})

test('后台数据迟到时用最后一次布局先画完整外框，首帧不露空白和居中加载',{timeout:40000},async t=>{
  const {page,restart}=await desktop(t,'workspace.cjs')
  await begin(page)
  await page.locator('.nd.core').waitFor()
  await page.waitForFunction(()=>!!localStorage.getItem('e0.workspace.layout'))
  const before=await page.locator('.nd.core').boundingBox()
  await page.mouse.move(14,120)
  await page.mouse.down()
  await page.mouse.move(164,153,{steps:8})
  await page.mouse.up()
  await delay(420)
  assert((await page.locator('.nd.core').boundingBox())!.x>before!.x+120)
  const prior=await page.evaluate(()=>[innerWidth,innerHeight,JSON.parse(localStorage.getItem('e0.workspace.layout')||'{}').boxes.length])
  const again=await restart(`
    const {ipcMain,app}=require('electron')
    const handle=ipcMain.handle.bind(ipcMain)
    ipcMain.handle=(channel,fn)=>handle(channel,channel==='workspace:read'?async(...args)=>{
      await new Promise(resolve=>setTimeout(resolve,1300))
      return fn(...args)
    }:fn)
    app.once('browser-window-created',(_,win)=>win.once('show',()=>{
      global.info=win.webContents.executeJavaScript("([innerWidth,innerHeight,document.querySelector('#root').innerHTML.slice(0,160),localStorage.getItem('e0.workspace.layout')?.slice(0,50)])")
      global.skeleton=win.webContents.executeJavaScript("[...document.querySelectorAll('.skeleton .box0')].map(el=>{const {x,y,width,height}=el.getBoundingClientRect();return [x,y,width,height]})")
      global.firstFrame=win.webContents.executeJavaScript("['#stage','#brand','#backdrop','#card','#talk','.skeleton[data-cached=true]','.starting'].map(s=>!!document.querySelector(s))")
    }))
  `)
  for(let i=0;i<100&&!await again.app.evaluate(()=>!!Reflect.get(globalThis,'firstFrame'));i++)await delay(50)
  const frame=await again.app.evaluate(()=>Reflect.get(globalThis,'firstFrame'))
  assert.deepEqual(frame,[true,true,true,false,true,true,false],JSON.stringify([prior,await again.app.evaluate(()=>Reflect.get(globalThis,'info')),await again.page.evaluate(()=>[innerWidth,innerHeight,localStorage.getItem('e0.workspace.layout')?.slice(0,50)])]))
  await again.page.locator('.nd.core').waitFor()
  assert.equal(await again.page.locator('.skeleton').count(),0)
  await delay(820)
  const boxes:number[][]=await again.app.evaluate(()=>Reflect.get(globalThis,'skeleton'))
  const actual=await again.page.locator('.nd.core').evaluate(el=>{
    const {x,y,width,height}=el.getBoundingClientRect()
    return [x,y,width,height]
  })
  assert(boxes.some(box=>box.every((v,i)=>Math.abs(v-actual[i])<2)),JSON.stringify({boxes,actual,viewport:await again.page.evaluate(()=>[innerWidth,innerHeight,...['#state.show','#talk','#card','#world'].map(s=>document.querySelector(s)?.getBoundingClientRect())])}))
})


test('切换本机账号时沿用已有记录，完成后个人页和模型面板同步换成新账号',{timeout:46000},async t=>{
  const {page,transcript}=await desktop(t,'workspace.cjs')
  const {writeFile,readFile}=await import('node:fs/promises')
  await page.locator('#sname').fill('清禾')
  await page.waitForFunction(async()=>!!(await window.e0.models('codex')).models.length)
  await button(page,'继续').click()
  await page.locator('.pv2').filter({hasText:'ChatGPT plus'}).waitFor()
  await button(page,'继续').click()
  await button(page,'稍后登记').click()
  await page.locator('.nd.me').click()
  const get=()=>page.locator('#card').getByText(/ChatGPT (plus|team|enterprise)/).first()
  await get().waitFor()
  await writeFile(transcript+'.catalog',JSON.stringify({who:'甲',plan:'team',used:13,userMs:600}))
  const started=Date.now()
  await button(page.locator('#card'),'重新核对').click()
  assert.match(await get().innerText(),/ChatGPT plus/)
  assert.doesNotMatch(await page.locator('#card').innerText(),/核对中/)
  await page.locator('#card').getByText(/ChatGPT team/).first().waitFor({timeout:2500})
  assert.ok(Date.now()-started<2500)
  assert.doesNotMatch(await page.locator('#card').innerText(),/ChatGPT plus/)
  await get().click()
  const modal=page.getByRole('dialog')
  await modal.getByText(/ChatGPT team/).waitFor()
  await writeFile(transcript+'.catalog',JSON.stringify({who:'乙',plan:'enterprise',used:33,userMs:600}))
  await button(modal,'重新读取模型列表').click()
  assert.match(await modal.innerText(),/ChatGPT team/)
  assert.doesNotMatch(await modal.innerText(),/正在读取|核对中/)
  await modal.getByText(/ChatGPT enterprise/).waitFor({timeout:2500})
  assert.doesNotMatch(await modal.innerText(),/ChatGPT team/)
  const tag=await page.evaluate(async()=>(await window.e0.models('codex')).account_tag)
  await writeFile(transcript+'.catalog',JSON.stringify({who:'丙',plan:'enterprise',used:7,userMs:300,title:'新账号专有模型'}))
  await button(modal,'重新读取模型列表').click()
  await modal.getByText(/新账号专有模型/).waitFor({timeout:2500})
  assert.match(await modal.innerText(),/ChatGPT enterprise · 账号已切换 · 额度已用 7%/)
  assert.notEqual(await page.evaluate(async()=>(await window.e0.models('codex')).account_tag),tag)
  await page.keyboard.press('Escape')
  await page.locator('.nd.core .vhd').click()
  await page.locator('#card #s-model').click()
  await page.locator('#card').getByText(/ChatGPT enterprise.*账号已切换.*7%/).waitFor({timeout:2500})
  assert.equal((await readFile(transcript,'utf8')).split('\n').filter(s=>s.includes('"account/read"')).length,4)
})

test('群内交流和折叠过程可以透过工作区读取复合游标，普通对话仍只接受消息序号',{timeout:32000},async t=>{
  const {page}=await desktop(t,'observer.cjs')
  await begin(page)
  const result=await page.evaluate(()=>window.e0.activity({goal_id:'',group_id:'core',before:{at:Date.now(),id:''}}))
  assert.deepEqual(result.entries,[])
  await assert.rejects(()=>page.evaluate(()=>window.e0.activity({goal_id:'',group_id:'core',before:{at:'错',id:''} as never})),/无效/)
  await assert.rejects(()=>page.evaluate(()=>window.e0.read({goal_id:'',before:{at:Date.now(),id:''} as never})),/无效的消息位置/)
})

test('仅首次读取失败时可原地重试，保留已连接的后台',{timeout:38000},async t=>{
  const {page,restart}=await desktop(t)
  await begin(page)
  const again=await restart(`
    const {ipcMain}=require('electron')
    const handle=ipcMain.handle.bind(ipcMain)
    ipcMain.handle=(channel,fn)=>handle(channel,channel==='workspace:read'?async(...args)=>{
      if(!global.retry)throw Error('一次读取失败')
      return fn(...args)
    }:fn)
  `)
  const retry=button(again.page,'重新连接')
  await retry.waitFor()
  await again.page.waitForFunction(async()=>(await window.e0.system()).status==='active')
  await again.app.evaluate(()=>Reflect.set(globalThis,'retry',true))
  await retry.click()
  await again.page.locator('.nd.core').waitFor()
})

test('自选图片稍后才完成时，优先保留后来的恢复默认操作',{timeout:30000},async t=>{
  const {app,page}=await desktop(t)
  await begin(page)
  const {resolve}=await import('node:path')
  await app.evaluate(({dialog},file)=>{
    dialog.showOpenDialog=()=>new Promise(resolve=>Reflect.set(globalThis,'selected',
      ()=>resolve({canceled:false,filePaths:[file]})))
  },resolve('src/renderer/ice-lake.jpg'))
  await page.evaluate(()=>{(window as any).pending=window.e0.choosePicture()})
  for(let i=0;i<40&&!await app.evaluate(()=>!!Reflect.get(globalThis,'selected'));i++)await delay(30)
  await page.evaluate(()=>window.e0.editLook({reset:true}))
  await app.evaluate(()=>Reflect.get(globalThis,'selected')())
  await page.evaluate(()=>(window as any).pending)
  assert.equal(await page.evaluate(async()=>(await window.e0.appearance()).picture),'lake')
})
