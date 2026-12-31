// 浏览器访问真实临时宿主。只替换同包组件、设备认证器、Mac 签名程序和模型。
import { test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { DatabaseSync } from 'node:sqlite'
import { chmod, copyFile, mkdir, readFile, writeFile, access, unlink } from 'node:fs/promises'
import { runInNewContext } from 'node:vm'
import { createServer } from 'node:https'
import { constants, createGzip, gzipSync } from 'node:zlib'
import { createHash, X509Certificate } from 'node:crypto'
import { request } from 'node:http'
import { dirname, join, resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { setTimeout as delay } from 'node:timers/promises'
import { chromium, type Page } from 'playwright-core'
import { begin, button, desktop, relayPort } from './desktop'
import { checkKeys } from './keys'
import { checkButtons,checkTone } from './buttons'
import { awayFromMac, deliverNotices, loginItem, showingConversation } from '../src/background'

const origin='https://phone.example.test'
const output=process.env.E0_PHONE_SHOTS
async function shot(page:Page,name:string){
  await checkButtons(page,name)
  if(!output)return
  await mkdir(output,{recursive:true})
  await page.screenshot({path:join(output,name+'.png'),animations:'disabled',scale:'css'})
}

test('系统启动代理首次登记，换版后仍开启的重新登记，关闭后不自动重新登记，后台通知按前台会话分流',async t=>{
  const {mkdtemp,rm}=await import('node:fs/promises')
  const scratch=await mkdtemp(join(tmpdir(),'login-'))
  t.after(()=>rm(scratch,{recursive:true,force:true}))
  let status='disabled'
  const calls:string[]=[]
  const fake=async(action:string)=>{
    calls.push(action)
    if(action==='enable')status='enabled'
    if(action==='disable')status='disabled'
    return status
  }
  assert.equal(await loginItem(scratch,'startup','b1',fake),'enabled')
  assert.equal(await loginItem(scratch,'startup','b1',fake),'enabled')
  assert.equal(await loginItem(scratch,'startup','b2',fake),'enabled')
  assert.equal(await loginItem(scratch,'startup','b2',fake),'enabled')
  status='requires-approval'
  assert.equal(await loginItem(scratch,'startup','b2',fake),'requires-approval')
  assert.equal(await loginItem(scratch,'settings','b2',fake),'requires-approval')
  await assert.rejects(loginItem(scratch,'disable','b2',async()=>status),/撤销/)
  assert.equal(await loginItem(scratch,'disable','b2',fake),'disabled')
  assert.equal(await loginItem(scratch,'startup','b2',fake),'disabled')
  assert.equal(await loginItem(scratch,'startup','b3',fake),'disabled')
  assert.equal(await loginItem(scratch,'startup','b3',fake),'disabled')
  assert.deepEqual(calls,['enable','status','refresh','status','status','settings','disable','status','refresh','status'])
  await unlink(join(scratch,'login-agent'))
  assert.equal(await loginItem(scratch,'startup','b3',async()=>'disabled'),'failed')
  assert.equal(await loginItem(scratch,'startup','b3',fake),'enabled')
  assert.equal(calls.at(-1),'enable')
  assert(awayFromMac('locked',1)&&awayFromMac('idle',1)&&awayFromMac('active',0))
  assert(!awayFromMac('active',1))
  assert(showingConversation('g',[{focused:true,conversation:'g'}]))
  assert(!showingConversation('g',[{focused:true},{focused:true,conversation:''},{focused:false,conversation:'g'}]))
})

test('桌面启动和关窗后不因收到消息申请权限，未获准不签收',async()=>{
  const pending=[{goal_id:'g',message_id:'m',kind:'reminder' as const,created_at:1,text:'到期提醒'}]
  const calls:string[]=[]
  let granted=false
  const deliver=(windows:{focused:boolean;conversation?:string}[])=>deliverNotices(pending,windows,
    async()=>{calls.push('查询权限');return granted},
    async(_,visible)=>{calls.push(visible?'已读':'已通知');return true},()=>calls.push('系统通知'))
  assert(await deliver([{focused:false}]))
  assert(await deliver([]))
  assert(!await deliver([{focused:true,conversation:'g'}]))
  assert.deepEqual(calls,['查询权限','查询权限','已读'])
  granted=true
  assert(!await deliver([]))
  assert.deepEqual(calls.slice(-3),['查询权限','已通知','系统通知'])
})

test('冷启动和关窗后收到系统授权说明时只查通知状态，回到窗口点击后才申请',{timeout:43000},async t=>{
  const {page,restart,service}=await desktop(t)
  await begin(page)
  const again=await restart(`
    const {app,powerMonitor,dialog}=require('electron')
    global.trace=[]
    global.permission='default'
    dialog.showErrorBox=()=>global.trace.push('错误弹窗')
    powerMonitor.getSystemIdleState=()=>'active'
    app.on('browser-window-created',(_,w)=>{w.isFocused=()=>true})
    const bridge=require.resolve('./permissions.node')
    require.cache[bridge]={loaded:true,exports:{notifications(request,reply){
      global.trace.push(request?'申请':'查询')
      if(request)global.permission='denied'
      reply(global.permission)
    }}}
  `)
  const trace=():Promise<string[]>=>again.app.evaluate(()=>Reflect.get(globalThis,'trace'))
  await again.page.waitForFunction(async()=>(await window.e0.system()).notifications==='default')
  const send=()=>service.request('message.send',{goal_id:'',request_id:crypto.randomUUID(),media:[],text:'说明系统弹窗'})
  if(!await again.page.locator('#talk.open').count())await again.page.locator('#talkTile').click()
  await send()
  const body=again.page.locator('#talk .msg .tx')
  await body.filter({hasText:'文件夹权限'}).waitFor()
  await body.filter({hasText:'已送达授权说明'}).waitFor()
  assert((await trace()).every(step=>step==='查询'))
  await again.page.close()
  assert.equal(await again.app.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows().length),0)
  const before=(await trace()).length
  await send()
  const pending=()=>service.request<{kind:string;text:string}[]>('notices.pending')
  for(let i=0;i<150;i++){
    if((await pending()).some(row=>row.kind==='decision')&&(await trace()).length>before)break
    await delay(80)
  }
  assert((await pending()).some(row=>row.kind==='decision'&&row.text.includes('文件夹权限')))
  const closed=await trace()
  assert(closed.length>before&&closed.every(step=>step==='查询'))
  const next=again.app.waitForEvent('window')
  await again.app.evaluate(({app})=>{app.emit('activate')})
  const reopened=await next
  const hint=reopened.getByRole('status',{name:'通知权限提示'})
  await button(hint,'开启通知').click({timeout:8000})
  await button(hint,'打开通知设置').waitFor({timeout:8000})
  assert.deepEqual((await trace()).filter(step=>step!=='查询'),['申请'])
})

async function browser(t:TestContext,scratch:string,socketPath:string){
  // 本机 TLS 替代中转，保留原 Host 和 Origin。测试证书只给本次临时 Chrome 使用。
  const cert=join(scratch,'certificate.pem'),key=join(scratch,'fixture.pem')
  execFileSync('/usr/bin/openssl',['req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=phone.example.test',
    '-keyout',key,'-out',cert],{stdio:'ignore'})
  const transfers:{path:string;bytes:number;cache:string;cookie:boolean}[]=[]
  const server=createServer({cert:await readFile(cert),key:await readFile(key)},(req,res)=>{
    const target=request({socketPath,path:req.url,headers:req.headers,method:req.method},reply=>{
      if(req.url==='/api/changes'&&!reply.headers['content-length']&&reply.statusCode===200){
        res.writeHead(200,{...reply.headers,'content-encoding':'gzip'})
        reply.pipe(createGzip({flush:constants.Z_SYNC_FLUSH})).pipe(res)
        return
      }
      const data:Buffer[]=[]
      reply.on('data',chunk=>data.push(chunk))
      reply.on('end',()=>{
        const raw=Buffer.concat(data)
        const zip=/^(text\/(javascript|css)|application\/(json|manifest\+json))/.test(reply.headers['content-type']??'')
        const payload=zip?gzipSync(raw):raw
        const headers={...reply.headers}
        if(zip)headers['content-encoding']='gzip'
        delete headers['transfer-encoding']
        headers['content-length']=String(payload.length)
        transfers.push({path:req.url!,bytes:payload.length,cache:headers['cache-control']!,cookie:!!headers['set-cookie']})
        res.writeHead(reply.statusCode!,headers)
        res.end(payload)
      })
    })
    target.on('error',()=>{res.writeHead(502);res.end()})
    res.on('close',()=>target.destroy())
    req.pipe(target)
  })
  await new Promise<void>(done=>server.listen(relayPort,'127.0.0.1',done))
  const address=server.address()
  assert(address&&typeof address==='object')
  // 忽略所有证书错误会让 Chrome 跳过图片缓存。只让这个测试进程信任这次生成的证书。
  const spki=new X509Certificate(await readFile(cert)).publicKey.export({type:'spki',format:'der'})
  const pin=createHash('sha256').update(spki).digest('base64')
  const chrome=await chromium.launch({channel:'chrome',headless:true,env:{HOME:scratch,TMPDIR:scratch,PATH:'/usr/bin:/bin'},
    args:['--ignore-certificate-errors-spki-list='+pin,'--no-proxy-server','--disable-background-networking','--host-resolver-rules=MAP phone.example.test:443 127.0.0.1:'+address.port+', MAP * ~NOTFOUND, EXCLUDE localhost']})
  const close=async()=>{try{await chrome.close()}finally{server.closeAllConnections();server.close()}}
  const context=await chrome.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true,locale:'zh-CN'})
  const p=await context.newPage()
  p.setDefaultTimeout(6500)
  const errors:string[]=[]
  p.on('pageerror',e=>errors.push(e.message))
  t.after(()=>assert.deepEqual(errors,[]))
  const cdp=await context.newCDPSession(p)
  await cdp.send('WebAuthn.enable')
  const {authenticatorId}=await cdp.send('WebAuthn.addVirtualAuthenticator',{options:{
    protocol:'ctap2',transport:'internal',hasResidentKey:true,hasUserVerification:true,isUserVerified:true,automaticPresenceSimulation:true}})
  return {p,cdp,authenticatorId,context,close,transfers,chrome}
}

function readCode(bytes:Buffer){
  // 从真正呈现在桌面上的二维码解码，不从内部状态取配对码。
  return execFileSync('/usr/bin/swift',['-e',`
    import CoreImage
    let image=CIImage(data:FileHandle.standardInput.readDataToEndOfFile())!
    let detector=CIDetector(ofType:CIDetectorTypeQRCode,context:nil,options:[CIDetectorAccuracy:CIDetectorAccuracyHigh])!
    print((detector.features(in:image).first as? CIQRCodeFeature)?.messageString ?? "")
  `],{input:bytes,encoding:'utf8',timeout:45000}).trim()
}

const post=(p:Page,path:string,data:unknown={},csrf?:string)=>p.evaluate(async({path,data,csrf})=>{
  const token=csrf??document.querySelector<HTMLMetaElement>('meta[name=csrf]')?.content??''
  return (await fetch(path,{method:'POST',body:JSON.stringify(data),headers:{'X-e0-CSRF':token,'Content-Type':'application/json'}})).status
},{path,data,csrf})

// 只在当前临时目录内追加展示样本，群间消息、工具回执和签名仍走真实宿主。
function seed(db:DatabaseSync,total:number){
  const at=Date.now()-30000
  const rows=db.prepare("SELECT id,goal_id FROM groups WHERE kind='work' AND name='材料调查群'").get()!
  const existing=db.prepare("SELECT count(*) n FROM groups WHERE status<>'released'").get()!.n as number
  db.exec('BEGIN IMMEDIATE')
  const task=db.prepare(`INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,title,state,created_at,updated_at,origin,snapshot,progress)
    VALUES(?,?,?,?,?,'','核对材料','running',?,?,'group','{}',?)`)
  if(total===7){
    db.prepare(`INSERT INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at) VALUES('continuity','记录连续性核对','核对两份导出记录','{"roots":[]}','',?,?)`).run(at,at)
    for(const [member,desc] of [['co-1','正在安排第二轮复核'],['ve-1','正在比对两次导出的结果'],['re-1','正在搜集变更记录'],['en-1','正在检查恢复脚本'],['problems-co','正在归类今天的问题']]){
      task.run('sample-'+member,'flow-'+member,member==='problems-co'?'':'continuity',member==='problems-co'?'problems':'core',member,at,at,desc)
    }
  }
  const samples=[
    ['记录复核群','核对恢复后缺少的记录','正在比对第 9、14、15 条记录','恢复后少了三条记录，准备复核'],
    ['版本对照群','比较两版导出逻辑','正在整理版本差异表','两次导出的顺序都已复核'],
    ['桌面修复群','修复恢复时的重复写入','正在检查恢复路径','已补充重复写入的回归样本'],
    ['修复：恢复记录遗漏','修复恢复后缺少的记录','正在验证候选版本','原始用例已经通过，正在独立验证'],
  ]
  for(let i=existing;i<total;i++){
    const id='isolated-'+i,goal=i===5?rows.goal_id as string:i===6?'e0-self':'continuity'
    const [name,mission,progress,text]=samples[i-3]??['复核群 '+i,'核对第 '+i+' 批记录','正在核对第 '+i+' 批导出','已收到这一批导出材料']
    db.prepare("INSERT INTO groups(id,name,goal_id,creator,status,mission,workspace,created_at) VALUES(?,?,?,'core','active',?,'',?)").run(id,name,goal,mission,at+i)
    const member=id+'-en-'+i
    for(const [key,role,label] of [[member,'en','工程师'],[id+'-ve-'+i,'ve','复核者']])
      db.prepare("INSERT INTO members(id,group_id,role,name,status,created_at) VALUES(?,?,?,?,'active',?)").run(key,id,role,label,at)
    task.run('sample-'+i,'flow-'+i,goal,id,member,at,at,progress)
    for(let j=0;j<i%4+1;j++){
      const key='done-'+i+'-'+j
      task.run(key,'flow-'+key,goal,id,member,at-5000,at-1000,'已复核')
      db.prepare("UPDATE tasks SET state='done' WHERE id=?").run(key)
    }
    db.prepare("INSERT INTO handoffs(id,task_id,goal_id,sender,recipient,text,created_at,kind,source_job) VALUES(?,?,?,?,?,?,?,'review','')").run('note-'+i,'sample-'+i,goal,'en-'+i,'ve-'+i,text,at-800)
  }
  db.exec('COMMIT')
}
function append(db:DatabaseSync,start:number,count:number){
  const insert=db.prepare(`INSERT INTO messages(id,at,goal_id,member_id,role,text,kind,reply_to) VALUES(?,?,'continuity',?,?,?,?,?)`)
  const at=Date.now()-count*400
  db.exec('BEGIN IMMEDIATE')
  for(let i=start;i<start+count;i++){
    const reply=i%2===1
    insert.run('log-'+i,at+400*(i-start),reply?'co-1':'',reply?'core':'human',
      reply?'已核对这一批记录，共 27 条，顺序一致。':'核对第 '+(i/2+1)+' 批导出记录',reply?'answer':'message',reply?'log-'+(i-1):'')
  }
  db.exec('COMMIT')
}

async function liveFlow(t:TestContext,mac:Page,p:Page,root:string,transcript:string){
  const send=async(text:string)=>{
    await p.getByLabel('消息',{exact:true}).fill(text)
    const result=p.waitForResponse(r=>r.url().endsWith('/api/send'))
    await button(p,'发送').click()
    assert.equal((await result).status(),200)
  }
  const live=button(p,'动态')
  await p.setViewportSize({width:390,height:844})
  await send('持续整理复核材料')
  for(let i=0;i<180;i++){
    if(await access(transcript+'.ready').then(()=>true,()=>false))break
    await delay(80)
  }
  await access(transcript+'.ready')
  const db=new DatabaseSync(join(root,'e0.sqlite'))
  db.exec('PRAGMA busy_timeout=5000')
  try{
    seed(db,7)
    append(db,0,320)
    await p.reload()
    await live.click()
    await p.locator('.vgc[data-g="isolated-3"]').waitFor()
    await mac.reload()
    await mac.locator('[data-k="isolated-3"]').waitFor()
    assert.equal(await mac.locator('#card').count(),0)
    // 此夹具的七个群都是常驻群。Mac 读左栏的成员行，手机仍读动态卡。
    const residents=mac.locator('.home .core[data-k]')
    assert.equal(await residents.count(),7)
    assert.equal(await mac.locator('.stage .gcard').count(),0)
    const team=residents.filter({hasText:'材料调查群'})
    await team.scrollIntoViewIfNeeded()
    const id=await team.getAttribute('data-k')
    assert(id)
    await Promise.all([p,mac].map(page=>page.evaluate(selector=>{
      const observer=new MutationObserver(()=>{
        const lines=document.querySelectorAll(selector)
        if([...lines].some(n=>n.clientWidth&&n.textContent?.includes('cargo test --test delivery'))){
          document.body.dataset.receipt=String(Date.now())
          observer.disconnect()
        }
      })
      observer.observe(document.body,{childList:true,subtree:true,characterData:true,attributes:true,attributeFilter:['title']})
    },page===mac?'.home [data-k="'+id+'"] .mrow':'.vgc[data-g="'+id+'"] .va')))
    await writeFile(transcript+'.go','回执')
    await Promise.all([p,mac].map(async page=>{
      try{await page.waitForFunction(()=>!!document.body.dataset.receipt)}
      catch(e){
        const line=await (page===mac?team:p.locator('.vgc[data-g="'+id+'"]')).allInnerTexts()
        const events=db.prepare("SELECT seq,kind,member_id,action_id FROM events WHERE group_id=(SELECT id FROM groups WHERE name='材料调查群') ORDER BY seq DESC LIMIT 6").all()
        throw Error((page===mac?'Mac':'手机')+' 未见回执 '+JSON.stringify({line,events}),{cause:e})
      }
    }))
    const view=await mac.evaluate(()=>window.e0.read({goal_id:''}))
    const group=view.collaboration!.cards!.find(g=>g.name==='材料调查群')!
    const member=group.members.find(m=>m.activity?.action.includes('cargo test'))!
    const ms=await Promise.all([mac,p].map(async page=>Number(await page.locator('body').getAttribute('data-receipt'))-member.activity!.since))
    t.diagnostic('同一工具回执到达 Mac 和手机行的延迟为 '+ms.join('、')+' 毫秒')
    assert(ms.every(n=>n>=0&&n<1000))
    const target=p.locator('[data-g="'+group.id+'"]')
    for(const width of [390,430]){
      await p.setViewportSize({width,height:width===390?844:932})
      await p.locator('.lv').evaluate(el=>el.scrollTop=0)
      await delay(580)
      await shot(p,'21-动态-'+width)
      await target.locator('.vhd').click()
      const active=target.locator('.vmr').filter({hasText:'cargo test'}).first()
      await active.click()
      await active.locator('.vo').filter({hasText:'已通过 18 项'}).waitFor()
      assert.equal(await active.locator('.vtl span:visible').count(),6)
      await delay(590)
      await target.evaluate(el=>el.scrollIntoView({block:'center'}))
      assert(await active.evaluate(el=>{
        const r=el.getBoundingClientRect(),box=el.closest('.vfull')!.getBoundingClientRect()
        return r.top>=box.top-1&&r.bottom<=box.bottom+1
      }),'成员展开后命令行和六步均在卡片内')
      await shot(p,'21-成员展开-'+width)
      await target.locator('.vhd').click()
      await button(p,'目标').click()
      await shot(p,'21-目标-'+width)
      await button(p.locator('.gs'),'完成').click()
    }
    const session=await mac.context().newCDPSession(mac)
    for(const [width,height] of [[1280,800],[1680,1050],[1920,1080],[2560,1050]]){
      await session.send('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:false})
      await delay(900)
      const bounds=await residents.evaluateAll(nodes=>nodes.map(el=>{
        el.scrollIntoView({block:'center',behavior:'instant'})
        const box=el.closest('.home')!.getBoundingClientRect(),r=el.getBoundingClientRect()
        return {id:el.getAttribute('data-k'),inside:r.left>=box.left&&r.right<=box.right+.5&&r.top>=box.top-.5&&r.bottom<=box.bottom+.5,
          width:el.scrollWidth-el.clientWidth}
      }))
      assert(bounds.length===7&&bounds.every(b=>b.inside&&b.width<=1),JSON.stringify(bounds))
      await mac.locator('.home').evaluate(el=>el.scrollTop=0)
      await shot(mac,'24-画布-'+width)
    }
    await session.send('Emulation.clearDeviceMetricsOverride')
    await session.detach()
    await writeFile(transcript+'.end','继续')
    await p.getByRole('button',{name:/^对话/}).first().click()
    await p.locator('.tab').filter({hasText:'记录连续性核对'}).click()
    await p.locator('[data-message=log-319]').waitFor()
    await p.context().setOffline(true)
    await p.locator('.offline').waitFor()
    assert(await button(p,'发送').isDisabled())
    await shot(p,'20-断线-430')
    append(db,320,142)
    seed(db,20)
    await p.context().setOffline(false)
    await p.locator('[data-message=log-461]').waitFor()
    const ids=await p.locator('.feed section').evaluateAll(rows=>rows.map(el=>el.getAttribute('data-round')))
    assert.deepEqual(ids,Array.from({length:101},(_,i)=>'log-'+(260+i*2)))
    const macIds=(await mac.evaluate(()=>window.e0.read({goal_id:'continuity'}))).messages.map(m=>m.id)
    assert.deepEqual(ids.slice(-30),macIds.filter((_,i)=>i%2===0))
    await live.click()
    await p.waitForFunction(()=>document.querySelectorAll('.lv .vgc').length===20)
    const frames=await p.locator('.lv').evaluate(async el=>{
      let prev=performance.now(),max=0
      for(let i=0;i<60;i++){
        await new Promise<void>(r=>requestAnimationFrame(()=>r()))
        el.scrollTop=(el.scrollHeight-el.clientHeight)*i/59
        const now=performance.now();max=Math.max(max,now-prev);prev=now
      }
      return {max:Math.round(max),offset:el.scrollTop}
    })
    assert(frames.offset>650)
    t.diagnostic('20 群、462 条消息滚动 60 帧，最长帧间隔 '+frames.max+' 毫秒')
    await shot(p,'21-二十群滚动-430')
    await p.getByRole('button',{name:/^对话/}).first().click()
    await p.locator('.now').click()
    assert(await p.locator('.now.open .row').count()>10)
    await shot(p,'21-此刻-430')
    await p.locator('.now').click()
    await send('询问材料版本')
    await button(p,'第二版').waitFor()
    await checkTone(button(p,'第一版'),'primary',38)
    await checkTone(button(p,'第二版'),'option',38)
    await checkTone(button(p.locator('.dec'),'回复…'),'normal',38)
    for(const width of [390,430]){
      await p.setViewportSize({width,height:width===390?844:932})
      assert(await button(p,'第二版').evaluate(el=>{
        const r=el.getBoundingClientRect(),box=el.closest('.feed')!.getBoundingClientRect()
        return r.top>=box.top&&r.bottom<box.bottom
      }),'提问和选项在输入框上方')
      await shot(p,'21-对话-'+width)
    }
    await button(p,'第二版').click()
    await p.locator('.bub').filter({hasText:'第二版'}).waitFor()
    const response=await mac.evaluate(()=>window.e0.read({goal_id:'continuity'}))
    assert(response.decisions.some(d=>d.answer==='第二版'))
    await p.locator('.tx').filter({hasText:'按第二版核对'}).waitFor()
    await button(p,'引用回复').last().click()
    await p.locator('.rep').filter({hasText:'按第二版核对'}).waitFor()
    await send('请核实这条回复')
    await p.locator('article.me .qt').filter({hasText:'按第二版核对'}).waitFor()
    await shot(p,'21-引用-430')
    await p.locator('input[type=file]').setInputFiles(resolve('dist/icon.png'))
    await p.locator('.pictures img').waitFor()
    await send('附上核对图片')
    await p.locator('img.picture').waitFor()
    await shot(p,'21-图片-430')
    await send('提议对照线上资料')
    await p.locator('.dec.prop').filter({hasText:'写入资料目录'}).getByText('不采纳').click()
    await p.locator('.dec.done').filter({hasText:'写入资料目录'}).waitFor()
    await send('提议对照线上资料')
    await p.locator('.dec.prop').filter({hasText:'写入资料目录'}).getByText('去确认').click()
    await p.locator('.cs .diff').waitFor()
    await p.waitForFunction(()=>document.querySelector('.tab.on .n')?.textContent==='1')
    await button(p.locator('.cs'),'不采纳').click()
    await p.locator('.cs .done-l').filter({hasText:'已不采纳'}).waitFor()
    await button(p.locator('.cs'),'完成').click()
    assert.equal(await p.locator('.tab.on .n').count(),0)
    await p.locator('section:last-child .dec.done').filter({hasText:'写入资料目录'}).waitFor()
    await send('提议增加付费额度')
    await p.locator('.dec.prop').filter({hasText:'写入归档目录'}).getByText('去确认').click()
    await p.locator('.cs .diff').filter({hasText:'资料'}).waitFor()
    const proposal=await mac.evaluate(async()=>{
      const view=await window.e0.read({goal_id:'continuity'})
      const {id,digest}=view.approval!.pending.find(a=>a.goal_id==='continuity')!
      return {id,digest}
    })
    await p.evaluate(()=>{
      new MutationObserver((_,obs)=>{
        if(document.querySelector('.cs .done-l')?.textContent?.includes('Mac Touch ID')){
          document.body.dataset.applied=String(Date.now());obs.disconnect()
        }
      }).observe(document.body,{subtree:true,childList:true,characterData:true})
    })
    await mac.evaluate(data=>window.e0.confirm({action:'approve',...data}),proposal)
    await p.waitForFunction(()=>document.body.dataset.applied)
    const resolved=db.prepare("SELECT resolved_at FROM proposals WHERE id=? AND state='applied'").get(proposal.id)!
    const elapsed=Number(await p.locator('body').getAttribute('data-applied'))-Number(resolved.resolved_at)
    t.diagnostic('Mac 确认落库到手机显示已确认 '+elapsed+' 毫秒')
    assert(elapsed>=0&&elapsed<1000)
    await shot(p,'22-Mac确认后手机-430')
    await button(p.locator('.cs'),'完成').click()
    await p.locator('section:last-child .tx').filter({hasText:'处理完成'}).waitFor()
    await send('提议缩小核对范围')
    await p.locator('.dec.prop').filter({hasText:'只比对第二轮'}).getByText('去确认').click()
    await p.locator('.cs .diff').filter({hasText:'只核对第二轮的导出记录'}).waitFor()
    await checkTone(button(p.locator('.cs'),'不采纳'),'normal',38)
    await checkTone(button(p.locator('.cs'),'确认采纳'),'confirm',38)
    await shot(p,'21-普通提议-430')
    const goalText=()=>db.prepare("SELECT goal FROM goals WHERE id='continuity'").get()?.goal
    assert.equal(goalText(),'核对两份导出记录')
    await button(p.locator('.cs'),'确认采纳').click()
    await p.locator('.cs .done-l').filter({hasText:'已批准'}).waitFor()
    assert.equal(goalText(),'只核对第二轮的导出记录')
    await button(p.locator('.cs'),'完成').click()
    await button(p,'目标').click()
    const row=p.locator('.gr').filter({hasText:'记录连续性核对'})
    for(const [action,next] of [['暂停','人工暂停'],['恢复','推进中'],['终止','已终止']]){
      await button(row,action).click()
      if(action!=='恢复')await button(row,'确认'+action).click()
      await row.locator('small').filter({hasText:next}).waitFor()
      const status=await mac.evaluate(async()=>(await window.e0.read({goal_id:'continuity'})).goals.find(g=>g.id==='continuity')?.status)
      assert.equal(status,next)
    }
    await button(p.locator('.gs'),'完成').click()
  }finally{
    db.close()
    await writeFile(transcript+'.end','结束')
  }
}

// 宿主的加密和订阅验证在 Rust 里完成。这里跑真实页面和推送脚本，替换浏览器的系统弹窗和推送服务。
async function reminder(p:Page){
  const script=await p.evaluate(async()=>{
    Object.defineProperty(window,'Notification',{value:{permission:'default',async requestPermission(){
      document.body.dataset.asked=(Number(document.body.dataset.asked||0)+1).toString()
      return this.permission='denied'
    }}})
    Object.defineProperty(window,'PushManager',{value:Object})
    Object.defineProperty(navigator,'serviceWorker',{value:{
      async getRegistration(){return undefined},
      async register(url:string){if(!/^\/sw-[a-f0-9]+\.js$/.test(url))throw Error(url)},
      ready:Promise.resolve({pushManager:{async subscribe(opts:PushSubscriptionOptions){
        if(!opts.userVisibleOnly||opts.applicationServerKey?.byteLength!==65)throw Error('推送密钥错误')
        return {toJSON(){return {endpoint:'https://push.invalid/test'}}}
      }}}),
    }})
    return (await fetch(document.querySelector<HTMLMetaElement>('meta[name=worker]')!.content)).text()
  })
  await button(p,'这台手机').click()
  await p.getByText(/系统通知框点/).waitFor()
  await shot(p,'23-打开提醒-430')
  assert.equal(await p.locator('body').getAttribute('data-asked'),null)
  await button(p,'打开提醒').click()
  await p.getByText(/设置 → 通知 → e0/).waitFor()
  await shot(p,'27-通知被拒-430')
  await button(p,'重新检查').click()
  assert.equal(await p.locator('body').getAttribute('data-asked'),'1')
  await p.evaluate(()=>{
    Reflect.set(Notification,'permission','granted')
    window.dispatchEvent(new Event('focus'))
  })
  await p.route('**/api/subscribe',r=>r.fulfill({json:{subscribed:true}}),{times:1})
  await button(p,'打开提醒').click()
  await button(p,'已打开提醒').waitFor()
  assert.equal(await p.locator('body').getAttribute('data-asked'),'1')
  await shot(p,'23-订阅完成-430')
  const listeners:Record<string,(e:object)=>void>={}
  let destination='',page=''
  runInNewContext(script,{URLSearchParams,self:{
    addEventListener:(type:string,fn:(e:object)=>void)=>listeners[type]=fn,
    registration:{showNotification:(title:string,options:NotificationOptions)=>{
      assert.equal(title,'协调者')
      assert.equal(options.body,'已核对这一批记录。')
      destination=options.data
    }},
    clients:{openWindow:(url:string)=>page=url},
  }})
  const click=(data:object)=>{
    listeners.push({data:{json:()=>({title:'协调者',body:'已核对这一批记录。',goal_id:'continuity',...data})},waitUntil(){}})
    listeners.notificationclick({notification:{close(){},data:destination},waitUntil(){}})
    return page
  }
  assert.equal(click({group_id:'isolated-3'}),'/?goal=continuity&group=isolated-3')
  assert.equal(click({message_id:'log-311'}),'/?goal=continuity&message=log-311')
  await p.goto(origin+page)
  await p.locator('[data-target][data-round="log-310"] [data-message="log-311"]').waitFor()
  await shot(p,'23-提醒回到原对话-430')
}

async function simulateRegion(dir:string,loc:string){
  for(const name of ['chatgpt.com','api.anthropic.com'])await writeFile(join(dir,'trace',name),'h='+name+'\nloc='+loc+'\n')
}

async function prepareRelay(dir:string){
  await mkdir(join(dir,'trace'))
  await simulateRegion(dir,'US')
  const helper=join(dir,'e0d/target/debug/e0-relay')
  await mkdir(dirname(helper),{recursive:true})
  await copyFile(resolve('../e0d/tests/fixtures/phone-relay.sh'),helper)
  await chmod(helper,0o700)
  return dirname(helper)
}

async function waitForRelay(page:Page){
  for(let i=0;i<100;i++){
    const state=await page.evaluate(()=>window.e0.phone('status'))
    assert.equal(state.error,'')
    if(state.listening)return
    await delay(50)
  }
  assert.fail('等待隔离中转就绪超时')
}

test('手机访问先配好服务器，登记本机密钥后回到扫码入口',async t=>{
  const {page}=await desktop(t,'phone.cjs',async dir=>{await prepareRelay(dir)})
  await begin(page)
  await page.evaluate(host=>window.e0.connectPhone('test-server',host),new URL(origin).host)
  await waitForRelay(page)
  await page.evaluate(()=>window.e0.phone('disable'))
  await button(page,'设置').click()
  await page.locator('#card .row').filter({hasText:'手机访问'}).click()
  const dialog=page.getByRole('dialog')
  await button(dialog,'登记签名密钥').click()
  await button(dialog,'取消').click()
  await button(dialog,'登记签名密钥').click()
  await dialog.locator('.primary').click()
  await dialog.getByRole('checkbox').click()
  await button(dialog,'完成').click()
  await button(dialog,'添加手机').waitFor()
  assert.equal(await dialog.locator('input,.phone-pair,.codes').count(),0)
  await button(dialog,'添加手机').click()
  await dialog.getByAltText('手机配对二维码').waitFor()
  await button(dialog,'取消配对').click()
  await button(dialog,'关闭手机访问').click()
  await button(dialog,'关闭手机访问').waitFor({state:'detached'})
  await button(dialog,'添加手机').waitFor()
  const status=await page.evaluate(()=>window.e0.phone('status'))
  assert(!status.enabled&&!status.listening&&!status.pending&&!status.devices.length)
})

test('手机与 Mac 配对、通行密钥、签名、实时动态、断线补读与撤销',{timeout:160000},async t=>{
  let cleanup=async()=>{}
  t.after(()=>cleanup())
  const {app,page:mac,root,transcript}=await desktop(t,'phone.cjs',async dir=>{
    const path=await prepareRelay(dir)
    for(const step of ['conflict','dns'])await writeFile(join(path,step),'')
  })
  const scratch=dirname(root)
  const component=join(scratch,'e0d/target/debug')
  const metrics=await mac.context().newCDPSession(mac)
  await metrics.send('Emulation.setDeviceMetricsOverride',{width:1280,height:800,deviceScaleFactor:1,mobile:false})
  await begin(mac)
  await checkKeys(mac,root,'enroll')
  await button(mac,'设置').click()
  await mac.locator('#s-settings').getByText('登录时启动',{exact:true}).click()
  await mac.locator('#card .row').filter({hasText:'登录时启动宿主'}).scrollIntoViewIfNeeded()
  await delay(600)
  await shot(mac,'25-登录启动设置-Mac')
  await button(mac,'返回设置').click()
  const phone=mac.locator('#card .row').filter({hasText:'手机访问'})
  await phone.click()
  const dialog=mac.getByRole('dialog')
  const connect=button(dialog,'连接服务器')
  await connect.waitFor()
  await assert.rejects(access(join(component,'started')))
  await dialog.getByLabel('服务器的 SSH 登录').fill('test-server')
  await dialog.getByLabel('给 e0 用的子域名').fill(new URL(origin).host)
  await checkTone(connect,'primary')
  await shot(mac,'34-连接服务器-Mac')
  await connect.click()
  const approveSite=button(dialog,'同意并继续')
  await approveSite.waitFor()
  assert.equal(await dialog.locator('pre').count(),1)
  await checkTone(approveSite,'confirm')
  await shot(mac,'34-已有网站确认-Mac')
  await approveSite.click()
  await dialog.getByText(/CAA 0 issue/).waitFor()
  assert.equal(await dialog.locator('pre').count(),2)
  for(const theme of ['dark','light']){
    await mac.evaluate(value=>{document.documentElement.dataset.theme=value},theme)
    for(const record of await dialog.locator('pre').all())await checkTone(record,['var(--field)','var(--ink)'])
  }
  await shot(mac,'34-DNS设置-Mac')
  await button(dialog,'后台继续').click()
  await dialog.waitFor({state:'hidden'})
  assert.equal((await mac.evaluate(()=>window.e0.phone('status'))).setup?.state,'dns')
  await phone.getByText('等域名解析',{exact:true}).waitFor()
  await phone.click()
  await dialog.getByText('等域名解析',{exact:true}).waitFor()
  await dialog.getByText(/CAA 0 issue/).waitFor()
  await mac.keyboard.press('Escape')
  await dialog.waitFor({state:'hidden'})
  await writeFile(join(component,'confirmed'),'')
  await waitForRelay(mac)
  await phone.getByText('可以扫码连接',{exact:true}).waitFor()
  await phone.click()
  const add=button(dialog,'添加手机')
  await add.waitFor()
  await checkTone(add,'primary')
  assert.equal(await dialog.locator('img[alt="手机配对二维码"]').count(),0)
  await shot(mac,'35-添加手机前-Mac')
  const missing=join(root,'missing-signature')
  await writeFile(missing,'')
  await assert.rejects(mac.evaluate(()=>window.e0.confirm({action:'phone',enable_only:false})),/signature|签名/)
  await unlink(missing)
  const unsigned=await mac.evaluate(()=>window.e0.phone('status'))
  assert(!unsigned.enabled&&!unsigned.pending&&!unsigned.devices.length)
  // 服务器已经配置，但中转未运行。打开面板不授权，添加手机一次就接通并签名。
  await button(dialog,'完成').click()
  await mac.evaluate(()=>window.e0.phone('disable'))
  await phone.click()
  await add.waitFor()
  assert.equal(await dialog.locator('input,.phone-address,.phone-pair').count(),0)
  assert.equal(await button(dialog,'重新连接').count(),0)
  assert(!(await mac.evaluate(()=>window.e0.phone('status'))).listening)
  await add.click()
  const qr=dialog.locator('img[alt="手机配对二维码"]')
  // 页面缩放后按元素的 CSS 坐标裁图会截掉部分二维码，直接识别桌面实际呈现的整帧。
  await qr.evaluate((img:HTMLImageElement)=>img.decode())
  const frame=await (await app.browserWindow(mac)).evaluate(async win=>
    (await win.webContents.capturePage()).toPNG().toString('base64'))
  const url=readCode(Buffer.from(frame,'base64'))
  await shot(mac,'35-配对二维码-Mac')
  assert(url.startsWith(origin+'/pair#pair=')&&url.length>origin.length+40,'桌面二维码必须能读出一次性地址')
  const local=await readFile(join(component,'proxy'),'utf8')
  assert(local.startsWith(join(process.env.E0_REPLAY_TMP??'/private/tmp','e0-phone-')))
  const {p,cdp,authenticatorId,context,close,transfers,chrome}=await browser(t,scratch,local)
  cleanup=close
  const res=await p.goto(origin)
  assert.equal(res?.status(),200)
  await button(p,'登录').waitFor()
  assert(!(await p.content()).includes('改进 e0'))
  await checkTone(button(p,'登录'),'primary',38)
  await shot(p,'20-登录-390')
  for(const path of ['/api/view','/api/changes','/api/review','/api/control','/api/send','/api/confirm','/api/revoke','/api/subscribe','/rpc']){
    assert.equal(await post(p,path),401,path)
  }
  for(const path of ['/phone.js','/manifest.webmanifest','/sw.js','/icon.png','/phone-assets.json','/main.cjs']){
    assert.equal(await p.evaluate(async path=>(await fetch(path)).status,path),404)
  }
  const calls:string[]=[]
  p.on('request',req=>{if(req.url().includes('/pair/')||req.url().endsWith('/login'))calls.push(new URL(req.url()).pathname)})
  await p.goto(url)
  const pair=button(p,'创建通行密钥')
  await p.waitForFunction(()=>!document.querySelector('button')?.disabled)
  await checkTone(pair,'primary',38)
  await shot(p,'35-存储通行密钥')
  transfers.length=0
  await pair.click()
  await p.locator('.tb').waitFor()
  assert.deepEqual(calls,['/pair/start','/pair/finish'])
  const logo=p.locator('.logo-btn img.logo')
  assert.equal(await logo.evaluate(async (img:HTMLImageElement)=>{await img.decode();return img.naturalWidth}),180)
  await p.getByText(/要在 iPhone 上收到提醒/).waitFor()
  await shot(p,'35-添加到主屏幕')
  const cold=transfers.filter(row=>!row.path.startsWith('/pair/'))
  const bytes=cold.reduce((n,row)=>n+row.bytes,0)
  assert(cold.some(x=>x.path==='/api/view'))
  assert(cold.some(x=>x.path.startsWith('/lake-')))
  for(const x of cold){
    if(x.path==='/'||x.path.startsWith('/api/'))assert.equal(x.cache,'no-store')
    else{
      assert.match(x.path,/^\/[a-z]+-[\da-z]+\.(css|js|png|jpg|webmanifest)$/i)
      assert.equal(x.cache,'public, max-age=31536000, immutable')
      assert(!x.cookie&&!x.path.startsWith('/home-'))
    }
  }
  assert(bytes<=300000,'手机冷启动传输 '+bytes)
  t.diagnostic('首次进入对话传输 '+bytes+' 字节，含页面与快照，静态资源 '+cold.filter(x=>!x.cookie).length+' 项')
  const warm:number[]=[]
  for(let i=0;i<3;i++){
    transfers.length=0
    const start=Date.now()
    await p.goto(origin)
    await p.locator('.now').waitFor()
    warm.push(Date.now()-start)
    await delay(300)
    assert.deepEqual(transfers.filter(x=>x.path!=='/api/changes').map(x=>x.path),['/','/api/view'])
    assert.equal(await p.locator('.first-visit').count(),0)
  }
  t.diagnostic('本机模拟中转三次复开到对话显示 '+warm.join('、')+' 毫秒')
  const home=await context.newPage()
  await home.addInitScript(()=>{
    Object.defineProperty(navigator,'standalone',{value:true})
    Object.defineProperty(window,'Notification',{value:{permission:'default',async requestPermission(){
      localStorage.setItem('asked',String(Number(localStorage.getItem('asked'))+1))
      return this.permission='denied'
    }}})
  })
  await home.goto(origin)
  await home.getByText(/iPhone 会询问是否允许通知/).waitFor()
  assert.equal(await home.evaluate(()=>localStorage.getItem('asked')),null)
  await shot(home,'35-主屏幕首次打开')
  await button(home,'打开提醒').click()
  await home.locator('.first-visit').waitFor({state:'hidden'})
  await home.reload()
  await home.locator('.now').waitFor()
  assert.equal(await home.locator('.first-visit').count(),0)
  assert.equal(await home.evaluate(()=>localStorage.getItem('asked')),'1')
  await home.close()
  const second=await chrome.newPage({viewport:{width:390,height:844},isMobile:true})
  await second.goto(url)
  await second.getByText('这张二维码已用过，请在 Mac 上点「添加手机」重新生成。').waitFor({timeout:4000})
  await shot(second,'35-二维码已用过')
  await second.close()
  const status=await mac.evaluate(()=>window.e0.phone('status'))
  assert(status.enabled&&!status.pending&&status.devices.length===1&&status.devices[0].name==='iPhone')
  await dialog.getByText('iPhone',{exact:true}).waitFor()
  const cookies=await context.cookies()
  const cookie=cookies.find(c=>c.name==='__Host-e0-session')
  assert(cookie?.secure&&cookie.httpOnly&&cookie.sameSite==='Strict'&&cookie.expires>Date.now()/1000+29*86400)
  await dialog.getByText(/已连接 \d+ 台 iPhone/).waitFor()
  await shot(mac,'25-手机访问与电源-Mac')
  await button(dialog,'完成').click()
  await mac.keyboard.press('Escape')
  await simulateRegion(scratch,'CN')
  for(const page of [mac,p]){
    await page.locator('.model-warning').filter({hasText:'模型请求的出口在 CN，不在服务商支持的地区。成员已暂停调用模型，出口恢复后自动继续。'}).waitFor()
    await shot(page,page===mac?'38-出口暂停-Mac':'38-出口暂停-手机')
  }
  await simulateRegion(scratch,'US')
  for(const page of [mac,p])await page.locator('.model-warning').waitFor({state:'hidden'})
  assert.equal(await post(p,'/api/view',{},'wrong-csrf'),403)
  const csrf=await p.locator('meta[name=csrf]').getAttribute('content')
  const wrongOrigin=await new Promise<number|undefined>((resolve,reject)=>{
    const req=request({socketPath:local,path:'/api/view',method:'POST',headers:{
      Host:new URL(origin).host,Origin:'https://other.example.test',Cookie:cookie.name+'='+cookie.value,
      'X-E0-CSRF':csrf!,'Content-Type':'application/json',
    }},res=>{res.resume();resolve(res.statusCode)})
    req.on('error',reject)
    req.end('{}')
  })
  assert.equal(wrongOrigin,403)
  for(const method of ['rpc','model.set','members','approval.key_start','phone.begin','study','grant','config.read','monitor']){
    assert.equal(await post(p,'/api/'+method),404,method)
  }
  assert.equal(await post(p,'/api/control',{action:'grant',request_id:'bad',id:'',grant:{roots:['/']}}),409)
  assert.equal(await post(p,'/api/send',{request_id:'bad',text:'禁止附加授权',goal_id:'',grant:{}}),409)
  await shot(p,'21-初次登录-390')
  const shared=join(scratch,'资料')
  await mkdir(shared)
  const grant=await mac.evaluate(dir=>window.e0.control({action:'grant',id:'',request_id:crypto.randomUUID(),rev:1,grant:{roots:[dir]}}),shared) as {id:string}
  const approve=p.getByRole('button',{name:'去确认'})
  await approve.click()
  await p.getByLabel('差异原文').getByText(/资料/).waitFor()
  await checkTone(button(p,'用面容确认'),'confirm',38)
  await shot(p,'22-确认-390')
  await p.setViewportSize({width:430,height:932})
  await shot(p,'22-确认-430')
  await mac.locator('#talkTile').click()
  await button(mac.locator('#talk'),'查看差异并确认').first().click()
  await dialog.getByLabel('差异原文').waitFor({state:'attached'})
  const confirm=button(p,'用面容确认')
  const signed=async()=>{
    const response=p.waitForResponse(r=>r.url().endsWith('/api/confirm'))
    await confirm.click()
    return response
  }
  for(const bits of [{isBogusSignature:true},{isBadUV:true}]){
    await cdp.send('WebAuthn.setResponseOverrideBits',{authenticatorId,...bits})
    assert.equal((await signed()).status(),409)
    await p.getByRole('alert').click()
  }
  await cdp.send('WebAuthn.setResponseOverrideBits',{authenticatorId})
  await p.route('**/api/confirm',r=>r.continue({postData:JSON.stringify({...r.request().postDataJSON(),digest:'0'.repeat(64)})}),{times:1})
  assert.equal((await signed()).status(),409)
  await p.getByRole('alert').click()
  await mac.evaluate(()=>{
    new MutationObserver((_,obs)=>{
      if(document.querySelector('dialog')?.textContent?.includes('iPhone 面容')){
        document.body.dataset.applied=String(Date.now());obs.disconnect()
      }
    }).observe(document.body,{subtree:true,childList:true,characterData:true})
  })
  const start=Date.now()
  const accepted=await signed()
  assert.equal(accepted.status(),200)
  await mac.waitForFunction(()=>document.body.dataset.applied)
  const latency=Number(await mac.locator('body').getAttribute('data-applied'))-start
  assert(latency>=0&&latency<1000,'Mac 确认同步用时 '+latency+' 毫秒')
  t.diagnostic('手机确认到 Mac 显示已确认 '+latency+' 毫秒')
  const proof=accepted.request().postDataJSON()
  assert.equal(proof.id,grant.id)
  assert.equal(await post(p,'/api/confirm',proof),409)
  await p.locator('.cs .done-l').filter({hasText:'iPhone 面容'}).waitFor()
  await shot(p,'22-已确认-430')
  await shot(mac,'22-已确认-Mac')
  await button(p.locator('.cs'),'完成').click()
  await button(dialog,'稍后').click()
  await mac.locator('#fold').click()
  await metrics.send('Emulation.clearDeviceMetricsOverride')
  await metrics.detach()
  await liveFlow(t,mac,p,root,transcript)
  await reminder(p)
  for(const [unavailable,message] of [['sleep','Mac 睡着了'],['stopped','e0 没在运行']]){
    // 刷新前的页面也在长轮询。保持不可用状态直到新页面显示提示，再恢复服务。
    await p.route('**/api/changes',r=>r.fulfill({json:{unavailable}}))
    await p.reload()
    await p.locator('.offline').filter({hasText:message}).waitFor()
    assert(await button(p,'发送').isDisabled())
    await shot(p,unavailable==='sleep'?'20-睡眠提示-430':'20-停机提示-430')
    await p.unroute('**/api/changes')
    await p.locator('.offline').waitFor({state:'hidden'})
  }
  await button(p,'这台手机').click()
  await button(p,'撤销这台手机').click()
  await button(p,'确认撤销').click()
  await button(p,'登录').waitFor()
  assert.equal(await post(p,'/api/view'),401)
  const login=p.waitForResponse(r=>r.url().endsWith('/login'))
  await button(p,'登录').click()
  assert.notEqual((await login).status(),200)
  const off=await mac.evaluate(()=>window.e0.phone('disable'))
  assert(!off.enabled&&!off.listening&&!off.setup&&!off.devices.length)
  assert.equal(await readFile(join(component,'started'),'utf8'),await readFile(join(component,'stopped'),'utf8'))
  await assert.rejects(access(local))
})
