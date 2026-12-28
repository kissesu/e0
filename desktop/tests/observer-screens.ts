// 单独运行。先在隔离应用通过正式成员工具建立协作和回复，再从真实监控窗口检查。
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFile,chmod,stat,writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { execFileSync } from 'node:child_process'
import type { WebContentsView } from 'electron'
import { setTimeout as delay } from 'node:timers/promises'
import { begin,button,cleanedCursor,desktop } from './desktop'
import { capture } from './capture'

test('观测区逐屏核对',{timeout:180000},async t=>{
  const {app,page,service,root,transcript,errors}=await desktop(t,'observer.cjs')
  await begin(page)
  const queue=async(text:string,goal_id='')=>{
    await service.request('message.send',{goal_id,request_id:crypto.randomUUID(),media:[],text})
    await cleanedCursor(service)
    const log=await readFile(transcript,'utf8')
    assert(!log.includes('"success":false'),'成员工具失败 '+log.split('\n').find(x=>x.includes('"success":false'))?.slice(-300))
    return page.evaluate(goal_id=>window.e0.read({goal_id}),goal_id)
  }
  const social=await queue('持续整理复核材料')
  const goal=social.goals.find(g=>g.name==='材料复核')!
  assert.ok(goal)
  await queue('说明现有判断',goal.id)
  await queue('核心群私信，请完成交接')
  await service.request('message.send',{goal_id:'',request_id:crypto.randomUUID(),media:[],text:'核对问题收集群的拒收说明'})
  const before=await cleanedCursor(service)
  const opening=app.waitForEvent('window')
  await button(page,'在观测区打开协作网络').click()
  const p=await opening
  p.on('pageerror',e=>errors.push(e.message))
  const {shot,folder,width,height}=await capture(app,p)
  const card=p.locator('#card')
  const home=async()=>{
    await p.locator('#brand button').filter({hasText:'推进中的目标'}).first().click()
    await card.locator('h2').filter({hasText:'协作网络'}).waitFor()
    await p.mouse.move(4,4)
  }
  try{
    await p.locator('.monitor-app').waitFor()
    await p.locator('.nd.grp').filter({hasText:'材料调查群'}).waitFor()
    const net=await p.evaluate(()=>window.monitor.query({kind:'network'}))
    console.log('实际群与状态',net.groups.map(g=>[g.name,g.status]),'实际往来',net.edges.map(e=>e.count))
    await card.locator('h3').filter({hasText:'来龙去脉'}).waitFor()
    await card.locator('.cons').first().waitFor()
    await delay(180)
    await shot('O1')
    await p.locator('#brand button').filter({hasText:'全部历史'}).click()
    await p.locator('#far[data-ready="true"]').waitFor()
    await shot('O2')
    await p.locator('.far-item[aria-label="材料复核"]').click()
    await p.locator('.nd.grp .tag').first().waitFor()
    await p.locator('.nd.grp').filter({hasText:'材料调查群'}).locator('.tag').first().hover()
    await p.locator('#hov').waitFor()
    await shot('O4')
    await home()
    await p.locator('.nd.grp').filter({hasText:'材料调查群'}).locator('.nh').click()
    await card.getByText('身份',{exact:true}).waitFor()
    await p.mouse.move(3,3)
    await shot('O5')
    await p.locator('.nd.grp').filter({hasText:'问题收集群'}).locator('.nh').click()
    await card.getByText('去重后',{exact:true}).waitFor()
    await p.mouse.move(3,3)
    await card.getByText(/信号里夹带了原始材料 1 次/).waitFor()
    const report=await p.evaluate(()=>window.monitor.query({kind:'overview'}))
    assert(!JSON.stringify(report).includes('仅限隔离验收的原始材料'))
    await shot('O6')
    await home()
    await card.locator('.sec').filter({hasText:'此刻在动'}).locator('button.row').filter({hasText:'材料调查群'}).first().click()
    await card.locator('.lm').filter({hasText:'内部核对已接收'}).waitFor()
    await shot('O7')
    await home()
    await p.locator('.nd.board[data-k="board:'+goal.id+'"]').click()
    await button(p,'展开消息板').click()
    await p.locator('.plist .post').first().waitFor()
    await shot('O8')
    await p.locator('.post').filter({hasText:'内部原件标记'}).first().click()
    await p.locator('.thd .post').first().waitFor()
    await shot('O9')
    await button(p.locator('#panel'),'关闭').click()
    await home()
    await p.locator('#meter').click()
    await p.locator('#usage button.rr').first().waitFor()
    await shot('O14')
    await p.keyboard.press('Escape')
    await p.locator('#cmd').click()
    await p.locator('#pq').fill('材料')
    await p.locator('#pl .pi').filter({hasText:'材料调查群'}).first().waitFor()
    await delay(380)
    await shot('O19')
    await p.keyboard.press('Escape')
    await home()
    await button(card,'变更与监控标注').click()
    await card.locator('.an').first().click()
    await card.locator('.anbox input').fill('核对本次交回内容与原始记录。')
    await p.keyboard.press('Escape')
    await home()
    await card.locator('.sec').filter({hasText:'来龙去脉'}).locator('button.row').first().click()
    await card.locator('.cg').first().waitFor()
    await shot('O10')
    await button(card,'讨论').click()
    const win=await app.browserWindow(p)
    for(let i=0;i<80;i++){
      if(await win.evaluate(async w=>{
        const wc=(w.contentView.children[0] as WebContentsView|undefined)?.webContents
        return wc&&await wc.executeJavaScript("Boolean(document.querySelector('#wtx:not([readonly])'))")
      }))break
      await delay(90)
    }
    const layer=await win.evaluate(async w=>{
      const v=w.contentView.children[0] as WebContentsView
      const wc=v.webContents
      const state=await wc.executeJavaScript(`(async()=>{
        const field=document.querySelector('#wtx')
        document.querySelector('#wpop .btn').click()
        const shake=document.querySelector('#wpop').classList.contains('shake')
        await new Promise(done=>setTimeout(done,400))
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(field,'核对这项任务完成之后的复核记录，并说明还有哪些材料待补充。')
        field.dispatchEvent(new Event('input',{bubbles:true}))
        await new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))
        return {shake,refs:document.querySelectorAll('#wpop .rf').length}
      })()`)
      const img=await wc.capturePage()
      const bounds=v.getBounds()
      return {size:w.getContentSize(),bounds,state,content:img.resize({width:bounds.width,height:bounds.height}).toPNG().toString('base64')}
    })
    assert.ok(layer.state.shake&&layer.state.refs>0)
    const {x,y,width:child,height:deep}=layer.bounds
    console.log('讨论视图和主窗口',layer.size,layer.bounds)
    await card.locator('.in').evaluate(el=>el.scrollTop=0)
    await p.mouse.move(2,2)
    await shot('O17')
    // 原生子视图使用独立渲染器，页面截图只含主视图。按原窗口的中心、底部锚点叠合两张实际截屏。
    const childPath=join(folder,'discussion-layer.png'),out=join(folder,'O17.png')
    await writeFile(childPath,Buffer.from(layer.content,'base64'))
    assert.equal(child,720)
    assert.equal(deep,386)
    const left=x+Math.floor((width-layer.size[0])/2),top=y+height-layer.size[1]
    execFileSync('magick',[out,childPath,'-geometry','+'+left+'+'+top,'-composite',out])
    await win.evaluate(async w=>{
      const v=w.contentView.children[0] as WebContentsView
      await v.webContents.executeJavaScript("document.querySelector('#wpop .x').click();true")
    })
    await home()
    // 刚回到首页时仍有“查看全部成果”入口，等到原成果本身载入再点。
    await card.locator('.sec').filter({hasText:'成果与能力'}).locator('button.row').filter({hasText:'形成候选'}).first().click()
    await card.locator('#s-chain .story .slink').first().waitFor({state:'attached'})
    await card.locator('#s-chg .an').first().waitFor()
    await shot('O11')
    const change=card.locator('#s-chg')
    await change.locator('.an').last().click()
    await change.locator('input').fill('核对本次交回内容与原始记录。')
    await change.locator('input').press('Enter')
    await change.locator('.note').first().waitFor()
    await change.locator('.an').first().click()
    await change.locator('input').fill('这份交回的工具只核对了输入样本。')
    await change.evaluate(el=>el.scrollIntoView({block:'end'}))
    await shot('O15')
    await home()
    await p.locator('.nd.grp.past').first().locator('.nh').click()
    await card.locator('#rel').waitFor()
    await card.locator('#rel').evaluate(el=>el.scrollIntoView({block:'end'}))
    await shot('O16')
    await home()
    assert.equal(await cleanedCursor(service),before)
    const index=join(root,'observer'),mode=(await stat(index)).mode&0o777
    await chmod(index,0)
    try{
      await p.locator('#msync.off').waitFor({timeout:16000})
      await button(p,'去沟通').waitFor()
      await shot('O18')
    }finally{await chmod(index,mode)}
    await p.locator('#msync.off').waitFor({state:'hidden',timeout:14000})
    assert.equal(await cleanedCursor(service),before)
    assert.deepEqual(errors,[])
  }catch(err){
    console.log('当前画面',(await p.locator('body').innerText()).slice(0,970))
    await shot('排查')
    throw err
  }
})
