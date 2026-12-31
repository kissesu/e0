import { test, before, after, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { build } from 'esbuild'
import { chromium, type Browser, type Page } from 'playwright-core'

// 用团队关系图的实际节点和样式测量。构建物只在内存中，不覆盖运行中的应用。
let browser:Browser,css:string,script:string
before(async()=>{
  const dir=fileURLToPath(new URL('../src/renderer/',import.meta.url))
  const bundle=await build({write:false,bundle:true,outfile:'scene.js',jsx:'automatic',target:'es2023',external:['*.jpg'],
    define:{'process.env.NODE_ENV':'"production"'},stdin:{resolveDir:dir,loader:'tsx',contents:`
      import {createRoot} from 'react-dom/client'
      import {Observer} from './observation'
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
        const {count=2,zoomed,only=false,far=false,activity='正在运行 cargo test',seq=8,receivedBy='group-1',posts=0,to,defer=false,history=false}=options
        document.body.className='mon'
        const profile={name:'清禾',color:0}
        const goal=only?'e0-self':'plan'
        const goals=['e0-self',...only?[]:['plan']].map(id=>({id,name:id==='e0-self'?'改进 e0':'修复排期与多端交付核对 · 本周桌面工作区实际体验回访',status:'推进中',goal_rev:1,group_count:id===goal?count:0,released_count:id===goal?10:0,active_count:0}))
        const roster=(group_id,n)=>Array.from({length:n},(_,i)=>({id:group_id+'-en-'+(i+1),role:'en',name:'跨平台交付清单与完整性核对工程师',status:'active',group_id}))
        const groups=Array.from({length:count+10},(_,i)=>({id:'group-'+i,goal_id:goal,kind:'work',status:i<count?'active':'released',
          name:i<count?'核对群 '+i:'结束的群 '+i,mission:'核对各窗口的卡片间距和文字起点，保留复核结果',total:2,active:1,done:0,
          members:roster('group-'+i,i===0?17:4)}))
        const now=options.quiet?[]:['working','waiting'].map((state,i)=>({member_id:'group-0-en-'+(i+1),group_id:'group-0',goal_id:goal,state,
          action:i?'在等复核':activity,since:Date.now()-120000}))
        const links=[['group-0','group-1'],['core','group-0'],['group-1','core'],['group-0','group-7'],['group-0','group-4']].map(([source,target],i)=>
          ({source,target,count:history?1:3,at:i?8:seq,last_seq:i?8:seq,last_target:i?target:receivedBy,busy:i===0,blocked:false,latest:'交付清单已更新'}))
        const service={id:'problems',name:'问题收集群',kind:'service',goal_id:'',status:'active',members:[]}
        const network={goals:defer?[]:goals,groups:[{id:'core',kind:'core',status:'待命',name:'核心群',member_count:0,task_count:0,goal_id:''},
          ...[...groups,service].map(g=>({...g,member_count:g.members.length,task_count:g.total,status:g.status==='released'?'已释放':'协作中'}))],
          cursor:options.cursor,edges:options.edges??links,now,boards:posts?[{goal_id:goal,posts,pending:posts,claimed:0,result:0,verified:0}]:[],activities:[]}
        const emit=(...args)=>document.body.dataset.called=JSON.stringify(args)
        const observer={network,all:network,profile,go:emit,pick:emit,period:{label:'今天',to},location:{page:'network',far,zoom:zoomed}}
        root.render(<><Observer.Provider value={observer}><NetworkPage/></Observer.Provider>
          <aside id="card" style={{height:260}}/></>)
      }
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
  return page
}

const windows=[[1280,800],[1440,900],[1920,1080],[2560,1050],[3840,1080]]

test('五档窗口中团队目标框包住所有行，放大目标后仍无交叠',async t=>{
  const page=await open(t)
  for(const [width,height] of windows){
    await page.setViewportSize({width,height})
    for(const zoomed of [null,'plan']){
      await display(page,{count:6,zoomed})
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
      assert.deepEqual([sizes.top,sizes.left,sizes.bottomSpace],[54,20,20])
      assert.equal(sizes.width,width)
      assert.equal(sizes.columns,520)
      assert.ok(sizes.inside,JSON.stringify({width,zoomed}))
      assert.equal(sizes.expanded,!!zoomed)
      if(!zoomed)assert.equal(sizes.outside,0)
    }
  }
})

test('团队保留消息板和释放汇总卡，文字起点一致，副标题完整',async t=>{
  const page=await open(t)
  await display(page,{})
  const contents=await page.locator('.nd[data-k="board:plan"],.nd[data-k="more:plan"]').evaluateAll(els=>els.map(el=>{
    const title=el.querySelector('.tl b')!,label=el.querySelector('.st,.tl>svg[data-icon="right"]')!,sub=el.querySelector('small')!
    const tile=el.querySelector<HTMLElement>('.tile')!
    return {text:el.textContent,x:Math.round((title.getBoundingClientRect().left-el.getBoundingClientRect().left)*el.clientWidth/el.getBoundingClientRect().width),
      aligned:Math.abs(title.getBoundingClientRect().top-label.getBoundingClientRect().top)<2,
      full:sub.getBoundingClientRect().bottom<=el.getBoundingClientRect().bottom&&sub.scrollHeight<=sub.clientHeight,
      icon:tile.offsetWidth,h:el.clientHeight}
  }))
  assert.equal(contents.length,2)
  assert.match(contents[0].text!,/^消息板待接手 0/)
  assert.equal(await page.locator('.nd[data-k="board:plan"] small').innerText(),'0 个主帖 · 0 条回复与更正')
  assert.match(contents[1].text!,/^已释放的群 · 10 个查看交付与释放记录$/)
  for(const item of contents)assert.ok(item.aligned&&item.full&&item.x===68&&item.icon===40&&item.h>=72,JSON.stringify(item))
})

test('团队连线只汇总有效消息并支持鼠标和键盘',async t=>{
  const page=await open(t)
  const links=page.locator('#edges .ehit')
  await display(page,{})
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
  await display(page,{count:6})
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
  await display(page,{})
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

test('远景保持 WebGL 群聚合，在同一画线层呈现目标扇出',async t=>{
  const page=await open(t)
  await display(page,{far:true})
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
  await display(page,{far:true})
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
  await display(page,{far:true,cursor:100,edges:[latest,earlier]})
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
  await display(page,{far:true,cursor:100,edges:[]})
  const target=page.locator('.far-item[data-anchor="plan"]')
  const arrived=()=>target.evaluate(el=>getComputedStyle(el).getPropertyValue('--arrive'))
  assert.equal(await arrived(),'')
  await display(page,{cursor:100,edges:[edge]})
  assert.equal(await arrived(),'')
  await display(page,{cursor:101,edges:[{...edge,count:2,last_seq:101}]})
  assert.notEqual(await arrived(),'')
})

test('团队在矮抽屉中完整适配，放大目标后仍能点中工作群',async t=>{
  const page=await open(t)
  for(const height of [604,300]){
    await page.setViewportSize({width:1280,height})
    await display(page,{zoomed:null,posts:21})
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
  await display(page,{})
  await display(page,{seq:9,receivedBy:'group-0'})
  const arrived=await page.locator('.nd[data-k^="group-"]').evaluateAll(els=>
    els.filter(el=>getComputedStyle(el).getPropertyValue('--arrive')).map(el=>el.getAttribute('data-k')))
  assert.deepEqual(arrived,['group-0'])
  await display(page,{seq:66,to:Date.now(),receivedBy:'group-1'})
  assert.equal(await page.locator('[data-k="group-1"]').evaluate(el=>getComputedStyle(el).getPropertyValue('--arrive')),'')
})

test('打开抽屉后才读到的指定目标仍按放大布局居中',async t=>{
  const page=await open(t)
  await display(page,{zoomed:'plan',defer:true})
  await display(page,{defer:false})
  const target=(await page.locator('.fr[data-k="plan"]').boundingBox())!
  const card=(await page.locator('#card').boundingBox())!
  assert.ok(Math.abs(target.x+target.width/2-(30+card.x-18)/2)<2)
})

test('新显现的历史群不触发到达，跨行数字在同一条曲线的可见位置',async t=>{
  const page=await open(t)
  await display(page,{count:2,history:true})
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
