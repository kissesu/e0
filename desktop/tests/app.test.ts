import { test } from 'node:test'
import { begin,button,electronArgs,stopTestService } from './desktop'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import assert from 'node:assert/strict'
import { _electron, type ElectronApplication } from 'playwright-core'
import { copyFile, cp, mkdir, mkdtemp, rm, readFile, writeFile } from 'node:fs/promises'
import { join,resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { Service } from '../src/client'
import { setTimeout as sleep } from 'node:timers/promises'
import type { WorkspaceAPI } from '../src/api'

const source=resolve('../e0d/target/debug/e0d')
const fixtures=resolve('../e0d/tests/fixtures')
const image='iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='

test('窗口在宿主登记前关闭时，等原实例退出再清理隔离目录',{timeout:35_000},async()=>{
  const scratch=await mkdtemp(join(tmpdir(),'e0-app-'))
  const host=join(scratch,'e0d')
  const root=join(scratch,'data')
  await copyFile(source,host)
  const service=new Service(root,host)
  // 先固定在已有守护锁、尚未写入实例的时点，避免靠计时抢在登记前。
  await writeFile(join(root,'guard.lock'),'',{mode:0o600})
  const stopped=stopTestService(service,true)
  const guard=spawn(host,['guard','--data',root],{stdio:'ignore',env:{
    PATH:process.env.PATH,HOME:scratch,CODEX_HOME:join(scratch,'codex'),
    E0_CODEX_BIN:join(fixtures,'codex.cjs'),E0_CLAUDE_BRIDGE:join(fixtures,'claude.cjs')
  }})
  const exited=once(guard,'exit')
  await stopped
  service.close()
  assert.deepEqual(await exited,[0,null])
  await rm(scratch,{recursive:true})
})

test('Electron 双窗口、附件、同源保护、回到原会话及无窗口提醒',{timeout:100_000},async t=>{
  // 并行 Cargo 构建会重新链接调试程序。两次打开桌面使用同一份独立的程序和资源。
  const sandbox=await mkdtemp(join(tmpdir(),'e0-app-'))
  const root=join(sandbox,'data')
  const desktop=join(sandbox,'desktop')
  const backend=join(sandbox,'e0d/target/debug')
  const host=join(backend,'e0d')
  try {
    await mkdir(backend,{recursive:true})
    await cp('dist',join(desktop,'dist'),{recursive:true})
    await copyFile('package.json',join(desktop,'package.json'))
    await copyFile(source,host)
  } catch (error) {
    await rm(sandbox,{recursive:true,force:true})
    throw error
  }
  const service=new Service(root,host)
  const env={...process.env,HOME:sandbox,CODEX_HOME:join(sandbox,'codex'),E0_BACKGROUND_TEST:'1',E0_DATA_DIR:root,E0_CODEX_BIN:join(fixtures,'codex.cjs'),E0_FIXTURE_MODULE:join(fixtures,'team.cjs'),E0_CLAUDE_BRIDGE:join(fixtures,'claude.cjs'),E0_CLAUDE_LOG:join(sandbox,'claude.jsonl')}
  const launch=()=>_electron.launch({args:electronArgs(desktop),env,timeout:20_000})
  let client:ElectronApplication|undefined
  let starting=true
  const calls:string[]=[]
  t.after(async()=>{
    await client?.close().catch(()=>{})
    await stopTestService(service,starting)
    service.close()
    await rm(sandbox,{recursive:true})
    assert.deepEqual(calls,[])
  })
  client=await launch()
  const page=await client.firstWindow()
  page.on('pageerror',e=>calls.push(e.message))
  page.setDefaultTimeout(9_000)
  await page.waitForSelector('.app')
  starting=false
  await begin(page)
  const logo=page.locator('#brand img.logo')
  assert.equal(await logo.evaluate(async (img:HTMLImageElement)=>{await img.decode();return img.naturalWidth}),128)
  await button(page,'全部目标').click()
  const preset=page.locator('#card .goal-option .tile img.logo').first()
  assert(await preset.evaluate(img=>img.clientWidth===img.parentElement!.clientWidth),'改进 e0 使用完整图标')
  await page.keyboard.press('Escape')
  const background=()=>client!.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows().every(w=>w.isVisible()&&!w.isFocused()))
  assert(await background(),'测试窗口应在后台显示')
  const base=await page.evaluate(async()=>({
    props:Object.keys(window.e0),api:typeof (window as unknown as {require:unknown}).require,
    view:await window.e0.read({goal_id:''})
  }))
  assert.equal(base.api,'undefined')
  assert(!base.props.some(x=>['invoke','request','shutdown','token'].includes(x)))
  assert.equal(base.view.members.length,7)
  assert.equal(base.view.messages.length,0)
  assert.deepEqual(base.view.goals.map(g=>g.id),['e0-self'])
  assert.deepEqual(base.view.default_grant,{roots:[]})
  const identity=JSON.parse(await readFile(join(root,'instance.json'),'utf8'))
  async function until(check:(view:Awaited<ReturnType<WorkspaceAPI['read']>>)=>boolean) {
    for (let n=0;n<100;n++){
      const snapshot=await page.evaluate(()=>window.e0.read({goal_id:''}))
      if(check(snapshot))return
      await sleep(80)
    }
    throw Error("等待真实后台状态提交超时")
  }
  const post=async (text:string)=>{
    await page.locator('#say').fill(text)
    await button(page,'发送').click()
  }
  await post('交接')
  await page.locator('.msg .tx').getByText('研究者独立答复',{exact:true}).first().waitFor()
  const row=await page.evaluate(()=>window.e0.read({goal_id:''}))
  // 研究者和验证者交回各自的工作，宿主在复核收齐后交付协调者留下的正式答复。
  const handoffs=await page.evaluate(()=>window.e0.handoffs({goal_id:''}))
  assert(handoffs.rows.some(h=>h.sender==='co-1'&&h.recipient==='re-1'&&h.task_id===row.messages[0].task_id))
  assert(handoffs.rows.some(h=>h.sender==='co-1'&&h.recipient==='ve-1'&&h.task_id===row.messages[0].task_id))
  assert.equal(row.messages.at(-1)?.member_id,'co-1')
  assert.equal(row.messages.at(-1)?.reply_to,row.messages[0].id)
  const newPage=client.waitForEvent('window')
  await client.evaluate(({Menu})=>Menu.getApplicationMenu()!.items[1].submenu!.items[0].click())
  const other=await newPage
  await other.waitForSelector('.app')
  assert(await background(),'新开测试窗口不抢焦点')
  assert.equal((await other.evaluate(()=>window.e0.read({goal_id:''}))).dataset,row.dataset)
  const edited=await page.evaluate(async()=>{
    const a=await window.e0.config('en-1')
    return window.e0.saveConfig({member_id:'en-1',text:a.text+'\n先记录回执。',rev:a.rev})
  })
  assert.equal((await other.evaluate(()=>window.e0.config('en-1'))).rev,edited.rev)
  const unused=await other.evaluate(async base64=>window.e0.stage({
    name:'未发送.png',type:'image/png',bytes:Uint8Array.from(atob(base64),c=>c.charCodeAt(0)).buffer
  }),image)
  await other.close()
  for (let i=0;i<80;i++) {
    if (!await service.request('media.read',{id:unused.id}).then(()=>true,()=>false)) break
    await sleep(30)
  }
  await assert.rejects(service.request('media.read',{id:unused.id}))
  const before=await page.evaluate(()=>window.e0.read({goal_id:''}))
  await page.getByLabel('选择媒体',{exact:true}).setInputFiles({name:'一张图.png',mimeType:'image/png',buffer:Buffer.from(image,'base64')})
  await button(page,'发送').click()
  await until(v=>v.messages.length>=before.messages.length+2)
  const attachment=await page.evaluate(async()=>{
    const list=await window.e0.read({goal_id:''})
    const media=list.messages.flatMap(m=>m.media??[]).at(-1)!
    const file=await window.e0.media(media.id)
    return {id:media.id,status:media.status,b64:btoa(String.fromCharCode(...new Uint8Array(file.bytes)))}
  })
  assert.equal(attachment.b64,image)
  assert.equal(attachment.status,'已交给模型')
  const rejected=await page.evaluate(()=>window.e0.control({
    action:'shutdown',id:'',request_id:crypto.randomUUID()
  } as unknown as Parameters<WorkspaceAPI['control']>[0]).then(()=>false,()=>true))
  assert(rejected)
  await post('长期工作')
  await until(v=>v.goals.some(g=>g.id!=='e0-self'))
  const model=await page.evaluate(()=>window.e0.models('codex'))
  assert.equal(model.models[0].efforts.length,7)
  assert(!JSON.stringify(model).includes('identity'))
  assert.match(model.account_tag??'',/^[0-9a-f]{8}$/)
  assert.doesNotMatch(JSON.stringify(model),/测试用户|[a-f0-9]{64}/)
  await post('2 秒后提醒我重新打开窗口')
  await until(v=>v.follows.length===1)
  await client.close()
  client=undefined
  await sleep(3000)
  client=await launch()
  const reopened=await client.firstWindow()
  await reopened.waitForSelector('.app')
  const last=await reopened.evaluate(()=>window.e0.read({goal_id:''}))
  assert.equal(last.dataset,base.view.dataset)
  assert.equal(last.messages.filter(m=>m.text==='重新打开窗口').length,1)
  assert.equal(last.notices.at(-1)?.kind,'reminder')
  assert.equal(last.follows.length,0)
  assert.equal(JSON.parse(await readFile(join(root,'instance.json'),'utf8')).instance,identity.instance)
  assert.equal((await reopened.evaluate(id=>window.e0.media(id).then(f=>f.name),attachment.id)),'一张图.png')
  const rejectedSource=await client.evaluate(async({BrowserWindow},preload)=>{
    const main=BrowserWindow.getAllWindows()[0]
    const outsider=new BrowserWindow({show:false,webPreferences:{preload,contextIsolation:true,sandbox:true}})
    await outsider.loadURL(main.webContents.getURL())
    try{return await outsider.webContents.executeJavaScript("window.e0.read({}).then(()=>false,e=>e.message.includes('窗口来源不符'))")}
    finally{outsider.destroy()}
  },join(desktop,'dist/preload.cjs'))
  assert.equal(rejectedSource,true)
  // 只中断本次隔离运行的服务，验证异常退出与主动停止不会混同。
  assert.equal(identity.directory,await import('node:fs/promises').then(f=>f.realpath(root)))
  assert.equal(identity.dataset,base.view.dataset)
  process.kill(identity.pid,'SIGKILL')
  let ready=false
  for(let retry=0;retry<100;retry++){
    await sleep(100)
    const current=await readFile(join(root,'instance.json'),'utf8').then(JSON.parse,()=>undefined)
    if(!current||current.instance===identity.instance)continue
    const data=await reopened.evaluate(()=>window.e0.read({goal_id:''})).catch(()=>null)
    if(!data)continue
    assert.equal(data.dataset,base.view.dataset)
    assert.equal(data.messages.filter(m=>m.text==='重新打开窗口').length,1)
    ready=true
    break
  }
  assert(ready,'服务异常退出后没有恢复')
  await service.request('shutdown')
  await sleep(1800)
  assert(!await readFile(join(root,'instance.json')).then(()=>true,()=>false),'手动停止后意外重启')
})
