const fs = require('node:fs')
const vm = require('node:vm')
const path = require('node:path')

// 在内存中运行桌面构建和原稿 Canvas 回退路径，不依赖 dist 或真实项目。
function project(onChoose, installed) {
  let script
  const files = {
    readFileSync: fs.readFileSync,
    writeFileSync(file, value) {
      if (file.endsWith('network.js')) script = value
    },
  }
  if (installed) script = fs.readFileSync(installed, 'utf8')
  else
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
      '    taskPoint:()=>tasks[0].p, anchors:()=>labelRoots.map((n,i)=>({x:n.p.x,y:n.p.y,style:medals[i].style.transform})), links:()=>[...wires.values()],trace:()=>trace,pickNode:(kind,j)=>chooseNode(nodes.find(n=>n.kind===kind && n.j===j)), draw, other, nearest, paintOuter, points:()=>outskirts, render,',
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
// 原稿八个锚点的归一化坐标。t=0，视角为零，窗口与无窗口用例共用。
const input = Array.from({ length: 190 }, (_, j) => ({
  id: 'row-' + j,
  number: j + 1,
  code: 'E0-' + (j + 1),
  status: j < 3 ? '执行中' : '已交付',
  done: j >= 3,
  busy: j < 3,
  title: ['恢复离线消息', '重传失败的附件', '清理临时文件'][j] || '外围任务',
  deps: j === 1 ? ['row-0'] : [],
  session: j < 3 ? { id: 'test' + j, label: ['Codex 01', 'Claude 01', 'Codex 02'][j] } : undefined,
  bots: j < 2 ? [{ id: 'helper', name: '工程助手' }] : [],
  records:
    j >= 3
      ? []
      : Array.from({ length: 12 }, (_, i) => ({
          id: 'record-' + j + '-' + i,
          text: ['核对重连后的阅读位置', '正在重试上传失败的附件', '检查中断后的文件状态'][j],
          time: '14:32:00',
          source: '测试记录',
        })),
}))
const expected = [
  [-133.24325, -71.60948],
  [135.39044, -69.02835],
  [10.19435, 124.91086],
  [-84.38421, -19.88312],
  [77.67739, -29.47439],
  [45.19574, 69.43814],
  [0, 0],
  [5.77482, -64.08477],
]
const anchors = { input, expected }
module.exports = { project, anchors }
