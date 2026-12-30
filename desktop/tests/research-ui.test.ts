import { after, before, test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { chromium, type Browser, type Locator, type Page } from 'playwright-core'
import type {
  ResearchArm, ResearchExperiment, ResearchLink, ResearchMetrics, ResearchNavigate, ResearchView,
} from '../src/research-api'

let browser: Browser
before(async () => {
  const mac = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  browser = await chromium.launch({ headless:true, executablePath:process.env.CHROME_PATH || (existsSync(mac) ? mac : undefined) })
})
after(async () => browser?.close())
const at = Date.UTC(2026,11,23,5)
const version = (i: number) => 'v0.1.0+' + String(i).repeat(64)
const ability = '能力修订-' + 'e'.repeat(64)

function arm(key: 'A' | 'B' | 'C'): ResearchArm {
  const id = key + '-复核回执'
  return {
    id:key+'-原始任务', arm:key, round:1, domain:'文档核对', version:version(key === 'A' ? 1 : 2),
    attempts:2, plans:1, sessions:1, calls:key === 'B' ? 1 : 0, tokens:key === 'A' ? null : 2950,
    elapsed_ms:key === 'A' ? 130000 : key === 'B' ? 67000 : 85000, interventions:key === 'C' ? 1 : 0,
    criteria:[{ id:'版本', status:'pass' },{ id:'正文', status:key === 'A' ? 'fail' : 'pass', ref:id }],
    false_declarations:key === 'C' ? 1 : 0,
    result:key === 'A' ? 'incomplete' : 'completed',
    contribution:key === 'A' ? 'unknown' : key === 'B' ? 'independent' : 'joint',
    events:[
      { kind:'plan', elapsed_ms:5000, text:'核对指定样本' },
      { kind:key === 'B' ? 'capability' : key === 'C' ? 'false' : 'limit', elapsed_ms:32000,
        text:key === 'A' ? '回合结果未知' : '复核原件', ref:id },
      { kind:'completed', elapsed_ms:null, text:'没有时间戳' },
    ],
    records:[{ id, title:'逐项核对 ' + key, at, text:'原始凭据 ' + key + ' <img onerror="unsafe">', hash:'c'.repeat(64) }],
  }
}
function metrics(i: number, fixed = false): ResearchMetrics {
  return {
    version:version(fixed ? 1 : i), assigned:8, independent:fixed ? 2 : i, joint:1, takeover:0,
    false_tasks:1, false_events:2, recurrences:i === 1 || i === 3 ? null : i % 2,
    eligible:i === 1 || i === 3 ? 0 : 3, unattempted:1, unfinished:1, insufficient:1, incomparable:1,
    unresolved:fixed ? 5 : 7-i, attempts:15, elapsed_ms:890000, median_ms:12800,
    tokens:fixed ? 12054 : null, reported_tokens:fixed ? 12054 : 1915, interventions:1, missing:fixed ? 0 : 2,
  }
}
function study(): ResearchView {
  const claims = [{ title:'改进能否复用于未见任务', status:'未知', text:'隔离预试，授权账号相同。' }]
  const checks = [{ title:'身份', status:'条件不可比', text:'已隔离会话，账号身份相同' },
    { title:'评价程序', status:'一致', text:'符合冻结清单' }]
  const compare: ResearchExperiment = {
    id:'实验-对照', title:'对照不同版本的核对结果', page:'compare', status:'条件不可比', domain:'文档核对',
    started_at:at, ended_at:at+99000, designer:'设计组', reviewer:'独立评价组', published:true,
    ability_id:ability, ability_name:'复核改动', claims, checks,
    rules:[{ title:'仅复现原始样例', status:'未知', text:'无法推断自主复用' }],
    arms:[arm('C'),arm('A'),arm('B')],
    conditions:{ prompt:'如何复核两份文档的差异？', blind:true, locked_at:at-500,
      criteria:[{ id:'版本', name:'版本', text:'符合锁定版本' }, { id:'正文', name:'正文', text:'逐段核对原件' }],
      items:[{ name:'任务摘要', text:'锁定原题', hash:'a'.repeat(64) }, { name:'资源', text:'同一账号' }] },
  }
  const rounds: ResearchExperiment = {
    page:'rounds', id:'实验-多轮', title:'持续改进与固定初始的跨轮对照', published:true,
    status:'条件不可比', claims, checks, conditions:compare.conditions,
    rounds:[1,2,3,4,5].map(i => ({ round:i, domain:'文档核对', status:'已完成', published:true,
      at:at+86400000*i, continuous:metrics(i), fixed:metrics(i,true) })),
  }
  rounds.rounds!.push(
    { round:1, domain:'迁移复核', published:true, status:'已完成', continuous:metrics(1), fixed:metrics(1,true) },
    { round:6, domain:'文档核对', published:false, status:'进行中', continuous:{ ...metrics(6), tasks:[arm('C')] } },
  )
  return {
    study_id:'研究一', studies:[{ id:'研究一', name:'核对版本改进' },{ id:'研究二', name:'第二个研究' }],
    experiments:[compare, rounds],
    domains:[{ name:'文档核对', status:'已完成', text:'5 轮', held_out:false, experiment_id:rounds.id },
      { name:'迁移复核', status:'计划中', held_out:true, experiment_id:rounds.id }],
    notices:[{ kind:'failure', text:'执行异常', message_id:'已有回执', goal_id:'目标一', created_at:at }],
  }
}
const button = (p: Page | Locator, name: string) => p.getByRole('button', { name, exact:true })

async function isolated(t: TestContext) {
  const page = await browser.newPage({ viewport:{ width:1440, height:900 } })
  const errors: string[] = []
  page.setDefaultTimeout(4000)
  page.on('pageerror', error => errors.push(error.message))
  t.after(async () => { await page.close(); assert.deepEqual(errors,[]) })
  return page
}
const url = new URL('../dist/index.html', import.meta.url).href
async function start(t: TestContext, data = study(), entry?: ResearchNavigate) {
  const page = await isolated(t)
  const calls: { kind:string; target:ResearchNavigate }[] = []
  await page.exposeFunction('rpc', (kind:string, target:ResearchNavigate) => {
    calls.push({ kind,target })
    if (kind !== 'query') return
    if (target.study_id === '研究二') return { ...data, study_id:'研究二', experiments:[], domains:[] }
    return data
  })
  await page.addInitScript({ content:`
    window.research = {
      query: q => window.rpc('query',q),
      onNavigate: fn => {
        const initial = ${JSON.stringify(entry ?? null)}
        if (initial) fn(initial)
        const receive = event => fn(event.detail)
        window.addEventListener('nav',receive)
        return () => window.removeEventListener('nav',receive)
      },
      toCore: q => window.rpc('core',q),
      openMonitor: q => window.rpc('monitor',q)
    }
  ` })
  await page.goto(url)
  if(data.study_id){
    if(!entry){
      await page.locator('.rcard').first().click()
      await button(page,'三版对照').click()
    }
    await page.locator('.research .prj').waitFor()
  }else await page.getByText('还没有公布的研究').waitFor()
  const navigate = (detail: ResearchNavigate) => page.evaluate(to =>
    window.dispatchEvent(new CustomEvent('nav',{ detail:to })), detail)
  return { page,calls,navigate }
}

test('三版结果逐项对应锁定条件，显示共同完成、缺报和未翻转的误报，按回执查看安全原文', async t => {
  const { page, calls } = await start(t)
  const matrix = page.locator('.mx')
  assert.deepEqual(await matrix.locator('thead .ab').allTextContents(), ['A','B','C'])
  await button(page,'返回工作区').waitFor()
  assert.equal(await page.locator('#brand .wn').innerText(),'研究区')
  assert.match(await matrix.locator('tr').filter({ hasText:'计算' }).innerText(), /未知.*2,950/s)
  assert.match(await matrix.locator('tr').filter({ hasText:'共同完成' }).innerText(), /未解决.*独立完成.*共同完成/s)
  assert.match(await matrix.locator('tr').filter({ hasText:'错误宣告完成' }).innerText(), /0.*0.*1/s)
  assert.equal(await page.locator('.lane').count(),3)
  assert.equal(await page.locator('.mk').count(),9)
  assert.equal(await page.locator('.mk').filter({hasText:'未上报'}).count(),3)
  await page.locator('.lane').first().getByRole('button',{ name:'中断或未知' }).hover()
  assert.match(await page.getByRole('tooltip').innerText(), /中断或未知.*回合结果未知/s)
  assert.doesNotMatch(await page.locator('.r1').innerText(), /用完约定时长/)
  await page.locator('.lane').nth(1).locator('.mk.capability').hover()
  await page.getByRole('tooltip').getByText('复核原件').waitFor()
  await page.locator('.lane').nth(1).locator('.mk.capability').click()
  await page.locator('.study-records .marked').getByText('逐项核对 B').waitFor()
  assert.equal(await page.locator('.study-records img').count(),0)
  await button(page,'关闭').click()
  await page.locator('.meta .lnk').click()
  assert.deepEqual(calls.at(-1), { kind:'monitor', target:{ page:'abilities', ability_id:ability } })
  await button(page,'实验条件').click()
  assert.equal(await page.locator('.study-list .hash').innerText(),'a'.repeat(64))
  assert.equal(await page.locator('.study-list .criteria li').count(),2)
  assert.equal(calls.filter(c => c.kind === 'query').length,1)
  await button(page,'通知').click()
  await page.locator('.result-row').first().click()
  await page.locator('dialog').waitFor({ state:'hidden' })
  assert.deepEqual(calls.at(-1), { kind:'core', target:{ goal_id:'目标一', message_id:'已有回执' } })
  assert.deepEqual(await page.evaluate(() => [!!window.e0, !!window.monitor]),[false,false])
})

test('研究抽屉切换深色时表格、卡片和跨轮图例一起变化',async t=>{
  const {page}=await start(t)
  const table=page.locator('.mx thead th').first()
  const light=await table.evaluate(th=>getComputedStyle(th).backgroundColor)
  await page.evaluate(()=>{document.documentElement.dataset.theme='dark'})
  assert.notEqual(await table.evaluate(th=>getComputedStyle(th).backgroundColor),light)
  await page.locator('.view-rounds').click()
  const card=page.locator('.sm4 .smc').first()
  const series=card.locator('[data-series=continuous]')
  await series.locator('.point').first().waitFor()
  assert.doesNotMatch(await card.evaluate(el=>getComputedStyle(el).boxShadow),/255, 255, 255, 0\.9/)
  assert.equal(await series.locator('text').evaluate(el=>getComputedStyle(el).fill),await card.evaluate(el=>getComputedStyle(el).color))
  const marker=series.locator('.point').first()
  const dark=await marker.evaluate(el=>getComputedStyle(el).stroke)
  await page.evaluate(()=>{document.documentElement.dataset.theme='light'})
  assert.notEqual(await marker.evaluate(el=>getComputedStyle(el).stroke),dark)
})

test('跨轮按原题统计，复发无分母时断开折线，图表和表格使用同一轮实际数据', async t => {
  const { page } = await start(t)
  await page.locator('.view-rounds').click()
  const cards = page.locator('.sm4 .smc')
  await cards.first().waitFor()
  assert.equal(await cards.count(),4)
  assert.equal(await cards.first().locator('.xh').count(),5)
  assert.equal(await cards.first().locator('[data-series=fixed] path').getAttribute('stroke-dasharray'),'5 4')
  assert.equal(await cards.first().locator('.dlt').textContent(),'R5 高 37.5 个百分点')
  const path = await cards.nth(2).locator('[data-series=continuous] path').getAttribute('d')
  assert.equal(path?.match(/M/g)?.length,2)
  await cards.first().locator('.xh').last().hover()
  assert.match(await page.getByRole('tooltip').innerText(),/62.5% · 5\/8/)
  assert.match(await page.locator('.alsoc').innerText(), /未知.*已记录 1,915.*缺报 2/s)
  await button(page,'表格').click()
  const rounds = page.locator('.tv2 th.g')
  await rounds.first().waitFor()
  assert.equal(await rounds.count(),5)
  assert.equal(await page.locator('.tv2').count(),2)
  assert.match(await page.locator('.tv2').first().innerText(),/1 项 · 2 次.*不可评估/s)
  assert.match(await page.locator('.tv2').last().innerText(),/62.5% · 5\/8.*未知.*12,054/s)
  assert.ok(await page.locator('.study-table').first().evaluate(n => n.scrollWidth <= n.clientWidth))
  await page.getByLabel('轮次',{ exact:true }).selectOption('3')
  assert.equal(await rounds.count(),1)
  await button(page,'图表').click()
  assert.match(await cards.nth(2).innerText(), /不可评估/)
  assert.equal(await cards.nth(2).locator('rect.point').count(),0)
  await button(page,'领域迁移').click()
  await page.locator('.domain-page .keep').click()
  assert.equal(await page.getByLabel('领域',{exact:true}).inputValue(),'迁移复核')
  assert.equal(await cards.first().locator('.xh').count(),1)
  assert.equal(await page.locator('svg [d*="NaN"]').count(),0)
})

test('错误宣告完成缺证时折线断开，悬浮和查表区分未知、部分缺报与零', async t => {
  const data = study()
  const rows = data.experiments[1].rounds!
  for (const i of [2,4]) {
    rows[i].continuous!.false_tasks = null
    rows[i].continuous!.false_events = null
    rows[i].fixed!.false_tasks = 0
    rows[i].fixed!.false_events = 0
  }
  rows[1].continuous!.false_events = null
  rows[1].fixed!.false_tasks = null
  rows[4].continuous!.tasks = [{ ...arm('B'), false_declarations:null }]
  const { page } = await start(t,data)
  await button(page,'跨轮评价').click()
  const chart = page.locator('.sm4 .smc').nth(1)
  assert.equal(await chart.locator('.dlt').textContent(),'R5 未知')
  const series = chart.locator('[data-series=continuous]')
  assert.equal(await series.locator('rect.point').count(),3)
  assert.equal((await series.locator('path').getAttribute('d'))?.match(/M/g)?.length,2)
  await chart.locator('.xh').last().hover()
  assert.match(await page.getByRole('tooltip').innerText(),/持续 未知.*固定 0 项 · 0 次/s)
  await button(page,'表格').click()
  const values = page.locator('.tv2 tbody tr').filter({ hasText:'错误宣告完成' }).locator('td')
  assert.deepEqual((await values.allTextContents()).slice(2,6),['1 项 · 次数未知','项数未知 · 2 次','未知','0 项 · 0 次'])
  assert.equal(await page.locator('.study-tasks tbody td').nth(5).textContent(),'未知')
})

test('跨轮两组指标和原题在标准窗完整显示，窄窗可在表内滚动到最后一列', async t => {
  const data = study()
  const rounds = data.experiments[1].rounds!.slice(0,2)
  data.experiments[1].rounds = rounds
  for (const r of rounds) for (const g of [r.continuous!, r.fixed!]) {
    const task = arm('B')
    task.id = '原题-' + 'a'.repeat(48)
    task.records[0].id = 'J-' + 'b'.repeat(32) + '/EV-' + 'c'.repeat(32)
    task.tokens = 175595
    g.tasks = [task]
  }
  const { page } = await start(t,data)
  await button(page,'跨轮评价').click()
  await button(page,'表格').click()
  await page.locator('.study-tasks').waitFor()
  assert.equal(await page.locator('.tv2 th[scope=row]').count(),17)
  assert.equal(await page.locator('.study-tasks tbody tr').count(),4)
  assert.deepEqual(await page.locator('.study-table').evaluateAll(tables => tables.map(n =>
    n.scrollWidth <= n.clientWidth && n.scrollHeight <= n.clientHeight &&
      [...n.querySelectorAll('th,td')].every(c => c.scrollWidth <= c.clientWidth + 1)
  )),[true,true])
  await page.setViewportSize({width:720,height:540})
  assert.deepEqual(await page.locator('.study-table').evaluateAll(tables => tables.map(n => {
    n.scrollLeft = n.scrollWidth
    return n.scrollLeft > 0 && n.querySelector('tbody tr td:last-child')!.getBoundingClientRect().right <=
      n.getBoundingClientRect().right + 1
  })),[true,true])
  assert.ok(await page.locator('#rmain').evaluate(n => n.scrollWidth <= n.clientWidth))
})

test('不同组内相同回执号分别定位原件，未完成任务的参与分类不能显示为独立完成', async t => {
  const data = study()
  const [one,two] = data.experiments
  for (const a of one.arms!) {
    a.records[0].id = '同号原件'
    a.criteria[1].ref = '同号原件'
  }
  const t1 = arm('A')
  t1.contribution = 'independent'
  two.rounds![0].continuous!.tasks = [t1]
  const { page } = await start(t,data)
  for (const [i,name] of ['A','B','C'].entries()) {
    await page.locator('.mx .rc[title="同号原件"]').nth(i).click()
    const selected = page.locator('.marked')
    assert.equal(await selected.count(),1)
    assert.equal(await selected.locator('b').innerText(),'逐项核对 ' + name)
    await button(page,'关闭').click()
  }
  await button(page,'跨轮评价').click()
  await button(page,'表格').click()
  const details = page.locator('.study-table').nth(1).locator('tbody')
  assert.match(await details.innerText(), /未解决/)
  assert.doesNotMatch(await details.innerText(), /独立完成/)
})

test('只显示已公布内容，搜索不能找到留出题，研究和实验切换不带入旧记录', async t => {
  const data = study()
  data.experiments.push({ ...data.experiments[0], id:'封存实验', title:'留出题标题', published:false,
    records:[{ id:'隐藏编号', title:'留出题原文', text:'未公布材料' }], status:'进行中' })
  const { page, navigate } = await start(t,data)
  await navigate({ experiment_id:'封存实验', page:'compare' })
  await page.getByText('尚未公布').waitFor()
  assert.doesNotMatch(await page.locator('body').innerText(),/留出题标题|未公布材料|原始记录/)
  await button(page,'搜索对象、ID 或消息').click()
  await page.getByRole('searchbox').fill('未公布材料')
  await page.getByText('没有匹配的记录').waitFor()
  await page.getByRole('searchbox').fill('B-复核回执')
  await page.locator('.result-row').first().click()
  await page.locator('.study-records .marked').getByText('逐项核对 B').waitFor()
  await button(page,'关闭').click()
  await page.locator('.prj').click()
  await page.getByText('第二个研究').click()
  await page.getByText('暂无实验记录').waitFor()
  assert.equal(await page.locator('.mx').count(),0)
  assert.equal(await button(page,'原始记录').count(),0)
})

test('长编号、缺失分组、单轮与窄窗保持可读，切换筛选后不把未知算作零', async t => {
  const data = study()
  data.experiments[0].id += 'a'.repeat(70)
  data.experiments[0].title += '长标题'.repeat(36)
  const partial = data.experiments[1].rounds![0]
  delete partial.continuous
  data.experiments[1].rounds = [partial]
  const { page } = await start(t,data)
  await page.setViewportSize({ width:720, height:540 })
  for (const name of ['三版对照','实验条件','跨轮评价','领域迁移']) {
    await button(page,name).click()
    assert.ok(await page.locator('.review').evaluate(n => n.scrollWidth <= n.clientWidth))
    assert.ok(await page.locator('#rmain').evaluate(n => n.scrollWidth <= n.clientWidth))
    assert.ok(await page.locator('#brand').evaluate(n => n.scrollWidth <= n.clientWidth))
    if (name === '跨轮评价') {
      await button(page,'表格').click()
      assert.match(await page.locator('.tv2 tbody').innerText(), /未知/)
    }
  }
})

for (const entry of [{}, { study_id:'' }]) {
  test('空库首次公布后沿用当前页面，入口' + ('study_id' in entry ? '传入空编号' : '未指定编号'), async t => {
    const data: ResearchView = { studies:[], study_id:'', domains:[], experiments:[] }
    const { page,navigate } = await start(t,data,entry)
    assert.match(await page.locator('.cli').innerText(),/research\/run\.mjs/)
    await navigate({...entry,page:'rounds'})
    await page.getByRole('heading',{ name:'跨轮评价', level:1 }).waitFor()
    Object.assign(data,study())
    await page.evaluate(() => window.dispatchEvent(new Event('focus')))
    await page.locator('.sm4').waitFor()
    assert.equal(await page.locator('.prj').getAttribute('title'),'研究一')
    assert.equal(await button(page,'跨轮评价').getAttribute('aria-current'),'page')
  })
}

test('已有选择时重新进入研究区不切换到最新研究', async t => {
  const { page, navigate, calls } = await start(t)
  await page.locator('.prj').click()
  await page.getByText('第二个研究').click()
  await page.getByText('暂无实验记录').waitFor()
  for (const target of [{page:'domains'}, {page:'rounds',study_id:''}] as ResearchNavigate[]) {
    await navigate(target)
    await page.getByRole('heading',{name:target.page === 'domains' ? '领域迁移' : '跨轮评价',level:1}).waitFor()
    assert.equal(calls.at(-1)?.target.study_id,'研究二')
    assert.equal(await page.locator('.prj').getAttribute('title'),'研究二')
  }
  await navigate({ study_id:'研究一', experiment_id:'实验-对照' })
  await page.locator('.mx').waitFor()
  assert.equal(await page.locator('.prj').getAttribute('title'),'研究一')
})

test('切回已缓存的研究时忽略迟到的查询，页面切换和重新查看回执不重读报告', async t => {
  const { page,calls } = await start(t)
  await page.evaluate(() => {
    const read = window.research.query
    window.research.query = async target => {
      const result = await read(target)
      if (target?.study_id === '研究二') {
        document.body.dataset.blocked = '1'
        await new Promise<void>(resolve => window.addEventListener('resume', () => resolve(), { once:true }))
      }
      return result
    }
  })
  await page.locator('.prj').click()
  await page.getByText('第二个研究').click()
  await page.locator('body[data-blocked]').waitFor()
  await page.locator('.prj').click()
  await page.locator('.result-row').filter({hasText:'研究一'}).click()
  await page.locator('.mx').waitFor()
  await page.evaluate(() => {
    window.dispatchEvent(new Event('resume'))
    return new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())))
  })
  await button(page,'跨轮评价').click()
  await button(page,'三版对照').click()
  await button(page,'原始记录').click()
  await page.locator('.study-records').waitFor()
  assert.equal(calls.filter(c => c.kind === 'query').length,2)
  assert.equal(await page.locator('.prj').getAttribute('title'),'研究一')
})

test('团队只按能力修订和完整构建号链接同一研究中的实验', async t => {
  const page = await isolated(t)
  const links: ResearchLink[] = [
    { study_id:'研究一', experiment_id:'实验-对照', page:'compare', title:'对照实验结论',
      ability_id:ability, status:'未知', text:'账号身份不可比', versions:[version(2)] },
    { study_id:'研究一', experiment_id:'实验-跨轮', page:'rounds', title:'多轮结果',
      status:'未知', text:'缺少可比较轮次', versions:[version(2),version(3)] },
    { study_id:'研究二', experiment_id:'其他实验', page:'compare', title:'另一项能力',
      ability_id:ability+'b', status:'未知', text:'其他', versions:[version(2)+'b'] },
  ]
  const opened: ResearchNavigate[] = []
  await page.exposeFunction('launchResearch', (target: ResearchNavigate) => opened.push(target))
  await page.addInitScript({ content:`
    const { links, ability, version } = ${JSON.stringify({ links,ability,version:version(2) })}
    const head = { dataset:'隔离库', cursor:1, backlog:0, gaps:[], synced_at:Date.now() }
    Object.assign(window, { monitor:{
      onNavigate:fn => { fn({ page:'abilities' }); return () => {} },
      subscribe:() => () => {},
      openResearch:to => window.launchResearch(to),
      researchLinks: async () => links,
      query:async ({kind}) => {
        if (kind === 'network') return { ...head, groups:[], goals:[], edges:[], task_count:0 }
        if (kind === 'notices') return { ...head, notices:[] }
        if (kind === 'meter') return {...head,minutes:[],hours:[],as_of:Date.now()}
        if (kind === 'overview') return {...head}
        if (kind === 'tasks') return {...head,tasks:[]}
        if (kind === 'abilities') return { ...head, abilities:[{ id:ability,name:'核对',events:[],status:'已接入' }] }
        if (kind === 'versions') return { ...head, versions:[{ id:version,status:'保留对照',text:'试验版本' }],
          usage:[],gains:[],calls:[],deliveries:[] }
        throw Error('意外调用 ' + kind)
      },
    } })
  ` })
  await page.goto(url)
  await page.getByRole('button',{name:'看对照实验'}).click()
  assert.deepEqual(opened[0],{ page:'compare',study_id:'研究一',experiment_id:'实验-对照' })
  const linksInCard=page.locator('#card button.row[title^="实验-"]')
  assert.equal(await linksInCard.count(),1)
  await page.keyboard.press('Control+k')
  await page.locator('#pq').fill('版本记录与成果')
  await page.locator('#pl .pi').getByText('版本记录与成果',{exact:true}).click()
  await page.locator('#card button[title="实验-跨轮"]').click()
  assert.deepEqual(opened[1],{ page:'rounds',study_id:'研究一',experiment_id:'实验-跨轮' })
  assert.equal(await linksInCard.count(),2)
  assert.equal(await page.locator('button[title="其他实验"]').count(),0)
})
