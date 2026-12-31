import { checkButtons } from './buttons'
import assert from 'node:assert/strict'
import { join,resolve } from 'node:path'
import { mkdir,writeFile } from 'node:fs/promises'
import { execFileSync } from 'node:child_process'
import type { ElectronApplication,Page } from 'playwright-core'
import { observerPage } from './desktop'

const folder=resolve(process.env.E0_SCREENS||'')
assert(folder.startsWith('/private/tmp/')||folder.startsWith('/tmp/'),'请指定独立的临时截图目录')
const width=Number(process.env.E0_WIDTH)||1600
const height=new Map([[1280,800],[1440,900],[1600,1000],[1920,1080],[2560,1050],[3840,1080]]).get(width)??1000

export async function capture(app:ElectronApplication,page:Page){
  const info:Record<string,unknown>={}
  let drawer:Page|undefined
  await mkdir(folder,{recursive:true})
  const prepare=async (p:Page)=>{
    await (await app.browserWindow(p)).evaluate((w,[x,y])=>{w.setContentSize(x,y)},[width,height])
    await p.setViewportSize({width,height})
    await p.emulateMedia({reducedMotion:'reduce'})
    p.setDefaultTimeout(7000)
  }
  const opening=async(mode:'monitor'|'research'='monitor')=>{
    await page.locator('#drawer[data-open=true]').waitFor()
    const p=await observerPage(app,mode)
    assert(await p.evaluate(key=>!!window[key]&&!window.e0,mode))
    assert.equal(await (await app.browserWindow(page)).evaluate(w=>w.contentView.children.filter((v:Electron.View)=>v.getVisible()).length),1)
    // macOS 在小屏会截短原生窗口。两层沿用同一 CSS 像素比例，按把手下沿确定子视图的取景范围。
    await p.setViewportSize({width,height:height-await drawerTop()})
    await p.emulateMedia({reducedMotion:'reduce'})
    drawer=p
    return p
  }
  async function drawerTop(){
    const zoom=await (await app.browserWindow(page)).evaluate(win=>win.webContents.getZoomFactor())
    return page.locator('#drawer[data-open=true] #drawer-grip').evaluate((el,k)=>Math.round(el.getBoundingClientRect().bottom*k),zoom)
  }
  async function shot(id:string,p=page){
    await p.evaluate(async()=>{await document.fonts.ready;await new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))})
    await checkButtons(p,id)
    if(p===drawer)await checkButtons(page,id+' 的工作区')
    const masked=p.locator('.codes b, input[type="password"]')
    const stats=await p.evaluate(()=>{
      const widgets=[...document.querySelectorAll('#frame,#stage,.flow-panel,#world,.nd,.fl,#card,#talk,#sheet,.sbox,.pop,#palette,#drawer,#drawer-grip,#drawer-tabs,#tr,#cmd,#brand,#state,.rw,#panel,.ch,.sec,.pop,#mfoot,#farl,#far,.far-item,.post,.kan,.facts,.cg')]
      // 只记录布局数据，避免将附件、对话或恢复码写进测量文件。
      const clipped=[...document.querySelectorAll<HTMLElement>('body *:not(svg *)')].flatMap(el=>{
        if(!el.offsetWidth||el.scrollWidth<=el.clientWidth+2||!el.clientWidth)return []
        const css=getComputedStyle(el)
        if(!['clip','hidden'].includes(css.overflowX)||el.matches('input,textarea,svg,video,img'))return []
        const label=[el.parentElement||document.body,el].map(n=>n.localName+(n.id?'#'+n.id:n.className&&typeof n.className==='string'?'.'+n.className.replaceAll(' ','.'):'')).join('>')
        const rect=el.getBoundingClientRect()
        return [[label,Math.round(rect.x),Math.round(rect.y),el.clientWidth,el.scrollWidth]]
      })
      const cards=[...document.querySelectorAll('#nodes .nd,#nodes .fl')].map(el=>el.getBoundingClientRect())
      const overlap=cards.flatMap((a,i)=>cards.slice(i+1).flatMap((b,j)=>
        Math.min(a.right,b.right)-Math.max(a.left,b.left)>1&&Math.min(a.bottom,b.bottom)-Math.max(a.top,b.top)>1?[[i,i+j+1]]:[]))
      const top=[...document.querySelectorAll(document.querySelector('#tr #cmd')?'#brand,#tr>button':'#brand,#cmd,#tr')]
        .map(el=>el.getBoundingClientRect()).filter(r=>r.width).sort((a,b)=>a.left-b.left)
      const gaps=top.slice(1).map((r,i)=>Math.round(r!.left-top[i]!.right))
      return {size:[innerWidth,innerHeight],overlap,clipped,gaps,widgets:widgets.map(el=>[(el as HTMLElement).id||el.className,...['x','y','width','height'].map(k=>Math.round(el.getBoundingClientRect()[k as keyof DOMRect] as number))]),
        invalid:[...document.querySelectorAll('h1,h2,h3,button,.quote,.hint,.chip,.kd')].flatMap(e=>{
          const match=e.textContent?.match(/你|时间轴|undefined|NaN|\bnull\b/)
          return match?[[e.localName,e.className,match[0]]]:[]
        })}
    })
    const top=p===drawer?await drawerTop():0
    const zoom=await (await app.browserWindow(top?page:p)).evaluate(win=>win.webContents.getZoomFactor())
    assert.ok(Math.abs(stats.size[0]*zoom-width)<1&&Math.abs(stats.size[1]*zoom+top-height)<1)
    info[id]=top?{...stats,drawerTop:top,windowSize:[width,height]}:stats
    const path=join(folder,id+'.png')
    if(top){
      // 主页面截图不包含 WebContentsView。保留遮罩，按实际位置叠合两张同尺寸比例的页面截图。
      const maskColor='#dae5f6'
      await page.screenshot({path,mask:[page.locator('.codes b, input[type="password"]')],maskColor,animations:'disabled'})
      const frame=await p.screenshot({mask:[masked],maskColor,animations:'disabled',omitBackground:true})
      execFileSync('magick',[path,'-resize',width+'x'+height+'!','(','png:-','-resize',width+'x'+(height-top)+'!',')',
        '-geometry','+0+'+top,'-composite',path],{input:frame})
    }else if(id==='W26-detail'){
      // Playwright 取景会恢复系统指针位置，悬停层随之关闭。直接读取当前 Electron 合成帧。
      assert.equal(await masked.count(),0)
      const frame=await (await app.browserWindow(p)).evaluate(async (w,viewport)=>{
        const image=await w.webContents.capturePage()
        const size=image.getSize()
        if(size.width*viewport.height!==size.height*viewport.width)throw new Error('合成帧与页面比例不符')
        return image.resize(viewport).toPNG().toString('base64')
      },{width,height})
      const png=Buffer.from(frame,'base64')
      assert.deepEqual([png.readUInt32BE(16),png.readUInt32BE(20)],[width,height])
      await writeFile(path,png)
    }else{
      const frame=await p.screenshot({mask:[masked],maskColor:'#dae5f6',animations:'disabled'})
      execFileSync('magick',['png:-','-resize',width+'x'+height+'!',path],{input:frame})
    }
    await writeFile(join(folder,'observations-'+Object.keys(info)[0]+'.json'),JSON.stringify(info,null,2))
    console.log('已截取',id)
    assert.deepEqual(stats.overlap,[],id+' 画布卡片交叠')
    assert.ok(stats.gaps.every(g=>g>=6),id+' 顶部控件间距 '+stats.gaps.join('、'))
  }
  await prepare(page)
  return {folder,width,height,prepare,observer:opening,shot}
}
