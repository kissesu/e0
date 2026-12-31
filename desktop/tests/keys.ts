// 只对临时库运行。测试凭据保留在当前进程内，不能进断言日志、截图或跟踪文件。
import type { Page } from 'playwright-core'
import { join } from 'node:path'
import { mkdir, readFile, readdir } from 'node:fs/promises'

export async function pasteCode(page:Page,value:string) {
  await page.evaluate(code=>{
    const transfer=new DataTransfer()
    transfer.setData('text/plain',code)
    const field=document.querySelector<HTMLInputElement>('#rcin input')
    field?.dispatchEvent(new ClipboardEvent('paste',{bubbles:true,clipboardData:transfer}))
  },value)
}

export async function checkKeys(page:Page,root:string,scope:'full'|'enroll'='full') {
  if(!root.includes('/e0-workspace-')||!root.endsWith('/data')) throw new Error('需要独立验收目录。')
  const button=(name:string)=>page.getByRole('button',{name,exact:true})
  const dialog=page.getByRole('dialog')
  const read=()=>page.evaluate(()=>window.e0.read({goal_id:''})).then(v=>v.approval!)
  const verify=(ok:boolean)=>{if(!ok) throw new Error('密钥或一次显示约束未通过。')}
  const keys=async()=>{
    await button('设置').click()
    await page.locator('#s-settings').getByText('签名密钥',{exact:true}).click()
  }
  const issued=async()=>{
    const done=button('完成')
    await done.or(dialog.getByRole('alert')).waitFor()
    if(await dialog.getByRole('alert').isVisible()) throw new Error(await dialog.getByRole('alert').innerText())
    const code=(await dialog.locator('.codes b').allTextContents()).join('-')
    verify(/^[A-F0-9]{8}(-[A-F0-9]{8}){5}$/.test(code))
    verify(await done.isDisabled())
    await page.keyboard.press('Escape')
    verify(await done.isVisible())
    await dialog.getByRole('checkbox').click()
    await done.click()
    await dialog.waitFor({state:'hidden'})
    await page.locator('.home .me .face').click()
    await keys()
    verify(!(await page.locator('body').innerText()).includes(code))
    verify(await page.locator('.codes').count()===0)
    return code
  }
  await keys()
  await button('登记签名密钥').click()
  await dialog.locator('.primary').click()
  const code=await issued()
  const initial=await read()
  verify(initial.key.generation===1)
  if(scope==='enroll')return scanCodes(root,[code])
  // 放宽授权的样本：增加一个数据目录之外的可写目录。
  const shared=join(root,'..','资料')
  await mkdir(shared,{recursive:true})
  await page.evaluate(dir=>window.e0.control({action:'grant',id:'',request_id:crypto.randomUUID(),rev:1,grant:{roots:[dir]}}),shared)
  await page.locator('.home .me .face').click()
  await page.locator('#card').getByText('待决定 1',{exact:true}).waitFor()
  verify((await read()).pending.length===1)
  await keys()
  await button('用恢复码登记').click()
  // 由页面本地填入本次临时库的码。不要用会在错误日志中回显参数的 fill。
  await pasteCode(page,code)
  await page.locator('#rcgo').click()
  const replacement=await issued()
  const current=await read()
  verify(current.key.generation===2 && current.key.public_key!==initial.key.public_key && current.pending.length===0 && code!==replacement)
  await button('更换密钥').click()
  await button('用旧密钥签名换钥').click()
  await page.waitForFunction(()=>!document.querySelector('dialog[open]')||!!document.querySelector('dialog [role=alert]'))
  if(await dialog.getByRole('alert').isVisible()) throw new Error(await dialog.getByRole('alert').innerText())
  const last=await read()
  verify(last.key.generation===3 && last.key.public_key!==current.key.public_key)
  await page.keyboard.press('Escape')
  await scanCodes(root,[code,replacement])
}

async function scanCodes(root:string,codes:string[]) {
  const scan=async(dir:string):Promise<void>=>{
    for(const item of await readdir(dir,{withFileTypes:true})){
      const path=join(dir,item.name)
      if(item.isDirectory()) await scan(path)
      if(!item.isFile()) continue
      const bytes=await readFile(path).catch((e:NodeJS.ErrnoException)=>{if(e.code!=='ENOENT') throw e})
      if(codes.some(code=>bytes?.includes(code)))throw new Error('临时库或输出中出现恢复码。')
    }
  }
  await scan(root)
}
