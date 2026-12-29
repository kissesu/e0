import assert from 'node:assert/strict'
import { writeFile,access } from 'node:fs/promises'
import { setTimeout as delay } from 'node:timers/promises'
import { button,observerPage } from './desktop'
import type { Context } from './feedback-actions'

export async function live({app,p,report,shot}:Context,log:string){
  await p.locator('#talkTile').click()
  await button(p.locator('#threads'),'总对话').click()
  const input=p.locator('#say')
  await input.fill('持续整理复核材料')
  await input.press('Enter')
  await p.locator('.msg.me').filter({hasText:'持续整理复核材料'}).first().waitFor()
  await p.locator('#fold').click()
  try{
    for(let i=0;i<240;i++){
      if(await access(log+'.ready').then(()=>true,()=>false))break
      await delay(80)
    }
    await access(log+'.ready')
    const team=p.locator('.nd.grp').filter({hasText:'材料调查群'})
    await team.locator('.vhd').click()
    const id=await team.getAttribute('data-k')
    assert(id)
    await team.locator('.vmr').first().waitFor()
    await p.locator('#s-now').waitFor()
    await shot('live-start')
    // 同一台机器上直接比较写入宿主事件与两个真实 DOM 行更新的时间。采样不触发刷新。
    await p.evaluate(id=>{
      const at:Record<string,number>={}
      ;(window as any).receiptTimes=at
      const observer=new MutationObserver(()=>{
        for(const [name,selector] of Object.entries({sidebar:'#s-now',node:'.nd[data-k="'+id+'"] .vmr'})){
          if(!at[name]&&document.querySelector(selector)?.textContent?.includes('cargo test --test delivery'))at[name]=Date.now()
        }
        if(at.sidebar&&at.node)observer.disconnect()
      })
      observer.observe(document.body,{subtree:true,childList:true,characterData:true})
    },id)
    await writeFile(log+'.go','发送回执')
    await p.waitForFunction(()=>Object.keys((window as any).receiptTimes).length===2)
    const at:Record<string,number>=await p.evaluate(()=>(window as any).receiptTimes)
    const view=await p.evaluate(async()=>window.e0.read({goal_id:''}))
    const member=view.collaboration?.now?.find(row=>row.group_id===id&&row.action.includes('cargo test --test delivery'))
    assert(member)
    const times={node:at.node-member.since,sidebar:at.sidebar-member.since}
    report.timings={...times,received:member.since,painted:at,action:member.action}
    await team.locator('.vmr').first().hover()
    await p.locator('#hov').filter({hasText:'cargo test --test delivery'}).waitFor()
    await shot('live-receipt',p,true)
    assert.match(await p.locator('#hov').innerText(),/cargo test --test delivery/)
    assert(Object.values(times).every(n=>n>=0&&n<=1000),JSON.stringify(times))
    const link=view.collaboration?.links?.find(e=>e.source===id||e.target===id)
    assert(link?.busy&&link.latest)
    const point=await p.locator('.ehit[data-to="'+id+'"]').evaluate(el=>{
      const line=el as SVGPathElement
      for(let i=0;i<24;i++){
        const sample=.5+(i%2?-1:1)*i/50
        const pt=line.getPointAtLength(sample*line.getTotalLength()).matrixTransform(line.getScreenCTM()!)
        if(document.elementFromPoint(pt.x,pt.y)===line)return {x:pt.x,y:pt.y}
      }
    })
    assert(point)
    await p.mouse.move(point.x,point.y)
    await p.locator('#hov').filter({hasText:link.latest}).waitFor()
    await shot('live-hover',p,true)
    assert((await p.locator('#hov').innerText()).includes(link.latest))
    await p.mouse.click(point.x,point.y)
    await p.locator('#card').getByText('群间交流',{exact:true}).first().waitFor()
    await p.locator('#card').getByText('仅交给目标群的核对请求',{exact:false}).first().waitFor()
    report.latest=link.latest
    await shot('live-pair')
    await team.locator('.vhd').click()
    await button(p.locator('#s-discussion'),'群内交流').click()
    const thought=p.locator('#card .thought').first()
    await thought.waitFor()
    assert.equal(await thought.getAttribute('aria-expanded'),'false')
    await thought.click()
    await p.locator('#card').getByText('先比对来源清单，再逐件核实附件。',{exact:false}).first().waitFor()
    await shot('live-thread')
  }finally{
    await writeFile(log+'.end','继续交付')
  }
  // 群内交流展示成员互传和工具，给核心群的回复归在两群间的原消息。
  await p.locator('.ehit[aria-label*="材料调查群"]').first().press('Enter')
  await p.locator('#card').getByText('内部核对已接收',{exact:false}).first().waitFor()
  await shot('live-reply')
  await button(p.locator('#card'),'在团队中查看').first().click()
  await p.locator('#drawer[data-open=true]').waitFor()
  const monitor=await observerPage(app)
  await monitor.locator('#def').waitFor()
  await shot('live-location',monitor)
}
