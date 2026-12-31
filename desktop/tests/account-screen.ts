// 在真实客户端上记录点击、首帧和下一帧，保持两个版本的响应时延与输入完全一致。
import assert from 'node:assert/strict'
import { writeFile,readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import type { Locator,Page } from 'playwright-core'
import { button } from './desktop'

export const sample={screen:true,who:'甲',plan:'plus',used:26,title:'文档核对模型',userMs:1650,quotaMs:1350}
type Reading={ms:number;loading:boolean;body:string;next:number}
export async function accountScreens(p:Page,path:string,folder:string,before:boolean) {
  const report:Record<string,unknown>={delays:[sample.userMs,sample.quotaMs,5]}
  const save=()=>writeFile(join(folder,'account-checks.json'),JSON.stringify(report,null,2))
  const photo=async(name:string)=>p.screenshot({path:join(folder,name+'.jpg'),quality:92,scale:'css'})
  const runs=async()=>(await readFile(path,'utf8').catch(error=>{if(error.code==='ENOENT')return '';throw error})).split('\n').filter(s=>s.includes('"account/read"')).length
  async function measure(name:string,element:Locator,selector:string,match:string,timeout=200,previous='') {
    await element.waitFor()
    await element.scrollIntoViewIfNeeded()
    await element.evaluate((el,{selector,match,previous})=>{
      el.addEventListener('click',()=>{
        const start=performance.now()
        let loading=false
        const ready=new Promise(resolve=>{
          const checks:FrameRequestCallback[]=[]
          checks.push(()=>{
            const node=document.querySelector<HTMLElement>(selector)
            const body=node?.innerText||''
            if(body.match(/核对中|正在读取/))loading=true
            const ms=performance.now()-start
            const done=node&&node.getBoundingClientRect().width&&new RegExp(match,'s').test(body)
            if(previous&&!done&&!new RegExp(previous,'s').test(body))loading=true
            if(ms>7300||done){
              requestAnimationFrame(()=>resolve({ms:Math.round(ms),next:Math.round(performance.now()-start),loading,body:body.slice(0,600)}))
            }else requestAnimationFrame(checks[0])
          })
          requestAnimationFrame(checks[0])
        })
        Reflect.set(window,'accountReady',ready)
      },{capture:true,once:true})
    },{selector,match,previous})
    await element.click()
    if(before||timeout>200){
      await delay(160)
      await photo(name+'-early')
    }
    const record=await p.evaluate(()=>Reflect.get(window,'accountReady')) as Reading
    console.log(name,record.ms,record.next,record.loading)
    report[name]=record
    await save()
    await delay(275)
    if(name==='account-personal'&&!before)await button(p.locator('#card'),'重新核对').evaluate(el=>el.scrollIntoView({block:'center'}))
    await photo(name)
    assert.match(record.body,new RegExp(match,'s'))
    if(!before){
      assert(!record.loading,'已有记录时不能显示核对中')
      assert(record.next<=timeout,name+' 到第二帧耗时 '+record.next+' 毫秒')
    }
  }
  try{
    await p.locator('#sname').fill('清禾')
    // 确认启动预热已到达。整个取景期间不以 models.list 提前触发核对。
    if(!before)await delay(2300)
    const pre=await runs()
    const both=before?'ChatGPT plus.*Claude 测试订阅':'ChatGPT plus.*26%.*Claude 测试订阅'
    await measure('account-entry',button(p,'继续'),'.prov',both)
    await button(p,'继续').click()
    await button(p,'稍后登记').click()
    await p.locator('dialog').waitFor({state:'hidden'})
    // 只测账号所在的整节。个人页另一节的「正在读取变更」与账号无关。
    const details=before?'#card':'#card #s-accounts'
    await measure('account-personal',p.locator(before?'.nd.me':'.home .me .face'),details,both)
    await p.locator(before?'.nd.core .nh':'.home [data-k=core] .group-entry').click()
    const model=p.locator('#card #s-model')
    if(before){
      await model.scrollIntoViewIfNeeded()
      await delay(340)
      await photo('account-core')
      report['account-core']={present:(await p.locator('#card').innerText()).includes('模型账号')}
    }else await measure('account-core',model,details,both)
    await measure('account-model',button(model,'调整'),'dialog',before?'文档核对模型':'ChatGPT plus.*26%.*文档核对模型')
    const count=await runs()
    report.queriesBefore=pre
    report.queriesAfter=count
    if(!before){
      assert.equal(count,pre)
      await writeFile(path+'.catalog',JSON.stringify({...sample,who:'乙',plan:'team',used:53,title:'复查模型'}))
      await measure('account-change',button(p.getByRole('dialog'),'重新读取模型列表'),'dialog','ChatGPT team.*账号已切换.*53%.*复查模型',2500,'ChatGPT plus.*26%.*文档核对模型')
      assert.doesNotMatch(await p.getByRole('dialog').innerText(),/ChatGPT plus|文档核对模型/)
      assert.equal(await runs(),pre+1)
      await button(p.getByRole('dialog'),'取消').click()
      await p.locator('.home .me .face').click()
      const card=p.locator('#card')
      await card.getByText(/ChatGPT team.*53%/).first().waitFor()
      await writeFile(path+'.catalog',JSON.stringify({...sample,who:'丙',plan:'enterprise',used:71,title:'交接模型'}))
      await measure('account-recheck',button(card,'重新核对'),details,
        'ChatGPT enterprise.*71%.*Claude 测试订阅',2500,'ChatGPT team.*53%')
      assert.doesNotMatch(await card.innerText(),/ChatGPT (plus|team)|53%/)
      assert.equal(await runs(),pre+2)
      report.queriesAfterRecheck=await runs()
    }
    await save()
  }catch(error){
    console.log('账号取景中断',(await p.locator('body').innerText()).slice(-750))
    await photo('account-failure')
    throw error
  }
}
