// 调用已签名的 macOS 程序。只在临时用户目录内启动，保留所有业务代码和签名校验。
import assert from 'node:assert/strict'
import {mkdtempSync,writeFileSync,readFileSync,existsSync,mkdirSync,rmSync,realpathSync} from 'node:fs'
import {join,resolve} from 'node:path'
import {homedir} from 'node:os'
import {zstdCompressSync} from 'node:zlib'
import {execFileSync,spawn} from 'node:child_process'
import {setTimeout as wait} from 'node:timers/promises'
import { _electron,type ElectronApplication } from 'playwright-core'
import {capture} from './capture'
import {button} from './desktop'

const pkg=realpathSync(process.argv[2]||resolve('release/e0.app'))
const program=join(pkg,'Contents/MacOS/e0')
const resource=join(pkg,'Contents/Resources')
const exe=join(resource,'e0d')
const manifest=JSON.parse(readFileSync(join(resource,'release.json'),'utf8'))
execFileSync('/usr/bin/codesign',['--verify','--deep','--strict',pkg])
const scratch=mkdtempSync('/private/tmp/e0-packed-')
const root=join(scratch,'Library/Application Support/e0')
const privatePaths=['Library/Application Support/e0','Applications/e0.app','.codex','.claude','.claude.json','.config/claude'].map(x=>join(homedir(),x))
const sb=join(scratch,'isolated.sb')
const paths=privatePaths.map(x=>'(subpath '+JSON.stringify(x)+')')
writeFileSync(sb,['(version 1)(allow default)','(deny file* '+paths.join(' ')+')',
  '(deny file-read* (subpath "/opt/homebrew") (subpath "/usr/local"))',
  '(deny network-outbound (remote ip "*:*"))'].join('\n'))
const env={HOME:scratch,CFFIXED_USER_HOME:scratch,TMPDIR:scratch,PATH:'/usr/bin:/bin'}
const rpc=(method:string)=>JSON.parse(execFileSync(exe,['rpc',method,'--data',root],{input:'{}',encoding:'utf8',cwd:scratch,env,timeout:8000}))
let stage:ElectronApplication|undefined
mkdirSync(root,{recursive:true})
const daemon=spawn('/usr/bin/sandbox-exec',['-f',sb,exe,'serve','--data',root],{env,cwd:scratch,stdio:['ignore','ignore','inherit']})
try{
  for(let i=0;i<300&&!existsSync(join(root,'instance.json'))&&daemon.exitCode===null;i++)await wait(80)
  assert.equal(daemon.exitCode,null)
  const status=rpc('status')
  assert(status.dataset)
  console.log('已启动隔离签名后台')

  stage=await _electron.launch({args:['--background'],executablePath:program,env,cwd:scratch,timeout:30000})
  const errors:string[]=[]
  stage.on('window',w=>w.on('pageerror',e=>errors.push(e.message)))
  const page=await stage.firstWindow({timeout:30000})
  const paths=await stage.evaluate(({app})=>[app.isPackaged,app.getPath('userData'),process.resourcesPath] as const)
  assert.deepEqual([paths[0],realpathSync(paths[1]),realpathSync(paths[2])],[true,join(root,'desktop'),resource])
  const current=JSON.parse(readFileSync(join(root,'instance.json'),'utf8'))
  assert.equal(current.build,manifest.build)
  console.log('签名包工作目录隔离，后台版本',current.build.slice(0,16))
  const {shot,prepare,observer}=await capture(stage,page)
  page.setDefaultTimeout(12000)
  await page.locator('#sname').waitFor()
  await shot('A1-packed')
  await page.locator('#sname').fill('清禾')
  await button(page,'继续').click()
  await button(page,'继续').click()
  await button(page,'稍后登记').click()
  await page.locator('dialog').waitFor({state:'hidden'})
  await page.locator('.nd.core').waitFor()
  const v=await page.evaluate(()=>window.e0.read({goal_id:''}))
  assert.equal(v.members.length,7)
  assert.deepEqual(v.goals.map(g=>g.id),['e0-self'])
  assert.equal(v.collaboration?.groups.filter(g=>g.kind==='service').length,1)
  assert.equal(v.messages.length,0)
  await shot('A5-packed')
  await button(page,'在观测区打开协作网络').click()
  const p=await observer()
  p.on('pageerror',e=>errors.push(e.message))
  await p.locator('#card h2').filter({hasText:'协作网络'}).waitFor({timeout:12000})
  const net=await p.evaluate(()=>window.monitor.query({kind:'network'}))
  assert.equal(net.groups.length,2)
  await shot('O1-packed',p)
  await button(page,'收起观测区').click()
  await page.locator('#drawer').waitFor({state:'hidden'})
  const research=stage.waitForEvent('window',{timeout:12000})
  await page.evaluate(()=>window.e0.openResearch())
  const r=await research
  await prepare(r)
  await r.getByText('还没有公布的研究').waitFor({timeout:12000})
  await shot('R4-packed',r)
  // 调试取景窗口不会激活。签名包需要从真正位于前台的研究窗口操作。
  const study=await stage.browserWindow(r),main=await stage.browserWindow(page)
  await study.evaluate(w=>w.focus())
  for(let i=0;i<50&&!await study.evaluate(w=>w.isFocused());i++)await wait(40)
  assert(await study.evaluate(w=>w.isFocused()),'研究窗口未取得焦点')
  await button(r,'观测区').click()
  await page.locator('#drawer[data-open=true]').waitFor()
  await p.getByRole('tab',{name:'能力',selected:true}).waitFor()
  assert(await main.evaluate(w=>w.isFocused()),'研究链接未前置主窗口')
  assert.equal(await stage.evaluate(({BrowserWindow})=>BrowserWindow.getAllWindows().length),2)
  console.log('从前台研究窗口点击观测区，主窗口已前置并定位能力页')
  // 发布版没有替身开关。用隔离 HOME 的标准路径实测发布版索引、顶栏刷新与抽屉读数。
  await button(page,'收起观测区').click()
  await page.locator('#drawer').waitFor({state:'hidden'})
  await page.locator('#meter').click()
  await page.locator('#usage').waitFor()
  assert.equal((await page.evaluate(()=>window.e0.meter())).hours.length,0)
  const codex=join(scratch,'.codex/archived_sessions')
  const claude=join(scratch,'.claude/projects/package/session/subagents')
  mkdirSync(codex,{recursive:true})
  mkdirSync(claude,{recursive:true})
  const cursor=rpc('status').cursor
  const started=Date.now()
  const timestamp=new Date(started).toISOString()
  const text=[{type:'session_meta',payload:{id:'package'}},{type:'turn_context',payload:{model:'gpt-6.2-sol'}},
    {type:'event_msg',timestamp,payload:{type:'token_count',info:{total_token_usage:{total_tokens:50000},
      last_token_usage:{input_tokens:40000,cached_input_tokens:12000,output_tokens:10000,total_tokens:50000}}}}]
  writeFileSync(join(codex,'rollout-packed.jsonl.zst'),zstdCompressSync(text.map(v=>JSON.stringify(v)).join('\n')+'\n'))
  const reply=JSON.stringify({type:'assistant',requestId:'package',cwd:scratch,timestamp,
    message:{id:'answer',model:'claude-sonnet-4-6',usage:{input_tokens:11000,output_tokens:6000}}})+'\n'
  writeFileSync(join(claude,'agent-1.jsonl'),reply+reply)
  await page.waitForFunction(()=>document.querySelector('.ut.f span:nth-child(2)')?.textContent==='2',undefined,{timeout:5000})
  const delay=Date.now()-started
  assert(delay<=5000)
  const meter=await page.evaluate(()=>window.e0.meter())
  assert.equal(meter.hours.reduce((n,row)=>n+row.tokens!,0),67000)
  await shot('W26-packed',page)
  await page.keyboard.press('Escape')
  await button(page,'在观测区打开协作网络').click()
  await page.locator('#drawer[data-open=true]').waitFor()
  const drawer=await p.evaluate(()=>window.monitor.query({kind:'meter'}))
  assert.deepEqual(drawer.hours,meter.hours)
  assert.equal(rpc('status').cursor,cursor)
  console.log('签名包的顶栏自动刷新耗时（毫秒）',delay,'抽屉与顶栏均收到 67000 Token，事件游标未变')
  assert.deepEqual(errors,[])
  console.log('首次使用、工作区、观测区和研究区均已从包内打开，零业务消息。')
}finally{
  const running=()=>existsSync(join(root,'instance.json'))
  try{await stage?.close()}finally{if(running())rpc('shutdown')}
  for(let i=0;i<160&&(running()||daemon.exitCode===null);i++)await wait(75)
  if(!running()&&daemon.exitCode!==null)rmSync(scratch,{recursive:true,force:true})
  else throw Error('试验后台未退出，临时库保留在 '+scratch)
}
