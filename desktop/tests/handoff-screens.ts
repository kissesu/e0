// 仅在隔离换版验收中调用。交接前后从签名包各加载一次桌面资源，连接试验中的真实后台。
import assert from 'node:assert/strict'
import { cp,mkdir,realpath,symlink } from 'node:fs/promises'
import { join } from 'node:path'
import { _electron } from 'playwright-core'
import { capture } from './capture'
import { button } from './desktop'

async function main(){
  const dir=await realpath(process.argv[2])
  assert.match(dir,/^\/private\/tmp\/e0-improve-[a-zA-Z0-9]+$/)
  const root=join(dir,'state')
  const resources=join(dir,'test.app/Contents/Resources')
  assert.equal(await realpath(root),root)
  assert.equal(await realpath(resources),resources)
  const before=process.argv[3]==='before'
  const windowRoot=join(dir,before?'previous':'window')
  const entry=join(windowRoot,'desktop/dist')
  await cp(join(resources,'app/dist'),entry,{recursive:true})
  await mkdir(join(windowRoot,'e0d/target/debug'),{recursive:true})
  await symlink(join(resources,'e0d'),join(windowRoot,'e0d/target/debug/e0d'))
  const app=await _electron.launch({args:[join(entry,'main.cjs')],env:{
    PATH:process.env.PATH!,HOME:dir,E0_BACKGROUND_TEST:'1',E0_DATA_DIR:root,
  }})
  try{
    const page=await app.firstWindow()
    const {shot:work,observer}=await capture(app,page)
    const card=page.locator('#card')
    await page.locator('#sname,#card .ch').first().waitFor()
    if(await page.locator('#sname').isVisible()){
      await page.locator('#sname').fill('清禾')
      for(let i=0;i<2;i++)await page.getByRole('button',{name:'继续',exact:true}).click()
      // 交接库已有登记时，接入模型之后直接回到工作区。
      await page.getByRole('dialog',{name:'接入模型'}).waitFor({state:'hidden'})
      const later=button(page,'稍后登记')
      if(await later.isVisible())await later.click()
      await page.locator('dialog').waitFor({state:'hidden'})
    }
    await button(page.locator('#brand'),'全部目标').click()
    await button(card,'换版详情').click()
    await card.locator('#s-run').waitFor()
    if(before){
      await work('W24-checks')
      await page.locator('#state .stp').waitFor({timeout:900000})
      await page.locator('#state .step-target').waitFor()
      await work('W24')
      assert.ok(await card.locator('#s-run details.rerun .yes').count()>=5)
      assert.equal(await card.locator('.facts').first().locator('.fact').count(),6)
      assert.equal(await card.locator('#s-run .facts .yes').count(),3)
      return
    }
    await card.locator('.fact').getByText('新版本已启用').waitFor()
    assert.equal(await card.locator('#s-run .facts .yes').count(),3)
    await work('W24-adopted')
    await page.evaluate(()=>window.e0.openMonitor({page:'versions'}))
    const p=await observer()
    const shot=(id:string)=>work(id,p)
    await p.getByRole('tab',{name:'版本记录与成果',selected:true}).waitFor()
    const data=await p.evaluate(()=>window.monitor.query({kind:'overview'}))
    const fix=data.improvement!.runs[0]
    assert.equal(fix.stage,'observing')
    assert(fix.adopted_cursor)
    assert(fix.comparison.total)
    const rows=p.locator('#card .facts').first().locator('.fact')
    await rows.first().waitFor()
    assert.equal(await rows.count(),6)
    await rows.nth(3).getByText('新版本已启用').waitFor()
    await p.locator('#s-run .facts .yes').first().waitFor()
    assert.equal(await p.locator('#s-run .facts .yes').count(),3)
    await shot('O13')
    await p.locator('#s-run summary').first().click()
    await p.locator('#s-run details.rerun details[open]').waitFor({state:'hidden'})
    await p.locator('#s-run details.rerun details summary').last().click()
    await p.locator('#s-run details.rerun details[open] .lk').last().click()
    await p.locator('#card h3').filter({hasText:'原始记录'}).waitFor()
    await p.locator(before?'.nd.grp[data-k="problems"] .nh':'.home [data-k=problems] .group-entry').click()
    await p.locator('#card').getByText('去重后',{exact:true}).waitFor()
    await p.mouse.move(0,0)
    await shot('O6')
    await page.evaluate(group_id=>window.e0.openMonitor({group_id}),fix.fix_group)
    await p.locator('#rel').waitFor()
    await p.locator('#card .in').evaluate(el=>{el.scrollTop=0})
    await shot('O16-group')
    await p.locator('#rel').evaluate(el=>el.scrollIntoView({block:'end'}))
    await shot('O16')
  }finally{
    await app.close()
  }
}
main().catch(e=>{console.error(e);process.exitCode=1})
