import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { join,resolve } from 'node:path'
import { readFile,stat,writeFile } from 'node:fs/promises'
import { setTimeout as delay } from 'node:timers/promises'
import type { Page } from 'playwright-core'
import { button,observerPage } from './desktop'
import { checkTone } from './buttons'
import type { Context } from './feedback-actions'

const variables=(target:Page)=>target.evaluate(()=>['--bg-color','--bg-image','--bg-blur','--panel-color','--panel-alpha','--panel-blur']
  .map(k=>getComputedStyle(document.documentElement).getPropertyValue(k).trim().slice(0,34)))
async function surface(target:Page,selector:string){
  const el=target.locator(selector).first()
  await el.waitFor()
  return el.evaluate(e=>{
    const s=getComputedStyle(e)
    return [s.backgroundColor,s.backdropFilter]
  })
}
export async function look({p,app,report,shot}:Context,root:string,relaunch:()=>Promise<Page>){
  const profile=join(root,'appearance','profile.json')
  const initial=await variables(p)
  assert.match(initial[1],/ice-lake\.jpg/)
  await p.locator('.home .me .face').click()
  const prefs=p.locator('#appearance')
  await prefs.scrollIntoViewIfNeeded()
  await shot('look')
  await p.evaluate(()=>window.e0.openResearch({}))
  const study=await observerPage(app,'research')
  await button(p,'收起研究').click()
  await p.locator('#drawer').waitFor({state:'hidden'})
  await button(p,'打开团队').click()
  await p.locator('#drawer[data-open=true]').waitFor()
  const monitor=await observerPage(app)
  await button(p,'收起团队').click()
  await p.locator('#drawer').waitFor({state:'hidden'})
  const targets=[p,study,monitor]
  const changes:string[][]=[]
  async function same(index:number,value:string){
    await Promise.all(targets.map(t=>t.waitForFunction(([i,expected])=>{
      const key=['--bg-color','--bg-image','--bg-blur','--panel-color','--panel-alpha','--panel-blur'][Number(i)]
      return getComputedStyle(document.documentElement).getPropertyValue(key).trim()===expected
    },[index,value],{timeout:2400})))
    changes.push(await variables(p))
  }
  await button(prefs,'不使用图片').click()
  await same(1,'none')
  await prefs.getByLabel('背景色',{exact:true}).fill('#b1d1e2')
  await same(0,'#b1d1e2')
  for(const [i,color] of ['#ffffff','#f2f6ff','#edf9fa','#f4f1ff','#fff1f2','#fff7e8'].entries()){
    await button(prefs,'弹层配色 '+(i+1)).click()
    await same(3,color)
  }
  await prefs.getByLabel('自定义弹层背景色').fill('#ecf7f4')
  await same(3,'#ecf7f4')
  for(const [label,index,values] of [['背景模糊',2,[0,40,16]],['弹层模糊',5,[0,40,18]],['弹层不透明度',4,[55,100,87]]] as const){
    const slider=prefs.getByLabel(label,{exact:true})
    assert.equal(await slider.getAttribute('min'),String(values[0]))
    assert.equal(await slider.getAttribute('max'),String(values[1]))
    for(const value of values){
      await slider.fill(String(value))
      await same(index,index===4?String(value/100):value+'px')
    }
  }
  await shot('look-color')
  report.adjustments=changes
  const samples:Record<string,string[]>={}
  samples.sidebar=await surface(p,'#card')
  await p.locator('#talkTile').click()
  samples.chat=await surface(p,'#talk.open')
  await shot('look-talk')
  await p.locator('#fold').click()
  await p.locator('#cmd').click()
  samples.search=await surface(p,'#palette')
  await shot('look-search')
  await p.keyboard.press('Escape')
  await button(p.locator('#brand'),'新目标').click()
  samples.sheet=await surface(p,'.sbox')
  await shot('look-sheet')
  await button(p.getByRole('dialog',{name:'新目标'}),'取消').click()
  await button(p,'打开团队').click()
  await p.locator('#drawer[data-open=true]').waitFor()
  samples.drawer=await surface(p,'#drawer')
  samples.observer=await surface(monitor,'#card')
  await shot('look-drawer',monitor)
  await button(p,'收起团队').click()
  await p.locator('#drawer').waitFor({state:'hidden'})
  await p.evaluate(()=>window.e0.openResearch({}))
  await p.locator('#drawer[aria-label=研究][data-open=true]').waitFor()
  samples.research=await surface(study,'.rpanel:visible,.rcard:visible')
  await shot('look-research',study)
  await button(p,'收起研究').click()
  await p.locator('#drawer').waitFor({state:'hidden'})
  report.surfaces=samples
  assert.match(samples.sidebar[1],/blur\(18px\)/)
  assert.match(samples.sidebar[0],/0\.87/)
  for(const [key,pair] of Object.entries(samples))assert.deepEqual(pair,samples.sidebar,key)


  // 用项目自带的图像做格式夹具。系统选择器只返回指定路径，复制、转码、存储与重载都走应用自身逻辑。
  const lake=resolve('src/renderer/ice-lake.jpg')
  const heic=join(root,'外观样本.heic')
  execFileSync('/usr/bin/sips',['-s','format','heic',lake,'--out',heic])
  const choose=async(file:string)=>{
    await app.evaluate(({dialog},file)=>{dialog.showOpenDialog=async()=>({canceled:false,filePaths:[file]})},file)
    await button(prefs,'选择图片…').click()
  }
  const oversized=join(root,'超限.jpg')
  await writeFile(oversized,Buffer.alloc(20*1024*1024+1))
  await choose(oversized)
  await p.locator('#toast').filter({hasText:'20 MB'}).waitFor()
  const close=button(p,'关闭提示')
  await checkTone(close,'glass',24)
  await close.click()
  await same(1,'none')
  const webp=join(root,'外观样本.webp')
  const encoded=await p.evaluate(()=>document.createElement('canvas').toDataURL('image/webp').split(',')[1])
  await writeFile(webp,Buffer.from(encoded,'base64'))
  const results=[]
  for(const [ext,file] of [['png',resolve('../assets/metr-agent-ensemble.png')],['webp',webp],['jpg',lake],['heic',heic]]){
    await choose(file)
    await prefs.getByText('自选图片',{exact:true}).waitFor()
    await Promise.all(targets.map(t=>t.waitForFunction(()=>document.documentElement.dataset.picture==='custom')))
    const saved=await readFile(profile,'utf8')
    const bytes=await readFile(join(root,'appearance',JSON.parse(saved).file))
    assert(!saved.includes(file)&&!saved.includes(root))
    if(ext==='heic')assert.equal(bytes.subarray(0,3).toString('hex'),'ffd8ff')
    if(ext==='png'||ext==='jpg')assert.deepEqual(bytes,await readFile(file))
    results.push({ext,size:(await stat(file)).size,savedSize:bytes.length,format:JSON.parse(saved).file.split('.').pop()})
    if(ext!=='heic'){
      await button(prefs,'恢复冰湖').click()
      await same(1,initial[1])
    }
  }
  report.formats=results
  await checkTone(button(prefs,'恢复冰湖'),'normal',32)
  await shot('look-image')
  const before=await variables(p)
  assert.match(before[1],/blob:/)
  assert.equal(await p.locator('#backdrop').evaluate(el=>getComputedStyle(el).backgroundImage),
    await prefs.locator('.look-preview').evaluate(el=>getComputedStyle(el).backgroundImage))
  assert.equal(await p.locator('#backdrop').evaluate(el=>getComputedStyle(el).filter),'blur(16px)')
  assert.match(await p.locator('#backdrop').evaluate(el=>getComputedStyle(el).transform),/^matrix\(1\.06, 0, 0, 1\.06,/)
  const next=await relaunch()
  await next.locator('.home .me .face').click()
  await next.locator('#appearance').getByText('自选图片',{exact:true}).waitFor()
  await next.waitForFunction(()=>document.documentElement.dataset.picture==='custom')
  const restarted=await variables(next)
  report.restarted=restarted
  assert.match(restarted[1],/blob:/)
  assert.deepEqual(restarted.slice(2),before.slice(2))
  assert.equal(restarted[0],before[0])
  await next.locator('#appearance').scrollIntoViewIfNeeded()
  await shot('look-restart',next)
  await button(next.locator('#appearance'),'恢复默认').click()
  await delay(260)
  assert.equal(await next.evaluate(()=>document.documentElement.dataset.picture),'custom')
  assert.deepEqual(await variables(next),[...restarted.slice(0,2),...initial.slice(2)])
  await shot('look-reset',next)
}
