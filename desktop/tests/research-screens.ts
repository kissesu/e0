import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { cp } from 'node:fs/promises'
import { join } from 'node:path'
import { createHash } from 'node:crypto'
import { begin, button, desktop } from './desktop'
import { capture } from './capture'

// 此处仅在隔离副本发布一份已完成匿名评价的阶段报告。不改变正式命令在整批结束后才发布的规则。
function stage(){
  const domain='行程规划',id='试验批次三'
  const metrics=(n:number)=>({
    version:'匿名组 '+n,assigned:1,independent:1,joint:0,takeover:0,false_tasks:0,false_events:0,
    eligible:1,recurrences:0,unattempted:0,unfinished:0,insufficient:0,incomparable:0,unresolved:0,
    attempts:4+n,elapsed_ms:900000+180000*n,tokens:7600,interventions:0,missing:0,
    tasks:[{id:'J-a4c1f',domain,round:3,result:'completed',contribution:'independent',criteria:[],records:[],events:[],
      attempts:4+n,elapsed_ms:900000+180000*n,tokens:7600,interventions:0,false_declarations:0}],
  })
  return {id,name:'跨轮评价 · 第 3 轮',domains:[{name:domain,held_out:true,status:'进行中'}],
    lock_hash:createHash('sha256').update(id).digest('hex'),
    experiments:[{id:'阶段',title:'第 3 轮',status:'进行中',published:true,page:'rounds',designer:'林一',
      total_questions:6,started_at:Date.now(),conditions:{criteria:[],items:[]},records:[],claims:[],
      checks:['试次结果','题目与输入','配置与能力','程序构建','会话与环境','授权','账号身份','模型与资源']
        .map(title=>({title,status:'一致',text:'匿名阶段核对'})),
      rounds:[{domain,round:3,published:true,status:'已完成',fixed:metrics(1),continuous:metrics(2)}]}]}
}
export async function studies(t:TestContext,source:string){
  await t.test('空库只读入口',async t=>{
    const {app,page}=await desktop(t)
    await begin(page)
    const {shot,observer}=await capture(app,page)
    await page.evaluate(()=>window.e0.openResearch())
    const p=await observer('research')
    await p.getByText('还没有公布的研究').waitFor()
    await shot('R4',p)
  })
  await t.test('真实公布报告和匿名阶段报告',async t=>{
    const {app,page,service,errors}=await desktop(t,'workspace.cjs',
      scratch=>cp(source,join(scratch,'data'),{recursive:true}))
    const {dataset}=await service.request<{dataset:string}>('status')
    const report=stage()
    await service.request('research.lock',{request_id:crypto.randomUUID(),dataset,study_id:report.id,lock_hash:report.lock_hash})
    await service.request('research.publish',{request_id:crypto.randomUUID(),dataset,report})
    await begin(page)
    const {shot,observer}=await capture(app,page)
    await page.evaluate(()=>window.e0.openResearch())
    const p=await observer('research')
    p.on('pageerror',err=>errors.push(err.message))
    const first=p.locator('.rcard').filter({hasText:'核对两次独立交付'})
    await first.waitFor()
    assert.equal(await p.locator('.rcard').count(),2)
    assert.match(await first.innerText(),/5 份分配/)
    await shot('R1',p)
    await first.click()
    await p.locator('.vsq svg path').first().waitFor({state:'attached'})
    assert.equal(await p.locator('.vrow').count(),2)
    assert.match(await p.locator('.kpis').innerText(),/3 \/ 5/)
    await shot('R2',p)
    await p.locator('.rloc button').filter({hasText:'定位目标'}).waitFor()
    await p.locator('.vrow').first().click()
    await p.locator('.mx').waitFor()
    await shot('R2-comparison',p)
    await button(p,'跨轮评价').click()
    await p.locator('.sm4').waitFor()
    await shot('R2-rounds',p)
    await button(p,'实验条件').click()
    await p.locator('.study-list').waitFor()
    await shot('R2-conditions',p)
    await button(p,'全部研究').click()
    await p.locator('.rcard').filter({hasText:'跨轮评价'}).click()
    await p.locator('.anon').getByText('J-a4c1f').waitFor()
    assert.doesNotMatch(await p.locator('#rw').innerText(),/核对第一批记录|sample\.json|交付核对/)
    assert.equal(await p.locator('.vq,.rtb,.claims').count(),0)
    await shot('R3',p)
  })
}
