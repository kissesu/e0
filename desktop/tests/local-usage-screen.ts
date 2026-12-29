// 三尺寸、两种数据库均用正常桌面入口。基线在旧工程目录运行本脚本，与新版共用相同的离线 CLI。
import {test} from 'node:test'
import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {mkdir,writeFile,readFile,appendFile,rename,unlink,realpath} from 'node:fs/promises'
import {join,resolve,dirname} from 'node:path'
import {fileURLToPath} from 'node:url'
import {setTimeout as wait} from 'node:timers/promises'
import {zstdCompressSync} from 'node:zlib'
import type {ElectronApplication,Page} from 'playwright-core'
import type {Meter} from '../src/api'
import {desktop,button,observerPage} from './desktop'
import {loadTest} from './usage-load'

const dir=resolve(process.env.E0_SCREENS||'')
assert(dir.startsWith('/private/tmp/')||dir.startsWith('/tmp/'))
const before=process.env.E0_SCREEN_BEFORE==='1'
const fixture=process.env.E0_HISTORY_FIXTURE
const sdk=fileURLToPath(new URL('./fixtures/usage-bridge.cjs',import.meta.url))
const rowSelector='#card .sec:has(.p4)'
const controls=['entry','personal','core','model']
const clauses=['.prov',rowSelector,rowSelector,'dialog .ogrp:first-of-type']
const size=(w:number,h:number)=>[
  "const electron=require('electron'),sized=Object.create(electron)",
  "Object.defineProperty(sized,'BrowserWindow',{value:new Proxy(electron.BrowserWindow,{",
  "construct(target,[options]){return new target({...options,enableLargerThanScreen:true,width:"+w+",height:"+h+"})}",
  "})})",
  "const Module=require('node:module'),load=Module._load",
  "Module._load=function(name,owner,...rest){return name==='electron'&&owner.filename===__dirname+'/main.cjs'?sized:load.call(this,name,owner,...rest)}",
  "electron.app.on('browser-window-created',(_,win)=>win.setContentSize("+w+","+h+"))",
].join('\n')

async function more(app:ElectronApplication){
  const page=app.waitForEvent('window',{timeout:8500})
  await app.evaluate(({Menu})=>{
    const action=Menu.getApplicationMenu()?.items.flatMap(m=>m.submenu?.items||[]).find(item=>item.label==='新建窗口')
    if(!action)throw Error('缺少新建窗口菜单')
    action.click(undefined,undefined,undefined)
  })
  const p=await page
  p.setDefaultTimeout(8500)
  await p.locator('.nd.me').waitFor()
  return p
}

async function quotaWatch(p:Page,index:number){
  const cls=index===3?'dialog .ogrp:has(.client)':clauses[index]
  const el=p.locator(cls).first()
  await el.getByText(/Claude team/).first().waitFor()
  if(index<3){
    const mark=el.locator('.p4').last().locator('div').nth(2)
    assert.match(await mark.getAttribute('class')??'',/off/)
  }
  await el.evaluate(n=>n.scrollIntoView({behavior:'instant',block:'center'}))
  await p.evaluate(({cls,index})=>{
    const watcher=new MutationObserver(()=>{
      const container=document.querySelector<HTMLElement>(cls)
      if(!container?.innerText.includes('29.1%'))return
      const markers=container.querySelectorAll<HTMLElement>('.p4')
      const badge=markers[markers.length-1]?.children[2]
      if(index!==3&&(!badge||badge.classList.contains('off')))return
      watcher.disconnect()
      requestAnimationFrame(()=>Reflect.set(window,'quotaAt',Date.now()))
    })
    watcher.observe(document.body,{subtree:true,characterData:true,attributes:true,childList:true})
  },{cls,index})
}

async function captureWindow(app:ElectronApplication,p:Page,w:number,h:number,path:string){
  const media=await (await app.browserWindow(p)).evaluate(win=>win.getMediaSourceId())
  const id=media.match(/^window:(\d+):/)?.[1]
  assert(id&&Number(id)>0)
  const png=path+'.png'
  execFileSync('/usr/sbin/screencapture',['-x','-o','-l',id,png])
  const bytes=await readFile(png)
  assert.equal(bytes.readUInt32BE(16)*h,bytes.readUInt32BE(20)*w)
  execFileSync('/usr/bin/sips',['-s','format','jpeg','-s','formatOptions','92','--resampleHeightWidth',String(h),String(w),png,'--out',path])
  await unlink(png)
}

const summarize=(meter:Meter)=>{
  const day=new Date(meter.as_of)
  day.setHours(0,0,0,0)
  const rows=meter.hours.filter(r=>r.at>=day.getTime())
  const model:Record<string,{input:number;output:number;cached:number;tokens:number;requests:number;usd:number}>={}
  for(const r of rows){
    const v=model[r.model]??={input:0,output:0,cached:0,tokens:0,requests:0,usd:0}
    for(const field of ['input','output','cached','tokens','requests','usd'] as const){
      const value=r[field]
      assert(value!=null,'用量缺报 '+r.model+' '+field)
      v[field]+=value
    }
  }
  const values=Object.values(model)
  return {requests:values.reduce((n,r)=>n+r.requests,0),tokens:values.reduce((n,r)=>n+r.tokens,0),
    usd:values.reduce((n,r)=>n+r.usd,0),model}
}

async function saveHistory(home:string){
  const key=crypto.randomUUID()
  await writeFile(join(home,'.history'),key,{mode:0o600})
  const env={...process.env,E0_HISTORY_DIR:home,E0_HISTORY_KEY:key,E0_HISTORY_CASE:''}
  if(fixture)execFileSync(fixture,['workspace_history','--ignored','--exact'],{env,stdio:'inherit'})
  else execFileSync('cargo',['test','--offline','--locked','--test','feedback','workspace_history','--','--ignored','--exact'],{cwd:'../e0d',env,stdio:'inherit'})
}

for(const rich of [true,false])for(const [w,h] of [[1280,800],[1600,1000],[1920,1080]]){
 const id=(rich?'history':'empty')+'-'+w
 if(process.env.E0_PICK&&!new RegExp(process.env.E0_PICK).test(id))continue
 test('用量与账号隔离验收 '+id,{timeout:300000},async t=>{
  const folder=join(dir,id)
  await mkdir(folder,{recursive:true})
  const suite=await desktop(t,'workspace.cjs',async tmp=>{
    await writeFile(join(tmp,'.fixture'),resolve('runtime/claude.mjs'))
    if(rich)await saveHistory(tmp)
  },sdk)
  const {root,service}=suite
  const home=await realpath(dirname(root))
  const rows=async()=> (await readFile(join(home,'requests.jsonl'),'utf8')).trim().split('\n').filter(Boolean).map(v=>JSON.parse(v))
  const report:Record<string,unknown>={rich,w,h,before}
  const save=()=>writeFile(join(folder,'checks.json'),JSON.stringify(report,null,2))
  const sizing=size(w,h)
  if(process.env.E0_LOAD)return loadTest(suite,folder,sizing,process.env.E0_LOAD==='all'||id==='empty-1280',before)
  let {app,page:p}=await suite.restart(sizing)
  const shot=async(page:Page,title:string,native=false)=>{
    await page.mouse.move(8,70)
    await page.evaluate(()=>document.fonts.ready.then(()=>undefined))
    await wait(355)
    assert.deepEqual(await page.evaluate(()=>[innerWidth,innerHeight]),[w,h])
    const path=join(folder,title+'.jpg')
    if(native)await captureWindow(app,page,w,h,path)
    else await page.screenshot({path,scale:'css',quality:92})
  }
  try{
    await p.locator('#sname').waitFor()
    const view=await service.request<{model:{rev:number}}>('view.read')
    await service.request('model.set',{provider:'claude',model:'opus',effort:'low',rev:view.model.rev})
    await p.locator('#sname').fill('清禾')
    await button(p,'继续').click()
    const personal=await more(app)
    await personal.locator('.nd.me').click()
    const core=await more(app)
    await core.locator('.nd.core .nh').click()
    await core.locator('#s-model').click()
    const model=await more(app)
    await model.locator('.nd.core .nh').click()
    await model.locator('#s-model').click()
    await button(model.locator('#card'),'调整').click()
    const pages=[p,personal,core,model]
    await Promise.all(pages.map(quotaWatch))
    await shot(p,'18-unused')
    assert.equal((await rows()).some(r=>'skip' in r),false,'按需核对调用了实验性额度接口')
    const initial=summarize(await p.evaluate(()=>window.e0.meter()))
    report.initial=initial
    const job=await service.request<{task_id:string}>('message.send',{request_id:crypto.randomUUID(),text:'核对这次的使用额度',media:[],goal_id:''})
    for(let i=0;i<200&&!(await rows()).some(r=>r.waiting);i++)await wait(40)
    assert((await rows()).some(r=>r.waiting),'未收到官方桥接的派发请求')
    await writeFile(join(home,'release-limit'),'')
    if(!before)await Promise.all(pages.map(window=>window.waitForFunction(()=>Reflect.has(globalThis,'quotaAt'),undefined,{timeout:2500})))
    else await wait(1300)
    const sent=(await rows()).find(r=>r.nativeAt).nativeAt
    const timings=await Promise.all(pages.map(async page=>{
      const ready=await page.evaluate(()=>Reflect.get(window,'quotaAt'))
      return ready?ready-sent:null
    }))
    report.quota=Object.fromEntries(controls.map((id,i)=>[id,timings[i]]))
    console.log('四个界面上报至首帧耗时（毫秒）',timings)
    await save()
    for(const [i,page] of pages.entries()){
      if(before)assert.equal(timings[i],null)
      else assert(timings[i]!=null&&timings[i]>=0&&timings[i]<=1000)
      if(i===1||i===2)await page.locator(rowSelector).first().evaluate(el=>el.scrollIntoView({behavior:'instant',block:'center'}))
      if(!before){
        const summary=page.locator(i===3?'dialog .ogrp:has(.client)':clauses[i]).first().getByText(/29\.1%/).first()
        const complete=await summary.evaluate(el=>{
          const text=document.createRange()
          text.selectNodeContents(el)
          const box=text.getBoundingClientRect()
          for(let node:Element|null=el;node;node=node.parentElement){
            const rect=node.getBoundingClientRect()
            const css=getComputedStyle(node)
            if(css.overflowX!=='visible'&&(box.x<rect.left-1||box.right>rect.right+1))return false
            if(css.overflowY!=='visible'&&(box.y<rect.top-1||box.bottom>rect.bottom+1))return false
          }
          return box.width>0&&box.height>0&&box.left>=0&&box.top>=0&&box.right<=innerWidth&&box.bottom<=innerHeight
        })
        assert(complete,controls[i]+' 的额度百分比被截断')
      }
      await shot(page,'18-'+controls[i])
    }
    await button(p,'继续').click()
    await button(p,'稍后登记').click()
    await p.locator('dialog').waitFor({state:'hidden'})
    const live=await service.request<{running:number;queued:number}>('status')
    assert.equal(live.running+live.queued,0,job.task_id)
    const own=summarize(await p.evaluate(()=>window.e0.meter()))
    report.member=own
    assert.equal(own.tokens-initial.tokens,34)
    assert.equal(own.requests-initial.requests,1)
    ;({app,page:p}=await suite.restart(sizing))
    await p.locator('.nd.me').click()
    const account=p.locator(rowSelector)
    await account.getByText(/Claude team/).first().waitFor()
    await account.evaluate(el=>el.scrollIntoView({behavior:'instant',block:'center'}))
    if(!before)await account.getByText(/29\.1%/).first().waitFor()
    await shot(p,'18-restart')
    const probes=async()=> (await rows()).filter(r=>'skip' in r).length
    const count=await probes()
    await writeFile(join(home,'change-account'),'')
    await button(account,'重新核对').click()
    await account.getByText(/Claude max/).first().waitFor()
    assert.doesNotMatch(await account.innerText(),/29\.1%/)
    assert.match(await account.locator('.p4').last().locator('div').nth(2).getAttribute('class')??'',/off/)
    assert.equal(await probes(),count)
    report.switched=true
    await shot(p,'18-changed')
    await save()
    // 同时保持工作区、抽屉用量面板打开，追加日志期间不手动刷新或切换界面。
    await p.keyboard.press('Escape')
    const second=await more(app)
    await second.locator('#tr button').filter({hasText:'协作网络'}).click()
    const monitor=await observerPage(app)
    await second.locator('#drawer[data-open=true]').waitFor()
    await second.locator('#drawer-grip').press('Home')
    await monitor.waitForFunction(h=>Math.abs(innerHeight-h+80)<=1,h)
    await monitor.locator('#meter').click()
    await button(monitor,'按模型').click()
    await p.locator('#meter').click()
    const surfaces=[p,monitor]
    const result=async()=>summarize(await p.evaluate(()=>window.e0.meter()))
    const check=async()=>{
      const current=await result()
      const drawer=summarize(await monitor.evaluate(()=>window.monitor.query({kind:'meter'})))
      assert.deepEqual(current,drawer)
      for(const page of surfaces){
        assert.equal(await page.locator('.ut.f span').nth(1).innerText(),String(current.requests))
        const day=await page.locator('#mday').innerText()
        const price=current.usd<.01?'<$0.01':'$'+current.usd.toFixed(2)
        assert.equal(day,price)
        assert((await page.locator('#usage .meter-cost b').innerText()).includes(price))
        assert.equal(await page.locator('#usage .ut.r').count(),Object.keys(current.model).length)
        const fields=Object.values(current.model)
        const input=fields.reduce((n,r)=>n+r.input,0)
        const cached=fields.reduce((n,r)=>n+r.cached,0)
        assert.equal(await page.locator('#usage .ut.f span').nth(3).innerText(),(cached*100/input).toFixed(1)+'%')
        for(const [model,data] of Object.entries(current.model)){
          const row=page.locator('#usage .ut.r').filter({hasText:model})
          assert.equal(await row.locator(':scope>span').nth(1).innerText(),String(data.requests))
        }
      }
      return current
    }
    const facts=async()=>await monitor.evaluate(async()=>{
      const resources=await window.monitor.query({kind:'resources'})
      const {accounts}=await window.monitor.query({kind:'weekly'})
      return {tasks:resources.resources.map(v=>[v.id,v.tokens,v.usd]),accounts:accounts.map(v=>[v.provider,v.account,v.current.tokens,v.current.usd,v.current.used,v.current.reset,v.history])}
    })
    await Promise.all(surfaces.map(page=>page.locator('.ut.f').waitFor()))
    assert.deepEqual(await check(),own)
    const unchanged=await facts()
    const state=await service.request<{cursor:number}>('status')
    const time=new Date().toISOString()
    const sessions=join(home,'.codex/sessions/2026/12/28')
    const archive=join(home,'.codex/archived_sessions')
    const project=join(home,'.claude/projects/isolated/terminal/subagents')
    for(const path of [sessions,archive,project])await mkdir(path,{recursive:true})
    const file=join(sessions,'rollout-2026-work.jsonl')
    const claudeFile=join(project,'agent-one.jsonl')
    const record=(type:string,payload:object)=>JSON.stringify({timestamp:time,type,payload})+'\n'
    const context=(model:string)=>record('turn_context',{model})
    const token=(input:number,cached:number,output:number,total:number)=>record('event_msg',{type:'token_count',
      info:{total_token_usage:{total_tokens:total},last_token_usage:{input_tokens:input,cached_input_tokens:cached,
        output_tokens:output,reasoning_output_tokens:2500,total_tokens:input+output}}})
    const first=token(2000000,1600000,200000,2200000)
    const text=record('session_meta',{id:'external-test'})+context('gpt-6.3-astra')+first+first
    const reply=(requestId:string,cwd=join(home,'terminal'))=>JSON.stringify({type:'assistant',sessionId:requestId==='e0'?'member-owned':'external',
      timestamp:time,requestId,cwd,message:{id:'model-reply',model:'claude-sonnet-4-6',
        usage:{input_tokens:100000,output_tokens:50000,cache_read_input_tokens:180000,cache_creation_input_tokens:20000}}})+'\n'
    const waitForRows=async(start:number,delta:number)=>{
      if(before){await wait(5250);assert.deepEqual(await check(),own);return null}
      const times=await Promise.all(surfaces.map(async page=>{
        await page.waitForFunction(target=>document.querySelector('.ut.f span:nth-child(2)')?.textContent===String(target),own.requests+delta,{timeout:5000})
        return Date.now()-start
      }))
      assert(Math.max(...times)<=5000)
      return times
    }
    const verify=(current:ReturnType<typeof summarize>,model:string,input:number,cached:number,output:number,requests:number,cost:number)=>{
      const old=own.model[model]
      const row=current.model[model]
      assert.equal(row.input-(old?.input??0),input)
      assert.equal(row.cached-(old?.cached??0),cached)
      assert.equal(row.output-(old?.output??0),output)
      assert.equal(row.tokens-(old?.tokens??0),input+output)
      assert.equal(row.requests-(old?.requests??0),requests)
      assert(Math.abs(row.usd-(old?.usd??0)-cost)<1e-8)
    }
    const started=Date.now()
    await Promise.all([writeFile(file,text),writeFile(claudeFile,reply('a')+reply('a')),
      writeFile(join(project,'agent-member.jsonl'),reply('e0',join(home,'data/work/core')))])
    report.firstMs=await waitForRows(started,2)
    const firstResult=await check()
    report.first=firstResult
    if(!before){
      verify(firstResult,'gpt-6.3-astra',2000000,1600000,200000,1,11.84)
      verify(firstResult,'claude-sonnet-4-6',300000,180000,50000,1,1.164)
    }
    await shot(p,'19-first')
    const packed=join(archive,'rollout-pack.jsonl.zst')
    const moved=join(archive,'rollout-copy.jsonl')
    await writeFile(packed,zstdCompressSync(text))
    await rename(file,moved)
    await wait(2250)
    assert.deepEqual(await check(),firstResult)
    const appended=Date.now()
    const next=context('gpt-6.2-sol')+token(300000,200000,10000,2510000)
    await Promise.all([appendFile(packed,zstdCompressSync(next)),appendFile(claudeFile,reply('b')+reply('b'))])
    report.appendMs=await waitForRows(appended,4)
    const all=await check()
    if(!before){
      verify(all,'gpt-6.3-astra',2000000,1600000,200000,1,11.84)
      verify(all,'gpt-6.2-sol',300000,200000,10000,1,.32)
      verify(all,'claude-sonnet-4-6',600000,360000,100000,2,2.328)
      assert.equal(all.tokens-own.tokens,3210000)
    }
    report.combined=all
    console.log('面板显示耗时（毫秒）',report.firstMs,report.appendMs,'今日累计',all.tokens)
    await shot(p,'19-work')
    await shot(second,'19-drawer',true)
    for(const [i,page] of surfaces.entries()){
      await button(page.locator('#umetric'),'Token').click()
      assert(await page.locator('#uchart .segment').count()>=Object.keys(all.model).length)
      const row=page.locator('#usage .ut.r').filter({hasText:'claude-sonnet-4-6'})
      await row.click()
      const expanded=page.locator('#usage .uexp.open')
      await expanded.getByText(/每百万 Token/).waitFor()
      assert.equal(await expanded.locator('.price').count(),2)
      assert.equal((await expanded.innerText()).includes('使用者'),before)
      await expanded.evaluate(node=>node.scrollIntoView({block:'nearest',behavior:'instant'}))
      await shot(i?second:p,i?'19-drawer-detail':'19-detail',!!i)
      await row.click()
      await button(page.locator('#umetric'),'请求').click()
      await button(page.locator('#urange'),'7 天').click()
      assert.equal(await page.locator('.ut.f span').nth(1).innerText(),String(all.requests))
      await button(page.locator('#urange'),'今日').click()
    }
    await Promise.all([unlink(packed),unlink(moved),unlink(claudeFile)])
    await wait(2350)
    assert.deepEqual(await check(),all)
    const after=await facts()
    assert.deepEqual(unchanged.tasks,after.tasks)
    assert.deepEqual(unchanged.accounts,after.accounts)
    assert.equal((await service.request<{cursor:number}>('status')).cursor,state.cursor)
    report.noTeamWrites=true
    report.afterRemoval=await result()
    await button(monitor,'按原任务').click()
    await monitor.locator('#usage').getByText('按原任务汇总',{exact:true}).waitFor()
    await shot(second,'19-tasks',true)
    await button(monitor,'按订阅').click()
    await shot(second,'19-week',true)
    await save()
    ;({app,page:p}=await suite.restart(sizing))
    await p.locator('#meter').click()
    await p.locator('.ut.f').waitFor()
    assert.deepEqual(await result(),all)
    await shot(p,'19-kept')
    report.afterRestart=await result()
    await save()
  }catch(e){
    await save()
    for(const [i,page] of app.context().pages().entries()){
      await page.screenshot({path:join(folder,'failure-'+i+'.jpg'),scale:'css'}).catch(()=>{})
      console.log('隔离窗口',i,(await page.locator('body').innerText().catch(()=>'')).slice(-350))
    }
    console.log('离线 CLI 状态',(await rows().catch(()=>[])).slice(-8).map(r=>Object.keys(r)))
    throw e
  }
 })
}
