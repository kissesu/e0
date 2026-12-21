const { test } = require('node:test')
const assert = require('node:assert/strict')
const { EventEmitter } = require('node:events')
const ts = require('typescript')
const source = ts.transpileModule(require('node:fs').readFileSync('desktop/vision.ts', 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText
function bitmap(scale) {
  const width = 280 * scale,
    height = 212 * scale
  const bytes = Buffer.alloc(width * height * 4)
  for (const y of [80, 180]) {
    for (let x = 4 * scale; x < 276 * scale; x++) {
      if (y === 80 && x >= 20 * scale && x < 260 * scale) continue
      bytes.set([156, 238, 189, 255], 4 * (y * scale * width + x))
    }
  }
  return { bytes, width, height }
}
function fixture(zoom = 1) {
  const screen = Object.assign(new EventEmitter(), {
    getDisplayMatching: () => ({ id: 1, scaleFactor: 2 }),
  })
  const { bytes, width, height } = bitmap(2)
  let calls = 0,
    url,
    version = 0
  const page = Object.assign(new EventEmitter(), {
    setWindowOpenHandler() {},
    executeJavaScript: async () => [0, 32, version, 2],
    isDestroyed: () => false,
    getZoomFactor: () => 1,
    getURL: () => url,
    capturePage: async (area) => {
      calls++
      assert.deepEqual(area, { x: 0, y: 32 * zoom, width: 280 * zoom, height: 212 * zoom })
      page.emit('capturing')
      return {
        isEmpty: () => false,
        getScaleFactors: () => [2],
        getSize: () => ({ width, height }),
        toBitmap: () => bytes,
      }
    },
  })
  class BrowserWindow extends EventEmitter {
    webContents = page
    loadURL(value) {
      url = value
    }
    show() {}
    isVisible() {
      return true
    }
    isFocused() {
      return true
    }
    isDestroyed() {
      return false
    }
    getBounds() {
      return {}
    }
  }
  const api = {}
  new Function('exports', 'require', source)(api, () => ({ BrowserWindow, screen }))
  return { ...api, page, screen, calls: () => calls, scroll: () => version++ }
}
test('P4 合成位图缩放、局部遮挡及端点缺证', () => {
  const { inspectLines } = fixture()
  for (const scale of [1, 1.25, 2]) {
    const { bytes, width, height } = bitmap(scale)
    assert.deepEqual(inspectLines(bytes, width, height), { upperCovered: true, lowerCovered: false })
    bytes.fill(0, 4 * (180 * scale * width + 100 * scale), 4 * (180 * scale * width + 104 * scale))
    assert.equal(inspectLines(bytes, width, height).lowerCovered, true)
    assert.throws(() => inspectLines(Buffer.alloc(bytes.length), width, height), /端点/)
    assert.throws(() => inspectLines(bytes.subarray(4), width, height), /缺失/)
  }
})
test('P4 模拟窗口未授权零采集，接管、失焦、换屏与撤权废弃在途帧', async () => {
  const f = fixture()
  const { win, grant, revoke, capture } = await f.openExercise()
  await assert.rejects(capture(0), /未授权/)
  assert.equal(f.calls(), 0)
  for (const stop of [
    revoke,
    () => win.emit('blur'),
    () => f.screen.emit('display-metrics-changed'),
    () => f.page.emit('before-mouse-event', {}, { type: 'mouseDown' }),
    () => f.page.emit('before-input-event'),
  ]) {
    const token = await grant()
    f.page.once('capturing', stop)
    await assert.rejects(capture(token), /失效/)
    const n = f.calls()
    await assert.rejects(capture(token), /失效/)
    assert.equal(f.calls(), n)
  }
  const token = await grant()
  const record = await capture(token)
  f.scroll()
  await assert.rejects(capture(token), /改变/)
  assert.ok(Object.isFrozen(record))
  assert.equal(record.lowerCovered, false)
  assert.equal(f.calls(), 6)
  win.emit('closed')
  await assert.rejects(capture(token), /失效/)
  assert.equal(f.screen.listenerCount('display-metrics-changed'), 0)
})

test('P4 缩放失配后恢复原比例也不能复用旧授权', async () => {
  const f = fixture()
  const { grant, capture } = await f.openExercise()
  const token = await grant()
  f.page.getZoomFactor = () => 1.25
  await assert.rejects(capture(token), /改变/)
  f.page.getZoomFactor = () => 1
  await assert.rejects(capture(token), /失效/)
  assert.equal(f.calls(), 0)
  assert.equal((await capture(await grant())).upperCovered, true)
})

test('P4 旧帧失效不撤销采集中重新签发的授权', async () => {
  const f = fixture()
  const { grant, capture } = await f.openExercise()
  const old = await grant()
  let fresh
  f.page.once('capturing', () => {
    fresh = grant()
  })
  await assert.rejects(capture(old), /失效/)
  assert.equal((await capture(await fresh)).lowerCovered, false)
  assert.equal(f.calls(), 2)
})

test('P4 重新授权等缩放事件落定，采集中再变化仍丢弃', async () => {
  const f = fixture(1.25)
  const { grant, capture } = await f.openExercise()
  const old = await grant()
  f.page.getZoomFactor = () => 1.25
  await assert.rejects(capture(old), /改变/)
  let frames = 0
  const execute = f.page.executeJavaScript
  f.page.executeJavaScript = async (script) => {
    if (!script.includes('requestAnimationFrame')) return execute(script)
    return new Function('requestAnimationFrame', 'return ' + script)((callback) => {
      if (++frames === 2) f.scroll()
      callback()
    })
  }
  f.page.once('capturing', () => {
    if (frames < 2) f.scroll()
  })
  const token = await grant()
  assert.equal((await capture(token)).upperCovered, true)
  f.page.once('capturing', f.scroll)
  await assert.rejects(capture(token), /改变/)
  await assert.rejects(capture(token), /失效/)
  assert.equal(f.calls(), 2)
})

test('P4 等待绘制时失焦或接管不能签发授权', async () => {
  const f = fixture()
  const { win, grant, capture } = await f.openExercise()
  const execute = f.page.executeJavaScript
  for (const stop of [() => win.emit('blur'), () => f.page.emit('before-input-event')]) {
    f.page.executeJavaScript = async (script) => {
      if (script.includes('requestAnimationFrame')) stop()
      return execute(script)
    }
    await assert.rejects(grant(), /失效/)
  }
  assert.equal(f.calls(), 0)
  f.page.executeJavaScript = execute
  assert.equal((await capture(await grant())).lowerCovered, false)
})
test('W7 原生确认后等待服务授权期间失焦或接管，恢复焦点也不采集', async () => {
  for (const event of ['blur', 'before-input-event']) {
    const f = fixture()
    const { win, grant } = await f.openExercise()
    if (event === 'blur') win.emit(event)
    else f.page.emit(event)
    win.emit('focus')
    await assert.rejects(grant(true), /已变化/)
    assert.equal(f.calls(), 0)
  }
})

test('W9 首次授权等待原生焦点，等待期间撤权后即使聚焦也禁止采集', async () => {
  for (const stop of [false, true]) {
    const f = fixture()
    const { win, grant, capture } = await f.openExercise()
    win.isFocused = () => false
    const pending = grant(true)
    assert.equal(f.calls(), 0)
    if (stop) win.emit('blur')
    win.isFocused = () => true
    if (stop) {
      await assert.rejects(pending, /已变化/)
      assert.equal(f.calls(), 0)
    } else {
      assert.equal((await capture(await pending)).upperCovered, true)
      assert.equal(f.calls(), 1)
    }
  }
})

test('W9 首次焦点始终未到时停止且零采集', async () => {
  const f = fixture()
  const { win, grant } = await f.openExercise()
  win.isFocused = () => false
  await assert.rejects(grant(true), /未获得原生焦点/)
  assert.equal(f.calls(), 0)
})
