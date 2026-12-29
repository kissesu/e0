import { checkButtons } from './buttons'
// 只对隔离应用做取景与结构测量。参数指向由当前提交或历史归档构建的真实客户端。
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { join,resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { mkdir,writeFile,readFile,copyFile } from 'node:fs/promises'
import { setTimeout as delay } from 'node:timers/promises'
import type { Page } from 'playwright-core'
import { desktop,button,begin,observerPage } from './desktop'
import { workspace,drawer,crossing } from './feedback-actions'
import { live } from './feedback-live'
import { look } from './feedback-look'
import { goals } from './feedback-goals'
import { recheck,slowWarmup,structuredGoals } from './feedback-recheck'
import { accountScreens,sample } from './account-screen'

const dir=resolve(process.env.E0_SCREENS||'')
assert(dir.startsWith('/private/tmp/')||dir.startsWith('/tmp/'))
const accountTest=process.env.E0_ACCOUNT_SCREEN==='1'
const fixture=process.env.E0_HISTORY_FIXTURE
const part=process.env.E0_PART
const before=process.env.E0_SCREEN_BEFORE==='1'
const sizes=[[1280,800],[1600,1000],[1920,1080]]
// 观察 show 后的首帧、合成帧和时间，不改页面内容或真实数据到达顺序。
function observe(folder:string,w:number,h:number) {
  return `
  const electron=require('electron')
  const {app,BrowserWindow}=electron
  // macOS 默认会将大于当前显示器工作区的窗口硬截小。只改变测试窗口的尺寸选项。
  const sized=Object.create(electron)
  Object.defineProperty(sized,'BrowserWindow',{value:new Proxy(BrowserWindow,{
    construct(target,[options]){return new target({...options,width:${w},height:${h},enableLargerThanScreen:true})}
  })})
  const Module=require('node:module')
  const load=Module._load
  Module._load=function(name,owner,...rest) {
    if (name==='electron' && owner.filename===__dirname+'/main.cjs')return sized
    return load.call(this,name,owner,...rest)
  }
  const fs=require('node:fs')
  app.once('browser-window-created',(_,win)=>{
    win.setContentSize(${w},${h})
    const wc=win.webContents,folder=${JSON.stringify(folder)}
    win.once('show',()=>{
      let frames=[],index=0
      const start=performance.now()
      const save=async()=>{
        const at=Math.round(performance.now()-start)
        const image=await wc.capturePage()
        if(image.isEmpty()){setTimeout(save,16);return}
        const path='frame-'+String(++index).padStart(3,'0')+'.jpg'
        const info=await wc.executeJavaScript("({frame:!!document.getElementById('frame'),stage:!!document.getElementById('stage'),card:!!document.getElementById('card'),talk:!!document.getElementById('talk'),loading:!!document.querySelector('.starting'),skeleton:!!document.querySelector('.skeleton')})")
        const png=image.resize({width:${w},height:${h},quality:'good'}).toJPEG(85)
        fs.writeFileSync(folder+'/'+path,png)
        frames.push({at,path,...info})
        if(at<1250)setTimeout(save,Math.max(0,33-(performance.now()-start-at)))
        else fs.writeFileSync(folder+'/frames.json',JSON.stringify(frames))
      }
      void save()
    })
  })`
}
for(const rich of [true,false])for(const [w,h] of sizes){
  const id=(rich?'history':'empty')+'-'+w
  if(process.env.E0_PICK&&!new RegExp(process.env.E0_PICK).test(id))continue
  test('本机隔离复验 '+id,{timeout:150000},async t=>{
    const folder=join(dir,id)
    const startup=join(folder,'startup')
    await mkdir(startup,{recursive:true})
    const suite=await desktop(t,part==='recheck'||part==='structured'?fileURLToPath(new URL('./fixtures/recheck.cjs',import.meta.url)):part==='goals'?'workspace.cjs':part==='live'?'live-group.cjs':'observer.cjs',async scratch=>{
      if(accountTest)await writeFile(join(scratch,'fixture.jsonl.catalog'),JSON.stringify(sample))
      if(!rich&&part!=='cross')return
      const key=crypto.randomUUID()
      await writeFile(join(scratch,'.history'),key,{mode:0o600})
      const env={...process.env,E0_HISTORY_DIR:scratch,E0_HISTORY_KEY:key,E0_HISTORY_CASE:part==='cross'?(rich?'cross':'cross-empty'):''}
      if(fixture)execFileSync(fixture,['workspace_history','--ignored','--exact'],{env,stdio:'inherit'})
      else execFileSync('cargo',['test','--offline','--locked','--test','feedback','workspace_history','--','--ignored','--exact'],{cwd:'../e0d',env,stdio:'inherit'})
    })
    if(!accountTest)await begin(suite.page,'清禾')
    else if(!before)await delay(2200)
    await delay(300)
    if(part==='recheck')await slowWarmup(suite.transcript)
    let {app,page:p}=await suite.restart(observe(startup,w,h))
    if(accountTest)return accountScreens(p,suite.transcript,folder,before)
    const report:Record<string,unknown>={}
    p.on('console',m=>{if(m.type()==='error')console.log('页面诊断',m.text().slice(0,120))})
    const shot=async(name:string,page:Page=p,hover=false)=>{
      if(!hover)await page.mouse.move(4,120)
      await delay(420)
      await page.evaluate(()=>document.fonts.ready.then(()=>undefined))
      const facts=await page.evaluate(()=>{
        // 旧客户端只有 SVG 曲线。将端点变换到屏幕坐标，逐个对照实际相接的卡片边界。
        const nodes=[...document.querySelectorAll<HTMLElement>('#nodes .nd[data-k]')]
        const edges=[...document.querySelectorAll<SVGPathElement>('#edges .ehit')].map(line=>{
          const [from,to]=[0,line.getTotalLength()].map(offset=>{
            const point=line.getPointAtLength(offset).matrixTransform(line.getScreenCTM()!)
            const closest=nodes.map(node=>{
              const r=node.getBoundingClientRect()
              const distance=Math.hypot(Math.max(0,r.left-point.x,point.x-r.right),Math.max(0,r.top-point.y,point.y-r.bottom))
              return {key:node.dataset.k,distance,past:node.classList.contains('past')}
            }).sort((a,b)=>a.distance-b.distance)[0]
            return {...closest,x:point.x,y:point.y}
          })
          return {from,to,source:line.dataset.from,target:line.dataset.to,label:line.getAttribute('aria-label')}
        })
        return {size:[innerWidth,innerHeight],edges,elements:[...document.querySelectorAll('#brand,#cmd,#tr,#stage,.nd,.fl,.fr,#talk,#card,#sheet,#palette,#usage,#drawer')].map(el=>[el.id||el.className,el.getAttribute('data-k'),...['x','y','width','height'].map(k=>Math.round(el.getBoundingClientRect()[k as 'x']))]),
          cards:[...document.querySelectorAll<HTMLElement>('#card .in')].map(el=>[el.clientHeight,el.scrollHeight]),
          alerts:[...document.querySelectorAll('[role=alert]')].map(el=>el.textContent?.slice(0,100))}
      })
      await checkButtons(page,name)
      const path=join(folder,name+'.jpg')
      const drawer=!before&&await p.locator('#drawer[data-open=true]').count()>0
      if(drawer&&page!==p)assert.equal(facts.size[0],w)
      else assert.deepEqual(facts.size,[w,h])
      report[name]=facts
      // Chromium 截图时会按系统光标重新发送 mousemove。悬停也取原生合成图，以免提示先被收起。
      if(hover||drawer&&(page===p||await page.locator('.monitor-app').count())){
        // WebContentsView 不包含在 page.screenshot 中。只取隔离主窗口，保留原生合成的全部图层。
        const media=await (await app.browserWindow(p)).evaluate(win=>win.getMediaSourceId())
        const windowId=media.match(/^window:(\d+):/)?.[1]
        assert(windowId&&Number(windowId)>0)
        const native=join(folder,name+'-window.png')
        execFileSync('/usr/sbin/screencapture',['-x','-o','-l',windowId,native])
        const png=await readFile(native)
        assert.equal(png.readUInt32BE(16)*h,png.readUInt32BE(20)*w)
        execFileSync('/usr/bin/sips',['-s','format','jpeg','-s','formatOptions','92','--resampleHeightWidth',String(h),String(w),native,'--out',path])
      }else await page.screenshot({path,quality:90,scale:'css',animations:'disabled'})
      await writeFile(join(folder,'checks.json'),JSON.stringify(report))
      console.log(id,name)
    }
    try {
      await p.locator('#stage .nd.core').waitFor()
      await p.locator('#talkTile').waitFor()
      // 等待冷启动采样结束，避免较快的导航把打开目标的过渡混进启动序列。
      for(let n=0;n<100;n++){
        if(await readFile(join(startup,'frames.json'),'utf8').then(()=>true,()=>false))break
        await delay(30)
      }
      console.log('窗口实测',await app.evaluate(({screen,BrowserWindow})=>[screen.getAllDisplays().map(s=>s.workAreaSize),BrowserWindow.getAllWindows()[0].getContentSize()]))
      assert.deepEqual(await p.evaluate(()=>[innerWidth,innerHeight]),[w,h])
      const stats=await p.evaluate(async()=>{
        const v=await window.e0.read({goal_id:''})
        return {goals:v.goals.length,groups:v.collaboration?.groups.filter(g=>g.status==='released').length,more:v.has_more,messages:v.messages.length}
      })
      console.log('工作区数据',stats)
      assert.equal(stats.groups,rich?10:0)
      assert.equal(stats.more,rich)
      report.snapshot=stats
      if(part==='cross'){
        await crossing({app,p,w,h,rich,report,shot},before)
      }else if(before){
        await shot('canvas')
        await p.locator('#talkTile').click()
        await shot('conversation')
        await p.locator('#fold').click()
        await p.locator('.nd.core .vhd').click()
        await shot('core')
        await p.locator('.nd.me').click()
        await shot('personal')
        if(before) {
          await button(p,'设计规范').click()
          await shot('spec')
          await p.keyboard.press('Escape')
          await p.locator('dialog[open]').waitFor({state:'hidden'})
        }
        await button(p,'全部目标').first().click()
        await shot('goals')
        if(before) {
          await button(p,'开始一件事').click()
          await shot('create')
          await p.keyboard.press('Escape')
        }
        await p.locator('#cmd').click()
        await shot('search')
        await p.locator('#pq').fill('修复')
        await shot('results')
        await p.keyboard.press('Escape')
        await p.locator('#meter').click()
        await p.locator('#usage').waitFor()
        await shot('usage')
        await p.keyboard.press('Escape')
        await p.locator('.fl[data-k="e0-self"]').click()
        await shot('improve')
        if(rich) {
          await p.locator('.fl[data-k="plan"]').dblclick()
          await shot('zoom')
          await p.locator('.nd[data-k="unit-0"] .vhd').click()
          await shot('group')
          await button(p.locator('#brand'),'全部目标').click()
        }
        if(before){
          const opening=app.waitForEvent('window')
          await p.evaluate(()=>window.e0.openMonitor({}))
          const monitor=await opening
          const size=async(v:Page)=>{
            await (await app.browserWindow(v)).evaluate((win,[w,h])=>win.setContentSize(w,h),[w,h])
            v.setDefaultTimeout(7500)
          }
          await size(monitor)
          await monitor.locator('.monitor-app .nd.core').waitFor()
          await shot('network',monitor)
          await monitor.locator('#meter').click()
          await shot('resources',monitor)
          await monitor.keyboard.press('Escape')
          const study=app.waitForEvent('window')
          await p.evaluate(()=>window.e0.openResearch({}))
          const res=await study
          await size(res)
          await res.locator('.app.research').waitFor()
          await shot('research',res)
          report.windows=app.windows().length
        }
      }else{
        const context={app,p,w,h,rich,report,shot}
        if(part==='recheck')await recheck(context,suite.service,suite.transcript)
        if(part==='structured')await structuredGoals(context,suite.transcript)
        if(part==='live')await live(context,suite.transcript)
        if(part==='goals')await goals(context)
        if(part==='look')await look(context,suite.root,async()=>{
          const dest=join(folder,'look-startup')
          await mkdir(dest,{recursive:true})
          const next=await suite.restart(observe(dest,w,h))
          app=next.app
          p=next.page
          return p
        })
        if(!part||part==='work')await workspace(context)
        if(!part||part==='drawer')await drawer(context)
      }
      const frames=JSON.parse(await readFile(join(startup,'frames.json'),'utf8'))
      assert(frames.length>=2)
      if(!before)assert.deepEqual(frames.filter((f:{stage:boolean;card:boolean;talk:boolean;loading:boolean})=>!f.stage||f.card||!f.talk||f.loading),[])
      await copyFile(join(startup,frames[0].path),join(folder,'first.jpg'))
      report.frames=frames.length
      await writeFile(join(folder,'checks.json'),JSON.stringify(report,null,2))
    }catch(e){
      console.log('出错界面',(await p.locator('body').innerText()).slice(0,480))
      await p.screenshot({path:join(folder,'failure.jpg'),scale:'css'})
      throw e
    }
  })
}
