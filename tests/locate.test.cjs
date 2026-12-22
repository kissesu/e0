const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const vm = require('node:vm')
const path = require('node:path')

// 在内存中运行桌面构建和原稿 Canvas 回退路径，不依赖 dist 或真实项目。
function project(onChoose) {
  let script
  const files = {
    readFileSync: fs.readFileSync,
    writeFileSync(file, value) {
      if (file.endsWith('network.js')) script = value
    },
  }
  vm.runInNewContext(fs.readFileSync('desktop/build-network.cjs', 'utf8'), {
    __dirname: path.resolve('desktop'),
    require: (id) => (id === 'node:fs' ? files : require(id)),
  })
  const noop = () => {}
  const ctx = new Proxy(
    { createRadialGradient: () => ({ addColorStop: noop }) },
    { get: (o, k) => o[k] ?? noop },
  )
  const animations = []
  const elements = new Map()
  const element = () => ({
    clientWidth: 740,
    clientHeight: 550,
    hidden: true,
    dataset: {},
    style: { setProperty: noop },
    classList: { toggle: noop, contains: () => false, remove: noop, add: noop },
    getBoundingClientRect: () => ({ left: 20, top: 0, width: 740, height: 550, right: 760 }),
    getContext: (type) => (type === '2d' ? ctx : null),
    setPointerCapture: noop,
    addEventListener(type, handler, options) {
      if (type === 'lostpointercapture' || options === true || options?.capture) this[type] = handler
    },
    append: noop,
    prepend: noop,
    remove: noop,
    cloneNode: () => element(),
    animate: (frames) => {
      animations.push(frames)
      return {}
    },
    replaceChildren: noop,
    setAttribute(name, value) {
      this[name] = value
    },
    content: { cloneNode: noop },
    querySelector: get,
  })
  function get(id) {
    if (!elements.has(id)) elements.set(id, element())
    return elements.get(id)
  }
  const visibility = { hidden: false }
  const install = vm.runInNewContext(
    script.replace(
      '    render,',
      '    taskPoint:()=>tasks[0].p, links:()=>[...wires.values()],trace:()=>trace,pickNode:(kind,j)=>chooseNode(nodes.find(n=>n.kind===kind && n.j===j)), draw, other, nearest, paintOuter, points:()=>outskirts, render,',
    ) + ';installNeuralCanvas',
    {
      document: {
        getElementById: get,
        createElement: element,
        createElementNS: element,
        get hidden() {
          return visibility.hidden
        },
        addEventListener(type, fn) {
          visibility[type] = fn
        },
      },
      devicePixelRatio: 1,
      matchMedia: element,
      ResizeObserver: class {
        observe() {}
      },
      requestAnimationFrame: (cb) => {
        visibility.tick = cb
        return 1
      },
    },
  )
  const root = element(),
    canvas = get('#graph')
  const engine = install(root, onChoose ?? noop)
  engine.enable(true)
  return Object.assign(engine, {
    ctx,
    animations,
    visibility,
    wheelAt({ x, y }) {
      root.wheel({
        clientX: Math.round(x + 20),
        clientY: Math.round(y),
        deltaY: -250,
        preventDefault: noop,
        stopImmediatePropagation: noop,
      })
    },
    gesture() {
      const event = { clientX: 300, clientY: 250, stopImmediatePropagation: noop, preventDefault: noop }
      canvas.onpointerdown(event)
      canvas.onpointermove({ ...event, clientX: 344, clientY: 219 })
      canvas.onpointerup(event)
      root.wheel({ ...event, deltaY: -120 })
      canvas.pointerdown({ ...event, shiftKey: true })
      canvas.pointermove({ ...event, clientX: 50, clientY: 480 })
      canvas.lostpointercapture()
    },
  })
}
test('隔离项目：搜索初始视野外的微光点，详情旁居中后仍可拾取', () => {
  const engine = project()
  const row = {
    id: 'task5',
    number: 5,
    title: '隔离任务',
    bots: [],
    records: [],
    deps: [],
    unstarted: true,
    status: '待定',
  }
  engine.render('隔离项目', [row], row.id, true)
  engine.draw()
  assert.equal(engine.points().length, 0)
  engine.locate(380)
  engine.draw()
  assert.equal(engine.other(180, 275)?.id, 5)
})

test('旋转、平移、缩放后依次定位待定、待办、执行和交付，关闭详情保留视角', () => {
  const ts = require('typescript')
  const projectRows = vm.runInNewContext(
    ts.transpile(fs.readFileSync('desktop/workspace.ts', 'utf8'), { target: ts.ScriptTarget.ES2022 }) +
      ';neuralProjection',
    {
      phase: (t) => (t.status === 'running' ? 'active' : 'idle'),
      needs: () => false,
      labels: {},
      numberOf: String,
    },
  )
  const engine = project()
  for (const status of ['pending', 'ready', 'running', 'done']) {
    const task = {
      id: 'a',
      n: 5,
      title: '隔离任务',
      status,
      stage: status,
      delivery: status === 'done',
      roles: {},
      deps: [],
    }
    const rows = projectRows({ bots: [], feed: [] }, [task])
    engine.render('隔离项目', rows, task.id, true)
    engine.gesture()
    engine.locate(380)
    engine.draw()
    if (status === 'running') {
      assert.equal(engine.points().length, 0)
      assert.equal(engine.nearest(180, 275)?.task, task.id)
    } else {
      assert.equal(engine.other(180, 275)?.status, status === 'done' ? '已交付' : '待派发')
      engine.focus('')
      engine.draw()
      assert.equal(engine.other(180, 275)?.id, 5)
    }
  }
})

test('外围微光点不成网，邻近连线两端均为已交付点', () => {
  const engine = project()
  const rows = Array.from({ length: 100 }, (_, i) => ({
    number: i + 1,
    id: String(i),
    bots: [],
    unstarted: true,
  }))
  let start
  const lines = []
  engine.ctx.moveTo = (x, y) => {
    start = [x, y]
  }
  engine.ctx.lineTo = (x, y) => {
    lines.push([start, [x, y]])
  }
  engine.render('隔离项目', rows, '', true)
  engine.paintOuter(0, 0, 1, false)
  assert.equal(lines.length, 0)
  engine.render(
    '隔离项目',
    rows.map((r, i) => (i % 2 ? r : { ...r, unstarted: false, done: true })),
    '',
    true,
  )
  engine.paintOuter(0, 0, 1, false)
  assert.ok(lines.length > 0)
  for (let i = 6; i < lines.length; i += 7) {
    for (const [x, y] of lines[i]) assert.equal(engine.other(x, y)?.status, '已交付')
  }
})

test('N3 多前置跨主链与外围，分组不入图，交付重开后按当前证据重新着色', () => {
  const engine = project()
  const rows = [[], [], ['0', '1'], ['2'], ['2'], ['3', '4'], []].map((deps, i) => ({
    id: String(i),
    number: i + 1,
    title: '演练' + i,
    code: String(i),
    bots: [],
    records: [],
    deps,
    parent: '6',
    unstarted: i >= 3,
    failed: i === 0,
  }))
  engine.render('演练', rows, '2', true)
  engine.draw()
  assert.deepEqual([...engine.trace().roots], ['0', '1'])
  assert.deepEqual([...engine.trace().downstream], ['3', '4', '5'])
  assert.equal(engine.trace().links.length, 6)
  assert.ok(engine.links().some((l) => l.class === 'prereq' && l.stroke === '#ff7979'))
  engine.focus('3')
  engine.locate(740)
  engine.draw()
  assert.ok(engine.links().some((l) => l.class === 'outerDependency' && l.d.includes(' L')))
  assert.deepEqual([...engine.trace().upstream], ['2', '0', '1'])
  const delivered = rows.map((r, i) =>
    i < 2 ? { ...r, done: true, delivery: '凭证' + i, failed: false } : r,
  )
  engine.render('演练', delivered, '3', false)
  engine.draw()
  assert.deepEqual([...engine.trace().roots], ['2'])
  engine.render('演练', rows, '3', true, true)
  engine.draw()
  assert.deepEqual([...engine.trace().roots], ['0', '1'])
  engine.render('演练', delivered, '3', false)
  assert.deepEqual([...engine.trace().roots], ['2'])
  engine.render('演练', [rows[0], ...delivered.slice(1)], '3', false)
  assert.deepEqual([...engine.trace().roots], ['0'])
  engine.focus('')
  engine.draw()
  assert.equal(engine.links().length, 0)
})

test('N3 当前交付沿前置到下游脉冲一次，回看和返回当前不重播', () => {
  const engine = project()
  const rows = [1, 2].map((number) => ({
    id: String(number),
    number,
    bots: [],
    records: [],
    deps: number === 2 ? ['1'] : [],
    code: String(number),
    title: '演练',
    unstarted: true,
  }))
  const done = [{ ...rows[0], delivery: '新签收', done: true }, rows[1]]
  engine.render('演练', rows, '2', false)
  engine.draw()
  engine.render('演练', done, '2', false)
  engine.draw()
  engine.draw()
  assert.equal(engine.links()[0]?.dataset.done, 'true')
  assert.equal(engine.animations.length, 1)
  engine.render('演练', rows, '2', true, true)
  engine.draw()
  assert.equal(engine.links()[0]?.dataset.done, 'false')
  engine.render('演练', done, '2', false)
  engine.draw()
  assert.equal(engine.animations.length, 1)
})

test('N2 原稿会话和进展按各自任务定位，共用 Bot 回传稳定编号', () => {
  const clicks = []
  const engine = project((...args) => clicks.push(args))
  const rows = ['甲', '乙'].map((id, i) => ({
    id,
    number: i + 1,
    code: String(i + 1),
    title: id,
    busy: true,
    status: '执行中',
    bots: [{ id: 'bot1', name: '审阅' }],
    deps: [],
    session: { id: '同会话', label: '消息演练' },
    records: [{ id: '记录' + id, source: '演练', text: '工具回执', time: '12:00' }],
  }))
  engine.render('隔离项目', rows, '', true)
  engine.pickNode('session', 1)
  engine.pickNode('event', 0)
  engine.pickNode('bot', 3)
  assert.deepEqual(clicks, [
    ['乙', '同会话', 'session'],
    ['甲', '记录甲', 'event'],
    ['bot1', undefined, 'bot'],
  ])
})

async function withWorkspace(check) {
  const ts = require('typescript')
  const nodes = new Map()
  function el(id) {
    if (!nodes.has(id))
      nodes.set(id, {
        dataset: {},
        children: [],
        classList: { toggle() {} },
        selectedOptions: [],
        replaceChildren(...values) {
          this.children = values
        },
        append(x) {
          this.children.push(x)
        },
        toggleAttribute() {},
        querySelector() {
          return { toggleAttribute() {} }
        },
        setAttribute() {},
        addEventListener() {},
        before() {},
      })
    return nodes.get(id)
  }
  const tasks = new Map(
    Array.from({ length: 5 }, (_, i) => [
      String(i),
      {
        id: String(i),
        n: i,
        rev: 1,
        title: '任务' + i,
        roles: { b: 'assist' },
        deps: [],
        stage: 'executing',
        status: 'running',
        executor: { session: 's', provider: 'codex' },
      },
    ]),
  )
  const data = {
    bots: [{ id: 'b', name: '协作' }],
    proposals: [{ id: 'p', botId: 'a', title: '核对', bot: '主责', sources: [{ botId: 'b' }] }],
    feed: [
      ['0', 's'],
      ['1', 'other'],
      ['1', 's'],
      ['1', 's'],
    ].map(([target, session], i) => ({
      id: String(i),
      target,
      type: 'tool',
      text: '工具回执',
      time: 1,
      source: { session, provider: 'codex' },
    })),
  }
  let pick, opened, focused, located
  const fixture = { el, tasks, data }
  const context = {
    usageFocus: null,
    showPreferences() {},
    toast() {},
    bridge: {
      async rewind(_, body) {
        if (fixture.rewind) return fixture.rewind(body)
        if (!body.at) return { events: [{ key: 'k', time: 1, kind: 'project' }] }
        return {
          rows: [...tasks.values()].map((t) => ({ ...t, number: t.n, bots: [], deps: t.deps.slice() })),
        }
      },
      settings: () =>
        new Promise((resolve) => {
          fixture.reply = resolve
        }),
    },
  }
  const ui = vm.runInNewContext(
    fs.readFileSync('desktop/network.js', 'utf8').split('function installNeuralCanvas')[0] +
      '\n' +
      ts.transpile(fs.readFileSync('desktop/workspace.ts', 'utf8'), { target: ts.ScriptTarget.ES2022 }) +
      ';installWorkspace()',
    {
      el,
      inp: el,
      select: el,
      make: () => ({}),
      serial: 1,
      selected: '',
      project: '本地',
      data,
      tasks,
      button: (text, click) => ({ text, click }),
      ...context,
      window: {
        setTimeout(fn) {
          fixture.run = fn
        },
      },
      clearTimeout,
      installNeuralCanvas: (_, cb) => {
        pick = cb
        return {
          enable() {},
          render(_, rows) {
            fixture.rows = rows
          },
          focus(id) {
            located = id
          },
          locate() {},
        }
      },
      needs: () => false,
      phase: () => 'active',
      numberOf: String,
      labels: {},
      openCard: async (t, event, locate) => {
        fixture.card = [t.id, locate]
        opened = [t.id, event]
      },
      fail: assert.fail,
      paint() {},
      paintBoard() {},
      paintFeed() {},
      returnToFeed() {},
      focusRecord: (id) => {
        focused = id
      },
    },
  )
  ui.start()
  ui.update()
  if (check) return check(Object.assign(fixture, { ui, pick }))
  pick('1', 's', 'session')
  assert.deepEqual(opened, ['1', '2'])
  pick('b', undefined, 'bot')
  assert.equal(el('botLinks').children.length, 6)
  const proposal = el('botLinks').children.at(-1)
  await proposal.click()
  assert.equal(focused, 'proposal-p')
  focused = ''
  el('showInbox').onclick()
  const pending = el('waitingNet').children[0]
  data.proposals = []
  ui.update()
  await pending.click()
  assert.equal(focused, '')
  assert.equal(el('waitingNet').children.length, 0)
  pick('b', undefined, 'bot')
  data.bots = []
  ui.update()
  assert.equal(el('botLinks').children.length, 0)

  // 同一窗口回看时，真实视图重开不能替换旧快照的关系与凭证。
  opened = undefined
  tasks.get('1').deps = ['0']
  tasks.get('0').delivery = '历史签收'
  ui.update()
  await el('rewind').onclick()
  pick('1')
  tasks.get('0').delivery = null
  tasks.get('0').rev = 2
  ui.update()
  const link = el('trailLinks').children[0]
  assert.match(link.text, /前置 0 · 修订 1 .*已满足/)
  link.click()
  assert.equal(located, '0')
  assert.equal(opened, undefined)
  el('liveNet').onclick()
  assert.equal(el('trailLinks').children.length, 0)
  link.click()
  assert.equal(opened, undefined)
}
test('N2 会话只定位同任务同会话的最新回执，Bot 覆盖外围责任与合并提案，撤回后清空', async () => {
  await withWorkspace()
})

test('N4 同窗主链与外围数值、缺报、零、部分估价及重置后迟到回执', async () => {
  await withWorkspace(async (f) => {
    const pending = f.run()
    const range = { period: 'range', start: '2026-12-01', end: '2026-12-02', metric: 'cost' }
    const view = {
      bySession: [{ id: 's', calls: 4, known: 3, priced: 2, tokens: 31, cost: 1 }],
      byBot: [{ id: 'b', calls: 4, known: 3, priced: 2, tokens: 31, cost: 1 }],
      projectUsage: { calls: 4, known: 3, priced: 2, tokens: 31, cost: 1 },
      byTask: [
        { id: '0', calls: 2, known: 2, priced: 1, tokens: 31, cost: 1 },
        { id: '3', calls: 1, known: 1, priced: 1, tokens: 0, cost: 0 },
        { id: '4', calls: 1, known: 0, priced: 0, tokens: null, cost: null },
      ],
    }
    f.ui.applyUsage(range, view)
    assert.match(f.rows[0].session.label, /31 Token/)
    assert.match(f.rows[0].bots[0].name, /0\.000001/)
    assert.equal(f.rows[0].amountLabel, '估价 $0.000001（部分 1/2）')
    assert.equal(f.rows[3].amountLabel, '估价 $0.000000')
    assert.equal(f.rows[1].amountLabel, '暂无记录')
    assert.match(f.rows[4].amountLabel, /未上报/)
    assert.equal(f.el('tokenTotal').textContent, '31 Token（部分 3/4）')
    f.pick('0', 's', 'session')
    assert.equal(f.el('usageStart').value, range.start)
    f.ui.applyUsage({ ...range, metric: 'tokens' }, view)
    assert.equal(f.rows[0].amount, 31)
    assert.equal(f.rows[3].amount, 0)
    f.ui.reset()
    f.reply(view)
    await pending
    assert.equal(f.el('tokenTotal').textContent, '')
  })
})

test('N4 费用环沿用原稿外围投影和拾取，退出后视角不变', () => {
  const engine = project()
  const rows = [
    { id: 'a', number: 1, busy: true, records: [], bots: [], deps: [] },
    { id: 'b', number: 5, done: true, records: [], bots: [], deps: [] },
  ]
  engine.render('同窗', rows, 'b', true)
  engine.gesture()
  engine.locate(380)
  engine.draw()
  const before = engine.other(180, 275)
  assert.equal(before.id, 5)
  const arcs = []
  engine.ctx.arc = (x, y, r) => arcs.push([x, y, r])
  engine.render(
    '同窗',
    rows.map((r, i) => ({ ...r, meter: true, amount: i ? 25 : 100, amountLabel: '估价' })),
    'b',
    true,
  )
  engine.draw()
  assert.ok(arcs.some(([x, y, r]) => x === before.x && y === before.y && r === Math.sqrt(241)))
  engine.render('同窗', rows, 'b', true)
  engine.draw()
  assert.deepEqual(engine.other(180, 275), before)
})

test('N5 后台停止绘制与直接定位，恢复可见后按原编号居中', () => {
  const engine = project()
  const row = {
    id: 'task5',
    number: 5,
    title: '历史任务',
    bots: [],
    records: [],
    deps: [],
    unstarted: true,
    status: '待定',
  }
  engine.render('历史', [row], row.id, true, true)
  const v = engine.visibility
  v.hidden = true
  v.visibilitychange()
  const tick = v.tick
  v.tick = null
  tick(100)
  engine.reset()
  engine.locate(380)
  assert.equal(v.tick, null)
  assert.equal(engine.points().length, 0)
  v.hidden = false
  v.visibilitychange()
  v.tick(200)
  assert.equal(engine.other(180, 275)?.id, 5)
})

test('N5 时间轴按需读取，错序和退出后的历史响应不能覆盖实时进展', async () => {
  await withWorkspace(async (f) => {
    const { el, ui, tasks, data } = f
    const requests = []
    f.rewind = (body) => {
      requests.push(body)
      if (!body.at)
        return {
          events: ['b', 'a'].map((key) => ({
            key,
            time: 1,
            kind: 'ready',
            stage: 'ready',
            id: '1',
            number: 1,
          })),
        }
      if (body.at === 'a')
        return new Promise((resolve) => {
          f.resolve = resolve
        })
      return {
        rows: [
          {
            id: '1',
            rev: 1,
            number: 1,
            stage: 'ready',
            status: 'ready',
            bots: [],
            deps: [],
            calls: 1,
            tokens: 17,
            known: 1,
          },
        ],
      }
    }
    assert.equal(requests.length, 0)
    await el('rewind').onclick()
    assert.equal(requests.length, 2)
    const seek = el('seek')
    seek.value = '0'
    const slow = seek.oninput()
    seek.value = '1'
    await seek.oninput()
    f.resolve({ rows: [] })
    await slow
    assert.equal(f.rows[0].amount, 17)
    data.cursor = '新增'
    tasks.get('1').rev = 3
    ui.update()
    assert.equal(el('trailNew').textContent, '有新进展')
    assert.equal(f.rows[0].rev, 1)
    seek.value = '0'
    const late = seek.oninput()
    el('liveNet').onclick()
    f.resolve({ rows: [] })
    await late
    assert.equal(f.rows[1].rev, 3)
  })
})

test('N5 跨任务定位后重置，下一帧前按显示位置缩放仍锚定任务', () => {
  const engine = project()
  const rows = [1, 2].map((number) => ({
    id: String(number),
    number,
    bots: [],
    records: [],
    unstarted: number === 2,
  }))
  engine.render('隔离项目', rows, '2', true)
  engine.locate(380)
  engine.draw()
  engine.focus('')
  engine.reset()
  const p = engine.taskPoint()
  engine.wheelAt(p)
  engine.visibility.tick(100)
  const q = engine.taskPoint()
  assert.ok(Math.abs(p.x - q.x) < 2 && Math.abs(p.y - q.y) < 2, JSON.stringify({ p, q }))
  engine.render('隔离项目', rows, '1', true, true)
  engine.reset()
  engine.locate(380)
  engine.draw()
  assert.equal(engine.nearest(180, 275)?.task, '1')
  engine.render('隔离项目', rows, '', true)
  engine.draw()
  assert.deepEqual(engine.taskPoint(), q)
})

test('J2a 采用后按来源编号定位外围原卡，重复来源及兼任责任不重复列卡', async () => {
  await withWorkspace(async (f) => {
    const { ui, tasks, data, el } = f
    data.proposals = []
    const card = tasks.get('0')
    card.roles = {}
    card.status = 'delivered'
    card.stage = 'done'
    card.discoveries = [{ botId: 'b' }, { botId: 'b' }]
    tasks.get('1').discoveries = [{ botId: 'b' }]
    tasks.get('2').roles = {}
    tasks.get('2').discoveries = [{ botId: 'other', bot: '协作' }]
    ui.update()
    ui.showBot('b')
    const links = el('botLinks').children
    assert.equal(links.length, 4)
    assert.match(links[0].text, /提案来源.*任务0/)
    await links[0].click()
    assert.deepEqual(f.card, ['0', true])
    assert.ok(!links.some((x) => x.text.includes('任务2')))
  })
})
