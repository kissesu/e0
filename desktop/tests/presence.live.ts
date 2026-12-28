// 单独执行，验收者需要亲自在 macOS 系统弹窗验证。任何业务库、外部账号和订阅均不参与。
import { _electron } from 'playwright-core'
import { mkdtemp, rm, readFile } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { Service } from '../src/client'
import { begin } from './desktop'
import { checkKeys } from './keys'

// 单独核对另一种系统验证方式时只登记一次。认证方式须由本人确认，签名不携带该信息。
const enrollOnly=process.argv[2]==='--enroll-only'
if(process.argv.length>(enrollOnly?3:2))throw new Error('可用参数为 --enroll-only，省略时运行完整流程。')
const scratch=await mkdtemp('/tmp/e0-workspace-')
const root=join(scratch,'data')
const service=new Service(root,resolve('../e0d/target/debug/e0d'))
const app=await _electron.launch({args:['.'],env:{
  HOME:scratch,PATH:'/usr/bin:/bin',E0_DATA_DIR:root,
  CODEX_HOME:join(scratch,'account'),E0_CODEX_BIN:resolve('../e0d/tests/fixtures/codex.cjs'),
  E0_CLAUDE_BRIDGE:resolve('../e0d/tests/fixtures/claude.cjs')
}})
try {
  const page=await app.firstWindow()
  page.setDefaultTimeout(120_000)
  await page.locator('.app').waitFor()
  await begin(page)
  await checkKeys(page,root,enrollOnly?'enroll':'full')
  console.log(enrollOnly?'安全隔区首次登记、一次显示与本地数据扫描通过。':
    '安全隔区三把密钥登记、恢复、正常轮换、一次显示与本地数据扫描通过。')
} finally {
  await app.close()
  const running=()=>readFile(join(root,'instance.json')).then(()=>true,()=>false)
  if(await running()) await service.request('shutdown')
  for(let n=0;n<150&&await running();n++) await delay(100)
  service.close()
  if(!await running()) await rm(scratch,{recursive:true,force:true})
}
