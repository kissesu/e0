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
        const now=options.quiet?[]:['working','waiting'].map((state,i)=>({member_id:'group-0-en-'+(i+1),group_id:'group-0',goal_id:goal,state,
          action:i?'在等复核':activity,since:Date.now()-120000}))
        const links=[['group-0','group-1'],['core','group-0'],['group-1','core'],['group-0','group-7'],['group-0','group-4']].map(([source,target],i)=>
          ({source,target,count:history?1:3,at:i?8:seq,last_seq:i?8:seq,last_target:i?target:receivedBy,busy:i===0,blocked:false,latest:'交付清单已更新'}))
        const service={id:'problems',name:'问题收集群',kind:'service',goal_id:'',status:'active',members:[]}
        const core={id:'core',kind:'core',goal_id:'',name:'核心群',status:'active',members:roster('core',4)}
        const cards=[core,...groups.slice(0,count),service].map(g=>({total:0,done:0,tools:0,tokens:0,usd:0,...g,
          quota:options.quota&&g.id==='group-1'?{step:'等待复核原件',resume_at:Date.now()+60000}:undefined,
          members:g.members.map(m=>({...m,activity:now.find(a=>a.member_id===m.id),steps:Array.from({length:6},(_,i)=>'核对材料 '+i)})),
          latest:g.id===receivedBy?{at:seq,seq,source:'group-0',target:receivedBy,sender:'en-1',text:'交付清单已更新 '+seq}:undefined}))
        const view={goals,tasks:[],decisions:options.decisions??[],members:[],model:{provider:'codex',effort:'high'},cursor:seq,
          collaboration:{groups:[...groups,service],cards,feed:options.feed??[],roster:groups.flatMap(g=>g.members),links,now}}
        const network={goals:defer?[]:goals,groups:[{id:'core',kind:'core',status:'待命',name:'核心群',member_count:0,task_count:0,goal_id:''},
          ...[...groups,service].map(g=>({...g,member_count:g.members.length,task_count:g.total,status:g.status==='released'?'已释放':'协作中'}))],
          cursor:options.cursor,edges:options.edges??links,now,boards:posts?[{goal_id:goal,posts,pending:posts,claimed:0,result:0,verified:0}]:[],activities:[]}
        const emit=(...args)=>document.body.dataset.called=JSON.stringify(args)
        const navigate=(...args)=>{
          emit(...args)
          const [page,goal_id,item]=args
          window.display({route:{page,goal_id,item}})
        }
        const store={view,profile,open:emit,pick:navigate,go:navigate,route:options.route??(selected?{page:'group',item:selected,goal_id:goal}:{page:'canvas'}),zoom:zoomed=>window.display({zoomed})}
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

test('五列去掉目标框，十个回收群合并，未指定目录和空工作区有直接入口',async t=>{
  const page=await open(t)
  assert.equal(await page.locator('.fr,.fl,.nd.past').count(),0)
  assert.equal(await page.locator('.nd[data-k^="group-"]').count(),2)
  assert.equal(await page.locator('.recycled').count(),1)
  assert.equal(await page.locator('.recycled-list button').count(),10)
  await page.locator('.recycled-list button').first().click()
  assert.deepEqual(JSON.parse((await page.getAttribute('body','data-called'))!),['group','plan','group-2'])
  assert.equal(await page.getByRole('button',{name:'新目标'}).count(),0)
  await display(page,{only:true,count:0})
  await page.getByRole('button',{name:'指定目录'}).click()
  assert.equal(await page.getAttribute('body','data-called'),'["grant","e0-self"]')
  assert.match(await page.locator('.prompt.preset').innerText(),/改进 e0 · 指定源码目录后开始/)
  await page.getByRole('button',{name:'新目标'}).click()
  assert.equal(await page.getAttribute('body','data-called'),'["establish"]')
})

const windows=[[1280,800],[1440,900],[1920,1080],[2560,1050],[3840,1080]]
function geometry(page:Page){
  return page.locator('.nd[data-anchor]').evaluateAll((els:HTMLElement[])=>els.map(el=>{
    const {x,y,width,height}=el.getBoundingClientRect()
    return [x,y,width,height]
  }))
}
async function separate(page:Page){
  const collisions=await page.locator('.nd,.tf:not([hidden],.open)').evaluateAll(els=>{
    const rects=els.map(el=>el.getBoundingClientRect())
    return rects.filter((a,i)=>rects.slice(i+1).some(b=>a.left<b.right&&a.right>b.left&&a.top<b.bottom&&a.bottom>b.top))
  })
  assert.deepEqual(collisions,[])
}
test('五档窗口十五个群自动分列，动态更新不移动本人和群，横竖间距 34，块间距 60',async t=>{
  const page=await open(t)
  for(const [width,height] of windows){
    await page.setViewportSize({width,height})
    await display(page,{count:15})
    const boxes=await geometry(page)
    assert.ok(boxes.every(([x,y,w,h])=>x>=0&&y>=59&&x+w<=width&&y+h<=height),JSON.stringify([width,boxes]))
    await separate(page)
    await display(page,{activity:'继续核对。'.repeat(99),seq:45})
    assert.deepEqual(await geometry(page),boxes)
  }
  const coords=await page.evaluate(()=>{
    const list=['.nd.me','.nd.core','.nd.service','[data-k="group-0"]','[data-k="group-1"]','.prompt.preset']
      .map(sel=>document.querySelector<HTMLElement>(sel)!)
    const [me,core,service,one,two,prompt]=list
    const cards=[...document.querySelectorAll<HTMLElement>('.nd[data-k^="group-"]')]
    const columns=[...new Set(cards.map(g=>g.offsetLeft))]
    const bottom=Math.max(...cards.map(g=>g.offsetTop+g.offsetHeight))
    const aligned=cards.slice(1).every((g,i)=>g.offsetLeft===cards[i].offsetLeft
      ?g.offsetTop===cards[i].offsetTop+cards[i].offsetHeight+34
      :g.offsetLeft===cards[i].offsetLeft+cards[i].offsetWidth+34&&g.offsetTop===one.offsetTop)
    return [me.offsetLeft,core.offsetLeft,service.offsetLeft,one.offsetLeft,two.offsetTop-one.offsetTop-one.offsetHeight,
      prompt.offsetTop-bottom,columns.length,aligned]
  })
  assert.deepEqual(coords,[40,230,1150,1150,34,60,4,true])
})

test('只列在做和等待的成员，核心群列全员，同一目标群之间有直连线',async t=>{
  const page=await open(t)
  const node=page.locator('.nd[data-k="group-0"]')
  assert.equal(await node.locator('.vcr').count(),2)
  assert.match(await node.innerText(),/在做[\s\S]*在等[\s\S]*15 人待命/)
  assert.equal(await page.locator('.nd.core .vcr').count(),4)
  assert.equal(await node.locator('.vmr,.vfull,.vtl,.vmsg').count(),0)
  assert.doesNotMatch(await page.locator('#world').innerText(),/工具 0|0 Token|\$0.00/)
  assert.equal(await page.locator('[data-wire="peer-group-1"]').count(),1)
  assert.equal(await page.locator('[data-wire^="core-"]').count(),3)
  await node.locator('.vcr').last().click()
  assert.deepEqual(JSON.parse((await page.getAttribute('body','data-called'))!),['member','plan','group-0-en-2'])
})

test('右卡和选中态不改变画布位置与倍率',async t=>{
  const page=await open(t)
  await display(page,{only:true,count:0})
  const before=await geometry(page)
  await page.locator('#card').evaluate(el=>el.style.height='75vh')
  await display(page,{selected:'problems'})
  assert.deepEqual(await geometry(page),before)
  await display(page,{selected:null})
  await page.locator('#card').evaluate(el=>el.style.display='none')
  await page.locator('.nd.service .vhd').click()
  assert.deepEqual(await geometry(page),before)
})

test('双击群卡将群和所在动态区一起聚焦，完整落在顶栏与输入条之间',async t=>{
  const page=await open(t)
  await page.setViewportSize({width:2560,height:1050})
  await page.locator('#card').evaluate(el=>el.style.display='none')
  for(const id of ['core','problems',...Array.from({length:15},(_,i)=>'group-'+i)]){
    await display(page,{zoomed:null,count:15})
    const group=page.locator('.nd[data-k="'+id+'"]')
    const prev=(await group.boundingBox())!.width
    await group.locator('.vhd .tile').dblclick()
    const check=await page.locator('[data-focus="'+id+'"]').evaluate(el=>{
      const box=el.getBoundingClientRect(),foot=document.querySelector('#talk .bar2')!.getBoundingClientRect()
      return [box.left,box.top-60,innerWidth-box.right,foot.top-box.bottom]
    })
    assert.ok(check.every(n=>n>=12),JSON.stringify({id,check}))
    assert.ok((await group.boundingBox())!.width>prev)
  }
})

test('五档窗口中团队目标框包住所有行，放大目标后仍无交叠',async t=>{
  const page=await open(t)
  for(const [width,height] of windows){
    await page.setViewportSize({width,height})
    for(const zoomed of [null,'plan']){
      await display(page,{monitor:true,count:6,zoomed})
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
  assert.match(contents[0].text!,/^消息板待接手 0/)
  assert.equal(await page.locator('.nd[data-k="board:plan"] small').innerText(),'0 个主帖 · 0 条回复与更正')
  assert.match(contents[1].text!,/^已释放的群 · 10 个查看交付与释放记录$/)
  for(const item of contents)assert.ok(item.aligned&&item.full&&item.x===68&&item.icon===40&&item.h>=72,JSON.stringify(item))
})

test('团队连线只汇总有效消息并支持鼠标和键盘',async t=>{
  const page=await open(t)
  const links=page.locator('#edges .ehit')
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

test('平移后建立新目标和读取回执都保留手动视角，不再定位目标框',async t=>{
  const page=await open(t)
  await display(page,{only:true,count:0})
  await page.locator('#stage').dispatchEvent('wheel',{deltaX:110,deltaY:100})
  const position=()=>page.locator('#world').evaluate(n=>n.style.transform)
  const moved=await position()
  await display(page,{create:true})
  const form=page.getByRole('dialog',{name:'新目标'})
  await form.getByLabel('想做成什么').fill('核对本周排期')
  await form.getByRole('button',{name:'建立目标'}).click()
  await form.waitFor({state:'hidden'})
  await display(page,{only:false,count:2})
  await display(page,{seq:56})
  assert.equal(await position(),moved)
  assert.equal(await page.locator('.fr').count(),0)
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

test('团队在矮抽屉中完整适配，放大目标后仍能点中工作群',async t=>{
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

function step(id:string,group_id:string,index=1){
  return {id,group_id,member_id:group_id+'-en-'+index,at:Date.now(),tone:'look',text:'检查 '+id}
}

test('动态按进行中优先和时间分块换列，溢出再显现、成员状态变化和原位展开都不推走群卡',async t=>{
  const page=await open(t)
  await page.setViewportSize({width:2560,height:1050})
  await page.locator('#card').evaluate(el=>el.style.display='none')
  const stamp=Date.now()
  const run={...step('command','group-0'),at:stamp-45000,tone:'run',command:'cargo test',output:'一\n二\n三\n四\n五\n六'}
  const done=Array.from({length:50},(_,i)=>({...step('done-'+i,'group-'+i%2),finished_at:stamp-i}))
  const core=done.map((s,i)=>({...s,...step('co-'+i,'core'),text:'核对材料。'.repeat(40)}))
  const service=done.map((s,i)=>({...s,...step('sv-'+i,'problems')}))
  const feed=[...done,...core,...service,run]
  await display(page,{feed})
  const before=await geometry(page)
  const active=page.locator('[data-step=command]')
  const read=()=>page.locator('.tf:not([hidden])').evaluateAll((items:HTMLElement[])=>items.map(n=>[n.dataset.step,n.offsetLeft,n.offsetTop]))
  const positions=await read()
  assert.ok(positions.length<feed.length)
  for(const [prefix,left,cols] of [['co-',600,2],['sv-',1500,3],['done-',1500,3]] as const){
    const list=positions.filter(([id])=>String(id).startsWith(prefix))
    assert.deepEqual([...new Set(list.map(p=>p[1]))],Array.from({length:cols},(_,i)=>left+i*236))
    assert.deepEqual(list.map(item=>item[0]),list.map((_,i)=>prefix+i))
  }
  assert.equal((await active.evaluate(n=>getComputedStyle(n).getPropertyValue('--lines'))),'4')
  assert.equal(await active.locator('pre').innerText(),'四\n五\n六')
  assert.equal(await page.locator('[data-step="co-0"]').evaluate(n=>getComputedStyle(n).getPropertyValue('--lines')),'7')
  await separate(page)
  await active.click()
  assert.equal(await active.locator('pre').innerText(),run.output)
  assert.deepEqual(await read(),positions)
  const pinned=await active.evaluate((n:HTMLElement)=>[n.offsetLeft,n.offsetTop])
  for(let i=0;i<4;i++){
    const next={...step('new-'+i,'group-0'),at:stamp+i,tone:'say',finished_at:stamp+10+i}
    await display(page,{feed:[next,...feed.slice(i)],quiet:!!(i%2)})
    assert.deepEqual(await geometry(page),before)
    assert.deepEqual(await active.evaluate((n:HTMLElement)=>[n.offsetLeft,n.offsetTop]),pinned)
    await separate(page)
  }
  await page.keyboard.press('Escape')
  await page.locator('.tf.open').waitFor({state:'detached'})
  await display(page,{feed:[...done,{...run,finished_at:stamp+50,output:'核对通过',result:'已完成'}]})
  assert.equal(await active.count(),1)
  assert.match(await active.locator('time').innerText(),/^已完成 · \d\d:\d\d$/)
  assert.equal(await active.locator('pre').innerText(),'核对通过')
  await separate(page)
})

test('每根线单段直连，命中区 12，动态从成员行出发，离开成员退到群卡，五种点击按链联动',async t=>{
  const page=await open(t)
  const feed=[{...step('dispatch','core'),target:'group-0'},step('check','group-0'),step('wait','group-0',2),
    {...step('send','group-1'),target:'group-0'},step('other','group-1')]
  await display(page,{feed})
  await page.locator('#card').evaluate(el=>el.style.display='none')
  const path=page.locator('.flow-wires path[data-path]')
  const wires=page.locator('.flow-wires .ehit')
  assert.equal(await path.count(),12)
  assert.equal(await wires.count(),12)
  assert.ok(await path.evaluateAll(els=>els.every(el=>/^M[-.\d ]+C[-.\d ]+$/.test(el.getAttribute('d')!))))
  assert.ok(await wires.evaluateAll(els=>els.every(el=>getComputedStyle(el).strokeWidth==='12px')))
  const start=(id:string)=>page.locator('[data-path="from-'+id+'"]').evaluate(el=>(el as SVGPathElement).getPointAtLength(0).y)
  const row=page.locator('[data-member=group-0-en-1]')
  assert.equal(await start('check'),await row.evaluate((n:HTMLElement)=>n.closest<HTMLElement>('.nd')!.offsetTop+n.offsetTop+n.offsetHeight/2))
  assert.equal(await start('other'),await page.locator('.nd[data-k="group-1"]').evaluate((n:HTMLElement)=>n.offsetTop+22))
  const lit=()=>page.locator('.tf.lit').evaluateAll((els:HTMLElement[])=>els.map(n=>n.dataset.step).sort())
  const groups=()=>page.locator('.nd.rel[data-k]').evaluateAll((els:HTMLElement[])=>els.map(n=>n.dataset.k).sort())
  const node=page.locator('.nd[data-k="group-0"] .vhd .tile')
  await node.click()
  assert.deepEqual(await lit(),['check','dispatch','send','wait'])
  assert.deepEqual(await groups(),['core','group-0','group-1','me'])
  await node.click()
  assert.equal(await page.locator('#world.focus').count(),0)
  await row.click()
  assert.deepEqual(await lit(),['check'])
  assert.deepEqual(await groups(),['core','group-0','me'])
  await page.locator('.nd.core .vhd').click()
  assert.deepEqual(await lit(),['dispatch'])
  assert.deepEqual(await groups(),['core','group-0','group-1','me','problems'])
  await page.locator('[data-step="dispatch"]').click()
  assert.deepEqual(await lit(),['dispatch'])
  assert.deepEqual(await groups(),['core','group-0','me'])
  assert.equal(await page.locator('[data-member=core-en-1].lit').count(),1)
  assert.equal(await page.locator('path.lit[data-path="to-dispatch"]').count(),1)
  await page.locator('.tf.open').click()
  assert.equal(await page.locator('.tf.open').count(),0)
  const link=page.locator('[data-wire=core-group-0]')
  await link.press('Enter')
  assert.deepEqual(await lit(),['check','dispatch','send','wait'])
  await link.press('Enter')
  assert.equal(await page.locator('#world.focus').count(),0)
  await page.locator('[data-wire="from-check"]').dispatchEvent('click')
  assert.deepEqual(await lit(),['check'])
  await page.mouse.click(12,125)
  assert.equal(await page.locator('#world.focus').count(),0)
})

test('待决定优先、去回答跳转实时，已完成保留二十秒，展开时保留原卡',async t=>{
  const page=await open(t)
  const now=Date.now(),message={...step('old','core'),finished_at:now-18400}
  await display(page,{feed:[message,step('live','core')],decisions:[{id:'ask',status:'待人类决定',kind:'question',member_id:'core-en-2',created_at:now-85000,title:'使用哪一份材料？'}]})
  assert.deepEqual(await page.locator('.tf').evaluateAll((els:HTMLElement[])=>els.map(e=>e.dataset.step)),['ask','live','old'])
  await page.locator('.answer').click()
  assert.equal(await page.getAttribute('body','data-called'),'["now","","pending"]')
  const item=page.locator('[data-step="old"]')
  await item.click()
  await page.waitForTimeout(2350)
  assert.equal(await item.getAttribute('aria-expanded'),'true')
  await page.keyboard.press('Escape')
  await item.waitFor({state:'detached'})
  assert.equal(await page.locator('.tf.running:visible').count(),2)
  await display(page,{feed:[{...step('fading','core'),finished_at:Date.now()-19400}]})
  await page.locator('[data-step="fading"]').waitFor({state:'visible'})
  await page.locator('[data-step="fading"]').waitFor({state:'detached'})
})

test('静止时没有光点，新消息闪过两段原线，减少动态效果时没有亮点',async t=>{
  const page=await open(t)
  await display(page,{count:15})
  assert.equal(await page.locator('.ehit[data-from="core"][data-to^="group-"]').count(),15)
  await page.emulateMedia({reducedMotion:'no-preference'})
  const packets=page.locator('.flow-wires .packet')
  assert.equal(await packets.count(),0)
  await page.evaluate(()=>(window as any).deliver({kind:'message.received'}))
  await packets.first().waitFor({state:'attached'})
  await packets.evaluateAll(els=>els.forEach(el=>el.getAnimations().forEach(a=>a.finish())))
  await packets.first().waitFor({state:'detached'})
  const message={...step('msg','group-0'),target:'group-1',tone:'say'}
  await display(page,{feed:[message]})
  for(const id of ['from-msg','to-msg']){
    const d=await page.locator('[data-path="'+id+'"]').getAttribute('d')
    await page.locator('.packet[d="'+d+'"]').first().waitFor({state:'attached'})
    await packets.evaluateAll(els=>els.forEach(el=>el.getAnimations().forEach(a=>a.finish())))
  }
  await packets.first().waitFor({state:'detached'})
  await page.emulateMedia({reducedMotion:'reduce'})
  await display(page,{feed:[message,step('new','core')]})
  assert.equal(await packets.count(),0)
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
  const size=await page.locator('#world').evaluate((el:HTMLElement)=>{
    const bar=document.querySelector('#talk .bar2')!.getBoundingClientRect()
    const freeHeight=Math.min(innerHeight-18,bar.top-16)-60
    return [el.getBoundingClientRect().width,Math.min(innerWidth-48,freeHeight*el.offsetWidth/el.offsetHeight)]
  })
  assert.ok(Math.abs(size[0]-size[1])<1,JSON.stringify(size))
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
