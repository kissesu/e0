const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const vm = require('node:vm')
const path = require('node:path')

// 在内存中运行桌面构建和原稿 Canvas 回退路径，不依赖 dist 或真实项目。
function project() {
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
    replaceChildren: noop,
    setAttribute: noop,
    content: { cloneNode: noop },
    querySelector: get,
  })
  function get(id) {
    if (!elements.has(id)) elements.set(id, element())
    return elements.get(id)
  }
  const install = vm.runInNewContext(
    script.replace(
      '    render,',
      '    draw, other, nearest, paintOuter, points:()=>outskirts, render,',
    ) + ';installNeuralCanvas',
    {
      document: {
        getElementById: get,
        createElement: element,
        createElementNS: element,
        addEventListener: noop,
      },
      devicePixelRatio: 1,
      matchMedia: element,
      ResizeObserver: class {
        observe() {}
      },
      requestAnimationFrame: () => 1,
    },
  )
  const root = element(),
    canvas = get('#graph')
  const engine = install(root, noop)
  engine.enable(true)
  return Object.assign(engine, {
    ctx,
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
