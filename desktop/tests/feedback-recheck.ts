// 复验从第一次候选的隔离库里发现的边界。基线与最终件使用相同的客户端、数据和交互。
import assert from 'node:assert/strict'
import {readFile,writeFile,stat,unlink} from 'node:fs/promises'
import {setTimeout as delay} from 'node:timers/promises'
import type {Service} from '../src/client'
import {button,observerPage} from './desktop'
import type {Context} from './feedback-actions'

const baseline=process.env.E0_RECHECK_BASE==='1'
const original='**催款清单**\n## 核对清单\n找出缺项'
const draft='保留附件与原始引用，再核对一次。'
const account=(stale:boolean)=>JSON.stringify(stale
  ?{who:'甲',plan:'plus',gate:true,used:12,userMs:5400,quotaMs:1350}
  :{who:'乙',plan:'enterprise',used:37,userMs:1650,quotaMs:1350,title:'新账号模型'})

export async function slowWarmup(log:string){
  await writeFile(log,'')
  await writeFile(log+'.catalog',account(true))
}

async function duringWarmup({p,shot,report}:Context,log:string){
  const file=log+'.catalog'
  await p.locator('.nd.me').click()
  const side=p.locator('#card')
  await side.getByText(/ChatGPT plus/).first().waitFor()
  const refresh=button(side,'重新核对')
  await refresh.evaluate(el=>el.scrollIntoView({block:'center'}))
  await refresh.evaluate(el=>el.addEventListener('click',()=>{
    const start=performance.now()
    const first=Date.now()
    let blank=false
    const result=new Promise(resolve=>{
      const checks:FrameRequestCallback[]=[]
      checks.push(()=>{
        const body=document.querySelector<HTMLElement>('#card #s-accounts, #card .sec:has(.p4)')?.innerText||''
        if(!/ChatGPT (plus|enterprise)/.test(body)||body.includes('核对中'))blank=true
        if(body.includes('ChatGPT enterprise')&&body.includes('37%')||performance.now()-start>8500)
          resolve({first,blank,ms:Math.round(performance.now()-start)})
        else requestAnimationFrame(checks[0])
      })
      requestAnimationFrame(checks[0])
    })
    Reflect.set(window,'changeTime',result)
  },{capture:true,once:true}))
  const ready=await stat(file+'.running')
  await writeFile(file,account(false))
  const accountShot=async(name:string)=>{
    const section=side.locator('#s-accounts, .sec:has(.p4)').first()
    await section.evaluate(el=>el.scrollIntoView({block:'center',behavior:'instant'}))
    await shot(name)
    assert(await section.evaluate(el=>{
      const r=el.getBoundingClientRect(), card=el.closest('#card')!.getBoundingClientRect()
      return r.top>=card.top&&r.bottom<=card.bottom
    }))
  }
  await refresh.click()
  await accountShot('pending')
  const result=await p.evaluate(()=>Reflect.get(window,'changeTime')) as {first:number;blank:boolean;ms:number}
  const started=Math.round(result.first-ready.mtimeMs)
  const count=(await readFile(log,'utf8')).split('\n').filter(s=>s.includes('"account/read"')).length
  console.log('预热开始后点击',started,'ms，新账号显示',result.ms,'ms，查询数',count)
  assert(started>0&&started<4350)
  assert(!result.blank)
  assert.equal(count,2)
  assert.match(await side.innerText(),/ChatGPT enterprise/)
  assert.doesNotMatch(await side.innerText(),/ChatGPT plus/)
  assert.equal(result.ms<=2500,!baseline)
  report.manual={started,ms:result.ms,count,blank:result.blank}
  await accountShot('switched')
  await unlink(file)
}

async function waitForReceipt(ready:()=>Promise<boolean>){
  for(let i=0;i<150;i++){
    if(await ready())return
    await delay(80)
  }
  assert.fail('未收到预期回执')
}

type Source={receipt:string;task_id:string}
async function automatic({p,app,rich,report,shot}:Context,service:Service){
  const prior=await p.evaluate(()=>window.e0.meter())
  assert.equal((await p.evaluate(()=>window.e0.read({goal_id:''}))).model.model,'')
  const source=await service.request<Source>('message.send',{
    request_id:crypto.randomUUID(),text:'核对自动选型和用量',media:[],goal_id:'',
  })
  await waitForReceipt(()=>p.evaluate(async()=> (await window.e0.read({goal_id:''})).messages.some(m=>m.text==='自动选型已核实')))
  const now=await p.evaluate(()=>window.e0.meter())
  const row=now.hours.find(row=>row.selected_model===''&&row.tokens===101218000)
  assert(row,JSON.stringify(now.hours))
  const gap=rich?133.68:65.84
  console.log('自动选型',row.model,row.usd,prior.lifetime,now.lifetime)
  if(baseline){
    assert.equal(row.usd,null)
  }else{
    assert.equal(row.model,'gpt-6.3-astra')
    assert.equal(row.usd,65.84)
    assert(Math.abs((now.lifetime??0)-(prior.lifetime??0)-65.84)<1e-6)
  }
  report.actual={model:row.model,usd:row.usd,selected:row.selected_model}
  await p.locator('#meter').click()
  await p.locator('#usage').waitFor()
  await shot('priced')
  await p.keyboard.press('Escape')
  await button(p,baseline?'在观测区打开协作网络':'打开团队').click()
  await p.locator('#drawer[data-open=true]').waitFor()
  const m=await observerPage(app)
  if(baseline)await m.locator('#meter').click()
  else await m.locator('#card button.row').filter({hasText:'按原任务汇总'}).click()
  await m.locator('#usage').waitFor()
  await button(m,'按模型').click()
  await shot('priced-model',m)
  const observer=await m.evaluate(()=>window.monitor.query({kind:'meter'}))
  for(const meter of [now,observer]){
    if(baseline)assert(meter.hours.some(row=>row.usd==null&&row.tokens===101218000))
    else assert.equal(Math.round((meter.lifetime??0)*100)/100,gap)
  }
  await m.keyboard.press('Escape')
  await button(p,'收起观测区').click()
  await p.locator('#drawer').waitFor({state:'hidden'})
  return source
}

async function direct({p,report,shot}:Context){
  await button(p.locator('#brand'),'新目标').click()
  const form=p.getByRole('dialog',{name:'新目标'})
  await form.getByLabel('想做成什么').fill(original)
  await button(form,'建立目标').click()
  await form.waitFor({state:'hidden'})
  const g=await p.evaluate(async text=>(await window.e0.read({goal_id:''})).goals.find(g=>g.goal===text),original)
  assert(g)
  const frame=p.locator('.fr[data-k="'+g.id+'"]')
  await frame.waitFor()
  const name=await frame.innerText()
  assert.equal(/\*\*|## /.test(name),baseline)
  await p.locator('#fold').click()
  await shot('title')
  await p.locator('#talkTile').click()
  await waitForReceipt(()=>p.evaluate(async goal_id=>{
    const v=await window.e0.read({goal_id})
    return v.revisions.some(r=>r.kind==='understanding')&&v.messages.some(m=>m.author==='core'&&/补交|缺少日期/.test(m.text))
  },g.id))
  const v=await p.evaluate(goal_id=>window.e0.read({goal_id}),g.id)
  assert.equal(v.messages[0].text,original)
  const visible=v.messages.filter(m=>m.author==='core'&&/补交|缺少日期/.test(m.text)).map(m=>m.text)
  assert.deepEqual(visible,[baseline?'已补交理解。':'第十项缺少日期，其他条目齐全。'])
  report.repair={visible,title:name}
  await shot('delivery')
  return g.id
}

async function preserve({p,app,report,shot}:Context,service:Service,goal_id:string,source:Source){
  await service.request('message.send',{text:'询问材料版本',goal_id,request_id:crypto.randomUUID(),media:[]})
  await waitForReceipt(()=>p.evaluate(async id=>(await window.e0.read({goal_id:''})).decisions.some(d=>d.goal_id===id),goal_id))
  await button(p,baseline?'在观测区打开协作网络':'打开团队').click()
  await p.locator('#drawer[data-open=true]').waitFor()
  const m=await observerPage(app)
  await m.evaluate(s=>window.monitor.toCore({goal_id:'',discuss:true,references:[s.task_id,s.receipt]}),source)
  await p.locator('.drawer-preview').waitFor()
  await p.locator('#tray .att.ref').nth(1).waitFor()
  await p.locator('#say').fill(draft)
  await p.locator('#talk input[type=file]').setInputFiles({name:'核对.png',mimeType:'image/png',
    buffer:Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVQYV2NgYAAAAAMAASsJTYQAAAAASUVORK5CYII=','base64')})
  await button(p,'移除 核对.png').waitFor()
  await shot('discuss')
  await p.locator('#askchip').click()
  await p.locator('#msgs').getByText(/选用哪一版/).first().waitFor()
  await shot('decision')
  const count=()=>p.locator('#tray .att.ref').count()
  assert.equal(await count(),baseline?2:0)
  assert.equal(await p.locator('.drawer-preview').count(),baseline?1:0)
  if(baseline)await p.keyboard.press('Escape')
  if(!await p.locator('#drawer[data-open=true]').count())await p.evaluate(()=>window.e0.openMonitor({}))
  await p.locator('#drawer[data-open=true]').waitFor()
  await m.evaluate(()=>window.monitor.toCore({goal_id:''}))
  await p.locator('#drawer').waitFor({state:'hidden'})
  await delay(250)
  const back={text:await p.locator('#say').inputValue(),files:await button(p,'移除 核对.png').count(),refs:await count()}
  assert.deepEqual(back,baseline?{text:'',files:0,refs:0}:{text:draft,files:1,refs:2})
  await shot('returned')
  if(!baseline){
    await p.locator('#up').click()
    await waitForReceipt(()=>p.evaluate(async text=>(await window.e0.read({goal_id:''})).messages.some(m=>m.text===text),draft))
    const saved=await p.evaluate(async text=>(await window.e0.read({goal_id:''})).messages.find(m=>m.text===text),draft)
    assert.deepEqual(saved?.references,[source.task_id,source.receipt])
    assert.equal(saved?.media?.[0]?.name,'核对.png')
  }
  report.transfer=baseline?back:{...back,sent:true}
}

export async function recheck(context:Context,service:Service,log:string){
  await duringWarmup(context,log)
  const source=await automatic(context,service)
  const goal=await direct(context)
  await preserve(context,service,goal,source)
}

// 只等在尚未拟名的阶段，避免快慢不同的客户端使两版截图错开。
export async function structuredGoals({p,shot,report}:Context,log:string){
  for(const pretty of [false,true]){
    const caption=pretty?'核对各店本月的缺失日期':'请核对所有门店的月度催款清单'
    const text=JSON.stringify({conclusion:caption,next:'找出日期缺失的行'.repeat(22)},null,pretty?2:0)
    const gate=log+'.await-name'
    await writeFile(gate,'等待核对临时名称')
    await button(p.locator('#brand'),'新目标').click()
    const form=p.getByRole('dialog',{name:'新目标'})
    await form.getByLabel('想做成什么').fill(text)
    await button(form,'建立目标').click()
    await form.waitFor({state:'hidden'})
    const goal=await p.evaluate(async text=>(await window.e0.read({goal_id:''})).goals.find(g=>g.goal===text),text)
    assert(goal)
    const thread=p.locator('#threads [data-goal="'+goal.id+'"]')
    const frame=p.locator('.fr[data-k="'+goal.id+'"]')
    await thread.waitFor()
    await frame.waitFor()
    const read=()=>p.evaluate(goal_id=>window.e0.read({goal_id}),goal.id)
    const state=await read()
    assert.equal(state.messages[0].text,text)
    const title=baseline?text.split('\n')[0].slice(0,28):caption
    assert.equal(goal.name,title)
    assert.equal(await thread.textContent(),title)
    assert.equal(await frame.locator('.frame-name').textContent(),title)
    if(!baseline){
      assert.doesNotMatch(await frame.innerText(),/[{}]|"conclusion"|"next"/)
      assert.doesNotMatch(await p.locator('#msgs').innerText(),/[{}]|"conclusion"|"next"/)
    }
    const key=pretty?'multiline':'single'
    report[key+'Title']=title
    await shot(key)
    await unlink(gate)
    await waitForReceipt(async()=>(await read()).goals.some(g=>g.id===goal.id&&g.name==='材料复核'))
    assert.equal((await read()).messages[0].text,text)
  }
}
