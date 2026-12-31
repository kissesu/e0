import { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { cp, chmod, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'
import { setTimeout as delay } from 'node:timers/promises'
import { _electron, type ElectronApplication, type Locator, type Page } from 'playwright-core'
import type { Event } from '../src/api'
import { Service } from '../src/client'

// 改前和改后的程序都使用同一套离线客户端，运行目录只决定要核对的程序版本。
const fixtureRoot=fileURLToPath(new URL('../../e0d/tests/fixtures/',import.meta.url))
const host = resolve('../e0d/target/debug/e0d')
// 宿主隔离检查只允许本次分配的回环端口。本机单独验收仍由系统分配。
const [inspector,devtools,relay]=process.env.E0_TEST_PORTS?.split(',').map(Number)??[]
export const relayPort=relay??0
export function electronArgs(entry:string){
  return inspector?['--inspect='+inspector,'--remote-debugging-port='+devtools,entry]:[entry]
}
export function button(page: Page | Locator, name: string) {
  return page.getByRole('button', { name, exact: true })
}

// 窗口可能先于宿主登记超时。这里只等本次启动，不再调用 ensure 拉起另一份守护者。
export async function stopTestService(service:Service, starting:boolean) {
  const running=()=>existsSync(join(service.directory,'instance.json'))
  if(starting && existsSync(join(service.directory,'guard.lock'))){
    for(let i=0;i<150 && !running();i++) await delay(100)
    assert(running(),'宿主尚未完成登记，保留临时目录')
  }
  if(running()) await service.request('shutdown')
  for(let i=0;i<120 && running();i++) await delay(75)
  assert(!running(),'临时后台退出后才能清理目录')
}

export async function desktop(t: TestContext, fixture = 'workspace.cjs',
  prepare?:(scratch:string)=>Promise<void>, claudeBridge=join(fixtureRoot,'claude.cjs')) {
  const scratch = await mkdtemp(join(tmpdir(),'e0-workspace-'))
  const root = join(scratch, 'data')
  const account = join(scratch, 'empty-account')
  const transcript = join(scratch, 'fixture.jsonl')
  const claude = join(scratch, 'claude.jsonl')
  // Cargo 即使不重编也可能重建链接，改变开发程序的 ctime。
  // Electron、守护者和验收客户端共用同一独立副本，保留正式握手和文件身份检查。
  const executable=join(scratch,'e0d/target/debug/e0d')
  try{
    await prepare?.(scratch)
    await cp(host,executable)
  }catch(e){await rm(scratch,{recursive:true,force:true});throw e}
  const service = new Service(root, executable)
  let app: ElectronApplication | undefined
  let starting = false
  const errors: string[] = []
  t.after(async () => {
    await app?.close().catch(() => undefined)
    await stopTestService(service,starting)
    service.close()
    await rm(scratch, { recursive: true, force: true })
    assert.deepEqual(errors, [])
  })
  await mkdir(account)
  const binary = await readFile(executable)
  assert.ok(binary.includes('E0_CODEX_BIN') && binary.includes('E0_CLAUDE_BRIDGE'),
    '集成测试需要同时启用两种替身入口的调试构建')
  const dist=join(scratch,'desktop/dist')
  await cp(resolve('dist'),dist,{recursive:true})
  const software=(await readFile(resolve('tests/fixtures/presence.cjs'),'utf8')).replace('#!/usr/bin/env node','#!'+process.execPath)
  const presence=join(dist,'e0-presence.app/Contents/MacOS/e0-presence')
  await rm(join(dist,'e0-presence.app'),{recursive:true,force:true})
  await mkdir(join(presence,'..'),{recursive:true})
  await writeFile(presence,software)
  await chmod(presence,0o700)
  const launch = async(entry='main.cjs')=>{
    starting = true
    app = await _electron.launch({ args: electronArgs(join(dist,entry)), timeout: 25_000, env: {
      PATH: process.env.PATH ?? '/usr/bin:/bin',
      HOME: scratch, CODEX_HOME: account, E0_BACKGROUND_TEST:'1',E0_DATA_DIR: root,
      E0_CODEX_BIN: join(fixtureRoot,'codex.cjs'),
      E0_CLAUDE_BRIDGE: claudeBridge, E0_CLAUDE_LOG: claude,
      ...(existsSync(join(scratch,'trace'))?{E0_FIXTURE_TRACE:join(scratch,'trace')}:{}),
      E0_FIXTURE_MODULE: resolve('tests/fixtures', fixture), E0_FIXTURE_LOG: transcript,
    } })
    const page = await app.firstWindow()
    page.setDefaultTimeout(9_000)
    page.on('pageerror', err => errors.push(err.message))
    await page.locator(entry==='main.cjs'?'.app':'.app,.skeleton #brand').first().waitFor({timeout:15_000}).catch(async e=>{
      throw new Error('工作区未启动 '+(await page.locator('body').innerText()).slice(0,250)+' '+errors.join(' '),{cause:e})
    })
    starting = entry!=='main.cjs'
    return {app,page}
  }
  // 冷启动检查保留隔离库与个人资料，关闭前后台，再启动同一套程序。
  const restart = async (observer?:string, beforeStart?:()=>Promise<void>)=>{
    await app?.close()
    await stopTestService(service,starting)
    starting = false
    await beforeStart?.()
    if (observer)await writeFile(join(dist,'observe-start.cjs'),observer+"\nrequire('./main.cjs')\n")
    return launch(observer?'observe-start.cjs':'main.cjs')
  }
  return { ...await launch(), restart, service, root, transcript, claude, errors }

}

export async function begin(page:Page,name='清禾') {
  await page.locator('#sname').fill(name)
  await button(page,'继续').click()
  await button(page,'继续').click()
  await button(page,'稍后登记').click()
  await page.locator('dialog').waitFor({state:'hidden'})
}

// 队列归零后宿主还要清理每个任务的工作环境。等到对应回执落盘再记录只读核对的起点。
export async function cleanedCursor(service: Service) {
  const pending = new Set<string>()
  let cursor = 0
  for (let i=0; i<100; i++) {
    const batch = await service.request<{cursor:number; events:Event[]}>('events.subscribe',{cursor})
    for (const event of batch.events) {
      if (!event.task_id) continue
      if (event.kind === 'task.claimed') pending.add(event.task_id)
      if (event.kind === 'resources.cleaned' && event.member_id === 'host') pending.delete(event.task_id)
    }
    cursor = batch.cursor
    await delay(180)
    const current = await service.request<{cursor:number; running:number; queued:number}>('status')
    if (!pending.size && current.running === 0 && current.queued === 0 && current.cursor === cursor) return cursor
  }
  assert.fail('业务未稳定，等待清理的任务 ' + [...pending].join('、'))
}

// WebContentsView 在 Electron 中有独立页面和独立 preload，不产生 BrowserWindow。
export async function observerPage(app:ElectronApplication,mode:'monitor'|'research'='monitor'){
  for(let step=0;step<120;step++){
    for(const p of app.context().pages()){
      if(await p.evaluate(key=>!!window[key],mode).catch(()=>false)){
        p.setDefaultTimeout(9000)
        await p.locator(mode==='monitor'?'.monitor-app':'.app.research').waitFor()
        return p
      }
    }
    await delay(60)
  }
  throw new Error('找不到主窗口内的抽屉视图')
}
