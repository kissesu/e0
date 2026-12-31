import assert from 'node:assert/strict'
import { writeFile,access } from 'node:fs/promises'
import { setTimeout as delay } from 'node:timers/promises'
import { button } from './desktop'
import type { Context } from './feedback-actions'

export async function live({p,report,shot}:Context,log:string){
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
    const team=p.locator('.home .core').filter({hasText:'材料调查群'})
    await team.locator('.group-entry').click()
    const id=await team.getAttribute('data-k')
    assert(id)
    await team.locator('.mrow').first().waitFor()
    await p.locator('#s-now').waitFor()
    await shot('live-start')
    // 同一台机器上直接比较写入宿主事件与两个真实 DOM 行更新的时间。采样不触发刷新。
    await p.evaluate(id=>{
      const at:Record<string,number>={}
      ;(window as any).receiptTimes=at
      const observer=new MutationObserver(()=>{
        for(const [name,selector] of Object.entries({sidebar:'#s-now',node:'.home [data-k="'+id+'"] .mrow'})){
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
    await shot('live-receipt')
    assert(Object.values(times).every(n=>n>=0&&n<=1000),JSON.stringify(times))
    await p.locator('#s-discussion .r').click()
    await p.locator('#card #s-discussion').waitFor()
    await shot('live-thread')
  }finally{
    await writeFile(log+'.end','继续交付')
  }
  await p.locator('#card .back').click()
  await p.locator('#s-now .doing').waitFor({state:'hidden'})
  await shot('live-reply')
}
