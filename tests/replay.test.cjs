const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const ts = require('typescript')
const js = ts.transpile(require('node:fs').readFileSync('desktop/renderer.ts', 'utf8'), {
  target: ts.ScriptTarget.ES2022,
})
function page(bridge = {}, feed = { replaceChildren() {} }) {
  const nodes = { feed, desk: { style: {}, dataset: {} } }
  const released = {}
  const context = vm.createContext({
    installWorkspace: () => ({ start() {}, reset() {}, update() {}, close() {} }),
    window: {
      e0: { projects: () => new Promise(() => {}), onChange() {}, ...bridge },
      addEventListener: (name, fn) => (released[name] ??= []).push(fn),
      setTimeout() {},
    },
    released,
    Option: class {},
    document: {
      getElementById: (id) => (nodes[id] ??= { replaceChildren() {} }),
      querySelectorAll: () => [],
      addEventListener() {},
      body: { dataset: {}, classList: { remove() {}, add() {} } },
    },
    clearTimeout,
    crypto,
  })
  vm.runInContext(require('node:fs').readFileSync('desktop/network.js', 'utf8'), context)
  vm.runInContext(js, context)
  return (code) => vm.runInContext(code, context)
}
test('整批绘制后才确认，应用失败不越过游标，重试按事件去重', async () => {
  const calls = []
  const run = page({
    nextBatch: async (_, b) => {
      calls.push(b.after)
      return {
        project: 'p',
        previous: 'a',
        partial: true,
        cursor: 'b',
        receipt: 'r',
        feed: [
          { id: '2', target: 't', type: 'delta' },
          { id: '1', target: 't', type: 'delta' },
        ],
      }
    },
    ackBoard: async (_, b) => calls.push('确认' + b.cursor),
  })
  run(
    "project='p';confirmed='a';data={feed:[]};feedAnchor=()=>({});paintFeed=()=>{throw Error('绘制中断')}",
  )
  await assert.rejects(run('refresh()'), /绘制中断/)
  assert.deepEqual(calls, ['a'])
  run('paintFeed=()=>{if(data.feed.length!==2)throw Error("重复或被合并")}')
  await run('refresh()')
  assert.deepEqual(calls, ['a', 'a', '确认b'])
  assert.equal(run('confirmed'), 'b')
})
test('长列表跨多页仍保留首个部分可见事件和相对像素偏移', () => {
  let shift = 0
  const feed = { scrollTop: 1991, getBoundingClientRect: () => ({ top: 50 }) }
  const node = {
    dataset: { event: '99' },
    getBoundingClientRect: () => ({
      top: 50 + 1980 + shift - feed.scrollTop,
      bottom: 50 + 2000 + shift - feed.scrollTop,
    }),
  }
  feed.querySelectorAll = () => [node]
  feed.querySelector = (selector) => (selector === '[data-event="99"]' ? node : null)
  const run = page({}, feed)
  run('const anchor=feedAnchor();let items=Array.from({length:100},(_,i)=>({id:String(i)}))')
  for (let i = 0; i < 10; i++) {
    run('items=mergeFeed(Array.from({length:100},(_,i)=>({id:crypto.randomUUID()})),items,anchor.id)')
    assert.ok(run('items.length<=300 && items.some(x=>x.id==="99")'))
  }
  shift = 2040
  run('anchor.apply()')
  assert.equal(node.getBoundingClientRect().top, 39)
})

test('断线先重新鉴权再补读，确认后才读下一页，撤权清空投影', async () => {
  let change,
    initial = true
  const calls = []
  const run = page({
    onChange: (fn) => {
      change = fn
    },
    projects: async () => {
      if (initial) return new Promise(() => {})
      calls.push('项目列表')
      return { projects: [{ id: 'p', name: '甲' }], build: '测试' }
    },
    watch: async (p) => calls.push('订阅' + p),
    nextBatch: async (p, { after }) => {
      calls.push('读取' + after)
      const cursor = after === 'a' ? 'b' : 'c'
      return {
        project: p,
        partial: true,
        previous: after,
        cursor,
        more: cursor === 'b',
        feed: [{ id: cursor }],
      }
    },
    ackBoard: async (_, b) => calls.push('确认' + b.cursor),
  })
  initial = false
  run(
    "project='p';confirmed='a';draftKey='task';textBox.value='本地草稿';data={feed:[{id:'a'}]};feedAnchor=()=>({});paintFeed=()=>{}",
  )
  change({ state: 'offline' })
  await run('connect()')
  assert.deepEqual(calls, ['项目列表', '订阅p', '读取a', '确认b', '读取b', '确认c'])
  assert.equal(run('data.feed.map(x=>x.id).join("")'), 'cba')
  assert.equal(run('textBox.value'), '本地草稿')
  change({ state: 'revoked' })
  assert.ok(run('!data&&!confirmed&&!project&&!textBox.value'))
})

test('逐条插入 110 条小数高度动态，滚动取整不累积，手动滚动后按新位置保持', () => {
  let top = 1808
  let inserted = 0
  const node = {
    dataset: { event: '18' },
    getBoundingClientRect() {
      const y = 1800 + inserted * 88.375 - top
      return { top: y, bottom: y + 88.375 }
    },
  }
  const feed = {
    get scrollTop() {
      return top
    },
    set scrollTop(value) {
      top = Math.round(value)
    },
    getBoundingClientRect: () => ({ top: 0 }),
    querySelectorAll: () => [node],
    querySelector: () => node,
  }
  const run = page({}, feed)
  for (const count of [110, 30]) {
    const start = node.getBoundingClientRect().top
    for (let i = 0; i < count; i++) {
      const anchor = run('feedAnchor()')
      inserted++
      anchor.apply()
      assert.ok(Math.abs(node.getBoundingClientRect().top - start) <= 0.5)
    }
    feed.scrollTop += 20
  }
})

test('讨论只传一次来源定位，预留请求期间取消引用会中止提交', async () => {
  const sent = []
  let cancel = false
  const run = page({
    saveDraft: async () => ({ rev: 1 }),
    reserveSubmission: async () => {
      if (cancel) run('selectCitation()')
      return crypto.randomUUID()
    },
    ackSubmission: async () => {},
    note: async (_, body) => sent.push(JSON.parse(JSON.stringify(body))),
  })
  run(`
    project='甲'
    draftKey=select('mode').value='note'
    textBox.focus=()=>{}
    document.createElement=()=>({})
    el('citation').append=()=>{}
    refresh=async()=>{}
    paint=()=>{}
    const source={kind:'note',id:'来源',policy:2,rev:1,access:'代次',text:'原话正文'}
    selectCitation(source)
  `)
  const send = () => run("textBox.value='讨论';el('send').onclick()")
  await send()
  assert.deepEqual(sent[0].citation, { kind: 'note', id: '来源', policy: 2, rev: 1, access: '代次' })
  await send()
  assert.equal(sent[1].citation, undefined)
  cancel = true
  run('selectCitation(source)')
  await send()
  assert.equal(sent.length, 2)
})
test('无新动态时刷新容量提示，重放分片保留最近读数', async () => {
  let idle = true
  const run = page({
    nextBatch: async () =>
      idle
        ? { project: 'p', previous: 'a', cursor: 'a', unchanged: true, capacity: '回执待落库' }
        : { project: 'p', previous: 'a', cursor: 'c', partial: true, feed: [] },
    ackBoard: async () => {},
  })
  run("project='p';confirmed='a';data={feed:[],capacity:'原读数'};feedAnchor=()=>({});paintFeed=()=>{}")
  await run('refresh()')
  assert.equal(run("el('capacity').textContent"), '回执待落库')
  idle = false
  await run('refresh()')
  assert.equal(run('data.capacity'), '回执待落库')
  assert.equal(run('confirmed'), 'c')
})
test('跨状态搜索优先精确编号，详情与工种可定位原卡', () => {
  const run = page()
  run(
    "data={bots:[{id:'b',name:'前端'}]};tasks.set('a',{n:2,title:'E0-001',priority:3,roles:{}});tasks.set('b',{n:1,status:'delivered',detail:'等待核查',roles:{b:'lead'}})",
  )
  assert.equal(run("searchBoard([...tasks.values()],'E0-001')[0].n"), 1)
  assert.equal(run("searchBoard([...tasks.values()],'等查前端')[0].n"), 1)
})
test('神经网络搜索覆盖执行中、技术失败和需要本人处理的任务，空搜索只列未完成项', () => {
  const run = page()
  run(
    "const sample = [{n:1, status:'running',stage:'executing'},{n:2,status:'merging',stage:'merge'},{n:4,status:'blocked',stage:'held'},{n:3,status:'delivered',stage:'done'},{n:5,status:'running',stage:'workspace',cause:'login'}]",
  )
  assert.equal(run("searchBoard(sample,'执行中').length"), 3)
  assert.equal(run("searchBoard(sample,'技术失败').map(t=>t.n).join()"), '4')
  assert.equal(run("searchBoard(sample,'需要你').map(t=>t.n).join()"), '5')
  assert.equal(run("searchBoard(sample,'已交付')[0].n"), 3)
  assert.equal(run("searchBoard(sample,'').length"), 4)
})
test('测试失败、复核退回和断线归技术失败，只有登录、macOS 授权和资源不足需要本人', () => {
  const run = page()
  const stages = (test) =>
    run(`Object.keys(labels).filter(stage=>(${test})({stage,status:'running'})).join()`)
  assert.equal(stages('needs'), '')
  assert.equal(stages('faulty'), 'held,isolated,failed,blocked')
  const sorted = (task) =>
    run(`(t=>[needs(t),faulty(t),phase(t)].join())(${JSON.stringify({ status: 'running', ...task })})`)
  for (const cause of ['login', 'macos', 'resource']) {
    assert.equal(sorted({ stage: 'failed', cause }), 'true,false,blocked')
    assert.equal(sorted({ stage: 'workspace', cause }), 'true,false,blocked')
  }
  for (const stage of ['failed', 'workspace'])
    assert.equal(sorted({ stage, cause: 'technical' }), 'false,true,blocked')
  // 本人停止不算失败。重新执行后旧原因不再提示。
  assert.equal(sorted({ stage: 'failed', cause: 'owner' }), 'false,false,blocked')
  assert.equal(sorted({ stage: 'workspace', cause: 'owner' }), 'false,false,active')
  assert.equal(sorted({ stage: 'executing', cause: 'technical' }), 'false,false,active')
  // 分析断线留在原卡，不改变任务阶段。
  const notice = (cause) => ({ stage: 'ready', status: 'ready', notice: { cause, text: '原因' } })
  assert.equal(sorted(notice('technical')), 'false,true,idle')
  assert.equal(sorted(notice('login')), 'true,false,idle')
  assert.equal(stages("t=>phase(t)==='blocked'"), 'held,isolated,failed,blocked')
  assert.equal(stages("t=>phase(t)==='review'"), 'checking')
})
test('主要操作连点只算一次，重绘换掉按钮后仍沿用在途请求', async () => {
  const sent = []
  const reply = Promise.withResolvers()
  const run = page({
    executeTask: (...args) => {
      sent.push(args)
      return reply.promise
    },
  })
  run(`document.createElement=()=>({});project='p';refresh=async()=>{}
    const body={id:'t',rev:1,attempt:'a'}
    const draw=()=>button('开始执行',()=>action('executeTask',body),'primary')`)
  const first = run('draw().onclick({detail:1})')
  // 重绘后的新按钮：双击的第二下忽略，再次单击或按键并入原请求。
  assert.equal(await run('draw().onclick({detail:2})'), undefined)
  const again = run('draw().onclick({detail:1})')
  const keyed = run('draw().onclick({detail:0})')
  assert.deepEqual(structuredClone(sent), [['p', { id: 't', rev: 1, attempt: 'a' }]])
  reply.resolve()
  await Promise.all([first, again, keyed])
  await run('draw().onclick({detail:1})')
  assert.equal(sent.length, 2)
  // 普通按钮不受限制。
  assert.equal(run("let n=0;button('展开',()=>n++).onclick({detail:2});n"), 1)
})
test('一次重试：中断续用原工作树，已结束的修订重开后再执行，回收待检查只重新核对', async () => {
  const calls = []
  const keep = (cmd) => async (_, body) => void calls.push([cmd, structuredClone(body)])
  const run = page({
    ...Object.fromEntries(
      ['executeTask', 'reopen', 'prepareTask', 'retryCleanup'].map((cmd) => [cmd, keep(cmd)]),
    ),
    evidence: async () => [
      { execution: { provider: 'claude', requested: '上次模型' } },
      { execution: { provider: 'codex', requested: '更早' } },
    ],
  })
  run("project='p';refresh=async()=>{}")
  const retry = (task) =>
    run(
      `(async()=>{const t=${JSON.stringify({ id: 't', rev: 2, attempt: 'a', candidate: null, ...task })};tasks.set('t',t);await retryTask(t)})()`,
    )
  const target = { id: 't', rev: 2, attempt: 'a', candidate: null }
  const last = { provider: 'claude', model: '上次模型' }
  await retry({ stage: 'workspace' })
  await retry({ stage: 'failed' })
  await retry({ stage: 'held' })
  assert.deepEqual(calls, [
    ['executeTask', { id: 't', rev: 2, attempt: 'a', ...last }],
    ['reopen', target],
    ['prepareTask', { id: 't', rev: 3, execute: true, ...last }],
    ['retryCleanup', target],
  ])
  // 归属不明的现场、前置未交付和没有绑定仓库的任务不提供重试。
  run("data={repository:{path:'/仓库'}};isolatedWindow=true")
  const allowed = (task) => run(`retryable(${JSON.stringify({ deps: [], ...task })})`)
  assert.equal(allowed({ stage: 'failed' }), true)
  assert.equal(allowed({ stage: 'workspace', cause: 'technical' }), true)
  // 刚就绪、只有分析断线的工作树要由本人开始，不算重试。
  assert.equal(allowed({ stage: 'workspace', notice: { cause: 'technical', text: '' } }), false)
  assert.equal(allowed({ stage: 'isolated' }), false)
  assert.equal(allowed({ stage: 'blocked', deps: ['t'] }), false)
  run("tasks.get('t').delivery='d'")
  assert.equal(allowed({ stage: 'blocked', deps: ['t'] }), true)
  // 普通窗口同样在真实仓库上执行。
  run('isolatedWindow=false')
  assert.equal(allowed({ stage: 'failed' }), true)
  assert.equal(allowed({ stage: 'workspace', cause: 'login' }), true)
  run('data={}')
  assert.equal(allowed({ stage: 'failed' }), false)
})
test('按住按钮时推迟重绘，松开后补画，打开原卡不受影响', () => {
  const listeners = {}
  let painted = 0
  const host = {
    scrollTop: 0,
    getBoundingClientRect: () => ({ top: 0 }),
    querySelectorAll: () => [],
    querySelector: () => null,
    append() {},
    replaceChildren: () => void painted++,
    addEventListener: (name, fn) => (listeners[name] = fn),
  }
  const run = page({}, host)
  run('data={feed:[],proposals:[]};tasks.clear();setTimeout=(fn)=>fn();const wait=()=>paintFeed()')
  painted = 0
  run('wait()')
  assert.equal(painted, 1)
  listeners.pointerdown()
  run('wait();wait()')
  assert.equal(painted, 1)
  run('for(const fn of released.pointerup)fn()')
  assert.equal(painted, 2)
  listeners.pointerdown()
  run('paintFeed(true)')
  assert.equal(painted, 3)
})
test('流式正文读取期间合并二十次刷新，不并发覆盖终稿', async () => {
  const run = page()
  run(
    'let reads=0,resume;const host={dataset:{},isConnected:true};renderHistory=async()=>{if(++reads===1)await new Promise(resolve=>resume=resolve)}',
  )
  const first = run('refreshHistory({},host)')
  run('for(let i=0;i<20;i++)void refreshHistory({},host)')
  assert.equal(run('reads'), 1)
  run('resume()')
  await first
  assert.equal(run('reads'), 2)
})
test('脚本启动前所有静态控件均已解析', () => {
  const html = require('node:fs').readFileSync('desktop/index.html', 'utf8')
  const script = html.indexOf('<script src="renderer.js"')
  assert.ok(script > html.lastIndexOf(' id="'))
})

test('P3 模拟页面按来源拆开，原卡修订变化后撤下确认关联入口', async () => {
  const run = page({}, { replaceChildren() {}, append() {} })
  run(`
 const controls=new Map()
 document.createElement=()=>({dataset:{},append(){},add(){},set textContent(text){controls.set(text,this)}})
 feedAnchor=()=>({apply(){}})
 const calls=[]
 action=async(cmd,body)=>calls.push([cmd,body])
 data={feed:[],proposals:[{id:'a',task:'t',rev:1,state:'open',sources:[{id:'b',title:'遮挡',bot:'交互'}]}]}
 tasks.set('t',{id:'t',n:1,title:'原卡',rev:1})
 paintFeed(true)
 `)
  await run("controls.get('拆开此来源').onclick()")
  assert.equal(run('JSON.stringify(calls[0])'), JSON.stringify(['finding', { op: 'split', id: 'b' }]))
  assert.ok(run("controls.has('确认关联')"))
  run("tasks.get('t').rev=2; controls.clear(); paintFeed(true)")
  assert.equal(run("controls.has('确认关联') || controls.has('采用')"), false)
  assert.ok(run("controls.has('关联提案已过期，请重新选择原卡')"))
})

test('W3 受管正文断线补读，错轮不推进，重载从持久事实恢复终稿', async () => {
  const requests = []
  let fail = true
  const events = ['accepted', 'tool', 'delta', 'tool', 'final'].map((kind, i) => ({
    seq: i + 1,
    event: {
      kind,
      turn: 'r',
      tool: 'Bash',
      call: 'c',
      target: 'ls',
      output: i === 3 ? '两行输出' : undefined,
      state: i === 1 ? 'started' : 'completed',
      text: i === 2 ? '草稿' : '终稿',
    },
  }))
  const run = page({
    turnEvents: async (p, { session, id, after }) => {
      assert.equal(p, 'p')
      assert.equal(session, 's')
      assert.equal(id, 'm')
      requests.push(after)
      if (!after && fail) return events.slice(0, 3)
      if (fail) {
        fail = false
        return [{ seq: 4, event: { kind: 'delta', text: '误入', turn: 'old' } }]
      }
      return events.slice(after)
    },
  })
  run(`project='p';document.createElement=()=>({children:[],append(...xs){this.children.push(...xs)},isConnected:true})
  const target={session:'s',id:'m',phase:'accepted'}
  let host=managedReader(target)`)
  const tick = () => new Promise((resolve) => setImmediate(resolve))
  await tick()
  assert.equal(run('host.children[2].textContent'), '草稿')
  assert.equal(run('host.children[1].children[0].children[1].textContent'), '运行中')
  await run('activeReader.refresh()')
  assert.match(run('host.children[0].textContent'), /回合不符/)
  assert.equal(run('host.children[2].textContent'), '草稿')
  await run('activeReader.refresh()')
  assert.equal(run('host.children[2].textContent'), '终稿')
  // 开始和结果合并为一行，显示工具对象、状态和输出。
  assert.equal(run('host.children[1].children.length'), 1)
  assert.deepEqual(
    Array.from(run('host.children[1].children[0].children.map((c) => c.textContent)')).slice(0, 2),
    ['Bash · ls', '完成'],
  )
  assert.equal(run('host.children[1].children[0].children[2].children[1].textContent'), '两行输出')
  run('serial++;host=managedReader(target)')
  await tick()
  assert.equal(run('host.children[2].textContent'), '终稿')
  assert.deepEqual(requests, [0, 3, 3, 0])
})

test('执行引用只交定位信息，取消后不提交，成功后清空', async () => {
  const sent = []
  let cancel = true
  const run = page({
    saveDraft: async () => ({ rev: 1 }),
    reserveSubmission: async () => {
      if (cancel) run('selectCitation()')
      return crypto.randomUUID()
    },
    ackSubmission: async () => {},
    executeTask: async (_, body) => sent.push(JSON.parse(JSON.stringify(body))),
  })
  run(`
    project=select('projects').value='甲'; isolatedWindow=true;selected='t'
    tasks.set('t',{id:'t',rev:1,stage:'workspace',attempt:'a'})
    select('mode').value='executeTask'; draftKey='run-a'; inp('model').value='fixture';select('provider').value='codex'
    textBox.focus=()=>{};document.createElement=()=>({});el('citation').append=()=>{}
    refresh=async()=>{};paint=()=>{};changeMode=async()=>true
    const source={kind:'manual',id:'来源',policy:2,rev:1,access:'代次',text:'偏好正文'}
  `)
  const send = () => run("textBox.value='';selectCitation(source);el('send').onclick()")
  await send()
  assert.equal(sent.length, 0)
  cancel = false
  await send()
  assert.deepEqual(sent[0].citation, { kind: 'manual', id: '来源', policy: 2, rev: 1, access: '代次' })
  assert.equal(run('citation'), undefined)
})

test('N2 同会话分任务定位工具回执，返回保留阅读锚点，切项目清空', async () => {
  const run = page({}, { replaceChildren() {}, append() {} })
  run(`
 const controls=new Map()
 document.createElement=()=>({dataset:{},append(){},add(){},set textContent(text){controls.set(text,this)}})
 let restored=0
 feedAnchor=()=>({id:'old',apply(){restored++}})
 el('desk').dataset={pane:'log'}
 data={feed:['a','b'].map(target=>({target,id:'event-'+target,type:'tool',text:'工具回执',source:{session:'same',turn:target,provider:'codex'}})),proposals:[]}
 for(const [i,id] of ['a','b'].entries()) tasks.set(id,{id,n:i+1,title:id,rev:1})
 paintFeed(true)
 `)
  assert.ok(run("controls.has('查看原卡 · E0-002')"))
  run(`
 let focused=''
 paintBoard=()=>{}
 neural.card=()=>{el('desk').dataset.pane='card'}
 paintFeed=()=>{}
 el('feed').querySelectorAll=()=>data.feed.map(e=>({dataset:{event:e.id},focus(){focused=e.id},scrollIntoView(){}}))
 `)
  await run("controls.get('查看原卡 · E0-002').onclick()")
  assert.equal(run('selected+focused'), 'bevent-b')
  assert.equal(run('returnToFeed()'), true)
  assert.equal(run('restored'), 1)
  await run("controls.get('查看原卡 · E0-002').onclick()")
  run('serial++')
  assert.equal(run('returnToFeed()'), false)
  assert.equal(run('restored'), 1)
})

test('N2 会话读取失败后只补读，原卡关闭后旧重试失效', async () => {
  const run = page()
  run(`
    let reads=0, retryButton
    project='p';selected='t'
    const owner={id:'t'}
    tasks.set('t',owner)
    document.createElement=()=>({dataset:{},remove(){}})
    const host={isConnected:true,dataset:{},append(b){retryButton=b}}
    renderHistory=async()=>{reads++;throw Error('读取中断')}
  `)
  await run('refreshHistory(owner,host)')
  assert.equal(run('retryButton.textContent'), '重新读取会话')
  await run('retryButton.onclick()')
  assert.equal(run('reads'), 2)
  await run("host.isConnected=false;selected='other';retryButton.onclick()")
  assert.equal(run('reads'), 2)
})

test('N3 失效上游穿透中间交付，汇合下游去重，分组和缺失前置不冒充凭证', () => {
  const run = page()
  run(`
    for(const [id,deps,delivery] of [
      ['a',[],null],['b',['a'],'旧签收'],['c',['b','不可见'],null],
      ['d',['c'],null],['e',['c','d'],null],['f',[],null]
    ]) tasks.set(id,{id,deps,delivery,parent:'c'})
    const current=()=>dependencyTrace(tasks,'c')
  `)
  assert.equal(run("Array.from(current().roots).sort().join(',')"), 'a,不可见')
  assert.ok(run("current().waiting.has('b')"))
  assert.equal(run("Array.from(current().downstream).join(',')"), 'd,e')
  run("tasks.get('a').delivery='新签收'")
  assert.equal(run("current().waiting.has('b')"), false)
  assert.equal(run("Array.from(current().roots).join(',')"), '不可见')
})

test('N4 自选窗口追溯 Bot 回合，估价按微美元显示，切项目后失效', async () => {
  const calls = []
  const totals = { calls: 1, known: 1, tokens: 0, priced: 1, cost: 1 }
  const run = page({
    settings: async (p, body) => {
      calls.push([p, body])
      return {
        items: [],
        preview: { seconds: [] },
        usage: [],
        byTask: [],
        bySession: [],
        byBot: [{ id: 'b', ...totals }],
        projectUsage: totals,
        turns: [
          {
            id: 'r',
            session: 's',
            ordinal: 1,
            observed: 1,
            bots: ['b'],
            role: 'analysis',
            provider: 'claude',
            ...totals,
          },
        ],
      }
    },
  })
  run(
    ts.transpile(
      require('node:fs')
        .readFileSync('desktop/workspace.ts', 'utf8')
        .split('function installWorkspace')[0],
      { target: ts.ScriptTarget.ES2022 },
    ),
  )
  run(`
 project='p'
 data={bots:[{id:'b',name:'协作'}],feed:[]}
 document.createElement=tag=>({tag,children:[],setAttribute(){},append(...items){this.children.push(...items)}})
 Object.assign(el('usageSummary'),document.createElement('div'))
 panel.open=true
 select('usagePeriod').value='range'
 inp('usageStart').value=inp('usageEnd').value='2026-01-01'
 usageFocus={trace:'bot',target:'b'}
 `)
  await run('showPreferences()')
  assert.equal(calls[0][1].target, 'b')
  assert.equal(calls[0][1].from, new Date('2026-01-01T00:00:00').getTime())
  assert.equal(calls[0][1].until, new Date('2026-01-02T00:00:00').getTime())
  const detail = run("JSON.stringify(el('usageSummary').children)")
  assert.match(detail, /估价 \$0\.000001/)
  assert.match(detail, /会话 s · 第 1 回合 r/)
  assert.match(detail, /0 Token/)
  run("project='other';el('usageCanvas').onclick()")
  assert.equal(run('panel.open'), true)
})

test('账号查询仅手动触发，取消、关闭和切项目后丢弃旧响应', async () => {
  const replies = [],
    stopped = []
  const run = page({
    accounts: (_, b) => new Promise((resolve) => replies.push({ resolve, ...b })),
    cancelAccounts: async (_, b) => stopped.push(b.ticket),
  })
  run("project='p';panel.open=true")
  assert.equal(replies.length, 0)
  const first = run('accountButton.onclick()')
  await run('accountButton.onclick()')
  const second = run('accountButton.onclick()')
  replies[0].resolve({ codex: { login: true } })
  await first
  assert.match(run('accountText.textContent'), /正在查询/)
  run("project='q'")
  replies[1].resolve({ codex: { login: true } })
  await second
  assert.doesNotMatch(run('accountText.textContent'), /已登录/)
  const third = run('accountButton.onclick()')
  run('panel.open=false;panel.onclose()')
  replies[2].resolve({})
  await third
  assert.deepEqual(stopped, [replies[0].ticket, replies[2].ticket])
  assert.equal(run('accountText.textContent'), '')
  const fourth = run('panel.open=true;accountButton.onclick()')
  replies[3].resolve({ codex: { login: true, plan: 'prolite', primary: { used: 0 } }, claude: null })
  await fourth
  assert.match(
    run('accountText.textContent'),
    /e0 · 尚未登录 ChatGPT[\s\S]*终端 Codex .*已登录 · prolite.*不用于 e0 派发/,
  )
  assert.match(run('accountText.textContent'), /已用 0%，恢复时间 未知/)
  assert.match(run('accountText.textContent'), /Claude 本机 未知/)
  assert.match(run('accountText.textContent'), /SDK 资格.*关闭额外用量/)
  const fifth = run('accountButton.onclick()')
  replies[4].resolve({
    claude: { login: true, method: 'claude.ai', plan: 'max' },
    claudeCheck: '离线模拟 · SDK 有资格 · 剩余 1 · 额外用量关闭',
    claudeExpires: 1900000000000,
  })
  await fifth
  assert.match(
    run('accountText.textContent'),
    /Claude 本机 已登录 · max[\s\S]*离线模拟.*剩余 1[\s\S]*模拟证明有效至/,
  )
  assert.doesNotMatch(run('accountText.textContent'), /已用 0%/)
  const sixth = run('accountButton.onclick()')
  replies[5].resolve({
    e0Codex: { login: true, plan: 'plus', primary: { used: 42 } },
    codex: { login: true, plan: 'pro', primary: { used: 87 } },
    claude: null,
  })
  await sixth
  const current = run('accountText.textContent')
  assert.match(current, /e0 .*plus[\s\S]*已用 42%[\s\S]*发送前会复核账号和额度/)
  assert.match(current, /终端 Codex .*pro.*不用于 e0 派发[\s\S]*已用 87%/)
  assert.doesNotMatch(current, /剩余 1|额外用量关闭|模拟证明有效至/)
  const native = run('accountButton.onclick()')
  replies[6].resolve({
    claude: { login: true, method: 'claude.ai', plan: 'max', binding: '123456789abc' },
  })
  await native
  assert.match(run('accountText.textContent'), /本人账号标识 123456789abc.*SDK 复核账号与额度/)
})

test('R4 换项目、取消登录时不接收旧账号，不触发派发', async () => {
  const replies = [],
    stopped = []
  const run = page({
    loginCodex: (_, b) => new Promise((resolve) => replies.push({ resolve, ...b })),
    cancelAccounts: async (_, b) => stopped.push(b.ticket),
  })
  run("project='p';panel.open=true")
  const first = run('loginButton.onclick()')
  await run('loginButton.onclick()')
  const second = run('loginButton.onclick()')
  replies[0].resolve({ login: true, plan: 'old' })
  await first
  assert.doesNotMatch(run('accountText.textContent'), /old/)
  run("project='q';clearAccounts()")
  replies[1].resolve({ login: true, plan: 'late' })
  await second
  assert.equal(run('accountText.textContent'), '')
  assert.deepEqual(
    stopped,
    replies.map((r) => r.ticket),
  )
  const third = run('loginButton.onclick()')
  replies[2].resolve({ login: true, plan: 'plus' })
  await third
  assert.match(
    run('accountText.textContent'),
    /plus.*[\s\S]+发送前会复核账号和额度.*可能消耗积分.*不会切换到 API Key/,
  )
})

test('没有发出的分析写明未发送和原因，发出后断线才显示技术失败', async () => {
  const row = { request: 'r', question: '问', answer: '', provider: 'claude', requested: 'fixture' }
  const run = page(
    {
      history: async () => [
        // 启动前被挡下与启动后被挡下的状态不同，都没有交出正文。
        { ...row, id: 'a', status: 'interrupted', delivery: 'cancelled', blockedReason: '账号已变化' },
        { ...row, id: 'b', status: 'cancelled', delivery: 'cancelled', blockedReason: '额度缺报' },
        { ...row, id: 'c', status: 'interrupted', delivery: 'unknown', blockedReason: null },
        { ...row, id: 'd', status: 'cancelled', delivery: 'accepted', blockedReason: null },
      ],
    },
    { scrollTop: 0, getBoundingClientRect: () => ({ top: 0 }) },
  )
  await run(`
    project='p'; selected='t'; refresh=async()=>{}
    const node=()=>({isConnected:true,dataset:{},children:[],append(...items){this.children.push(...items)},querySelector(){return null},prepend(item){this.children.unshift(item)}})
    document.createElement=node
    document.createDocumentFragment=node
    const host=node()
    renderHistory({id:'t'},host)
  `)
  const texts = JSON.parse(
    run('JSON.stringify(host.children[0].children.map(p=>p.children.map(n=>n.textContent)))'),
  )
  assert.deepEqual(
    texts.map(([head]) => head.split('（未核实） · ')[1]),
    ['未发送', '未发送', '技术失败 · 已中断', '已取消'],
  )
  assert.ok(texts[0].includes('账号已变化') && texts[0].includes('打开账号与额度设置'))
  assert.ok(texts.every((x) => x.includes('重新发送') && x.includes('取回问题')))
})

test('订阅等待显示本地恢复时间，核验携带原请求，旧项目按钮失效', async () => {
  const calls = []
  const run = page(
    {
      history: async () => [
        {
          id: 'a',
          request: 'original',
          status: 'waiting',
          delivery: 'queued',
          resetAt: 1900000000000,
          blockedReason: '额度用尽',
          provider: 'codex',
          requested: 'fixture',
        },
      ],
      checkQuota: async (...args) => calls.push(args),
      interrupt: async (...args) => calls.push(args),
    },
    { scrollTop: 0, getBoundingClientRect: () => ({ top: 0 }) },
  )
  await run(`
    project='p'; selected='t'; refresh=async()=>{}
    const node=()=>({isConnected:true,dataset:{},children:[],append(...items){this.children.push(...items)},querySelector(){return null},prepend(item){this.children.unshift(item)}})
    document.createElement=node
    document.createDocumentFragment=node
    const host=node()
    renderHistory({id:'t'},host)
  `)
  assert.ok(
    run(
      'host.children[0].children[0].children.some(n=>n.textContent.includes(new Date(1900000000000).toLocaleString()))',
    ),
  )
  await run(
    `const press=(s)=>host.children[0].children[0].children.find(n=>n.textContent.startsWith(s)).onclick();press('立即核验')`,
  )
  await run("press('取消等待')")
  await run("project='other';press('立即核验')")
  assert.deepEqual(JSON.parse(JSON.stringify(calls)), [
    ['p', { id: 'a', request: 'original', resetAt: 1900000000000 }],
    ['p', { id: 'a' }],
  ])
})

// 只替换页面节点，登记表单、运行按钮和记录展开均走真实界面代码。
function checksPage(bridge) {
  const run = page(bridge)
  run(`
 project='p'
 data={bots:[],feed:[]}
 const node=tag=>({tag,children:[],append(...v){this.children.push(...v)},replaceChildren(...v){this.children=v},
  replaceWith(v){Object.assign(this,v)},focus(){},showModal(){this.open=true},close(){this.open=false}})
 document.createElement=node
 for(const id of ['checksDialog','checkList','checkRuns','checkForm','checksError','checkName'])Object.assign(el(id),node(id))
 for(const id of ['checkRef','checkName','checkCommand','checkTimeout','checkOutput','checkEnv','checkFiles'])el(id).value=''
 inp('checkBaseline').checked=true
 const texts=n=>[n.textContent??'',...(n.children??[]).map(texts)].filter(Boolean).join('|')
 const find=(n,text)=>n.textContent===text?n:(n.children??[]).map(c=>find(c,text)).find(Boolean)
 `)
  return run
}
const checkView = (runs) => ({
  bound: true,
  checks: [
    {
      id: 'c',
      rev: 2,
      name: '单元测试',
      command: 'run',
      timeout: 60,
      output: 64,
      env: ['CI'],
      files: [],
    },
  ],
  runs,
})
const step = (role, status, exit, more = {}) => ({
  role,
  commit: role === 'baseline' ? 'b'.repeat(40) : 'a'.repeat(40),
  status,
  exit,
  signal: null,
  elapsed: 1500,
  bytes: 12,
  digest: 'd'.repeat(64),
  truncated: 0,
  failures: [],
  note: '',
  ...more,
})
const record = (id, result, steps, detail = {}) => ({
  id,
  name: '单元测试',
  rev: 2,
  command: 'run',
  base: 'b'.repeat(40),
  head: 'a'.repeat(40),
  result,
  detail,
  created: 1,
  steps,
})
test('验证记录展开后显示真实退出码和输出，原有失败与新增失败分列', async () => {
  const reads = []
  const view = checkView([
    record('1', 'pass', [step('candidate', 'pass', 0)], { reason: '通过' }),
    record('2', 'new', [step('baseline', 'fail', 1), step('candidate', 'fail', 1, { truncated: 1 })], {
      reason: '新增失败 1 项，原有失败 1 项',
      new: ['tests::fresh'],
      existing: ['tests::old'],
    }),
    record('3', 'existing', [step('candidate', 'timeout', null, { signal: 9 })], { existing: [] }),
    record('4', 'environment', [step('candidate', 'missing', 127)]),
    record('5', 'review', [step('candidate', 'fail', 1), step('original', 'fail', 4)], {
      new: ['tests::skipped'],
      existing: ['tests::old'],
      hidden: ['tests::skipped'],
      config: ['package.json'],
    }),
  ])
  const run = checksPage({
    checks: async (p, body = {}) => {
      reads.push([p, structuredClone(body)])
      return body.run ? { output: '第一行\n<b>原文</b>' } : view
    },
  })
  await run("el('checksDialog').open=true;showChecks()")
  const lines = run("el('checkRuns').children.map(texts)")
  assert.match(lines[0], /^通过\|.*退出码 0 · 1\.5 秒/s)
  assert.match(lines[1], /^新增失败\|/)
  assert.match(lines[1], /新增失败 1 项\|tests::fresh\|原有失败 1 项\|tests::old/)
  assert.match(lines[1], /基线提交\|提交 bbbbbbbbbb · 失败 · 退出码 1/)
  assert.match(lines[1], /已截断/)
  assert.match(lines[2], /^原有失败\|.*超时 · 无退出码 · 信号 9/s)
  assert.match(lines[3], /^环境故障\|.*命令不存在或无法执行 · 退出码 127/s)
  assert.match(lines[4], /^交独立复核\|.*package\.json.*用原测试配置再验\|.*退出码 4/s)
  assert.match(lines[4], /新增失败 1 项\|tests::skipped\|原有失败 1 项\|tests::old/)
  assert.match(lines[4], /只在原配置下出现的失败 1 项\|tests::skipped/)
  // 输出只在展开时读取，按纯文本显示。刷新后未变化的记录保留展开内容。
  assert.equal(reads.length, 1)
  await run("find(el('checkRuns').children[0],'查看输出').onclick()")
  assert.deepEqual(reads[1], ['p', { run: '1', role: 'candidate' }])
  assert.match(run("texts(el('checkRuns').children[0])"), /第一行\n<b>原文<\/b>/)
  view.runs[1].detail.note = '变化'
  await run("var kept=el('checkRuns').children[0];el('checkRuns').children[1].open=true;showChecks()")
  assert.equal(run("el('checkRuns').children[0]===kept"), true)
  assert.equal(run("el('checkRuns').children[1].open"), true)
  assert.match(run("texts(el('checkRuns').children[1])"), /变化/)
})
test('验证命令按填写内容登记和运行，运行中只留停止，切换项目后清空', async () => {
  const calls = []
  let runs = [],
    failure
  const send = (cmd) => async (p, body) => {
    calls.push([cmd, p, structuredClone(body)])
    if (failure) throw Error(failure)
  }
  const run = checksPage({
    checks: async () => checkView(runs),
    ...Object.fromEntries(['saveCheck', 'runCheck', 'cancelCheck'].map((cmd) => [cmd, send(cmd)])),
  })
  run("el('checksDialog').open=true;el('addCheck').onclick()")
  assert.equal(run("el('checkForm').hidden"), false)
  run(`inp('checkName').value='构建';inp('checkCommand').value='make\\nmake test'
 inp('checkEnv').value='CI，TOKEN_NAME  LANG';inp('checkFiles').value='ci/run.sh\\n\\n'`)
  const submit = "el('checkForm').onsubmit({preventDefault(){}})"
  failure = '超时须为 1 至 7200 秒'
  await run(submit)
  assert.equal(run("el('checksError').textContent"), failure)
  assert.equal(run("el('checkForm').hidden"), false)
  failure = undefined
  await run(submit)
  assert.equal(run("el('checkForm').hidden"), true)
  assert.deepEqual(calls[1], [
    'saveCheck',
    'p',
    {
      name: '构建',
      command: 'make\nmake test',
      timeout: 1800,
      output: 256,
      env: ['CI', 'TOKEN_NAME', 'LANG'],
      files: ['ci/run.sh'],
    },
  ])
  run("inp('checkRef').value=' feature '")
  await run("find(el('checkList'),'运行').onclick()")
  assert.deepEqual(calls[2], ['runCheck', 'p', { id: 'c', baseline: true, ref: 'feature' }])
  runs = [record('r', 'running', [])]
  await run('showChecks()')
  assert.equal(run("find(el('checkList'),'运行')"), undefined)
  await run("find(el('checkRuns'),'停止').onclick()")
  assert.deepEqual(calls[3], ['cancelCheck', 'p', { id: 'r' }])
  const late = run('showChecks()')
  run("project='q';resetChecks()")
  await late
  assert.equal(run("el('checksDialog').open"), false)
  assert.equal(run("el('checkRuns').children.length+el('checkList').children.length"), 0)
})
