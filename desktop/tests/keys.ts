// 只对临时库运行。测试凭据保留在当前进程内，不能进断言日志、截图或跟踪文件。
import type { Page } from 'playwright-core'
import { join } from 'node:path'
import { readFile, readdir } from 'node:fs/promises'

export async function checkKeys(page:Page,root:string) {
  if(!root.includes('/e0-workspace-')||!root.endsWith('/data')) throw new Error('需要独立验收目录。')
  const button=(name:string)=>page.getByRole('button',{name,exact:true})
  const dialog=page.getByRole('dialog',{name:'本机确认'})
  const read=()=>page.evaluate(()=>window.e0.read({goal_id:''})).then(v=>v.approval!)
  const verify=(ok:boolean)=>{if(!ok) throw new Error('密钥或一次显示约束未通过。')}
  const issued=async()=>{
    const done=button('我已保存恢复码')
    await done.or(dialog.getByRole('alert')).waitFor()
    if(await dialog.getByRole('alert').isVisible()) throw new Error(await dialog.getByRole('alert').innerText())
    const code=(await dialog.locator('pre').innerText()).trim()
    verify(/^[A-F0-9]{8}(-[A-F0-9]{8}){5}$/.test(code))
    await done.click()
    await button('关闭').click()
    await button('本机确认').click()
    verify(!(await dialog.innerText()).includes(code))
    return code
  }
  await button('本机确认').click()
  await button('登记本机密钥').click()
  const code=await issued()
  const initial=await read()
  verify(initial.key.generation===1)
  await page.evaluate(()=>window.e0.control({action:'grant',id:'',request_id:crypto.randomUUID(),rev:1,grant:{network:true,roots:[],overage:false}}))
  await button('查看差异').waitFor()
  verify((await read()).pending.length===1)
  await button('用恢复码恢复').click()
  // 由页面本地填入本次临时库的码。不要用会在错误日志中回显参数的 fill。
  await page.evaluate(value=>{
    const field=document.querySelector<HTMLInputElement>('dialog input[type=password]')
    if(field) field.value=value
  },code)
  await button('验证恢复码并登记新密钥').click()
  const replacement=await issued()
  const current=await read()
  verify(current.key.generation===2 && current.key.public_key!==initial.key.public_key && current.pending.length===0 && code!==replacement)
  await button('正常换钥').click()
  await button('用旧密钥签名换钥').click()
  await button('正常换钥').or(dialog.getByRole('alert')).waitFor()
  if(await dialog.getByRole('alert').isVisible()) throw new Error(await dialog.getByRole('alert').innerText())
  const last=await read()
  verify(last.key.generation===3 && last.key.public_key!==current.key.public_key)
  await button('关闭').click()
  const scan=async(dir:string):Promise<void>=>{
    for(const item of await readdir(dir,{withFileTypes:true})){
      const path=join(dir,item.name)
      if(item.isDirectory()) await scan(path)
      if(!item.isFile()) continue
      const bytes=await readFile(path).catch((e:NodeJS.ErrnoException)=>{if(e.code!=='ENOENT') throw e})
      if(bytes?.includes(code)||bytes?.includes(replacement))throw new Error('临时库或输出中出现恢复码。')
    }
  }
  await scan(root)
}
