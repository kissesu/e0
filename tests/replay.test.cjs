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
    window: {
      rota: { projects: () => new Promise(() => {}), onChange() {}, ...bridge },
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
