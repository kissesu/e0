import { before, after, test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { chromium, type Browser, type Page } from 'playwright-core'
import type { Ability, AbilityStep, Annotation, BoardPost, CoreNavigate, EdgeMessage, MonitorEvent, MonitorHead, MonitorQuery,
  MonitorTask, MonitorUpdate, Network, Note, Versions } from '../src/monitor-api'

let browser: Browser
before(async () => {
  const mac = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  const executablePath = process.env.CHROME_PATH || (existsSync(mac) ? mac : undefined)
  browser = await chromium.launch({ executablePath, headless: true, args: ['--enable-unsafe-swiftshader'] })
})
after(async () => browser?.close())

async function open(t: TestContext, viewport = { width: 1440, height: 900 }) {
  const page = await browser.newPage({ viewport })
  const errors: string[] = []
  page.on('pageerror', err => errors.push(err.message))
  page.setDefaultTimeout(4500)
  t.after(async () => { await page.close(); assert.deepEqual(errors, []) })
  return page
}
const url = new URL('../dist/index.html', import.meta.url).href
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true })
const at = Date.now() - 240_000
const goal = 'goal-test'
const task: MonitorTask = {
  id: 't-isolated', goal_id: goal, title: '核对投影记录与实际回执的对应关系'.repeat(12),
  group_id: 'core', member_id: 'co-1', parent_id: '', flow_id: 'flow-test', status: '已完成', created_at: at,
  updated_at: at + 180_000, rev: 1, goal_rev: 1, source: 'message', action_count: 1, receipt_count: 1,
}
const history: MonitorEvent[] = Array.from({ length: 180 }, (_, index) => {
  const seq = index + 1
  const receipt = seq === 128
  return {
    seq, id: 'event-' + seq, at: at + seq * 1000, kind: receipt ? 'receipt' : seq === 1 ? 'message.received' : 'plan.submitted',
    goal_id: goal, task_id: task.id, flow_id: task.flow_id, group_id: 'core', member_id: seq === 1 ? 'human' : 'co-1',
    action_id: receipt ? 'run-test' : '', attempt_id: 'at-test', hash: 'hash-' + seq, corrects: '', cause: '',
    title: receipt ? '运行命令' : '计划 ' + seq, source: receipt ? '操作回执' : '宿主消息', category: '计划',
    status: receipt ? '确认成功' : '已完成',
  }
})
const original = '<script>throw Error()</script>' + '长原文'.repeat(250)
const other = 'g-branch-012345678901234567'
const thread: BoardPost = { id:'post-1', goal_id:goal, group_id:other, member_id:other + '-co-2', kind:'待接手的工作',
  text:'请复核隔离记录', status:'待接手', audience:[other], public_task_id:task.id, at }
const posts: BoardPost[] = [thread, { ...thread, id:'post-2', status:'已接手', text:'检查读取记录' },
  { ...thread, id:'post-3', status:'有结果', text:'结果待核对' },
  { ...thread, id:'post-4', status:'已验证', text:'已核对原始证据' },
  { ...thread, id:'post-5', kind:'发现', text:'发现消息边界', status:undefined, audience:[] }]
async function start(t: TestContext, multi = false, improvement?:import('../src/api').Improvement,diagram=true) {
  const page = await open(t)
  const events = history.slice()
  const currentTask = {...task}
  const calls: MonitorQuery[] = []
  const business = { online: false, checks: 0 }
  const core: CoreNavigate[] = []
  const notes: Note[] = []
  const hours:import('../src/api').Meter['hours']=[]
  const accounts: import('../src/monitor-api').WeekAccount[] = []
  const workWeek:Partial<import('../src/monitor-api').MonitorViews['work_week']>={}
  const resources:import('../src/monitor-api').MonitorViews['resources']['resources']=[]
  const abilities: Ability[] = []
  const artifacts:import('../src/api').Artifact[]=[]
  const versions: Versions = { versions:[], calls:[], usage:[], gains:[], deliveries:[] }
  const head: MonitorHead = { dataset: 'isolated', cursor: 180, synced_at: Date.now(), backlog: 0, note_cursor: 0, gaps: [] }
  const network: Network = {
    goals: [{ id: goal, name: '验收组', status: '推进中', group_count: 0, member_count: 0, active_count: 0 }],
    groups: [{ id: 'core', name: '核心群', goal_id: '', goal_ids: [goal], member_count: 7, task_count: 6, status: '协作中',
      members: [{ id: 'co-1', name: '协调者', role: 'co', status: '可接手' }] }],
    edges: [{ source: 'human', target: 'core', count: 3 }], task_count: 6,
  }
  const edgeRows: EdgeMessage[] = [
    { id:'reply', seq:3, at:at + 20, goal_id:goal, source:other, target:'core', kind:'直接消息',
      text:'已回复原文', task_id:task.id, reply_to:'first' },
    { id:'notice', seq:2, at:at + 10, goal_id:goal, source:other, target:'core', kind:'消息板',
      text:thread.text, task_id:task.id, post_id:thread.id },
    { id:'first', seq:1, at, goal_id:goal, source:'core', target:other, kind:'直接消息',
      text:'原消息', event_id:'event-2' },
  ]
  if (multi) {
    Object.assign(network.goals[0], { group_count: 1, member_count: 3, active_count: 1 })
    network.groups[0].roles = ['co','re','en','ve','ch']
    network.groups.push(
      { id:other, goal_id:goal, name:'记录回放群', roles:['co','ve','ch'], member_count:3, task_count:2,
        status:'协作中', members:[
          { id:other+'-co-2', name:'协调者', role:'co', status:'工作中' },
          { id:other+'-ve-2', name:'验证者', role:'ve', status:'等待新证据' },
          { id:other+'-ch-5', name:'检查者', role:'ch', status:'已暂停', target:other+'-co-2' },
        ] },
      { id:'retired', goal_id:goal, name:'已交接的群', member_count:0, task_count:1, status:'已解散', merged_into:other },
    )
    network.edges.push({ source:'core', target:other, count:edgeRows.length })
  }
  const update = async (detail: MonitorUpdate) => page.evaluate(payload =>
    window.dispatchEvent(new CustomEvent('monitor-update', { detail: payload })), detail)
  await page.exposeFunction('toCore', (to: CoreNavigate) => { core.push(to) })
  await page.exposeFunction('annotate', (body: Annotation) => {
    const note = { ...body, author: '我', at: Date.now(), id: 'note-' + notes.length }
    notes.push(note)
    return note
  })
  await page.exposeFunction('query', (q: MonitorQuery | { kind: 'business' }) => {
    if (q.kind === 'business') {
      business.checks++
      return business.online
    }
    calls.push(q)
    if(q.query==='分路核对'){
      if(q.kind==='tasks'){
        const items=(q.before?[1]:[7,6,5,4,3,2]).map(n=>({...task,id:'split-'+n,title:'分路核对任务 '+n}))
        return {...head,tasks:items,total:7,has_more:!q.before,next:2}
      }
      if(q.kind==='lookup'){
        const found=(q.before?[5,2,1]:[12,11,8,7,6]).map(seq=>({id:'split-event-'+seq,seq,at,
          goal_id:goal,group_id:'core',source:'core',target:other,text:'分路核对消息 '+seq}))
        return {...head,found,total:8,overlap:4,has_more:!q.before}
      }
      if(q.kind==='events'){
        const rows=(q.before?[5,4,3]:[12,11,10,9,8]).map(seq=>({...events[0],id:'split-event-'+seq,
          seq,goal_id:goal,title:'分路核对日志 '+seq,summary:''}))
        return {...head,events:rows,total:8,has_more:!q.before}
      }
    }
    switch (q.kind) {
      case 'overview':return {...head,improvement,stats:{provider:'codex',model:'',effort:'low',session_count:1,today:0,rejected:0,opened:0}}
      case 'meter':return {...head,minutes:[],hours,limits:[],as_of:head.synced_at,
        lifetime:hours.length&&hours.every(r=>r.usd!=null)?hours.reduce((s,r)=>s+r.usd!,0):null}
      case 'outputs':return {...head,artifacts,outputs:[]}
      case 'mission':return {...head,revisions:[],current:{goal:'原目标',goal_rev:1,coordinator:'co-1',created_at:at},groups:network.groups.filter(g=>g.goal_id===q.goal_id)}
      case 'lookup':{
        if(q.query==='同名原帖')return {...head,total:2,overlap:0,found:[
          {id:'poster',seq:12,post_id:'post-0',goal_id:goal,at,group_id:'core',text:'同名原帖'},
          {id:'notice',seq:11,message_id:'msg-1',source:'core',target:other,goal_id:goal,at,group_id:'core',text:'同名原帖'},
        ]}
        if(q.query!=='查找旧帖')return {...head,found:[],total:0,overlap:0}
        const n=q.before??227
        const length=Math.min(q.limit??45,n-1)
        return {...head,total:226,overlap:0,found:Array.from({length},(_,i)=>({id:'item-'+(n-1-i),seq:n-1-i,post_id:'p-'+i,
          goal_id:goal,at,group_id:'core',text:'旧帖第 '+(n-1-i)+' 项'})),has_more:n-length>1}
      }
      case 'resources':return {...head,resources}
      case 'work_week': {
        const to=q.to??head.synced_at
        return {...head,from:to-7*86400000,to,as_of:head.synced_at,...workWeek,
          items:q.to?[]:workWeek.items}
      }
      case 'abilities': return { ...head, abilities }
      case 'versions': return { ...head, ...versions }
      case 'group': return { ...head, group:network.groups.find(g => g.id === q.group_id),
        workspace:'/private/tmp/隔离测试', events:['创建新群','委派复核任务','移交任务','解散旧群'].map((title,i) =>
          ({ ...events[i], title, category:'组织' })) }
      case 'edge': {
        if(q.source==='human'||q.target==='human')return {...head,total:1,has_more:false,
          messages:[{id:'human-message',seq:1,at,source:'human',target:'core',text:'人类原始消息',kind:'直接消息',goal_id:goal}]}
        const rows = edgeRows.filter(m => !q.before || m.seq < q.before)
        return { ...head, messages:rows.slice(0,2), total:edgeRows.length, has_more:rows.length > 2 }
      }
      case 'board': {
        const post = q.post_id === 'corrected' ? { ...thread, id:'corrected', text:original, corrects:thread.id }
          : posts.find(p => p.id === q.post_id)
        const action = { group_id:other, member_id:other+'-en-1', id:'action', at, task_id:task.id, event_id:'event-4' }
        const labels={pending:'待接手',claimed:'已接手',result:'有结果',verified:'已验证'}
        const rows=multi?posts.filter(p=>q.goal_id===p.goal_id&&(!q.query||p.text.includes(q.query))
          &&(!q.board_status||labels[q.board_status as keyof typeof labels]===p.status)
          &&(!q.post_type||q.post_type==='work'||(q.post_type==='other'?!p.status:q.post_type===p.kind))):[]
        return { ...head, posts:rows,total:rows.length, has_more:false, post,
          replies:post?.id === 'corrected' ? [thread] : post ? [{ ...post, id:'corrected', text:original, corrects:post.id }] : [],
          claims:[{ ...action, status:'已接手' }], reads:[{...action,status:'已读取',post_id:post?.id},{...action,id:'unrelated',status:'其他帖子',post_id:'unrelated'}],
          verifications:[{ ...action, status:'已验证', references:['receipt-4'] }] }
      }
      case 'weekly': return { ...head, as_of:head.synced_at, accounts }
      case 'network': return { ...head, ...network,boards:network.boards??(multi?[{goal_id:goal,posts:5,replies:0,pending:1,claimed:1,result:1,verified:1}]:[]), groups: q.to ?
        network.groups.map(g => ({ ...g, status: '未知', task_count: 1 })) : network.groups }
      case 'notices': return { ...head, notices: [
        { message_id: 'notice', goal_id: goal, text: '待处理的提醒', kind: 'reminder', created_at: at },
      ] }
      case 'tasks': return { ...head, tasks: [currentTask], total: 1, has_more: false, children: [], artifacts: [],
        attempts: [{ id: 'at-test', member_id: task.member_id, created_at: at + 100, completed_at: at + 155_000,
          state: 'complete', provider: 'codex' }] }
      case 'events': {
        const changes=['创建新群','委派复核任务','移交任务','解散旧群'].map((title,i)=>({...events[i],title,category:'组织'}))
        const rows = (q.group_changes?changes:events).filter(e => (!q.before || e.seq < q.before) && (!q.after || e.seq > q.after) && (!q.communication || e.member_id === 'human') &&
          (!q.category || e.category === q.category) && (!q.query || e.id === q.query) &&
          (!q.event_kind||e.kind===q.event_kind)&&(!q.event_id||q.event_id===e.id)).reverse()
        const shown = (q.after?rows.reverse():rows).slice(0, q.limit)
        return { ...head, events: shown, total: rows.length, has_more: shown.length < rows.length, annotations: notes }
      }
      case 'detail': {
        const event = events.find(e => e.id === q.event_id)!
        return { ...head, event, raw: { id: event.id, data: { item: { command: original, type: 'command' } } },
          related: [event], annotations: notes, independent_hash: event.hash }
      }
      case 'verify': return { ...head, matched: 180, different: 0, missing: 0, unverified: 0, checked_at: Date.now() }
    }
  })
  await page.addInitScript({ content: `
    function listen(name, handler) {
      const on = e => handler(e.detail)
      window.addEventListener(name, on)
      return () => window.removeEventListener(name, on)
    }
    window.monitor = { query: async q => Object.freeze(await query(q)), annotate, toCore,
      context:async()=>({profile:{name:'清禾',color:0}}),
      subscribe: (scope, handler) => listen('monitor-update', handler),
      onNavigate: handler => listen('nav', handler) }
  ` })
  await page.goto(url)
  const canvas = page.locator('#stage')
  await page.locator('.roster-list').waitFor()
  if(diagram){
    await button(page,'关系图').click()
    await canvas.waitFor()
    await page.locator('.nd.core').waitFor()
  }
  return { page, core, notes, calls, update, head, network, canvas, edgeRows, abilities, artifacts, versions, accounts, business, hours, resources, workWeek, events, currentTask }
}

async function jump(page:Page,name:string){
  await page.keyboard.press('Control+k')
  await page.locator('#pq').fill(name)
  await page.locator('#pl .pi span').getByText(name,{exact:true}).or(page.locator('#pl .pi').getByText(name,{exact:true})).first().click()
  await page.locator('#pq').waitFor({state:'hidden'})
}

async function navigate(page:Page,detail:import('../src/monitor-api').MonitorNavigate){
  await page.evaluate(detail=>window.dispatchEvent(new CustomEvent('nav',{detail})),detail)
}

test('团队默认列出群与成员，可检索并进入详情，关系图按需打开',async t=>{
  const {page,canvas}=await start(t,true,undefined,false)
  assert.equal(await canvas.count(),0)
  const roster=page.locator('.roster-list')
  await roster.getByText('核心群',{exact:true}).first().waitFor()
  for(const [width,height] of [[800,600],[1600,900]]){
    await page.setViewportSize({width,height})
    const box=(selector:string)=>page.locator(selector).evaluate(el=>{
      const {top,bottom,left,right}=el.getBoundingClientRect()
      return {top,bottom,left,right,mid:(top+bottom)/2}
    })
    const [tabs,sync,field,button,left,right]=await Promise.all(
      ['#drawer-tabs','#msync','.roster-list .cq','.roster-list header .btn','.roster-list','#card'].map(box))
    assert.ok(sync.left-tabs.right>=10&&Math.abs(sync.mid-tabs.mid)<1)
    assert.ok(Math.abs(button.mid-field.mid)<1&&button.left-field.right>=6)
    assert.ok(Math.abs(left.top-right.top)<1&&Math.abs(left.bottom-right.bottom)<1)
    assert.equal(await page.locator('#mfoot').count(),0)
  }
  await roster.getByLabel('查找群或成员').fill('记录回放群')
  await roster.getByText('记录回放群',{exact:true}).click()
  await page.locator('#card h2').filter({hasText:'记录回放群'}).first().waitFor()
  await roster.getByLabel('查找群或成员').fill('')
  await roster.locator('.team-people button').first().click()
  await page.locator('#card .back').waitFor()
  await button(page,'关系图').click()
  await canvas.waitFor()
  await button(page,'成员列表').click()
  await roster.waitFor()
  assert.equal(await canvas.count(),0)
})

test('单一核心群命中成员和真实通信，近景可平移缩放和复位，远景使用 WebGL2',async t=>{
  const {page,canvas,calls}=await start(t)
  assert.equal(await page.evaluate(()=>!window.e0&&!('discussion' in window)),true)
  const core=canvas.locator('.nd.core')
  assert.equal(await core.count(),1)
  const line=canvas.locator('.ehit').filter({hasNot:page.locator('path')}).first()
  await line.waitFor({state:'attached'})
  const box=(await canvas.boundingBox())!
  const x=box.x+12,y=box.y+27
  await page.mouse.move(x,y)
  await page.mouse.down()
  await page.mouse.move(x+54,y+18,{steps:3})
  await page.mouse.move(x,y,{steps:3})
  await page.mouse.up()
  assert.equal(await page.locator('#card h2').innerText(),'群与成员')
  await core.locator('.nh').click()
  await page.locator('#def').waitFor()
  assert.match(await page.locator('#card').innerText(),/协调者/)
  await page.keyboard.press('Escape')
  await line.press('Enter')
  await page.getByText('人类原始消息').waitFor()
  assert.ok(calls.some(q=>q.kind==='edge'&&q.source==='human'&&q.target==='core'))
  await page.keyboard.press('Escape')
  const before=(await core.boundingBox())!.width
  await canvas.dispatchEvent('wheel',{deltaY:-49,ctrlKey:true,clientX:x+300,clientY:y+200})
  assert.ok((await core.boundingBox())!.width>before)
  await page.keyboard.press('Control+0')
  await page.waitForFunction(w=>Math.abs(document.querySelector('.nd.core')!.getBoundingClientRect().width-w)<1,before)
  await page.locator('#stage').dispatchEvent('wheel',{deltaY:2000,metaKey:true,clientX:372,clientY:305})
  const far=page.locator('#far[data-ready=true]')
  await far.waitFor()
  assert.ok(await far.evaluate(n=>(n as HTMLCanvasElement).getContext('webgl2')!=null))
  assert.equal(await page.locator('.far-item').count(),1)
})

test('监控断开保留上一帧，恢复按游标补读，通知和去沟通只跳转工作区',async t=>{
  const {page,update,network,head,calls,core,canvas}=await start(t)
  await update({disconnected_since:Date.now()-10500})
  await page.locator('#state.mon').waitFor()
  assert.doesNotMatch(await page.locator('#state').innerText(),/照常工作|团队仍在工作/)
  assert.match(await page.locator('#msync').innerText(),/画面停在/)
  assert.equal(await page.locator('.monitor-app[data-disconnected=true]').count(),1)
  assert.ok(await canvas.isVisible())
  const header=page.locator('.nd.core .nh')
  assert.equal(await header.getAttribute('title'),'6 项任务')
  await page.locator('#msync').click()
  await page.locator('#sync-log').getByText(/补不上的记录会标为未知/).waitFor()
  await page.keyboard.press('Escape')
  await button(page,'去沟通').click()
  assert.deepEqual(core,[{goal_id:''}])
  for(const n of [7,8]){
    network.groups[0].task_count=n
    head.cursor++
    await update(head)
    await page.locator('#state.mon').waitFor({state:'hidden'})
    await page.locator('.nd.core .nh[title="'+n+' 项任务"]').waitFor()
  }
  assert.ok(calls.some(q=>q.kind==='network'&&q.after===180))
  assert.equal(await page.getByRole('alert').count(),0)
  await jump(page,'通知')
  await page.getByText('待处理的提醒').click()
  assert.deepEqual(core.at(-1),{goal_id:goal,message_id:'notice'})
})

test('仅监控中断时确认业务在线，随后后台停机撤下在线提示',async t=>{
  const {page,update,head,business,core}=await start(t)
  assert.equal(business.checks,0)
  business.online=true
  await update({disconnected_since:Date.now()-800})
  await page.locator('#state').getByText(/团队仍在工作/).waitFor()
  business.online=false
  await page.locator('#state').getByText(/工作区也未连接/).waitFor({timeout:8500})
  assert.ok(business.checks>=2)
  assert.equal(await button(page,'去沟通').count(),1)
  assert.deepEqual(core,[])
  await update(head)
  await page.locator('#state').waitFor({state:'hidden'})
})

test('按时间查看会筛选群、消息和任务，无法还原的活动状态显示未知',async t=>{
  const {page,calls}=await start(t)
  await button(page,'时间范围').click()
  await button(page,'自定起止时间').click()
  const startAt=Date.now()-600000
  const local=new Date(startAt-new Date(startAt).getTimezoneOffset()*60000).toISOString().slice(0,16)
  await page.locator('input[type=datetime-local]').first().fill(local)
  await button(page,'查看这段时间').click()
  await page.locator('.nd.core .nh[title="1 项任务"]').waitFor()
  assert.match(await page.locator('.nd.core .st').innerText(),/未知/)
  await page.locator('.nd.core .nh').click()
  await page.locator('#def').waitFor()
  assert.ok(calls.some(q=>q.kind==='tasks'&&q.group_id==='core'&&q.from&&q.to))
  await page.keyboard.press('Escape')
  await page.locator('.ehit').first().press('Enter')
  await page.getByText('人类原始消息').waitFor()
  assert.ok(calls.some(q=>q.kind==='edge'&&q.source==='human'&&q.from&&q.to))
})

async function taskDetail(page: Page) {
  await jump(page,'所有任务')
  await page.getByTitle(task.title+' · '+task.id).click()
  await button(page,'执行记录').click()
  await page.locator('.cg[aria-current=true]').waitFor()
}

test('任务故事线只采用任务级结果，忽略工作失败、复测和纠正', async t => {
  const {page,events} = await start(t)
  for (const [i,kind] of ['task.completed','job.failed','verification.submitted','result.correction'].entries()) {
    events[176+i]={...events[176+i],kind,summary:kind==='task.completed'?'整项任务已交付':'局部工作记录'}
  }
  await taskDetail(page)
  assert.equal(await page.locator('#s-story .sn').last().locator('b').innerText(),'整项任务已交付')
})

test('任务故事线重开后不再引用上一修订的失败', async t => {
  const {page,events,currentTask}=await start(t)
  Object.assign(currentTask,{rev:2,status:'执行中',progress:'复查补充材料'})
  events[177]={...events[177],kind:'task.failed',status:'确认失败',summary:'原件缺失'}
  events[178]={...events[178],kind:'task.reopened'}
  events[179]={...events[179],kind:'task.claimed'}
  await taskDetail(page)
  assert.equal(await page.locator('#s-story .sn').last().locator('b').innerText(),'复查补充材料')
})

test('任务故事线在重新领取后显示成员暂停，不沿用上一次的额度等待', async t => {
  const {page,events,currentTask}=await start(t)
  Object.assign(currentTask,{status:'等待资源',progress:'成员已暂停，等待恢复'})
  events[177]={...events[177],kind:'task.waiting',status:'等待资源',summary:'额度已用尽'}
  events[178]={...events[178],kind:'task.claimed',status:'已接手'}
  events[179]={...events[179],kind:'turn.interrupted',status:'已取消'}
  await taskDetail(page)
  assert.equal(await page.locator('#s-story .sn').last().locator('b').innerText(),'成员已暂停，等待恢复')
})

test('长标题、长原文和长列表保留选中行，讨论只转交引用号，标注只发到监控侧', async t => {
  const { page, core, notes, calls } = await start(t)
  await taskDetail(page)
  const selected=page.locator('.cg[aria-current=true] .ct')
  assert.match(await selected.innerText(),/运行命令/)
  assert.ok(await selected.evaluate(el=>parseFloat(getComputedStyle(el).paddingLeft)>=10))
  assert.ok(await page.locator('#card .in').evaluate(n => {
    const box=n.getBoundingClientRect(),card=n.parentElement!.getBoundingClientRect()
    return n.scrollTop>0&&box.top-card.top>=12&&card.bottom-box.bottom>=12
  }))
  assert.equal(await page.locator('#card h2').innerText(),task.title)
  assert.ok(await page.locator('#card .in').evaluate(n=>n.scrollWidth<=n.clientWidth))
  await button(page,'讨论').click()
  assert.deepEqual(core, [{ goal_id: goal, references: [task.id, 'run-test'], discuss: true }])
  await selected.click()
  await page.locator('pre.raw').waitFor()
  assert.equal(await page.locator('pre script').count(), 0)
  assert.ok((await page.locator('.raw').innerText()).includes(original))
  assert.ok(await page.locator('.raw').evaluate(n => n.scrollHeight > n.clientHeight))
  assert.equal(await page.locator('#card .cf button[title]').count(),4)
  await page.getByText(/摘要与独立副本一致/).waitFor()
  const checks=()=>calls.filter(c=>c.kind==='verify'&&c.event_id==='event-128').length
  const before=checks()
  await button(page,'重新核对').click()
  await page.getByLabel('监控标注',{exact:true}).fill('复核确认')
  assert.ok(await page.locator('.anbox.expanded').evaluate(el=>{
    const [field,action]=[...el.children].map(child=>child.getBoundingClientRect())
    return Math.abs(field.left-el.closest('.sec')!.getBoundingClientRect().left)<1&&
      Math.abs(field.top-action.top)<1&&Math.abs(field.bottom-action.bottom)<1
  }))
  await button(page,'追加到监控侧').click()
  await page.locator('.note').waitFor()
  assert.equal(notes[0].event_id, 'event-128')
  await button(page,'更正').click()
  await page.getByLabel('监控标注',{exact:true}).fill('补充原因')
  await button(page,'追加到监控侧').click()
  await page.locator('.note').nth(1).waitFor()
  assert.deepEqual(notes.map(n => n.kind), ['note','correction'])
  const stamps = await page.locator('.note small').allInnerTexts()
  assert.equal(stamps.length, 2)
  for (const stamp of stamps) assert.match(stamp, /\d{2}-\d{2} \d{2}:\d{2}$/)
  assert.ok(checks()>before&&before>=1)
  assert.ok(calls.every(c => !JSON.stringify(c).includes('补充原因')))
  await page.getByTitle('run-test',{exact:true}).click()
  await page.locator('#card .ch').filter({ hasText: 'run-test' }).waitFor()
  await selected.waitFor()
  assert.ok(calls.some(q => q.kind==='events'&&q.object_type === 'action' && q.attempt_id === 'at-test'))
  await page.locator('#card .back').click()
  await page.locator('pre.raw').waitFor()
  await page.locator('#card .back').click()
  await selected.waitFor()
  assert.match(await selected.innerText(),/运行命令/)
})

test('观测搜索覆盖成员、实际成果、能力和问题，用编号查找后按原目标打开',async t=>{
  const issue={id:'ISS-deadbeef0321',code:'timeout',reproduce:'重新计算指标',priority:2,frequency:3,state:'open',
    first_signal:'sig-1',last_signal:'sig-1',created_at:at,updated_at:at}
  const {page,network,artifacts,abilities,calls}=await start(t,true,{problems:[issue],runs:[],signals:[],checks:[]})
  network.goals.push({...network.goals[0],id:'e0-self',name:'改进 e0'})
  network.groups.push({id:'problems',name:'问题收集群',kind:'service',goal_id:'',member_count:0,task_count:0,status:'协作中'})
  const file={id:'ART-aabb112233445566',name:'表格原件',goal_id:goal,task_id:task.id,status:'形成候选',created_at:at}
  artifacts.push(file)
  abilities.push({id:'skill-check',name:'表格原件',goal_id:'e0-self',status:'有效',events:[]})
  const search=async(q:string,section:string)=>{
    await page.keyboard.press('Control+k')
    await page.locator('#pq').fill(q)
    const group=page.locator('#pl [data-section="'+section+'"]')
    await group.waitFor()
    return group
  }
  const member=other+'-ve-2'
  const members=await search(member,'成员')
  await members.getByText('验证者',{exact:true}).waitFor()
  assert.ok(calls.some(q=>q.kind==='network'&&q.roster))
  assert.equal(await members.locator('.pg-goal').innerText(),'验收组')
  assert.ok(!(await members.innerText()).includes(member))
  await members.locator('.pi').click()
  await page.locator('#card').getByText('身份',{exact:true}).waitFor()
  assert.ok(calls.some(q=>q.kind==='tasks'&&q.member_id===member))
  const output=await search('表格原件','交付')
  await output.getByText('验收组',{exact:true}).waitFor()
  assert.equal(await output.locator('.pi').count(),2)
  assert.deepEqual((await output.locator('.pg-goal').allTextContents()).sort(),['改进 e0','验收组'].sort())
  await page.locator('#pq').fill(file.id)
  await output.getByText('表格原件',{exact:true}).click()
  await page.locator('#s-chain').waitFor()
  assert.ok(calls.some(q=>q.kind==='outputs'&&q.goal_id===goal&&q.artifact_id===file.id))
  const problems=await search(issue.id,'问题')
  assert.equal(await problems.locator('.pg-goal').innerText(),'改进 e0')
  assert.match(await problems.innerText(),/超时/)
  assert.ok(!(await problems.innerText()).includes(issue.id))
  await problems.locator('.pi').click()
  await page.locator('#card').getByText('问题收集群',{exact:true}).first().waitFor()
})

test('观测搜索在所属分组单独翻任务、日志和群间消息，交集跨页只计一次',async t=>{
  const {page,calls}=await start(t,true)
  await page.keyboard.press('Control+k')
  await page.locator('#pq').fill('分路核对')
  const goals=page.locator('#pl [data-section="目标"]')
  const talk=page.locator('#pl [data-section="对话"]')
  await goals.getByText('分路核对任务 7',{exact:true}).waitFor()
  await talk.getByText('分路核对消息 12',{exact:true}).waitFor()
  assert.equal(await goals.locator('.pg small').innerText(),'7')
  assert.equal(await talk.locator('.pg small').innerText(),'12')
  assert.equal(await goals.locator('.pi').count(),5)
  assert.equal(await talk.locator('.pi').count(),5)
  await goals.getByText('查看全部 7 条 ›',{exact:true}).click()
  await goals.locator('.more2').click()
  await goals.getByText('分路核对任务 1',{exact:true}).waitFor()
  const next=()=>calls.filter(c=>c.query==='分路核对'&&c.before).map(c=>[c.kind,c.before])
  assert.deepEqual(next(),[['tasks',2]])
  await talk.getByText('查看全部 12 条 ›',{exact:true}).click()
  assert.equal(await talk.locator('.pg-goal').count(),1)
  await talk.locator('.more2').filter({hasText:'消息'}).click()
  await talk.getByText('分路核对消息 1',{exact:true}).waitFor()
  assert.deepEqual(next(),[['tasks',2],['lookup',6]])
  await talk.locator('.more2').filter({hasText:'变更'}).click()
  await talk.getByText('分路核对日志 3',{exact:true}).waitFor()
  assert.deepEqual(next(),[['tasks',2],['lookup',6],['events',8]])
  assert.equal(await talk.locator('.pg small').innerText(),'12')
  assert.equal(await talk.locator('.pi').count(),12)
  assert.equal(await talk.getByText('分路核对日志 5',{exact:true}).count(),0)
  assert.equal(await talk.locator('.more2').count(),0)
})

test('同目标同名的原帖与通知合并，展开提示类型，非首页的帖子仍在最近',async t=>{
  const {page}=await start(t,true)
  const open=()=>page.keyboard.press('Control+k')
  await open()
  await page.locator('#pq').fill('同名原帖')
  const group=page.locator('#pl [data-section="对话"]')
  await group.getByText('同名原帖',{exact:true}).first().waitFor()
  assert.equal(await group.locator('.pi').count(),1)
  await group.getByText('×2',{exact:false}).click()
  assert.equal(await group.locator('.duplicate').count(),2)
  await group.locator('.duplicate').filter({hasText:'帖子'}).click()
  await page.locator('#pq').waitFor({state:'hidden'})
  const board=page.locator('#card #panel')
  await board.waitFor()
  await page.locator('#card .back').click()
  await board.waitFor({state:'hidden'})
  await open()
  const last=page.locator('#pl [data-section="最近"]')
  await last.getByText('同名原帖',{exact:true}).waitFor()
  await last.getByText('同名原帖',{exact:true}).click()
  await page.locator('#pq').waitFor({state:'hidden'})
  await board.waitFor()
  assert.ok(await page.evaluate(()=>!Object.entries(localStorage).some(([key,s])=>key.startsWith('e0.recent.')&&s.includes('同名原帖'))))
})

test('搜索用各类对象的游标翻过两百条命中，切换关键字清除旧页',async t=>{
  const {page,calls}=await start(t)
  await page.keyboard.press('Control+k')
  await page.locator('#pq').fill('查找旧帖')
  await page.getByText('旧帖第 226 项',{exact:true}).waitFor()
  const first=page.getByText('旧帖第 1 项',{exact:true})
  const more=page.locator('#pl button.more2').first()
  for(let i=0;i<24;i++){
    await first.or(more).first().waitFor()
    if(await first.isVisible())break
    await more.click()
  }
  await page.getByText('旧帖第 1 项',{exact:true}).waitFor()
  assert.deepEqual(calls.filter(c=>c.kind==='lookup').map(c=>c.before??0),[0,182,137,92,47,2])
  assert.equal(await page.locator('#pl button.more2').count(),0)
  await page.locator('#pq').fill('event-15')
  await page.locator('#pl .pi').filter({hasText:'计划 15'}).waitFor()
  assert.equal(await page.locator('#pl .pi').filter({hasText:'旧帖'}).count(),0)
  await page.locator('#pq').fill('查找旧帖')
  await page.getByText('旧帖第 226 项',{exact:true}).waitFor()
  assert.equal(calls.filter(c=>c.kind==='lookup'&&c.query==='查找旧帖').at(-1)?.before,undefined)
  assert.equal(await page.locator('#pl [data-section="对话"] .pi').count(),5)
})

test('从搜索定位较早事件，窄窗在任务、日志和网络之间切换', async t => {
  const { page } = await start(t)
  await page.setViewportSize({ width: 720, height: 540 })
  await page.keyboard.press('Control+k')
  await page.locator('#pq').fill('event-15')
  await page.locator('#pl .pi').filter({hasText:'计划 15'}).click()
  await page.locator('#card .ch').filter({hasText:'计划 15'}).waitFor()
  await page.locator('#card .cf').getByTitle(task.id,{exact:true}).click()
  const selected=page.locator('.cg[aria-current=true] .ct')
  await selected.filter({ hasText: '计划 15' }).waitFor()
  await button(page,'查看更新的记录').click()
  await page.locator('#card .cg').nth(179).waitFor()
  assert.equal(await selected.count(), 1)
  await selected.click()
  await page.getByLabel('监控标注',{exact:true}).fill('核对')
  await button(page,'追加到监控侧').click()
  await page.locator('.note').waitFor()
  await page.locator('#card .back').click()
  await selected.waitFor()
  assert.match(await selected.innerText(),/计划 15/)
  assert.ok(await page.locator('#card .in').evaluate(n=>n.scrollTop>0&&n.scrollWidth<=n.clientWidth))
  await selected.click()
  await button(page,'来龙去脉').click()
  await page.getByRole('heading',{name:task.title}).waitFor()
  await page.locator('#brand button').first().click()
  await page.locator('.roster-list').waitFor()
  assert.ok(await page.locator('.monitor-app').evaluate(n => n.scrollWidth <= n.clientWidth))
})

async function edge(page:Page) {
  await page.locator('#edges .ehit').and(page.getByRole('button',{name:/记录回放群 ⇄ 核心群|核心群 ⇄ 记录回放群/})).press('Enter')
  await page.locator('#card .lm[title=reply]').waitFor()
}
async function showBoard(page:Page,name='验收组'){
  await jump(page,'消息板 · '+name)
  await page.locator('#panel .kan').waitFor()
  assert.equal(await page.locator('#card #panel').count(),1)
  assert.equal(await page.getByRole('dialog',{name:'消息板'}).count(),0)
  assert.equal(await page.getByRole('tab',{name:'消息板',selected:true}).count(),1)
}

test('多群只画实际通信，保留解散身份，组织时间线与成员跟进分开展示', async t => {
  const { page, calls, core } = await start(t, true)
  await jump(page,'群与连线')
  await page.locator('#card .cg').nth(3).waitFor()
  assert.equal(await page.locator('.nd.core').count(), 1)
  assert.equal(await page.locator('.nd.past').count(), 1)
  assert.match(await page.locator('#card .ch').innerText(), /2 个群 · 已释放 1/)
  assert.equal(await page.locator('#edges .ecount').count(), 2)
  assert.equal(await page.locator('#card .cg').count(), 4)
  await page.getByTitle('记录回放群 · '+other).click()
  const members=page.locator('#card .row[title*=" · '+other+'-"]')
  await members.nth(2).waitFor()
  assert.deepEqual(await members.evaluateAll(els=>els.map(el=>el.getAttribute('title')!.split(' · ')[1])),['co-2','ve-2','ch-5'].map(s=>other+'-'+s))
  assert.match(await members.last().innerText(),/检查 co-2/)
  assert.ok(await members.evaluateAll(els=>els.every(el=>el.scrollWidth<=el.clientWidth)))
  const definition=page.locator('#def')
  assert.match(await definition.locator('.kv').innerText(),/记录回放群/)
  assert(!(await definition.innerText()).includes(other))
  assert(!(await definition.innerText()).includes('/private/tmp/隔离测试'))
  await definition.getByText('详情',{exact:true}).click()
  await definition.getByText('群编号 '+other,{exact:true}).waitFor()
  await definition.getByText('工作环境 /private/tmp/隔离测试',{exact:true}).waitFor()
  await edge(page)
  await page.locator('.links button').filter({hasText:/原消息|回复的帖子/}).click()
  await page.locator('.lm.on').filter({hasText:'原消息'}).waitFor()
  assert.equal(await page.locator('.lm.on + .links').getByTitle(task.id).count(), 0, '原消息没有任务，不借用其他消息的任务')
  assert.ok(calls.some(q=>q.kind==='edge'&&q.before===2&&q.source==='core'&&q.target===other&&q.goal_id===goal))
  await page.locator('.lm').filter({hasText:'已回复原文'}).click()
  await button(page,'讨论').click()
  assert.deepEqual(core,[{goal_id:goal,discuss:true,references:['reply']}])
  await page.locator('#card .back').click()
  await page.locator('.nd.core .nh').click()
  await page.locator('#card #def').waitFor()
  await edge(page)
  await page.locator('.links button').filter({hasText:'帖子'}).click()
  await page.locator('.thd .post.sel').getByText(thread.text).waitFor()
})

test('连线上的消息板回复按帖子编号打开原帖和更正，讨论引用当前查看的帖子', async t => {
  const {page,edgeRows,calls,core}=await start(t,true)
  Object.assign(edgeRows[1],{kind:'回复',reply_to:thread.id,post_id:'corrected',text:original})
  await edge(page)
  await page.locator('[title=notice] + .links button').filter({hasText:/原消息|回复的帖子/}).click()
  const detail=page.locator('#panel .thd')
  await detail.getByText(thread.text).waitFor()
  assert.ok(!calls.some(q=>q.kind==='edge'&&q.before),'帖子不在群间消息分页里查找')
  assert.ok(calls.some(q=>q.kind==='board'&&q.post_id===thread.id&&q.goal_id===goal))
  await detail.getByTitle('corrected',{exact:true}).click()
  await detail.locator('.post.sel').getByText(original).waitFor()
  await button(page,'带着这条帖子讨论').click()
  assert.deepEqual(core,[{goal_id:goal,discuss:true,references:['corrected']}])
  await detail.getByTitle(thread.id,{exact:true}).first().click()
  await detail.locator('.post.sel').getByText(thread.text).waitFor()
})

test('直接消息的原件不在范围内时保留选中项，补读后遇到新消息不丢掉已有行', async t => {
  const {page,edgeRows,head,update,core}=await start(t,true)
  edgeRows[0].reply_to='missing'
  await edge(page)
  await page.locator('.lm[title=reply]').click()
  await page.locator('.lm.on + .links .lk').first().click()
  await page.getByRole('alert').filter({hasText:'当前范围内找不到原消息'}).waitFor()
  await button(page,'关闭提示').click()
  edgeRows.unshift({...edgeRows[1],id:'later',seq:4,text:'稍后到达'})
  head.cursor++
  await update(head)
  await page.locator('.lm[title=later]').waitFor()
  assert.deepEqual(await page.locator('.lm').evaluateAll(els=>els.map(el=>el.getAttribute('title'))),['later','reply','notice','first'])
  await button(page,'讨论').click()
  assert.deepEqual(core,[{goal_id:goal,discuss:true,references:['reply']}])
})

test('多个目标时由人类从全部目标或总对话选择群与连线、消息板的目标', async t => {
  const {page,calls,network,head,update}=await start(t,true)
  network.goals.push({...network.goals[0],id:'another',name:'另一目标'})
  head.cursor++
  await update(head)
  await page.locator('.fl[data-k=another]').waitFor()
  await jump(page,'群与连线')
  await page.locator('#card').getByText('验收组',{exact:true}).click()
  await page.locator('#card .ch').filter({hasText:'验收组'}).waitFor()
  assert.ok(calls.some(q=>q.kind==='network'&&q.goal_id===goal))
  await page.locator('.nd.me').click()
  await button(page,'与核心群的往来').click()
  await page.getByText('人类原始消息').waitFor()
  await showBoard(page)
  await page.locator('.kan .post').first().waitFor()
  assert.ok(calls.filter(q=>q.kind==='board').every(q=>q.goal_id===goal))
})

test('消息板四栏、原文、更正与读取回执只读，定向正文不转交给核心群', async t => {
  const {page,notes,calls,core}=await start(t,true)
  await showBoard(page)
  await page.locator('.kan .post').nth(3).waitFor()
  assert.deepEqual(await page.locator('.kan .kc').evaluateAll(rows=>rows.map(row=>row.getAttribute('data-stage'))),
    ['待接手','已接手','有结果','已验证'])
  await page.locator('[data-post=post-4]').click()
  const drawer=page.locator('#panel')
  await drawer.locator('.thd').getByText('已核对原始证据').waitFor()
  assert.match(await drawer.locator('.topic p').innerText(),/发给记录回放群/)
  assert.equal(await drawer.locator('.thd .post').count(),2)
  assert.match(await drawer.locator('.thd .member-id').first().innerText(),/co-2/)
  assert.equal(await drawer.locator('script').count(),0)
  for(const [section,state] of [['接手登记','已接手'],['读过','已读取'],['结果与验证','已验证']]){
    const entry=drawer.locator('.sec').filter({has:page.locator('h3').filter({hasText:section})})
    const member=entry.getByTitle(other+'-en-1',{exact:true})
    await member.filter({hasText:state}).waitFor()
    assert.match(await member.innerText(),/en-1/)
    assert.ok(await member.evaluate(el=>el.scrollWidth<=el.clientWidth))
  }
  assert.equal(await drawer.getByText('其他帖子').count(),0)
  await drawer.getByTitle('receipt-4',{exact:true}).waitFor()
  await button(page,'带着这条帖子讨论').click()
  assert.deepEqual(core,[{goal_id:goal,discuss:true,references:['post-4']}])
  assert.deepEqual(notes,[])
  assert.ok(calls.filter(q=>q.kind==='board').every(q=>q.goal_id===goal))
  await page.locator('#card .back').click()
  await page.getByLabel('按标题查找帖子').fill('边界')
  await page.locator('.kan .post').first().waitFor({state:'hidden'})
  await drawer.getByText('发现消息边界').click()
  await drawer.locator('.topic').getByText(/发给全部群/).waitFor()
})

test('小窗口可查看群列表和消息，空消息板不渲染帖子', async t => {
  const {page}=await start(t)
  await page.setViewportSize({width:720,height:540})
  await jump(page,'群与连线')
  await page.locator('#card .row').filter({hasText:'清禾 ⇄ 核心群'}).click()
  await page.getByText('人类原始消息').waitFor()
  await page.locator('#card .back').click()
  await page.getByTitle('核心群 · core').click()
  await page.getByTitle(task.title+' · '+task.id).click()
  await page.getByRole('heading',{name:task.title}).waitFor()
  await showBoard(page)
  await page.getByText('没有符合的帖子').waitFor()
  assert.equal(await page.locator('#panel .post').count(),0)
  assert.ok(await page.locator('.monitor-app').evaluate(n=>n.scrollWidth<=n.clientWidth))
})

test('查看已释放的群时，空消息板旁边的群卡与汇总行互不覆盖',async t=>{
  const {page,head,network,update}=await start(t,true)
  network.boards=[]
  network.groups[1].status='已释放'
  head.cursor++
  await update(head)
  await page.locator('.nd.slim').waitFor()
  await page.keyboard.press('Control+k')
  await page.locator('#pq').fill('已交接的群')
  await page.locator('#pl .pi').filter({hasText:'已交接的群'}).first().click()
  const selected=page.locator('.nd[data-k=retired]')
  await selected.waitFor()
  const card=await selected.boundingBox(),more=await page.locator('.nd.slim').boundingBox()
  assert(card&&more&&card.y+card.height<=more.y,'已释放群与汇总行重叠')
})

test('放大目标后选中的通信保留端点并位于中间群卡下面，图形上下文丢失仍能读消息', async t => {
  const { page, head, network, update } = await start(t,true)
  for (let i=2; i<=6; i++) {
    network.groups.push({ ...network.groups[1], name:'工作群 ' + i, id:'stage-' + i })
    network.edges.push({ source:i%2 ? 'core' : other, target:'stage-' + i, count:i * 12 })
  }
  head.cursor++
  await update(head)
  await page.locator('.nd[data-k=stage-6]').waitFor()
  await page.locator('.fl[data-k="'+goal+'"]').dblclick()
  await page.locator('#world.zoomed').waitFor()
  await page.locator('.ehit').and(page.getByRole('button',{name:/记录回放群 ⇄ 工作群 6/})).press('Enter')
  await page.locator('.lm[title=reply]').waitFor()
  const check=()=>page.locator('.ehit').and(page.getByRole('button',{name:/记录回放群 ⇄ 工作群 6/})).evaluate(el=>{
    const obstacle=document.querySelector('.nd[data-k="stage-4"]')!.getBoundingClientRect()
    const path=el as SVGPathElement
    return Array.from({length:151},(_,i)=>path.getPointAtLength(i*path.getTotalLength()/150)).some(p=>{
      const world=p.matrixTransform(path.getScreenCTM()!)
      return world.x>obstacle.left&&world.x<obstacle.right&&world.y>obstacle.top&&world.y<obstacle.bottom
    })
  })
  const underCard=await check()
  const layers=await page.evaluate(()=>{
    const mesh=document.querySelector('canvas.mesh')!
    const node=document.querySelector('.nd[data-k="stage-4"]')!
    const rect=node.getBoundingClientRect()
    return [getComputedStyle(mesh).zIndex,getComputedStyle(mesh).pointerEvents,
      node.contains(document.elementFromPoint(rect.x+rect.width/2,rect.y+rect.height/2))]
  })
  assert.deepEqual(layers,['0','none',true],'连线不得拦截群卡，穿过群卡为'+underCard)
  assert.deepEqual(await page.locator('#edges .ehit').and(page.getByRole('button',{name:/记录回放群 ⇄ 工作群 6/}))
    .evaluate(n=>['data-from','data-to'].map(k=>n.getAttribute(k))),[other,'stage-6'])
  assert.equal(await page.locator('#edges .ecount').count(),7)
  await edge(page)
  await page.locator('#stage').dispatchEvent('wheel',{deltaY:100,metaKey:true,clientX:372,clientY:305})
  const canvas=page.locator('#far[data-ready=true]')
  const extension=await canvas.evaluateHandle(node=>(node as HTMLCanvasElement).getContext('webgl2')!.getExtension('WEBGL_lose_context')!)
  await extension.evaluate(e=>e.loseContext())
  await page.getByText(/WebGL 2 暂不可用/).waitFor()
  assert.ok(await page.getByText('已回复原文').isVisible())
  await extension.evaluate(e=>e.restoreContext())
  await page.locator('#far[data-lost=false]').waitFor()
  await page.locator('#card .back').click()
  await page.locator('#world.zoomed').waitFor()
  await page.locator('#edges .ecount').nth(6).waitFor()
  assert.equal(await page.locator('#edges .ecount').count(),7)
  await extension.dispose()
})

test('切换目标时清除消息板选择，不向新目标发送旧帖编号',async t=>{
  const {page,head,network,update,calls,core}=await start(t,true)
  await showBoard(page)
  await page.locator('[data-post=post-4]').click()
  await page.locator('#panel .thd').getByText('已核对原始证据').waitFor()
  network.goals.push({...network.goals[0],id:'another',name:'另一个目标'})
  head.cursor++
  await update(head)
  await page.locator('#card .back').click()
  await showBoard(page,'另一个目标')
  await page.getByText('没有符合的帖子').waitFor()
  assert.equal(await page.locator('#panel .thd').count(),0)
  assert.equal(await page.locator('#panel .post').count(),0)
  assert.ok(!calls.some(q=>q.kind==='board'&&q.goal_id==='another'&&q.post_id))
  assert.deepEqual(core,[])
})

const release = 'v1+'+'c'.repeat(62)
const previous = 'v1+'+'a'.repeat(62)
const revision = 'ability-'+'f'.repeat(32)
function capability(): Ability {
  const record = (kind:AbilityStep['kind'], seq:number, text:string, extra:Partial<AbilityStep> = {}): AbilityStep =>
    ({ kind, at:at+seq*1000, event_id:'event-'+seq, task_id:task.id, text, goal_id:goal,
      group_id:'core', member_id:'co-1', ...extra })
  return { id:revision, goal_id:goal, name:'核对历史记录', summary:'比对交接前后的记录摘要', status:'贡献未明',
    task_id:task.id, events:[
      record('gap',1,'无法核对早期交接前后的记录'),
      record('build',2,'构建核对工具并生成版本快照',{ member_id:'en-1' }),
      record('verify',3,'原始反例及相近样例均通过复测',{ status:'验证通过', member_id:'ve-1' }),
      record('share',4,'通过消息板分享原成果',{ post_id:thread.id }),
      record('proposal',5,'登记可复用的成果',{ member_id:'re-1' }),
      record('adopt',6,'成为后续默认能力',{ version:release, status:'后续默认使用' }),
      record('read',7,'已读',{ post_id:thread.id, group_id:other }),
      record('read',8,'已读',{ post_id:thread.id, group_id:'只读未调用群' }),
      record('call',128,'经当前任务绑定版本调用',{ version:release, group_id:other }),
    ] }
}

function results(): Versions {
  return {
    version:{ current:release, retained:[previous] },
    versions:[
      { id:'candidate', text:'隔离测试候选', group_id:other, verification:'未通过反例检验', status:'验证失败', event_id:'event-6' },
      { id:release, text:'接入核对工具', status:'后续默认使用', from:at, group_id:'core', build:'c'.repeat(64),
        event_id:'event-128', verification:'原例与相近样例通过复测' },
      { id:previous, text:'第一版核对工具', status:'保留对照', from:at-86_400_000, to:at, source:'初始版本' },
    ],
    deliveries:[{ kind:'能力', id:revision, name:'核对历史记录', text:'已调用', ability_id:revision }],
    calls:[{ kind:'ability', id:revision, count:1, groups:1, goals:1, event_id:'event-128' },
      { kind:'version', id:release, count:3, groups:2, goals:1 }],
    gains:[{ task_id:task.id, goal_id:goal, title:task.title }],
    usage:[{ at:at-86_400_000, tokens:15802 },{ at, tokens:null }],
  }
}

test('能力演化严格区分分享、读取和调用，晚登记不向更早的构建画线，回执可追到日志', async t => {
  const { page, abilities, calls, core, notes } = await start(t, true)
  abilities.push(capability())
  await jump(page,'能力')
  await page.locator('#card .steps4').waitFor()
  assert.equal(await page.locator('#card h2 .idf').getAttribute('title'),revision)
  assert.match(await page.locator('#lineage').innerText(),/调用 1 次 · 1 个群 · 1 个目标/)
  assert.doesNotMatch(await page.locator('#card').innerText(),/清禾指定|人类指定|由团队提出/)
  assert.match(await page.locator('#card').innerText(),/贡献未明/)
  const use=page.locator('.steps4 .unk').filter({hasText:'自主复用'})
  assert.match(await use.innerText(),/未知/)
  assert.ok(await page.locator('#claims .row').filter({hasText:'只读过，还没有调用'}).getByText('未知').isVisible())
  assert.match(await page.locator('#lineage').innerText(),/只读过/)
  assert.match(await page.locator('#lineage').innerText(),/调用 1 次/)
  const sequence=page.locator('.story .sn')
  assert.deepEqual(await sequence.evaluateAll(els=>els.map(el=>el.getAttribute('data-stage'))),['build','verify','share','adopt','call'])
  assert.deepEqual(await sequence.evaluateAll(els=>els.map(el=>el.hasAttribute('data-unlinked'))),[false,false,true,true,false])
  await page.locator('#lineage .row').filter({hasText:'调用 1 次'}).click()
  await page.locator('pre.raw').waitFor()
  assert.ok(calls.some(q => q.kind === 'detail' && q.event_id === 'event-128'))
  assert.deepEqual(core,[])
  assert.deepEqual(notes,[])
})

test('能力演化同一记录的缺口和登记不画虚假因果，保留旧修订来源', async t => {
  const { page, abilities, calls } = await start(t)
  const row = capability()
  const entry = row.events.find(e => e.kind === 'proposal')!
  const call = row.events.find(e => e.kind === 'call')!
  row.events[0] = { ...entry, kind:'gap', text:row.events[0].text }
  row.events.push({ ...call, event_id:'event-129', goal_id:'', at:call.at+1000 })
  row.status = '保留对照'
  row.claims = [{ title:'登记来源', status:'部分支持', text:'登记时注明由人类指定', event_id:entry.event_id }]
  abilities.push(row)
  await jump(page,'能力')
  await page.locator('#card .steps4').waitFor()
  const meta=page.locator('#lineage')
  assert.match(await meta.innerText(),/登记成员 re-1/)
  assert.doesNotMatch(await meta.innerText(),/最早提议|提出者/)
  assert.match(await meta.innerText(),/调用 2 次 · 1 个群 · 1 个目标/)
  assert.match(await meta.innerText(),/登记时记载/)
  assert.equal(await meta.getByTitle(entry.event_id,{exact:true}).count(),1)
  assert.equal(await page.locator('.sn[data-stage=proposal]').count(),0)
  assert.match(await page.locator('.steps4 .on').first().innerText(),/曾为默认/)
  assert.match(await page.locator('.steps4 .unk').last().innerText(),/效果有据\s*未知/)
  assert.match(await page.locator('#claims').innerText(),/登记时注明由人类指定/)
  await meta.getByTitle(entry.event_id).click()
  await page.locator('pre.raw').waitFor()
  assert.ok(calls.some(q => q.kind === 'detail' && q.event_id === entry.event_id))
})

test('能力禁用和恢复均可追查，只在有选择记录时标明自主复用', async t => {
  const { page, abilities, update, head } = await start(t)
  const row = capability()
  const use = row.events.at(-1)!
  use.group_id = 'core'
  use.autonomous = true
  row.status = '已暂停'
  row.events.push({ kind:'disable', at:at+148000, event_id:'event-148', text:'临时暂停使用', status:'已暂停' })
  abilities.push(row)
  await jump(page,'能力')
  await page.locator('#lineage .row[title=core]').waitFor()
  assert.match(await page.locator('#lineage .row[title=core]').innerText(),/核心群/)
  assert.match(await page.locator('#claims').innerText(),/核心群 使用过 /)
  assert.equal(await page.locator('.steps4 .on').filter({hasText:'自主复用'}).count(),1)
  await page.locator('#ability-events .more2').click()
  await page.locator('[data-stage=disable]').getByText(/临时暂停使用/).waitFor()
  row.status = '贡献未明'
  row.events.push({ kind:'restore', at:at+149000, event_id:'event-149', text:'复核后恢复', status:'后续默认使用' })
  head.cursor++
  await update(head)
  await page.locator('[data-stage=restore]').getByText(/复核后恢复/).waitFor()
  await page.locator('[data-stage=disable]').getByText(/临时暂停使用/).waitFor()
  await page.locator('[data-stage=restore]').getByTitle('event-149').click()
  await page.locator('pre.raw').filter({hasText:'event-149'}).waitFor()
})

test('问题归类与版本概览只在详情中显示技术编号',async t=>{
  const issue='ISS-0123456789abcdef',id='FIX-1234567890abcdef',receipt='EV-1111111111111111'
  const {page,network,versions}=await start(t,false,{
    problems:[{id:issue,code:'ui',reproduce:'**标题栏间距**',priority:1,frequency:4,state:'opened',
      first_signal:'s',last_signal:'s',created_at:at,updated_at:at}],
    signals:[{id:'s',code:'ui',receipt,metric:3,reproduce:'**标题栏间距**',created_at:at}],
    runs:[{id,issue,stage:'ready',fix_group:'',fix_task:task.id,check_group:'',check_task:'',proposal:'',
      initial_commit:'',commit_id:'',reason:'',baseline:{},comparison:{},created_at:at,updated_at:at,new_build:'d'.repeat(64)}],
    checks:[],
  })
  network.groups.push({id:'problems',name:'问题收集群',kind:'service',goal_id:'',member_count:0,task_count:0,status:'协作中'})
  Object.assign(versions,results())
  await navigate(page,{page:'groups',group_id:'problems'})
  const card=page.locator('#card .in')
  const problem=card.locator('button.row').filter({hasText:'标题栏间距'}).first()
  await problem.waitFor()
  assert.doesNotMatch(await card.innerText(),/ISS-|EV-111|\*\*/)
  const detail=card.locator('details').filter({hasText:issue}).first()
  await detail.locator('summary').click()
  assert.ok((await detail.innerText()).includes(issue))
  await problem.click()
  await card.locator('.rerun').first().waitFor()
  assert.match(await card.locator('.idf').first().innerText(),/标题栏间距/)
  assert.doesNotMatch(await card.innerText(),/ISS-|FIX-123|c{8}|d{8}/)
  await card.locator('details').filter({hasText:id}).first().locator('summary').click()
  assert.ok((await card.innerText()).includes(issue))
})

test('版本表保留失败候选与旧版，完成但未归因的任务和缺失 Token 均显示未知', async t => {
  const { page, versions, abilities, calls, core } = await start(t)
  Object.assign(versions,results())
  versions.versions.push({ id:release, text:'首次采用', status:'保留对照', from:at-172_800_000, to:at-86_400_000 })
  abilities.push(capability())
  await jump(page,'版本记录与成果')
  await page.locator('.rerun').nth(3).waitFor()
  assert.ok(await page.locator('#card .row>button.grow').first().evaluate(el=>{
    const s=getComputedStyle(el)
    return parseFloat(s.paddingLeft)>=10&&parseFloat(s.paddingTop)>=6
  }))
  assert.equal(await page.locator('.rerun').count(),4)
  const current=page.locator('.rerun[data-current=true]')
  assert.equal(await current.count(),1)
  assert.equal(await page.locator('.rerun').last().locator('summary b').innerText(),'首次采用')
  assert.equal(await current.locator('summary b').innerText(),'接入核对工具')
  assert.doesNotMatch(await page.locator('#card .in').innerText(),/c{8}/)
  await current.locator('summary').click()
  assert.ok((await current.innerText()).includes(release))
  assert.match(await current.innerText(),/核心群/)
  assert.ok((await current.innerText()).includes('c'.repeat(64)))
  await page.locator('.rerun').getByText('验证失败').waitFor()
  assert.equal(await page.locator('.rerun').getByText('保留对照').count(),2)
  assert.equal(await page.locator('#delivery .row .chip').count(),1)
  await page.locator('#delivery .chip').getByText('未知').or(page.locator('#delivery .chip').filter({hasText:'未知'})).waitFor()
  assert.equal(await page.locator('.rs6 b').first().innerText(),'未知')
  assert.equal(await page.locator('.rs6 b').last().innerText(),'未知')
  assert.doesNotMatch(await page.locator('#card .in').innerText(), /GPU|清禾指定|人类指定/)
  assert.equal(await page.locator('.v-chart .bar').count(),2)
  assert.equal(await page.locator('.v-chart .bar path').count(),1)
  assert.match(await page.locator('.v-chart .bar').last().getAttribute('aria-label') ?? '',/未知$/)
  assert.equal(await page.locator('.v-chart .bar').last().getByText('?').count(),1)
  await button(page,'表格').click()
  await page.locator('.tview').getByText('15,802').waitFor()
  await page.locator('.tview').getByText('未知').waitFor()
  await button(page,'图表').click()
  await page.locator('#delivery .row').filter({hasText:task.title}).click()
  await page.getByRole('heading',{name:task.title}).waitFor()
  await page.locator('#card .back').click()
  await page.setViewportSize({width:800,height:620})
  await page.locator('#delivery').waitFor()
  assert.ok(await page.locator('#card .in').evaluate(el=>el.scrollWidth<=el.clientWidth))
  await button(page,'能力演化').click()
  await page.locator('#lineage').waitFor()
  assert.ok(await page.locator('#card .in').evaluate(el=>el.scrollWidth<=el.clientWidth))
  assert.ok(calls.some(q => q.kind === 'abilities'))
  assert.deepEqual(core,[])
})

test('订阅金额贯穿今日、图表、模型、合计和历史，切到无用量日期仍可核对累计',async t=>{
  const {page,head,hours,update}=await start(t)
  hours.push({provider:'codex',at:head.synced_at,model:'gpt-6.3-astra',
    requests:1,input:101000000,cached:98800000,output:218000,tokens:101218000,rates:[8,.4,40],
    subscription:true,usd:65.84,subscription_usd:65.84,extra_usd:0,unassigned_usd:0})
  head.cursor++
  await update(head)
  await page.locator('#card button.row').filter({hasText:'按原任务汇总'}).click()
  await button(page,'按模型').click()
  const pop=page.locator('#usage')
  await pop.locator('.meter-cost b').filter({hasText:'$65.84'}).waitFor()
  await pop.locator('.est').filter({hasText:'估算'}).waitFor()
  await pop.getByText('订阅额度内 $65.84',{exact:true}).waitFor()
  await pop.locator('.ut.r').getByText('$65.84').waitFor()
  await pop.locator('.ut.f').getByText('$65.84').waitFor()
  await pop.getByText('历史累计 $65.84').waitFor()
  await pop.locator('#uchart g > rect:last-child').nth(new Date(head.synced_at).getHours()).hover()
  await pop.locator('.chart-tip .sum').getByText('$65.84').waitFor()
  await pop.locator('.ut.r').click()
  await pop.locator('.price').filter({hasText:'输入 $8 · 缓存读取 $0.4 · 输出 $40'}).waitFor()
  Object.assign(hours[0],{subscription:false,subscription_usd:0,unassigned_usd:65.84})
  head.cursor++
  await update(head)
  await pop.locator('.meter-cost span').waitFor({state:'hidden'})
  assert.equal(await pop.locator('.meter-cost b').innerText(),'$65.84')
  hours[0].at-=2*86400000
  head.cursor++
  await update(head)
  await pop.getByText('今天还没有用量').waitFor()
  await pop.getByText('历史累计 $65.84').waitFor()
})

test('订阅用量按单价折算，按模型区分缺价与缺报，展开只显示单价和明细，不按使用者区分',async t=>{
  const {page,head,update,hours}=await start(t,true)
  const base={provider:'codex' as const,at:head.synced_at,model:'样本一',
    requests:1,input:100,cached:20,output:50,tokens:150,usd:.35,extra_usd:.35}
  hours.push({...base},{...base},
    {...base,provider:'claude',model:'样本二',subscription:true,usd:65.84,subscription_usd:65.84,extra_usd:0})
  head.cursor++
  await update(head)
  await page.locator('#card button.row').filter({hasText:'按原任务汇总'}).click()
  await button(page,'按模型').click()
  await page.locator('#usage .ut.f').filter({hasText:'$66.54'}).waitFor()
  await page.locator('.ut.r').filter({hasText:'样本二'}).getByText('$65.84').waitFor()
  await page.locator('#usage').getByText('订阅额度内 $65.84 · 额外付费 $0.70',{exact:true}).waitFor()
  assert.equal(await page.locator('#umetric .on').innerText(),'花费')
  assert.equal(await page.locator('#uchart .segment').count(),2)
  const row=page.locator('.ut.r').filter({hasText:'样本一'})
  await row.click()
  const expanded=page.locator('#usage .uexp.open')
  await expanded.getByText(/300 Token/).waitFor()
  assert.equal(await expanded.locator('.price').count(),1)
  assert.doesNotMatch(await expanded.innerText(),/使用者|记录回放群|核心群/)
  assert.equal(await expanded.locator('.uu').count(),0)
  hours.push(...[1,2].map(()=>({...base,model:'样本三',usd:null,extra_usd:null,
    rates:null,missing_models:['codex|样本三']})))
  head.cursor++
  await update(head)
  await page.locator('.ut.f').filter({hasText:'≥$66.54'}).waitFor()
  await page.locator('.ut.r').filter({hasText:'样本三'}).locator('.na').filter({hasText:'—'}).waitFor()
  assert.doesNotMatch(await page.locator('#usage').innerText(),/未计全|缺单价|未登记模型|客户.*未上报/)
  await row.click()
  assert.equal(await expanded.count(),0)
})

test('用量有缺报时保留核实的数字，合计只标未知', async t => {
  const { page, versions } = await start(t)
  Object.assign(versions,results(),{usage:[{at,reported:28750,missing:1}]})
  await jump(page,'版本记录与成果')
  await page.locator('.v-chart').waitFor()
  assert.equal(await page.locator('.rs6 b').first().innerText(),'未知')
  assert.equal(await page.locator('.v-chart .bar path').count(),1)
  assert.match(await page.locator('.v-chart .bar').getAttribute('aria-label') ?? '',/已记录 28,750 Token · 缺报 1 条 · 未知/)
  await button(page,'表格').click()
  assert.deepEqual((await page.locator('.tview tbody td').allInnerTexts()).slice(1),['未知','28,750','1'])
})

test('空版本和能力如实显示，可从目标切回全部目标并选择能力修订', async t => {
  const { page, versions, abilities, calls } = await start(t)
  const before=calls.length
  await navigate(page,{page:'abilities',goal_id:goal})
  await page.getByText('暂无能力记录').waitFor()
  await navigate(page,{page:'versions',goal_id:goal})
  await page.getByText('暂无版本记录').waitFor()
  await page.getByText('暂无资源记录').waitFor()
  assert.ok(calls.slice(before).filter(q=>q.kind==='versions'||q.kind==='abilities').every(q=>q.goal_id===goal))
  Object.assign(versions,{...results(),waits:0,usage:[{at,tokens:0}]})
  await page.locator('.goal-scope summary').click()
  await page.locator('.goal-scope').getByText('全部目标',{exact:true}).click()
  await page.locator('.rs6').waitFor()
  assert.deepEqual(await page.locator('.rs6 b').allTextContents(),['0','1','0'])
  abilities.push(capability(),{...capability(),id:'alternative',name:'另一修订',status:'已弃用'})
  await jump(page,'能力')
  await page.locator('#catalog').getByText('另一修订').click()
  await page.locator('#card .ch').getByText('已弃用').waitFor()
  assert.equal(await page.locator('#card h2 .idf').innerText(),'alternative')
})

test('Token 用量随回执更新，跨供应商合计、空白时段和窄窗明细均可核对', async t => {
  const {page, accounts, head, update} = await start(t)
  await jump(page,'订阅用量')
  await page.getByText('还没有用量').waitFor()
  assert.deepEqual(await page.locator('.week-header .meta .chip').allInnerTexts(), ['估算'])
  assert.equal(await page.locator('.week-note').count(), 0)
  assert.deepEqual(await page.locator('.usage-summary dd').allTextContents(), ['—','—','—','—'])
  for (const provider of ['codex','claude'] as const) {
    const n = provider === 'codex' ? 100 : 60
    accounts.push({ provider, account:provider==='codex'?'cd108887':'acd001ab', history:[], last_at:head.synced_at,
      earlier:[{date:'2020-01-01',tokens:1812500,usd:4.50}],
      minutes_usd:[...Array(58).fill(null),0,n/1000],
      daily_usd:[...Array(22).fill(null),4,...Array(5).fill(null),0.02,n/100],
      current:{ usd:n/100, start:at, reset:null, used:null, samples:0, sample_at:null, tokens:n, cached:null,
        points:null, remaining:null, per_point:null, capacity:null, unreliable:false },
      minutes:[...Array(58).fill(null), 0, n], daily:[...Array(22).fill(null), 400, ...Array(5).fill(null), 2, n] })
  }
  head.cursor++
  await update(head)
  await page.locator('.usage-summary dd').filter({hasText:'$0.16'}).first().waitFor()
  const kpis = await page.locator('.usage-summary dd').allTextContents()
  assert.deepEqual(kpis,['$0.16','$1.60',new Date(head.synced_at).getDay()===1?'$1.60':'$1.64','$18.64'])
  const account=page.locator('.week-account').first()
  assert.doesNotMatch(await account.innerText(),/cd108887/)
  await account.locator('details summary').click()
  assert.match(await account.innerText(),/cd108887/)
  const history = page.locator('.spend-history')
  assert.equal(await button(page,'每周').getAttribute('aria-pressed'),'true')
  const older = history.locator('tbody tr').last().locator('td').last()
  assert.equal(await older.textContent(),'3.63M')
  assert.equal(await older.locator('span').getAttribute('title'),'3,625,000 Token')
  assert.equal(await history.locator('tbody tr').last().locator('td').nth(3).textContent(),'$9.00')
  await button(page,'每月').click()
  assert.equal(await history.locator('tbody tr').last().locator('td').first().textContent(),'2020-01')
  await button(page,'每日').click()
  assert.equal(await history.locator('tbody tr').count(),4)
  assert.match(await page.locator('.spend-controls').innerText(),/今日 160 .*昨日 4 .*近 7 天 164 .*近 30 天 964/)
  const live = page.locator('.usage-chart').first()
  assert.equal(await live.locator('.usage-legend strong').textContent(),'$0.16')
  assert.ok(await live.locator('.usage-stack').last().evaluate(n=>
    Math.abs(n.getBoundingClientRect().bottom-n.lastElementChild!.getBoundingClientRect().bottom)<1))
  await button(page,'Token').click()
  assert.equal(await live.locator('.u-codex').count(),3)
  assert.equal(await live.locator('.u-claude').count(),3)
  await live.locator('.usage-bars button').nth(58).focus()
  assert.equal(await live.locator('.usage-legend strong').textContent(),'0 Token')
  await live.locator('.usage-bars button').nth(57).focus()
  assert.equal(await live.locator('.usage-legend strong').textContent(),'— Token')
  await page.setViewportSize({width:720,height:540})
  await button(page,'14 天').click()
  await page.locator('.usage-days summary').click()
  assert.equal(await page.locator('details.usage-days tbody tr').count(),14)
  assert.equal(await page.locator('.week-list').evaluate(n=>n.scrollWidth<=n.clientWidth),true)
  accounts[0].minutes_usd[59]=2
  accounts[0].daily_usd[29]=null
  accounts[0].minutes[59]=200
  accounts[0].daily[29]=200
  head.cursor++
  await update(head)
  await page.locator('.usage-summary').getByText('$2.06',{exact:true}).waitFor()
  assert.equal(await page.locator('.usage-summary dd').last().textContent(),'≥$17.64')
  assert.equal(await live.locator('.usage-caption b').textContent(),'260')
})

test('释放汇总直达可筛选的群与释放记录，选择别的群不叠加返回路径',async t=>{
  const {page,head,network,update}=await start(t,true)
  for(let i=1;i<=9;i++)network.groups.push({id:'past-'+i,name:'核对群 '+i,status:'已解散',goal_id:goal,task_count:2,member_count:3})
  network.goals[0].released_count=10
  head.cursor++
  await update(head)
  const more=page.locator('[data-k^="more:"]').first()
  await more.getByText('已释放的群 · 10 个').waitFor()
  assert.doesNotMatch(await more.innerText(),/远景/)
  await more.click()
  const index=page.locator('.team-directory')
  await index.getByText('已释放的群',{exact:true}).waitFor()
  assert.equal(await index.locator('.row').count(),10)
  const list=index.locator('.directory-scroll')
  await page.setViewportSize({width:1280,height:650})
  assert.ok(await list.evaluate(el=>{
    el.scrollTop=el.scrollHeight
    const panel=el.parentElement!,box=el.getBoundingClientRect()
    return el.scrollTop>0&&panel.scrollTop===0&&panel.getBoundingClientRect().bottom-box.bottom>=12&&
      panel.querySelector('header')!.getBoundingClientRect().bottom<=box.top
  }))
  await page.locator('#card #rel').waitFor()
  assert.equal(await page.locator('#far,#stage').count(),0)
  await index.getByPlaceholder('查找群').fill('核对群 5')
  await index.getByText('核对群 5').click()
  await page.locator('#card h2').filter({hasText:'核对群 5'}).waitFor()
  assert.equal(await index.locator('.row.on').count(),1)
  await page.keyboard.press('Control+[')
  await more.waitFor()
  assert.equal(await index.count(),0)
})

test('团队与目标历史在不同窗口宽度均保留导航、时间范围，移除重复工作区入口',async t=>{
  const {page}=await start(t,true)
  const errors:string[]=[]
  assert.equal(await page.locator('#cmd,#meter,#tr [aria-label="回到核心群"]').count(),0)
  for(const far of [false,true]){
    if(far){
      await button(page,'目标历史').click()
      await page.locator('.team-directory h2').filter({hasText:'目标历史'}).waitFor()
    }
    for(const width of [720,800,900,980,981,1024,1051,1141,1200,1201,1280,1321,1366,1401,1440,1561,1600,1920]){
      await page.setViewportSize({width,height:800})
      const gaps=await page.evaluate(()=>{
        const [a,b]=['brand','mrng'].map(id=>document.getElementById(id)!.getBoundingClientRect())
        const side=document.getElementById('card')!.getBoundingClientRect()
        return [b.left-a.right,innerWidth-b.right,innerWidth-side.right,side.width-innerWidth*.40].map(Math.round)
      })
      if(gaps.some(n=>n<6))errors.push([far?'历史':'近景',width,...gaps].join('/'))
    }
  }
  assert.deepEqual(errors,[])
})

test('原任务与历史花费计入订阅额度，缺单价或缺报时不低报合计',async t=>{
  const {page,head,accounts,resources,update}=await start(t)
  const base={goal_id:'',group_id:'core',elapsed:3000,waiting:0,actions:2,corrections:0,pending:0,answered:0,tokens:40}
  resources.push({...base,id:'T-a',title:'仅订阅',subscription:true,usd:1.5,subscription_usd:1.5},
    {...base,id:'T-b',title:'计价回执',usd:0.25},{...base,id:'T-c',title:'无价格',usd:null,missing_models:['codex|未知']},
    {...base,id:'T-d',title:'无回执',usd:null,tokens:null})
  await jump(page,'资源')
  const list=page.locator('#usage')
  await list.locator('button.rr').filter({hasText:'仅订阅'}).getByText('$1.50').waitFor()
  await list.locator('button.rr').filter({hasText:'无价格'}).getByText('—').waitFor()
  await list.locator('button.rr').filter({hasText:'无回执'}).getByText('—').first().waitFor()
  assert.match(await list.locator('.rr.f').innerText(),/≥\$1\.75/)
  await page.keyboard.press('Escape')
  accounts.push({provider:'claude',account:'订阅',history:[],last_at:head.synced_at,earlier:[],
    minutes:[...Array(59).fill(null),40],minutes_usd:[...Array(59).fill(null),1.5],minutes_subscription:[...Array(59).fill(false),true],
    daily:[...Array(29).fill(null),40],daily_usd:[...Array(29).fill(null),1.5],daily_subscription:[...Array(29).fill(false),true],
    current:{subscription:true,usd:1.5,start:at,reset:null,used:null,samples:0,sample_at:null,tokens:40,cached:null,
      points:null,remaining:null,per_point:null,capacity:null,unreliable:false}})
  await jump(page,'订阅用量')
  const totals=page.locator('.usage-summary dd')
  await totals.first().filter({hasText:'$1.50'}).waitFor()
  assert.deepEqual(await totals.allInnerTexts(),Array(4).fill('$1.50'))
  accounts.push({...accounts[0],daily:[...accounts[0].daily],provider:'codex',account:'另计',daily_subscription:[],daily_usd:[...Array(29).fill(null),0.25],
    minutes_subscription:[],minutes_usd:[...Array(59).fill(null),0.25],current:{...accounts[0].current,subscription:false,usd:.25}})
  head.cursor++
  await update(head)
  await totals.first().filter({hasText:'$1.75'}).waitFor()
  assert.deepEqual(await totals.allInnerTexts(),Array(4).fill('$1.75'))
  accounts[1].daily_usd[29]=null
  head.cursor++
  await update(head)
  await totals.last().filter({hasText:'≥$1.50'}).waitFor()
  accounts[1].daily[29]=null
  accounts[1].daily_spend=[...Array(29).fill(null),{usd:null,missing_usage:true}]
  head.cursor++
  await update(head)
  await page.locator('.usage-legend').last().filter({hasText:'Codex —'}).waitFor()
  assert.equal(await totals.last().innerText(),'≥$1.50')
})

test('仅有混合任务时仍显示已知的订阅金额和缺失的额外付费',async t=>{
  const {page,resources}=await start(t)
  resources.push({goal_id:'',group_id:'core',elapsed:3000,waiting:0,actions:2,corrections:0,pending:0,answered:0,tokens:40,
    id:'T-mixed',title:'一项混合任务',usd:null,subscription_usd:65.84,extra_usd:null,unassigned_usd:0,missing_models:['claude|未知']})
  await jump(page,'资源')
  const cost=page.locator('#usage .task-cost')
  await cost.waitFor()
  assert.match(await cost.innerText(),/花费 ≥\$65\.84[\s\S]*订阅额度内 \$65\.84/)
  assert.match(await page.locator('#usage .rr.f').innerText(),/≥\$65\.84/)
})

test('工作周报汇总原始委托，标出超过同类两倍的用时并能回查任务',async t=>{
  const {page,head,workWeek,calls,currentTask}=await start(t)
  const counts={member_ms:240000,queue_ms:7000,checks_run:3,checks_reused:2,packages:1,unknown:1,review_rounds:2}
  const item={...counts,task_id:'T-week',goal_id:'',title:'核对两轮回执',mode:'fix',started_at:head.synced_at-300000,
    state:'done',first_reply_ms:10000,completed_ms:268000,peer_ms:80000,over_twice:true}
  Object.assign(workWeek,{totals:{...counts,member_ms:320000,first_reply_ms:10000,completed_ms:268000,completed:1,answered:1},
    items:[item,{...item,task_id:'T-open',title:'还没收到答复',state:'waiting',over_twice:false,member_ms:80000,first_reply_ms:null,completed_ms:null}]})
  Object.assign(currentTask,{id:item.task_id,title:item.title,goal_id:item.goal_id})
  await jump(page,'工作周报')
  const report=page.locator('#work-week')
  await report.getByText('核对两轮回执').waitFor()
  assert.match(await report.innerText(),/2 件事[\s\S]*回复 1 件[\s\S]*清单完成 1 件/)
  assert.match(await report.innerText(),/成员累计[\s\S]*5m20s/)
  const long=report.locator('.work-entry').filter({hasText:'核对两轮回执'})
  assert.equal(await report.locator('.work-entry .over-twice').count(),1)
  assert.match(await long.innerText(),/超过同类两倍[\s\S]*1m20s/)
  assert.match(await long.innerText(),/首次回复 10s[\s\S]*清单完成 4m28s/)
  assert.match(await long.innerText(),/检查 3 次[\s\S]*复用 2 次[\s\S]*打包 1 次[\s\S]*结果未知 1 次[\s\S]*复核 2 轮/)
  assert.match(await report.locator('.work-entry').filter({hasText:'还没收到答复'}).innerText(),/尚未回复[\s\S]*清单未完成/)
  await page.setViewportSize({width:870,height:740})
  assert.ok(await report.evaluate(e=>e.scrollWidth<=e.clientWidth))
  await report.getByRole('button',{name:'前一周'}).click()
  await report.getByText('这周还没有新委托').waitFor()
  assert.ok(calls.some(q=>q.kind==='work_week'&&q.to===head.synced_at-7*86400000))
  await report.getByRole('button',{name:'后一周'}).click()
  await long.click()
  await page.locator('#card h2').filter({hasText:item.title}).waitFor()
  assert.ok(calls.some(q=>q.kind==='tasks'&&q.task_id==='T-week'))
  await jump(page,'资源')
  await page.locator('#usage').getByRole('button',{name:'工作周报'}).click()
  await long.waitFor()
})
