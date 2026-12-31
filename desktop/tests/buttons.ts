import assert from 'node:assert/strict'
import type { Locator, Page } from 'playwright-core'

// 读取合成后的背景，兼容透明色、color-mix 和过渡帧。焦点环不是按钮描边。
export async function checkButtons(page:Page,screen:string){
  // 切换主题后按钮底色还在过渡，等过渡结束再读，否则会读到上一主题的颜色。
  await page.evaluate(()=>Promise.all(document.getAnimations().filter(a=>a instanceof CSSTransition).map(a=>a.finished.catch(()=>{}))))
  const bad=await page.locator('button:visible,[role=button]:visible,a[href]:visible,details:not(.rpanel,.usage-days)>summary:visible:not(.row)').evaluateAll(nodes=>{
    const violations:string[]=[]
    const ctx=document.createElement('canvas').getContext('2d',{willReadFrequently:true})!
    for(const el of nodes){
      if(!(el instanceof HTMLElement)||el.matches('.tog'))continue
      const s=getComputedStyle(el)
      const label=[el.parentElement?.className,el.id||el.className||el.getAttribute('aria-label')||el.tagName].join(' / ')
      if(el.matches('.chip'))violations.push(label+' 状态标签可点击')
      if(el.matches('.scr button')&&el.offsetHeight<38)violations.push(label+' 手机按钮不足 38px')
      if([s.borderTopWidth,s.borderRightWidth,s.borderBottomWidth,s.borderLeftWidth].some(w=>w!=='0px')||s.boxShadow.includes('inset'))
        violations.push(label+' 描边 '+s.boxShadow)
      ctx.clearRect(0,0,1,1)
      ctx.fillStyle=s.backgroundColor
      ctx.fillRect(0,0,1,1)
      const [r,g,b,a]=ctx.getImageData(0,0,1,1).data
      if(!a&&s.backgroundImage==='none'||a===255&&Math.min(r,g,b)===255||
        a>0&&255-(255-Math.min(r,g,b))*a/255<160||s.color==='rgb(255, 255, 255)')
        violations.push(label+' 文字 '+s.color+' 底色 '+s.backgroundColor)
    }
    for(const group of document.querySelectorAll('.acts,.sact,.ops,.cbar')){
      if(group.querySelectorAll(':scope > button:is(.pri,.primary,.send)').length>1)
        violations.push(group.className+' 有多个主操作')
    }
    return [...new Set(violations)]
  })
  assert.deepEqual(bad,[],screen+' 的按钮应符合修复方案第 33 条')
}

// 期望值直接取自第 33 条，交给与页面相同的浏览器解析透明度和混色。
const tones={
  normal:['#15243e0d','#3a4b66'],hover:['#15243e17','#3a4b66'],
  primary:['#2b64fa14','#2b64fa'],primaryHover:['#2b64fa21','#2b64fa'],
  confirm:['#e3f5ec','#167a4d'],confirmHover:['#d5efe2','#167a4d'],danger:['#ffebe8','#ad342d'],
  option:['#c97a1217','#7a4a06'],glass:['#e9edf3c2','#3a4b66'],command:['#e9edf3c2','#6c809e'],
}
export async function checkTone(button:Locator,tone:keyof typeof tones|[string,string],height?:number){
  const result=await button.evaluate(async(el,[bg,ink])=>{
    const ref=document.createElement('span')
    ref.style.cssText='display:none;background-color:'+bg+';color:'+ink
    document.body.append(ref)
    const s=getComputedStyle(el),r=getComputedStyle(ref)
    await Promise.all(el.getAnimations().filter(a=>a instanceof CSSTransition).map(a=>a.finished.catch(()=>{})))
    const result={actual:[s.backgroundColor,s.color],expected:[r.backgroundColor,r.color],height:s.height}
    ref.remove()
    return result
  },typeof tone==='string'?tones[tone]:tone)
  const label=await button.innerText()
  assert.deepEqual(result.actual,result.expected,label)
  // 页面缩放会引入不足一个布局单位的舍入误差，例如 24px 读回 23.9977px。
  if(height)assert.ok(Math.abs(parseFloat(result.height)-height)<.02,label+' 高度 '+result.height+'，预期 '+height+'px')
}
