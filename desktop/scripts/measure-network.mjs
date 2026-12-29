// 在三个一次性数据目录内打开实际开发版应用，不改动安装包，也不产生验收截图。
// 先在 desktop 执行 npm run build，然后运行 node scripts/measure-network.mjs。
import assert from 'node:assert/strict'
import { execFile, execFileSync, spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { cpSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { _electron } from 'playwright-core'
import 'tsx/esm'

const {begin,observerPage}=await import('../tests/desktop.ts')

const desktop=resolve(dirname(fileURLToPath(import.meta.url)),'..')
const rust=resolve(desktop,'../e0d')
const electron=join(desktop,'node_modules/electron/dist/Electron.app/Contents/MacOS/Electron')
const cli=promisify(execFile)
const canvasSelector='canvas[data-network]'
const elapsed=start=>Math.round((performance.now()-start)*100)/100

function describe(rows){
  assert(rows.length>0,'没有绘制样本')
  const sorted=[...rows].sort((a,b)=>a-b)
  const pick=p=>Number(sorted[Math.ceil(sorted.length*p)-1].toFixed(2))
  return {样本:rows.length,中位:pick(.5),P95:pick(.95),最大:pick(1)}
}

function generate(temp,size){
  const key=randomUUID()
  writeFileSync(join(temp,'.fixture'),key,{mode:0o600})
  const data=execFileSync('cargo',['test','--locked','--release','--test','observer_load','network_fixture','--',
    '--ignored','--exact','--nocapture'],{cwd:rust,encoding:'utf8',
    env:{...process.env,E0_NETWORK_TEMP:temp,E0_NETWORK_KEY:key,E0_NETWORK_SIZE:String(size)}})
  const line=data.split('\n').find(text=>text.startsWith('图形负载 '))
  assert(line,'未生成负载')
  return JSON.parse(line.slice(line.indexOf('{')))
}

function environment(temp,data){
  const fixture=join(rust,'tests/fixtures')
  return {PATH:process.env.PATH,HOME:temp,TMPDIR:temp,E0_BACKGROUND_TEST:'1',E0_DATA_DIR:data,
    CODEX_HOME:join(temp,'codex'),E0_CODEX_BIN:join(fixture,'codex.cjs'),E0_FIXTURE_LOG:join(temp,'codex.jsonl'),
    E0_FIXTURE_MODULE:join(fixture,'team.cjs'),E0_CLAUDE_BRIDGE:join(fixture,'claude.cjs'),
    E0_CLAUDE_LOG:join(temp,'claude.jsonl'),LANG:'zh_CN.UTF-8'}
}

async function request(env,method,params={}){
  const pending=cli(host,['rpc',method,'--data',env.E0_DATA_DIR],{env,cwd:env.HOME,timeout:30000})
  pending.child.stdin.end(JSON.stringify(params))
  return JSON.parse((await pending).stdout)
}

async function until(condition,reason){
  const start=performance.now()
  while(!condition()){
    assert(elapsed(start)<25000,reason)
    await wait(40)
  }
}
async function stop(env){
  const identity=join(env.E0_DATA_DIR,'instance.json')
  if(!existsSync(identity))return
  await request(env,'shutdown')
  await until(()=>!existsSync(identity)&&!existsSync(join(env.E0_DATA_DIR,'e0.sock')),'隔离宿主未退出')
}

async function daemon(env){
  const child=spawn(host,['serve','--data',env.E0_DATA_DIR],{env,cwd:env.HOME,stdio:'ignore'})
  await until(()=>child.exitCode!=null||existsSync(join(env.E0_DATA_DIR,'instance.json')),'隔离宿主未就绪')
  assert.equal(child.exitCode,null,'隔离宿主提前结束')
  return child
}

function hostRss(data){
  const {pid}=JSON.parse(readFileSync(join(data,'instance.json'),'utf8'))
  assert(Number.isSafeInteger(pid)&&pid>0)
  return Number(execFileSync('/bin/ps',['-p',String(pid),'-o','rss='],{encoding:'utf8'}).trim())
}

async function memory(app,main){
  const handle=await app.browserWindow(main)
  const pid=await handle.evaluate(w=>{
    const views=w.contentView.children
    if(views.length!==1)throw Error('工作区应当只有一个观测视图')
    const child=views[0].webContents.getOSProcessId()
    if(!child||child===w.webContents.getOSProcessId())throw Error('未取得独立观测进程')
    return child
  })
  await handle.dispose()
  return app.evaluate(({app},pid)=>{
    const rows=app.getAppMetrics()
    return {
      渲染进程工作集KiB:rows.find(row=>row.pid===pid)?.memory.workingSetSize??null,
      应用共享GPU进程工作集KiB:rows.find(row=>row.type==='GPU')?.memory.workingSetSize??null,
      WebGL2:app.getGPUFeatureStatus().webgl2,Electron:process.versions.electron
    }
  },pid)
}

// 账号核对的瞬时通知不推进业务游标，仍须核对来源、序号和其余全部事件。
function businessEvents(batch){
  return batch.events.filter(event=>{
    if(event.kind!=='models.updated')return true
    assert.equal(event.seq,0)
    assert(['codex','claude'].includes(event.data.provider))
    return false
  }).map(event=>event.kind)
}

async function ready(page,seed){
  await page.waitForFunction(({groups,cursor,frames,selector})=>{
    const el=document.querySelector(selector)
    const frame=document.querySelector('.app.monitor-app')
    return el?.dataset.ready==='true'&&el.dataset.lost!=='true'&&Number(el.dataset.nodes)===groups-1
      &&Number(el.dataset.edges)===frames
      &&Number(frame?.dataset.cursor)>=cursor&&frame.dataset.backlog==='0'
  },{groups:seed.groups,cursor:seed.cursor,frames:seed.frames,selector:canvasSelector},{timeout:60000})
  return page.evaluate(selector=>new Promise(resolve=>requestAnimationFrame(()=>{
    const c=document.querySelector(selector)
    const gl=c.getContext('webgl2')
    const {width,height}=c.getBoundingClientRect()
    resolve({群方块:+c.dataset.nodes,目标与服务群框:+c.dataset.edges,窗口宽:innerWidth,窗口高:innerHeight,宽:width,高:height,像素比:devicePixelRatio,
      版本:gl?.getParameter(gl.VERSION),当前序号:+document.querySelector('.app.monitor-app').dataset.cursor})
  })),canvasSelector)
}

// 用浏览器送达的真实指针事件补测平移，时间起点不含测试代码发命令的开销。
async function pan(page){
  const box=await page.locator(canvasSelector).boundingBox()
  assert(box)
  const x=box.x+box.width*.48,y=box.y+box.height*.45
  await page.evaluate(selector=>{
    const c=document.querySelector(selector)
    let at
    const times=[]
    const move=e=>{if(e.buttons&&e.isTrusted)at=performance.now()}
    const tracker=new MutationObserver(()=>{
      if(at!=null){times.push(performance.now()-at);at=null}
    })
    tracker.observe(c,{attributes:true,attributeFilter:['data-revision']})
    document.querySelector('#stage').addEventListener('pointermove',move,true)
    window.endDragMeasure=()=>{
      tracker.disconnect()
      document.querySelector('#stage').removeEventListener('pointermove',move,true)
      return times
    }
  },canvasSelector)
  await page.mouse.move(x,y)
  await page.mouse.down()
  await page.mouse.move(x+54,y+18,{steps:18})
  await page.mouse.move(x,y,{steps:18})
  await page.mouse.up()
  const samples=await page.evaluate(()=>window.endDragMeasure())
  return describe(samples)
}

// 在每次实际绘制提交时读时间。只在单独的探针帧读像素，避免 GPU 同步污染帧时间。
async function sample(page,count,probe=false){
  const result=await page.evaluate(async({count,probe,selector})=>{
    const canvas=document.querySelector(selector)
    const gl=canvas.getContext('webgl2')
    const r=canvas.getBoundingClientRect()
    const cx=r.x+r.width/2,cy=r.y+r.height/2
    let prior=0,sent=0,previous=canvas.dataset.revision,pixels=0
    const delays=[],frames=[]
    const changes=new MutationObserver(()=>{
      if(canvas.dataset.revision===previous)return
      previous=canvas.dataset.revision
      const now=performance.now()
      if(prior)frames.push(now-prior)
      prior=now
      if(sent){delays.push(now-sent);sent=0}
      if(probe&&!pixels){
        const buffer=new Uint8Array(gl.drawingBufferWidth*gl.drawingBufferHeight*4)
        gl.readPixels(0,0,gl.drawingBufferWidth,gl.drawingBufferHeight,gl.RGBA,gl.UNSIGNED_BYTE,buffer)
        for(let i=3;i<buffer.length;i+=4)if(buffer[i]>40)pixels++
      }
    })
    changes.observe(canvas,{attributes:true,attributeFilter:['data-revision']})
    const tick=()=>new Promise(resolve=>requestAnimationFrame(resolve))
    for(let i=0;i<count;i++){
      await tick()
      sent=performance.now()
      canvas.dispatchEvent(new WheelEvent('wheel',{bubbles:true,cancelable:true,
        ctrlKey:true,deltaY:i%2===0?12:-12,clientX:cx,clientY:cy}))
    }
    await tick()
    await tick()
    changes.disconnect()
    return {frames,delays,pixels,error:gl.getError()}
  },{count,probe,selector:canvasSelector})
  assert.equal(result.error,0,'图形上下文返回了错误')
  if(probe){assert(result.pixels>0,'未读取到有效的 WebGL 2 像素');return result.pixels}
  assert(result.frames.length>=60,'持续缩放未产生足够的真实绘制')
  return {滚轮输入:count,绘制间隔毫秒:describe(result.frames),派发至绘制提交毫秒:describe(result.delays)}
}

async function restore(page,seed){
  const start=performance.now()
  const seen=await page.evaluate(selector=>new Promise((resolve,reject)=>{
    const el=document.querySelector(selector)
    const ext=el.getContext('webgl2').getExtension('WEBGL_lose_context')
    if(!ext){reject(Error('当前环境缺少 WebGL 丢失测试扩展'));return}
    const timer=setTimeout(()=>reject(Error('上下文恢复超时')),6000)
    let missing=false
    el.addEventListener('webglcontextlost',()=>{
      requestAnimationFrame(()=>requestAnimationFrame(()=>{
        missing=el.dataset.lost==='true'
        ext.restoreContext()
      }))
    },{once:true})
    el.addEventListener('webglcontextrestored',()=>{
      clearTimeout(timer);resolve(missing)
    },{once:true})
    ext.loseContext()
  }),canvasSelector)
  assert(seen,'上下文丢失时没有记录状态')
  await ready(page,seed)
  const duration=elapsed(start)
  const pixels=await sample(page,2,true)
  return {丢失至重绘毫秒:duration,恢复后像素:pixels}
}

async function snapshot(page,seed){
  const actual=await page.evaluate(async()=>{
    const result=await window.monitor.query({kind:'network'})
    const json=JSON.stringify(result)
    return {
      群:result.groups.length,成员:result.groups.reduce((n,g)=>n+g.member_count,0),
      核心群:result.groups.filter(g=>g.id==='core').length,
      边:result.edges.length,消息聚合:result.edges.reduce((n,e)=>n+e.count,0),
      图响应字节:new TextEncoder().encode(json).length,包含长正文:json.includes('测'.repeat(40)),
      积压:result.backlog,缺失:result.gaps.reduce((n,g)=>n+(g.unknown??0),0)
    }
  })
  assert.equal(actual.群,seed.groups)
  assert.equal(actual.核心群,1)
  assert.equal(actual.成员,seed.members)
  assert.equal(actual.边,seed.pairs+1)
  assert.equal(actual.消息聚合,seed.groupMessages+seed.humanMessages)
  assert.equal(actual.包含长正文,false)
  assert.equal(actual.积压,0)
  assert.equal(actual.缺失,0)
  return actual
}

async function disconnect(page,env,seed,restart){
  const start=performance.now()
  await stop(env)
  await page.locator('#msync.off').waitFor({state:'visible',timeout:30000})
  const offline=elapsed(start)
  assert(await page.locator(canvasSelector).isVisible(),'断开时丢失了最后快照')
  const resume=performance.now()
  await restart()
  await request(env,'work.control',{id:'',action:'follow.pause',request_id:randomUUID()})
  await request(env,'work.control',{id:'',action:'follow.resume',request_id:randomUUID()})
  const head=await request(env,'status')
  const delta=await request(env,'events.subscribe',{cursor:seed.cursor})
  const added=businessEvents(delta)
  assert.deepEqual(added,['version.loaded','follow.pause','follow.resume'],
    '重连只能新增真实启动握手和两次工作控制记录')
  assert.equal(head.cursor,seed.cursor+3,'重连期间出现预期外的业务动作')
  await page.locator('#msync.off').waitFor({state:'hidden'})
  await ready(page,{...seed,cursor:head.cursor})
  const recovered=elapsed(resume)
  const result=await snapshot(page,seed)
  return {停止至离线提示毫秒:offline,重启至新增记录同步毫秒:recovered,
    新增事件:added,最终积压:result.积压,未知:result.缺失}
}

async function measure(size){
  const temp=realpathSync(mkdtempSync('/tmp/e0-network-'))
  const data=join(temp,'data'),env=environment(temp,data)
  let app,service
  const restart=async()=>{service=await daemon(env)}
  try{
    const seed=generate(temp,size)
    const errors=[]
    await restart()
    app=await _electron.launch({executablePath:electron,args:[client],cwd:client,env,timeout:30000})
    const main=await app.firstWindow()
    await main.setViewportSize({width:1440,height:900})
    await begin(main)
    const entry=main.getByRole('button',{name:'打开团队',exact:true})
    await entry.waitFor({state:'visible',timeout:12000}).catch(async error=>{
      throw Error('工作区未就绪 '+(await main.locator('body').innerText()).slice(0,180),{cause:error})
    })
    const baseline=hostRss(data)
    const startup=await request(env,'events.subscribe',{cursor:seed.cursor})
    const initial=businessEvents(startup)
    assert.deepEqual(initial,['goal.created','version.loaded','version.adopted'],
      '首次启动只能初始化预设目标、完成握手与采用当前版本')
    assert.equal(startup.cursor,seed.cursor+initial.length)
    const active={...seed,cursor:startup.cursor}
    assert(!existsSync(join(data,'observer/index.sqlite')),'打开抽屉前已触发监控索引')
    const start=performance.now()
    await entry.click()
    await main.locator('#drawer[data-open=true]').waitFor()
    const page=await observerPage(app)
    page.on('pageerror',error=>errors.push(error.message))
    // 在固定工作区内按把手下沿取实际抽屉内容高度。系统可见区域可能小于该视口。
    const viewport=await main.locator('#drawer-grip').evaluate(grip=>({
      width:innerWidth,height:innerHeight-Math.round(grip.getBoundingClientRect().bottom)
    }))
    assert(viewport.height>0&&viewport.height<900)
    const cdp=await page.context().newCDPSession(page)
    await cdp.send('Emulation.setDeviceMetricsOverride',{...viewport,deviceScaleFactor:1,mobile:false})
    // 缩小关系图进入 WebGL 聚合视图。目标历史现在直接展示可检索的目标清单。
    await page.getByRole('button',{name:'关系图',exact:true}).click()
    await page.locator('#stage .nd.core').waitFor()
    await page.locator('#stage').dispatchEvent('wheel',{deltaY:2000,metaKey:true,clientX:372,clientY:305})
    const visible=await ready(page,active)
    const first=elapsed(start)
    assert.deepEqual([visible.窗口宽,visible.窗口高,visible.像素比],[1440,viewport.height,1])
    const rss=hostRss(data)
    assert.match(visible.版本,/WebGL 2/)
    const pixels=await sample(page,2,true)
    const timings=await sample(page,120)
    const drag=await pan(page)
    const memoryUse=await memory(app,main)
    assert(memoryUse.渲染进程工作集KiB>0,'缺少观测渲染进程内存数据')
    const counts=await snapshot(page,seed)
    const recovery=await restore(page,active)
    const reconnect=size===1007?await disconnect(page,env,active,restart):undefined
    assert.deepEqual(errors,[])
    // A2 首次设置会查两个订阅的身份与可选模型。任何启动会话或模型回合的操作都应使测量失败。
    const calls=(file,key)=>existsSync(file)?readFileSync(file,'utf8').trim().split('\n').filter(Boolean).map(line=>JSON.parse(line)[key]):[]
    const codex=calls(env.E0_FIXTURE_LOG,'method'),claude=calls(env.E0_CLAUDE_LOG,'op')
    assert(codex.every(v=>['initialize','initialized','account/read','account/rateLimits/read','model/list'].includes(v)), '非目录请求 '+codex.join('、'))
    assert(claude.every(v=>v==='catalog'),'非目录请求 '+claude.join('、'))
    console.log('图形测量 '+JSON.stringify({
      输入:seed,宿主首次启动:initial,首次设置目录查询:{codex,claude},历史首屏含首次建索引毫秒:first,初始未索引:active.cursor,首屏:visible,首次探针像素:pixels,
      ...timings,指针平移至绘制提交毫秒:drag,内存:{...memoryUse,宿主开窗前KiB:baseline,宿主首屏后KiB:rss},
      聚合:counts,图形重建:recovery,宿主断线:reconnect
    }))
  }finally{
    if(app)await app.close().catch(()=>{})
    try{
      await stop(env)
    }finally{
      if(service&&service.exitCode===null){
        await Promise.race([new Promise(resolve=>service.once('exit',resolve)),wait(1500)])
        if(service.exitCode===null)service.kill('SIGTERM')
      }
      rmSync(temp,{recursive:true,force:true})
    }
  }
}

assert(existsSync(join(desktop,'dist','monitor-preload.cjs')),'请先执行 npm run build')
execFileSync('cargo',['build','--locked','--bin','e0d'],{cwd:rust})
// 其他任务同时编译时，三个规模的窗口、守护进程和控制命令也要用同一个构建。
const build=realpathSync(mkdtempSync('/tmp/e0-network-build-'))
const host=join(build,'e0d/target/debug/e0d'),client=join(build,'desktop')
try{
  cpSync(join(rust,'target/debug/e0d'),host)
  const debug=readFileSync(host)
  assert(debug.includes('E0_CODEX_BIN')&&debug.includes('E0_CLAUDE_BRIDGE'),'测量需要启用替身客户端的调试构建')
  cpSync(join(desktop,'dist'),join(client,'dist'),{recursive:true,filter:file=>!file.endsWith('/e0-presence.app')})
  cpSync(join(desktop,'package.json'),join(client,'package.json'))
  const sizes=[16,128,1007].filter(n=>!process.env.E0_MEASURE_SIZE||n===Number(process.env.E0_MEASURE_SIZE))
  assert(sizes.length,'不支持该规模')
  for(const size of sizes)await measure(size)
}finally{
  rmSync(build,{recursive:true,force:true})
}
