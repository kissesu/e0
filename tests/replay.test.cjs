const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const ts = require('typescript')
const js = ts.transpile(require('node:fs').readFileSync('desktop/renderer.ts', 'utf8'), {
  target: ts.ScriptTarget.ES2022,
})
function page(bridge = {}, feed = { replaceChildren() {} }) {
  const nodes = { feed, desk: { style: {} } }
  const context = vm.createContext({
    installWorkspace: () => ({ start() {}, reset() {}, update() {}, close() {} }),
    window: {
      e0: { projects: () => new Promise(() => {}), onChange() {}, ...bridge },
      addEventListener() {},
      setTimeout() {},
    },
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
      return { projects: [{ id: 'p', name: '演练' }], build: '测试' }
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
test('神经网络搜索覆盖执行中和待处理的任务，空搜索只列未完成项', () => {
  const run = page()
  run(
    "const sample = [{n:1, status:'running',stage:'executing'},{n:2,status:'merging',stage:'approve'},{n:3,status:'delivered',stage:'done'}]",
  )
  assert.equal(run("searchBoard(sample,'执行中').length"), 2)
  assert.equal(run("searchBoard(sample,'需要处理')[0].n"), 2)
  assert.equal(run("searchBoard(sample,'已交付')[0].n"), 3)
  assert.equal(run("searchBoard(sample,'').length"), 2)
})
test('混合粘贴保留文本和媒体顺序，超限整批拒绝', async () => {
  const run = page()
  run(`function file(type,size=2){return {kind:'file',getAsFile:()=>({type,size,arrayBuffer:async()=>new Uint8Array([0,255]).buffer})}}
 const clip={items:[file('image/png'),{kind:'string',type:'text/plain'},file('audio/wav'),file('video/mp4')],getData:()=> '说明'}`)
  assert.deepEqual(
    JSON.parse(JSON.stringify(await run('clipboardParts(clip)'))).map((x) => x.kind + ':' + x.data),
    ['image:00ff', 'text:说明', 'audio:00ff', 'video:00ff'],
  )
  run(`isolatedWindow=true;selected='t';tasks.set('t',{id:'t',rev:1,stage:'workspace',attempt:'a'})
  select('mode').value='executeTask';draftKey='run-a';inp('model').value='fixture';select('provider').value='codex'
  textBox.value='甲乙';textBox.selectionStart=textBox.selectionEnd=1
  document.querySelector=()=>null
  let pasted=[]
  composeFixture=async(t,parts)=>{pasted=parts}
  textBox.onpaste({clipboardData:clip,preventDefault(){}})`)
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(run("pasted.map(x=>x.data).join(',')"), '甲,00ff,说明,00ff,00ff,乙')
  assert.equal(run('textBox.value'), '甲乙')
  await assert.rejects(run("clipboardParts({...clip,items:[file('audio/wav',30001)]})"), /30000/)
})
test('等你决定只列审批，模拟启动观察暂停、等待、执行、收起和停止', () => {
  const run = page()
  assert.equal(
    run(
      "['permit','approve','accept','failed','blocked','done'].filter(stage=>waitingDecision({stage})).length",
    ),
    3,
  )
  run('data={pilot:true,paused:true};updateProgress()')
  assert.match(run("el('stage').textContent"), /项目已暂停/)
  run('data.paused=false;updateProgress()')
  assert.match(run("el('stage').textContent"), /等待可派发/)
  run("tasks.set('t',{n:9,status:'running',stage:'test',detail:'本地检查'});updateProgress()")
  assert.match(run("el('stage').textContent"), /E0-009 · 测试中 本地检查/)
  run("el('dismissProgress').onclick();updateProgress()")
  assert.equal(run("el('progress').hidden"), true)
  run('data.pilot=false;updateProgress()')
  assert.equal(run('progressStart'), undefined)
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
test('模拟窗口入队丢响应后复用请求号，不重复暂存，重新打开读取原会话', async () => {
  const staged = [],
    queued = []
  const run = page({
    sessions: async () => [{ session: 's', target: 'fixture:t:1', model: 'fixture', provider: 'codex' }],
    sessionHistory: async () => [],
    stagePart: async (_, body) => {
      staged.push(body.kind)
      return { id: body.kind }
    },
    queueMessage: async (_, body, request) => {
      queued.push([body.parts.join(','), request])
      if (queued.length === 1) throw Error('丢响应')
    },
  })
  await run(`project='p';selected='t'
 document.createElement=()=>({isConnected:true,append(){},replaceChildren(){}})
 const fixture=el('fixture')
 fixture.showModal=()=>fixture.open=true
 fixture.replaceChildren=(...children)=>fixture.children=children
 const task={id:'t',n:1,rev:1}
 composeFixture(task,[{kind:'text',data:'说明'},{kind:'image',data:'00'}])`)
  await run('fixture.children[6].onclick()')
  assert.match(run('fixture.children[5].textContent'), /丢响应/)
  await run('fixture.children[6].onclick()')
  assert.deepEqual(staged, ['text', 'image'])
  assert.equal(queued.length, 2)
  assert.deepEqual(queued[0], queued[1])
  assert.equal(queued[0][0], 'text,image')
  await run('composeFixture(task)')
  assert.match(run('fixture.children[5].textContent'), /仅演练/)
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
      tool: 'append_text',
      call: 'c',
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
  await run('activeReader.refresh()')
  assert.match(run('host.children[0].textContent'), /回合不符/)
  assert.equal(run('host.children[2].textContent'), '草稿')
  await run('activeReader.refresh()')
  assert.equal(run('host.children[2].textContent'), '终稿')
  assert.equal(run('host.children[1].children.length'), 2)
  run('serial++;host=managedReader(target)')
  await tick()
  assert.equal(run('host.children[2].textContent'), '终稿')
  assert.deepEqual(requests, [0, 3, 3, 0])
})

test('判定记录按任务读取，只有可处理的请求显示操作，规则损坏时出现恢复入口', async () => {
  const calls = []
  const row = (seq, extra) => ({
    seq,
    kind: 'command',
    target: 'cargo test',
    command: 'cargo test',
    outcome: 'ask',
    rule: 'unregistered',
    reason: '命令未登记',
    provider: 'codex',
    revision: 1,
    attempt: '尝试',
    policy: '规则',
    time: 0,
    approvable: 0,
    granted: 0,
    ...extra,
  })
  const run = page({
    actions: async (p, body) => {
      calls.push(['actions', p, { ...body }])
      return {
        commands: [{ id: 3, command: ['cargo', 'build'] }],
        log: [
          row(5, { approvable: 1 }),
          row(4, { granted: 1, approvable: 1 }),
          row(3, { approvable: 1, kind: 'network', rule: 'network' }),
          row(2, { outcome: 'deny', kind: 'push', rule: 'push', command: null }),
          row(1),
        ],
      }
    },
    actionRule: async (p, body) => calls.push(['actionRule', p, { ...body }]),
  })
  run(`project='p';refresh=async()=>{};
  document.createElement=(tag)=>({tag,dataset:{},children:[],append(...xs){this.children.push(...xs)},isConnected:true})
  const all=(n)=>[n,...n.children.flatMap(all)]
  const buttons=(n)=>all(n).filter(x=>x.tag==='button')
  const node=actionLog({id:'t'},true)`)
  await run('node.ontoggle()')
  assert.equal(
    run("buttons(node).map(x=>x.textContent).join('/')"),
    '取消登记/允许一次/登记为本项目命令/撤销许可/允许一次',
  )
  assert.equal(run("all(node).filter(x=>x.tag==='section').length"), 5)
  // 再次展开不重复读取。
  await run('node.ontoggle()')
  for (const i of [0, 1, 2, 3]) await run(`buttons(node)[${i}].onclick()`)
  await run('buttons(repairRules())[0].onclick()')
  assert.deepEqual(calls, [
    ['actions', 'p', { id: 't' }],
    ['actionRule', 'p', { op: 'remove', rule: 3 }],
    ['actionRule', 'p', { op: 'allow', id: 't', seq: 5 }],
    ['actionRule', 'p', { op: 'register', id: 't', seq: 5 }],
    ['actionRule', 'p', { op: 'revoke', id: 't', seq: 4 }],
    ['actionRule', 'p', { op: 'repair' }],
  ])
  // 派发被拒后重新读取，恢复入口随之出现。
  run("let reads=0;refresh=async()=>{reads++};data={guarded:true};fail(Error('其他错误'))")
  assert.equal(run('reads'), 0)
  run("fail(Error('请在任务或项目动态中选择「恢复内置规则」后重试'))")
  assert.equal(run('reads'), 1)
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
    project='甲'; isolatedWindow=true;selected='t'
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
    /plus.*[\s\S]+发送仍需本人授权.*可能消耗积分.*不会切换到 API Key/,
  )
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
