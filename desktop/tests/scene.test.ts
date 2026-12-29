import { test, before, after, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { build } from 'esbuild'
import { chromium, type Browser, type Page } from 'playwright-core'

// 用实际的两套节点和样式测量。构建物只在内存中，不覆盖运行中的应用。
let browser:Browser,css:string,script:string
before(async()=>{
  const dir=fileURLToPath(new URL('../src/renderer/',import.meta.url))
  const bundle=await build({write:false,bundle:true,outfile:'scene.js',jsx:'automatic',target:'es2023',external:['*.jpg'],
    define:{'process.env.NODE_ENV':'"production"'},stdin:{resolveDir:dir,loader:'tsx',contents:`
      import {createRoot} from 'react-dom/client'
      import {Store} from './common'
      import {Observer} from './observation'
      import {WorkspaceScene} from './canvas'
      import {Establish} from './establish'
      import {NetworkPage} from './network'
      import './design.css'
      import './workspace.css'
      import './turns.css'
      import './monitor.css'
      import './drawer.css'
      import './controls.css'
      import '../live/live.css'
      const root=createRoot(document.querySelector('#frame'))
      let options={},notify=()=>{}
      window.e0={subscribe:f=>{notify=f;return ()=>{notify=()=>{}}}}
      window.deliver=e=>notify(e)
      window.display=change=>{
        options={...options,...change}
        const {monitor=false,count=2,zoomed,only=false,far=false,activity='正在运行 cargo test',seq=8,receivedBy='group-1',posts=0,to,selected,defer=false,chat=0,history=false}=options
        document.body.className=monitor?'mon':'work'
        const profile={name:'清禾',color:0}
        const goal=only?'e0-self':'plan'
        const goals=['e0-self',...only?[]:['plan']].map(id=>({id,name:id==='e0-self'?'改进 e0':'修复排期与多端交付核对 · 本周桌面工作区实际体验回访',status:'推进中',goal_rev:1,group_count:id===goal?count:0,released_count:id===goal?10:0,active_count:0}))
        const roster=(group_id,n)=>Array.from({length:n},(_,i)=>({id:group_id+'-en-'+(i+1),role:'en',name:'跨平台交付清单与完整性核对工程师',status:'active',group_id}))
        const groups=Array.from({length:count+10},(_,i)=>({id:'group-'+i,goal_id:goal,kind:'work',status:i<count?'active':'released',
          name:i<count?'核对群 '+i:'结束的群 '+i,mission:'核对各窗口的卡片间距和文字起点，保留复核结果',total:2,active:1,done:0,
          members:roster('group-'+i,i===0?17:4)}))
        const now=['working','waiting'].map((state,i)=>({member_id:'group-0-en-'+(i+1),group_id:'group-0',goal_id:goal,state,
          action:i?'在等复核':activity,since:Date.now()-120000}))
        const links=[['group-0','group-1'],['core','group-0'],['group-1','core'],['group-0','group-7'],['group-0','group-4']].map(([source,target],i)=>
          ({source,target,count:history?1:3,at:i?8:seq,last_seq:i?8:seq,last_target:i?target:receivedBy,busy:i===0,blocked:false,latest:'交付清单已更新'}))
        const service={id:'problems',name:'问题收集群',kind:'service',goal_id:'',status:'active',members:[]}
        const core={id:'core',kind:'core',goal_id:'',name:'核心群',status:'active',members:roster('core',4)}
        const cards=[core,...groups.slice(0,count),service].map(g=>({total:0,done:0,tools:0,tokens:0,usd:0,...g,
          quota:options.quota&&g.id==='group-1'?{step:'等待复核原件',resume_at:Date.now()+60000}:undefined,
          members:g.members.map(m=>({...m,activity:now.find(a=>a.member_id===m.id),steps:Array.from({length:6},(_,i)=>'核对材料 '+i)})),
          latest:g.id===receivedBy?{at:seq,seq,source:'group-0',target:receivedBy,sender:'en-1',text:'交付清单已更新 '+seq}:undefined}))
        const view={goals,tasks:[],decisions:[],members:[],model:{provider:'codex',effort:'high'},cursor:seq,
          collaboration:{groups:[...groups,service],cards,roster:groups.flatMap(g=>g.members),links,now}}
        const network={goals:defer?[]:goals,groups:[{id:'core',kind:'core',status:'待命',name:'核心群',member_count:0,task_count:0,goal_id:''},
          ...[...groups,service].map(g=>({...g,member_count:g.members.length,task_count:g.total,status:g.status==='released'?'已释放':'协作中'}))],
          cursor:options.cursor,edges:options.edges??links,now,boards:posts?[{goal_id:goal,posts,pending:posts,claimed:0,result:0,verified:0}]:[],activities:[]}
        const emit=(...args)=>document.body.dataset.called=JSON.stringify(args)
        const store={view,profile,open:emit,pick:emit,go:emit,route:options.route??(selected?{page:'group',item:selected,goal_id:goal}:{page:'now'}),zoom:zoomed=>window.display({zoomed})}
        if(options.create){
          if(!crypto.randomUUID)crypto.randomUUID=()=>'new-request'
          window.e0.send=async()=>({goal_id:'plan',message_id:'original'})
          store.pick=(page,goal_id)=>window.display({route:{page,goal_id},create:false})
          store.chat=()=>window.display({chat:1})
          store.refresh=async()=>{}
        }
        const observer={network,all:network,profile,go:emit,pick:emit,period:{label:'今天',to},location:{page:'network',far,zoom:zoomed}}
        root.render(<>{monitor?<Observer.Provider value={observer}><NetworkPage/></Observer.Provider>:
          <Store.Provider value={store}><WorkspaceScene zoomed={zoomed}/>{options.create&&<Establish close={()=>{}}/>}</Store.Provider>}
          <aside id="card" style={{height:260}}/>{!monitor&&<div key={chat} id="talk" className="surface"><div className="bar2"/></div>}</>)
      }
      window.display({})
    `}})
  css=bundle.outputFiles.find(f=>f.path.endsWith('.css'))!.text
  script=bundle.outputFiles.find(f=>f.path.endsWith('.js'))!.text
  const mac='/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  browser=await chromium.launch({executablePath:process.env.CHROME_PATH||(existsSync(mac)?mac:undefined),headless:true,args:['--enable-unsafe-swiftshader']})
})
after(async()=>browser?.close())

async function display(page:Page,options:Record<string,unknown>){
  await page.evaluate(options=>(window as any).display(options),options)
  await page.evaluate(()=>new Promise<void>(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))))
}
async function open(t:TestContext) {
  const page=await browser.newPage({viewport:{width:1600,height:1000},reducedMotion:'reduce'})
  const errors:string[]=[]
  page.on('pageerror',e=>errors.push(e.message))
  page.setDefaultTimeout(3000)
  t.after(async()=>{await page.close();assert.deepEqual(errors,[])})
  await page.setContent('<div id="frame"></div>')
  await page.addStyleTag({content:css})
  await page.addScriptTag({content:script})
  await page.locator('#stage .nd.core').waitFor()
  return page
}

test('十个已释放群不占两个活跃群的位置，预设目标仍能进入源码目录',async t=>{
  const page=await open(t)
  assert.equal(await page.locator('.nd.past').count(),0)
  assert.equal(await page.locator('.nd[data-k^="group-"]').count(),2)
  await page.getByRole('button',{name:'已释放 10 个群 ›'}).click()
  assert.equal(await page.getAttribute('body','data-called'),'["goalGroups","plan"]')
  assert.equal(await page.getByRole('button',{name:'新目标'}).count(),0)
  await display(page,{only:true})
  await page.getByRole('button',{name:'源码目录'}).click()
  assert.equal(await page.getAttribute('body','data-called'),'["grant","e0-self"]')
  await display(page,{only:true,count:0})
  assert.equal(await page.locator('.nd[data-k^="group-"]').count(),0)
  assert.equal(await page.locator('[data-k="scope:e0-self"]').count(),1)
  assert.match(await page.locator('.fl').innerText(),/用日常使用中发现的问题修复 e0/)
})

test('五档窗口中目标框自适应列数并包住所有行，放大目标和展开成员后仍无交叠',async t=>{
  const page=await open(t)
  for(const [width,height,columns] of [[1280,800,3],[1440,900,3],[1920,1080,3],[2560,1050,5],[3840,1080,6]]){
    await page.setViewportSize({width,height})
    for(const monitor of [false,true])for(const zoomed of [null,'plan']){
      await display(page,{monitor,count:6,zoomed})
      if(!monitor&&zoomed)await page.locator('[data-k="group-0"] .vmr.do').click()
      const sizes=await page.evaluate(()=>{
        const frame=document.querySelector('.fr[data-k="plan"]')!.getBoundingClientRect(),first=document.querySelector('[data-k="group-0"]')!.getBoundingClientRect()
        const cards=[...document.querySelectorAll<HTMLElement>('.nd[data-k^="group-"],.nd[data-k="board:plan"],.nd[data-k="more:plan"]')]
          .map(e=>e.getBoundingClientRect())
        const fail=cards.filter((c,i)=>c.left<frame.left||c.top<frame.top||c.right>frame.right||c.bottom>frame.bottom||
          cards.slice(i+1).some(d=>c.left<d.right&&c.right>d.left&&c.top<d.bottom&&c.bottom>d.top))
        const right=document.body.classList.contains('mon')?document.querySelector('#card')!.getBoundingClientRect().left:innerWidth
        const bottom=document.querySelector('#talk')?.getBoundingClientRect().top??innerHeight
        const outside=[...document.querySelectorAll('.nd,.fl,.fr')].filter(el=>{
          const r=el.getBoundingClientRect()
          return r.left<0||r.top<54||r.right>right||r.bottom>bottom
        })
        const box=document.querySelector<HTMLElement>('.fr[data-k="plan"]')!
        const last=[...box.querySelectorAll<HTMLElement>('.nd')].map(n=>n.offsetTop+n.offsetHeight)
        const bottomSpace=box.offsetHeight-Math.max(...last)
        const firstCard=box.querySelector<HTMLElement>('.nd')!
        const more=firstCard.querySelector('.more,.vmr.open')
        return {bottomSpace,top:firstCard.offsetTop,left:firstCard.offsetLeft,width:document.querySelector('#stage')!.getBoundingClientRect().width,inside:!fail.length,columns:Math.round(frame.width*firstCard.offsetWidth/first.width),
          expanded:!!more?.getBoundingClientRect().height,outside:outside.length}
      })
      assert.deepEqual([sizes.top,sizes.left,sizes.bottomSpace],monitor?[54,20,20]:[47,16,22])
      assert.equal(sizes.width,width)
      assert.equal(sizes.columns,monitor?520:16+328*columns)
      assert.ok(sizes.inside,JSON.stringify({width,monitor,zoomed}))
      assert.equal(sizes.expanded,!!zoomed)
      if(!zoomed)assert.equal(sizes.outside,0)
    }
  }
})

test('单个目标排满十五个群时，最宽一排也完整计入全景范围',async t=>{
  const page=await open(t)
  for(const [width,height] of [[1280,800],[1440,900],[1920,1080],[2560,1050],[3840,1080]]){
    await page.setViewportSize({width,height})
    await display(page,{only:true,count:15})
    const frame=(await page.locator('.fr').first().boundingBox())!
    const world=(await page.locator('#world').boundingBox())!
    assert.ok(frame.x>=world.x-1&&frame.x+frame.width<=world.x+world.width+1)
    assert.ok(frame.x>=0&&frame.x+frame.width<=width&&frame.y+frame.height<=height)
  }
})

test('头部侧卡再高，人类卡到核心群的实际间距仍是 48 像素',async t=>{
  const page=await open(t)
  await page.addStyleTag({content:'.scene-services{min-height:320px}'})
  await display(page,{count:2})
  const distances=await page.evaluate(()=>{
    const [core,me,head,service,goals]=['.nd.core','.nd.me','.scene-head','.nd.service','.scene-goals']
      .map(key=>document.querySelector(key)!.getBoundingClientRect())
    const scale=new DOMMatrix(getComputedStyle(document.querySelector('#world')!).transform).a
    return [me.height,core.top-me.bottom,service.left-core.right,goals.top-head.bottom].map(v=>Math.round(v/scale))
  })
  assert.deepEqual(distances.slice(0,2),[60,48])
  assert.ok(distances[2]>=56)
  assert.equal(distances[3],80)
})

test('右卡只让直接点中的受遮挡群横移到边缘，保留画布倍率和纵坐标',async t=>{
  const page=await open(t)
  await display(page,{only:true,count:0})
  const card=page.locator('#card'),group=page.locator('.nd.service')
  await card.evaluate(el=>el.style.height='75vh')
  const edge=(await card.boundingBox())!.x
  const rect=async()=>(await group.boundingBox())!
  const before=await rect()
  assert.ok(before.x+before.width>edge)
  await display(page,{selected:'problems'})
  assert.deepEqual(await rect(),before,'从其他入口打开群不移动画布')
  await display(page,{selected:null})
  await card.evaluate(el=>el.style.display='none')
  await group.click()
  await card.evaluate(el=>el.style.display='')
  await display(page,{selected:'problems'})
  const after=await rect()
  assert.ok(Math.abs(after.x+after.width-edge)<.02)
  for(const key of ['y','width','height'] as const)assert.ok(Math.abs(after[key]-before[key])<.001)
  await display(page,{selected:null})
  assert.deepEqual(await rect(),after)
})

test('观测区保留消息板和释放汇总卡，文字起点一致，副标题完整',async t=>{
  const page=await open(t)
  await display(page,{monitor:true})
  const contents=await page.locator('.nd[data-k="board:plan"],.nd[data-k="more:plan"]').evaluateAll(els=>els.map(el=>{
    const title=el.querySelector('.tl b')!,label=el.querySelector('.st,.tl>svg[data-icon="right"]')!,sub=el.querySelector('small')!
    const tile=el.querySelector<HTMLElement>('.tile')!
    return {text:el.textContent,x:Math.round((title.getBoundingClientRect().left-el.getBoundingClientRect().left)*el.clientWidth/el.getBoundingClientRect().width),
      aligned:Math.abs(title.getBoundingClientRect().top-label.getBoundingClientRect().top)<2,
      full:sub.getBoundingClientRect().bottom<=el.getBoundingClientRect().bottom&&sub.scrollHeight<=sub.clientHeight,
      icon:tile.offsetWidth,h:el.clientHeight}
  }))
  assert.equal(contents.length,2)
  assert.match(contents[0].text!,/消息板空本目标的群可读写/)
  assert.match(contents[1].text!,/^已释放的群 · 10 个查看交付与释放记录$/)
  for(const item of contents)assert.ok(item.aligned&&item.full&&item.x===68&&item.icon===40&&item.h>=72,JSON.stringify(item))
})

test('群内实时行展示完整操作，连线只汇总有效消息并支持鼠标和键盘',async t=>{
  const page=await open(t)
  const node=page.locator('[data-k="group-0"]')
  assert.match(await node.locator('.vmr.do .vl').innerText(),/en-1\s*正在运行 cargo test\s*2:0\d/)
  const action='正在修改 desktop/src/renderer/scene.tsx'
  await display(page,{activity:action})
  await node.locator('.vmr.do').hover()
  assert.match(await page.locator('#hov').innerText(),/正在修改 desktop\/src\/renderer\/scene.tsx/)
  const links=page.locator('#edges .ehit')
  const endpoints=await links.evaluateAll(els=>els.map(el=>[el.getAttribute('data-from'),el.getAttribute('data-to')]))
  assert.deepEqual(endpoints,[['me','core'],['problems','core'],['core','scope:e0-self'],['core','group-0'],['core','group-1'],['group-0','group-1']])
  await links.and(page.getByRole('button',{name:/核心群.*核对群 0/})).press('Enter')
  assert.equal(await page.getAttribute('body','data-called'),JSON.stringify(['exchange','plan','["core","group-0"]']))
  await display(page,{monitor:true})
  assert.equal(await links.count(),7)
  const edge=links.and(page.getByRole('button',{name:/核对群 0 ⇄ 核对群 1/}))
  const point=await edge.evaluate(el=>{
    const path=el as SVGPathElement
    const p=path.getPointAtLength(path.getTotalLength()/2).matrixTransform(path.getScreenCTM()!)
    return {x:p.x,y:p.y}
  })
  await page.mouse.move(point.x,point.y)
  assert.match(await page.locator('#hov').innerText(),/3 条消息.*交付清单已更新/s)
  await page.mouse.click(point.x,point.y)
  const [route]=JSON.parse((await page.getAttribute('body','data-called'))!)
  assert.deepEqual([route.page,route.source,route.target],['edge','group-0','group-1'])
  assert.equal(await page.locator('#stage canvas').count(),1)
  const ink=await page.locator('#stage canvas').evaluate(el=>{
    const canvas=el as HTMLCanvasElement
    return canvas.getContext('2d')!.getImageData(0,0,canvas.width,canvas.height).data.some((n,i)=>i%4===3&&n>0)
  })
  assert.ok(ink)
})

test('跨行往来沿原曲线从中间群卡下穿，悬停和点击归群卡',async t=>{
  const page=await open(t)
  await display(page,{monitor:true,count:6})
  const edge=page.locator('#edges .ehit').and(page.getByRole('button',{name:/核对群 0 ⇄ 核对群 4/}))
  const point=await edge.evaluate(el=>{
    const path=el as SVGPathElement
    const p=path.getPointAtLength(path.getTotalLength()/2).matrixTransform(path.getScreenCTM()!)
    return {x:p.x,y:p.y,hit:document.elementFromPoint(p.x,p.y)?.closest('.nd')?.getAttribute('data-k')}
  })
  assert.equal(point.hit,'group-2')
  await page.mouse.move(point.x,point.y)
  assert.equal(await page.locator('#hov b').innerText(),'核对群 2')
  await page.mouse.click(point.x,point.y)
  const [route]=JSON.parse((await page.getAttribute('body','data-called'))!)
  assert.deepEqual([route.page,route.group_id],['groups','group-2'])
})

test('横向与纵向曲线贴合各自端点，拖动缩放后仍跟随实体卡片',async t=>{
  const page=await open(t)
  await display(page,{monitor:true})
  const check=()=>page.locator('#edges .ehit').evaluateAll(paths=>paths.flatMap(el=>{
    const path=el as SVGPathElement
    const a=document.querySelector('[data-anchor="'+path.dataset.from+'"]')!.getBoundingClientRect()
    const b=document.querySelector('[data-anchor="'+path.dataset.to+'"]')!.getBoundingClientRect()
    const from=path.getPointAtLength(0),to=path.getPointAtLength(path.getTotalLength())
    const side=Math.abs(a.top-b.top)<1||[path.dataset.from,path.dataset.to].includes('problems')
    const dx=side?(a.left<b.left?Math.abs(from.x-a.right)+Math.abs(to.x-b.left):Math.abs(from.x-a.left)+Math.abs(to.x-b.right)):
      Math.abs(from.y-a.bottom)+Math.abs(to.y-b.top)
    return dx>.2||(!side&&a.top>b.top)?[[path.dataset.from,path.dataset.to]]:[]
  }))
  assert.deepEqual(await check(),[])
  await page.locator('#stage').dispatchEvent('wheel',{ctrlKey:true,deltaY:-24,clientX:456,clientY:340})
  await page.locator('#stage').dispatchEvent('wheel',{deltaX:-109,deltaY:-141})
  await page.evaluate(()=>new Promise(done=>requestAnimationFrame(done)))
  assert.deepEqual(await check(),[])
})

test('平移后建立新目标，选中先于快照时在新框入场时定位一次',async t=>{
  const page=await open(t)
  await display(page,{only:true,count:0})
  await page.locator('#stage').dispatchEvent('wheel',{deltaX:2100,deltaY:1600})
  await display(page,{create:true})
  const form=page.getByRole('dialog',{name:'新目标'})
  await form.getByLabel('想做成什么').fill('核对本周排期')
  await form.getByRole('button',{name:'建立目标'}).click()
  await form.waitFor({state:'hidden'})
  const frame=page.locator('.fr[data-k="plan"]')
  assert.equal(await frame.count(),0)
  await page.emulateMedia({reducedMotion:'no-preference'})
  await display(page,{only:false})
  assert.ok(await frame.evaluate(el=>el.getAnimations().some(a=>a.effect?.getTiming().duration===420)))
  const bounds=await frame.evaluate(async el=>{
    await Promise.all(el.getAnimations().map(a=>a.finished))
    const r=el.getBoundingClientRect()
    return {left:r.left,top:r.top,right:r.right,bottom:r.bottom,
      edge:document.getElementById('card')!.getBoundingClientRect().left,
      foot:document.getElementById('talk')!.getBoundingClientRect().top}
  })
  assert.ok(bounds.left>=0&&bounds.top>=54&&bounds.right<=bounds.edge&&bounds.bottom<=bounds.foot,JSON.stringify(bounds))
  await page.locator('#stage').dispatchEvent('wheel',{deltaX:1800})
  const moved=await page.locator('#world').evaluate(n=>n.style.transform)
  await display(page,{seq:56})
  assert.equal(await page.locator('#world').evaluate(n=>n.style.transform),moved)
})

test('新目标入场，群间消息到达时只更新消息行，减少动态效果时立即替换',async t=>{
  const page=await open(t)
  await display(page,{only:true,count:0})
  await page.emulateMedia({reducedMotion:'no-preference'})
  await display(page,{only:false,count:2})
  assert.ok(await page.locator('.fr[data-k="plan"]').evaluate(el=>el.getAnimations().some(a=>a.effect?.getTiming().duration===420)))
  const node=page.locator('.nd[data-k="group-1"]')
  await node.locator('.vgc').evaluate(el=>el.addEventListener('arrival',()=>el.setAttribute('data-arrived','yes')))
  await display(page,{seq:9})
  assert.match(await node.locator('.vmsg').innerText(),/交付清单已更新 8/)
  await page.setViewportSize({width:1390,height:900})
  await node.locator('[data-arrived]').waitFor()
  await node.locator('.vmsg [title="交付清单已更新 9"]').waitFor()
  assert.equal(await node.evaluate(el=>el.getAnimations().length),0)
  await page.emulateMedia({reducedMotion:'reduce'})
  await display(page,{seq:10})
  assert.match(await node.locator('.vmsg').innerText(),/交付清单已更新 10/)
})

test('远景保持 WebGL 群聚合，在同一画线层呈现目标扇出',async t=>{
  const page=await open(t)
  await display(page,{monitor:true,far:true})
  await page.locator('#far[data-ready=true]').waitFor()
  assert.equal(await page.locator('.far-item').count(),3)
  assert.equal(await page.locator('#far').getAttribute('data-nodes'),'13')
  assert.equal(await page.locator('#stage canvas.mesh').count(),1)
  assert.equal(await page.locator('#stage path[stroke-dasharray]').count(),0)
  const visible=await page.locator('.far-item').evaluateAll(els=>els.every(el=>{
    const r=el.getBoundingClientRect()
    return r.left>=0&&r.right<=document.getElementById('card')!.getBoundingClientRect().left&&r.top>=58&&r.bottom<=innerHeight
  }))
  assert.ok(visible)
})

for(const fallback of [false,true])test('远景'+(fallback?'丢失图形上下文后':'使用 WebGL 时')+'平移缩放，连线落点跟随同一批目标',async t=>{
  const page=await open(t)
  await display(page,{monitor:true,far:true})
  await page.locator('#far[data-ready=true]').waitFor()
  if(fallback){
    await page.locator('#far').evaluate(el=>(el as HTMLCanvasElement).getContext('webgl2')!.getExtension('WEBGL_lose_context')!.loseContext())
    await page.locator('#far[data-lost=true]').waitFor()
  }
  const endpoints=()=>page.evaluate(()=>{
    const canvas=document.querySelector<HTMLCanvasElement>('#stage .mesh')!
    const g=canvas.getContext('2d')!
    return [...document.querySelectorAll<HTMLElement>('.far-item')].map(item=>{
      const box=item.getBoundingClientRect()
      const x=Math.round((box.left+box.width/2)*canvas.width/canvas.clientWidth)
      const y=Math.round(box.top*canvas.height/canvas.clientHeight)
      const pixels=g.getImageData(x-1,y-1,3,3).data
      return {id:item.dataset.anchor,x,y,ink:pixels.some((v,i)=>i%4===3&&v>0)}
    })
  })
  const before=await endpoints()
  assert.equal(before.length,3)
  assert.ok(before.every(e=>e.ink))
  let previous=before
  for(const change of [{deltaX:-17,deltaY:-16},{ctrlKey:true,deltaY:8}]){
    await page.locator('#stage').dispatchEvent('wheel',change)
    await page.evaluate(()=>new Promise<void>(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))))
    const after=await endpoints()
    assert.deepEqual(after.map(e=>e.id),before.map(e=>e.id))
    assert.ok(after.every((e,i)=>e.x!==previous[i].x&&e.y!==previous[i].y))
    assert.ok(after.every(e=>e.ink),JSON.stringify(after))
    previous=after
  }
})

test('远景按序号最大的消息确定收件方向，较早的另一群消息不覆盖它',async t=>{
  const page=await open(t)
  const latest={source:'core',target:'group-0',count:2,last_seq:100,last_target:'group-0'}
  const earlier={source:'core',target:'group-1',count:1,last_seq:81,last_target:'group-1'}
  await display(page,{monitor:true,far:true,cursor:100,edges:[latest,earlier]})
  const received=()=>page.locator('#farl [data-anchor]').evaluateAll(els=>
    els.filter(el=>getComputedStyle(el).getPropertyValue('--arrive')).map(el=>el.getAttribute('data-anchor')))
  assert.deepEqual(await received(),[])
  await display(page,{cursor:101,edges:[{...latest,last_seq:101,last_target:'core'},earlier]})
  assert.deepEqual(await received(),['core'])
  await display(page,{cursor:102,edges:[latest,{...earlier,last_seq:102}]})
  assert.deepEqual(await received(),['core','plan'])
})

test('远景异步补齐旧消息时不误播，超过上次游标的新消息仍点亮目标',async t=>{
  const page=await open(t)
  const edge={source:'core',target:'group-0',count:1,last_seq:3,last_target:'group-0'}
  await display(page,{monitor:true,far:true,cursor:100,edges:[]})
  const target=page.locator('.far-item[data-anchor="plan"]')
  const arrived=()=>target.evaluate(el=>getComputedStyle(el).getPropertyValue('--arrive'))
  assert.equal(await arrived(),'')
  await display(page,{cursor:100,edges:[edge]})
  assert.equal(await arrived(),'')
  await display(page,{cursor:101,edges:[{...edge,count:2,last_seq:101}]})
  assert.notEqual(await arrived(),'')
})

test('观测区在矮抽屉中完整适配，放大目标后仍能点中工作群',async t=>{
  const page=await open(t)
  for(const height of [604,300]){
    await page.setViewportSize({width:1280,height})
    await display(page,{monitor:true,zoomed:null,posts:21})
    const behind=await page.locator('#stage .nd,#stage .fl,#stage .fr').evaluateAll(els=>els.filter(el=>{
      const r=el.getBoundingClientRect()
      return r.top<58||r.left<0||r.bottom>innerHeight||r.right>document.getElementById('card')!.getBoundingClientRect().left
    }).map(el=>el.getAttribute('data-k')))
    assert.deepEqual(behind,[])
    await display(page,{zoomed:'plan'})
    await page.locator('[data-k="group-0"] .nh').click()
    const [route]=JSON.parse((await page.getAttribute('body','data-called'))!)
    assert.deepEqual([route.page,route.group_id],['groups','group-0'])
  }
})

test('聚合消息对按最新真实收件方点亮，切换历史数据不凭空生成到达',async t=>{
  const page=await open(t)
  await display(page,{monitor:true})
  await display(page,{seq:9,receivedBy:'group-0'})
  const arrived=await page.locator('.nd[data-k^="group-"]').evaluateAll(els=>
    els.filter(el=>getComputedStyle(el).getPropertyValue('--arrive')).map(el=>el.getAttribute('data-k')))
  assert.deepEqual(arrived,['group-0'])
  await display(page,{seq:66,to:Date.now(),receivedBy:'group-1'})
  assert.equal(await page.locator('[data-k="group-1"]').evaluate(el=>getComputedStyle(el).getPropertyValue('--arrive')),'')
})

test('鼠标拖至右下角后卡片仍能交互，画布没有遮罩和裁切',async t=>{
  const page=await open(t)
  const stage=await page.locator('#stage').evaluate(el=>{
    const css=getComputedStyle(el)
    return [css.maskImage,css.overflow,el.clientWidth,el.clientHeight]
  })
  assert.deepEqual(stage,['none','visible',1600,1000])
  const card=page.locator('[data-k="group-1"]')
  const r=(await card.boundingBox())!
  const dx=1595-r.x-r.width,dy=995-r.y-r.height
  await page.mouse.move(15,115)
  await page.mouse.down()
  await page.mouse.move(15+dx,115+dy,{steps:4})
  await page.mouse.up()
  const after=(await card.boundingBox())!
  assert.ok(Math.abs(after.x+after.width-1595)<1&&Math.abs(after.y+after.height-995)<1)
  await card.locator('.vhd').click()
  assert.equal(await page.getAttribute('body','data-called'),'["group","plan","group-1"]')
})

test('打开抽屉后才读到的指定目标仍按放大布局居中',async t=>{
  const page=await open(t)
  await display(page,{monitor:true,zoomed:'plan',defer:true})
  await display(page,{defer:false})
  const target=(await page.locator('.fr[data-k="plan"]').boundingBox())!
  const card=(await page.locator('#card').boundingBox())!
  assert.ok(Math.abs(target.x+target.width/2-(30+card.x-18)/2)<2)
})

test('十五个群保持全部连线，静止时没有光点，消息按发送方颜色沿原线移动',async t=>{
  const page=await open(t)
  await display(page,{only:true,count:15})
  await page.emulateMedia({reducedMotion:'no-preference'})
  assert.equal(await page.locator('.ehit[data-from="core"][data-to^="group-"]').count(),15)
  const ink=()=>page.locator('canvas.mesh').evaluate(c=>(c as HTMLCanvasElement).toDataURL())
  const baseline=await ink()
  await page.waitForTimeout(180)
  assert.ok(await ink()===baseline)
  const sender=await page.evaluate(()=>{
    const ctx=document.querySelector<HTMLCanvasElement>('canvas.mesh')!.getContext('2d')!
    const stroke=ctx.stroke.bind(ctx)
    const lines:any[]=(window as any).lines=[]
    ctx.stroke=()=>{
      lines.push([ctx.strokeStyle,+ctx.lineWidth.toFixed(3),+ctx.globalAlpha.toFixed(3),ctx.getLineDash(),ctx.lineDashOffset])
      stroke()
    }
    const node=document.querySelector<HTMLElement>('[data-k="group-0"]')!
    node.style.setProperty('--c','#187c64')
    const receiver=document.querySelector<HTMLElement>('[data-k="group-1"] .vgc')!
    receiver.addEventListener('arrival',()=>receiver.dataset.arrived='yes',{once:true})
    return node.style.getPropertyValue('--c')
  })
  await display(page,{seq:33})
  await page.locator('[data-arrived="yes"]').waitFor()
  const strokes=await page.evaluate(()=>(window as any).lines)
  assert.deepEqual(strokes[0].slice(0,3),['#8ea5cc',1.6,1])
  assert.deepEqual(strokes[1].slice(0,3),[sender,7,.16])
  assert.deepEqual(strokes[2].slice(0,3),[sender,2.2,1])
  const [segment,space]=strokes[2][3]
  const length=await page.locator('.ehit[data-from="group-0"][data-to="group-1"]').evaluate(el=>(el as SVGPathElement).getTotalLength())
  assert.ok(Math.abs(segment-Math.min(30,length*.45))<.1&&Math.abs(space-segment-length)<.2)
  assert.ok(strokes[2][4]>strokes.at(-1)[4],'光段从发送方移向收件方')
  const idle=await page.evaluate(()=>(window as any).lines.length)
  await page.waitForTimeout(120)
  assert.equal(await page.evaluate(()=>(window as any).lines.length),idle)
  await page.emulateMedia({reducedMotion:'reduce'})
  await display(page,{seq:40})
  await page.waitForFunction(n=>(window as any).lines.length>n,idle)
  const reduced=await page.evaluate(n=>(window as any).lines.slice(n),idle)
  assert.ok(reduced.every(([style]:string[])=>style==='#8ea5cc'))
})

test('消息沿工作群间的直接连线到达指定群，连线数不变',async t=>{
  const page=await open(t)
  await page.locator('.vgc').evaluateAll(els=>els.forEach(el=>el.addEventListener('arrival',()=>el.setAttribute('data-arrived','yes'))))
  await display(page,{seq:33})
  await page.locator('[data-arrived]').waitFor()
  assert.deepEqual(await page.locator('[data-arrived]').evaluateAll(els=>els.map(e=>e.getAttribute('data-g'))),['group-1'])
  assert.equal(await page.locator('#edges .ehit').count(),6)
})

test('等额度只列停下的步骤和恢复时间，缩小后只留一行动态，放大时恢复成员',async t=>{
  const page=await open(t)
  await display(page,{quota:true,zoomed:'plan'})
  const waiting=page.locator('.vgc[data-g="group-1"]'),active=page.locator('.vgc[data-g="group-0"]')
  assert.match(await waiting.locator('.vwait').innerText(),/停在等待复核原件 · \d+:\d+ 恢复/)
  assert.equal(await waiting.locator('.vfull,.vbar,.vsummary').count(),0)
  const zoom=async(deltaY:number)=>{
    await page.locator('#stage').dispatchEvent('wheel',{ctrlKey:true,deltaY,clientX:540,clientY:300})
    await display(page,{seq:deltaY+600})
  }
  await zoom(180)
  assert(await active.locator('.vsummary').isVisible())
  assert(await active.locator('.vfull').isHidden())
  assert.equal(await active.evaluate(el=>el.getAnimations({subtree:true}).length),0)
  await zoom(-180)
  assert(await active.locator('.vsummary').isHidden())
  assert(await active.locator('.vfull').isVisible())
})

test('工作、等待各占一行，空闲收在底部，点击展开最近六步',async t=>{
  const page=await open(t)
  await display(page,{zoomed:'plan'})
  const card=page.locator('.nd[data-k="group-0"]')
  assert.equal(await card.locator('.vidle [data-role]').count(),15)
  assert.equal(await card.locator('.vmr.do').count(),1)
  const waiting=card.locator('.vmr.wait')
  await waiting.hover()
  assert.match(await page.locator('#hov').innerText(),/en-2\s*在等复核/)
  assert.equal(await waiting.locator('.vtl span:visible').count(),1)
  await waiting.click()
  assert.equal(await waiting.locator('.vtl span:visible').count(),6)
})

test('对话框正常展开和回弹收起时，画布每一帧都保持原位',async t=>{
  const page=await open(t)
  await display(page,{only:true,count:0})
  await page.emulateMedia({reducedMotion:'no-preference'})
  const result=await page.evaluate(async()=>{
    const talk=document.getElementById('talk')!,world=document.getElementById('world')!
    const initial=getComputedStyle(world).transform
    const closed=talk.offsetHeight
    let moving=0,drift=0
    for(const open of [true,false]){
      talk.classList.toggle('open',open)
      do{
        await new Promise(requestAnimationFrame)
        if(!open&&talk.offsetHeight!==closed)moving++
        if(getComputedStyle(world).transform!==initial)drift++
      }while(talk.getAnimations().length)
    }
    return {moving,drift}
  })
  assert.ok(result.moving>0,'应保留输入条原有的收起动效')
  assert.equal(result.drift,0,'对话开合期间不应带动画布')
})

test('展开对话时调整窗口再收起，画布重新占用可见区域',async t=>{
  const page=await open(t)
  await display(page,{chat:1})
  await page.locator('#talk').evaluate(el=>el.classList.add('open'))
  await page.setViewportSize({width:1280,height:800})
  await display(page,{})
  await page.locator('#talk').evaluate(el=>el.classList.remove('open'))
  await display(page,{})
  const width=(await page.locator('.nd.core').boundingBox())!.width
  assert.ok(width>340)
})

test('新显现的历史群不触发到达，跨行数字在同一条曲线的可见位置',async t=>{
  const page=await open(t)
  await display(page,{monitor:true,count:2,history:true})
  await page.evaluate(()=>{
    const labels:number[][]=[]
    const fill=CanvasRenderingContext2D.prototype.fillText
    const clear=CanvasRenderingContext2D.prototype.clearRect
    CanvasRenderingContext2D.prototype.clearRect=function(...args){
      if(!this.canvas.isConnected)labels.length=0
      clear.apply(this,args)
    }
    CanvasRenderingContext2D.prototype.fillText=function(text,x,y,...rest){
      if(text==='1')labels.push([x,y])
      fill.call(this,text,x,y,...rest)
    }
    ;(window as any).labels=labels
  })
  await display(page,{count:6})
  const info=await page.evaluate(()=>{
    const middle=document.querySelector('[data-k="group-2"]')!.getBoundingClientRect()
    const labels=(window as any).labels as number[][]
    return {labels:labels.length,points:labels,box:middle.toJSON(),under:labels.some(([x,y])=>x>middle.left&&x<middle.right&&y>middle.top&&y<middle.bottom),
      flash:getComputedStyle(document.querySelector('[data-k="group-4"]')!).getPropertyValue('--arrive')}
  })
  assert.ok(info.labels)
  assert.equal(info.flash,'')
  assert.equal(info.under,false,JSON.stringify(info))
})
