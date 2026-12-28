// 调用已签名的 macOS 程序。只在临时用户目录内启动，保留所有业务代码和签名校验。
import assert from 'node:assert/strict'
import {mkdtempSync,writeFileSync,readFileSync,existsSync,mkdirSync,rmSync,realpathSync} from 'node:fs'
import {join,resolve} from 'node:path'
import {homedir} from 'node:os'
import {execFileSync,spawn} from 'node:child_process'
import {setTimeout as wait} from 'node:timers/promises'
import { _electron,type ElectronApplication } from 'playwright-core'
import {capture} from './capture'
import {button} from './desktop'

const pkg=realpathSync(process.argv[2]||resolve('release/e0 Next.app'))
const program=join(pkg,'Contents/MacOS/e0 Next')
const resource=join(pkg,'Contents/Resources')
const exe=join(resource,'e0d')
const manifest=JSON.parse(readFileSync(join(resource,'release.json'),'utf8'))
execFileSync('/usr/bin/codesign',['--verify','--deep','--strict',pkg])
const scratch=mkdtempSync('/private/tmp/e0-packed-')
const root=join(scratch,'Library/Application Support/e0-next')
const privatePaths=['Library/Application Support/e0-next','Applications/e0 Next.app','.codex','.claude','.claude.json','.config/claude'].map(x=>join(homedir(),x))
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
  const {shot,prepare}=await capture(stage,page)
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
  const mon=stage.waitForEvent('window',{timeout:12000})
  await button(page,'在观测区打开协作网络').click()
  const p=await mon
  await prepare(p)
  await p.locator('#card h2').filter({hasText:'协作网络'}).waitFor({timeout:12000})
  const net=await p.evaluate(()=>window.monitor.query({kind:'network'}))
  assert.equal(net.groups.length,2)
  await shot('O1-packed',p)
  const research=stage.waitForEvent('window',{timeout:12000})
  await page.evaluate(()=>window.e0.openResearch())
  const r=await research
  await prepare(r)
  await r.getByText('还没有公布的研究').waitFor({timeout:12000})
  await shot('R4-packed',r)
  assert.deepEqual(errors,[])
  console.log('首次使用、工作区、观测区和研究区均已从包内打开，零业务消息。')
}finally{
  const running=()=>existsSync(join(root,'instance.json'))
  try{await stage?.close()}finally{if(running())rpc('shutdown')}
  for(let i=0;i<160&&(running()||daemon.exitCode===null);i++)await wait(75)
  if(!running()&&daemon.exitCode!==null)rmSync(scratch,{recursive:true,force:true})
  else throw Error('试验后台未退出，临时库保留在 '+scratch)
}
