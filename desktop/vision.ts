import { BrowserWindow, screen } from 'electron'

// 独立测试页没有预加载、项目数据、控制接口或外部资源。两条线都先于卡片绘制。
const url =
  'data:text/html;charset=utf-8,' +
  encodeURIComponent(`
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>连线巡视演练</title>
<style>
body{margin:0;height:600px;background:#111719}
main{position:absolute;top:32px;width:280px;height:212px}
div{position:absolute;left:4px;width:272px;height:6px;background:#bdee9c}
article{position:absolute;left:20px;top:40px;width:240px;height:120px;background:#2e3a3e}
</style>
<main><div style="top:77px"></div><div style="top:177px"></div><article></article></main>`)

export function inspectLines(bytes: Buffer, width: number, height: number) {
  if (width < 280 || height < 212 || bytes.length !== width * height * 4) throw Error('画面缺失')
  const line = (y: number) => {
    let covered = false
    for (let x = 8; x < 272; x++) {
      const i = 4 * (Math.floor((y * height) / 212) * width + Math.floor((x * width) / 280))
      // macOS NativeImage 位图按 BGRA 排列，允许颜色空间转换误差。
      if (bytes[i + 3] === 255 && bytes[i + 1] > 200 && bytes[i + 2] > 150 && bytes[i] < 195) continue
      if (x < 18 || x > 262) throw Error('连线端点缺失')
      covered = true
    }
    return covered
  }
  return { upperCovered: line(80), lowerCovered: line(180) }
}

export async function openExercise() {
  const win = new BrowserWindow({
    show: false,
    width: 480,
    height: 400,
    useContentSize: true,
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false },
  })
  const page = win.webContents
  page.setWindowOpenHandler(() => ({ action: 'deny' }))
  page.on('will-navigate', (e) => e.preventDefault())
  await win.loadURL(url)
  let previous = ''
  let epoch = 0,
    granted = false,
    busy = false
  const revoke = () => {
    epoch++
    granted = false
  }
  win.on('blur', revoke)
  win.on('hide', revoke)
  win.on('closed', revoke)
  win.on('minimize', revoke)
  win.on('move', revoke)
  win.on('resize', revoke)
  page.on('did-start-navigation', revoke)
  page.on('render-process-gone', revoke)
  page.on('before-input-event', revoke)
  page.on('before-mouse-event', (_, input) => {
    if (input.type === 'mouseDown') revoke()
  })
  page.on('zoom-changed', revoke)
  screen.on('display-metrics-changed', revoke)
  win.once('closed', () => screen.removeListener('display-metrics-changed', revoke))
  await page.executeJavaScript(`window.version=0;
    for(const name of ['scroll','resize','pointerdown','keydown']) addEventListener(name,()=>window.version++,true);
    new MutationObserver(()=>window.version++).observe(document.body,{attributes:true,childList:true,subtree:true});void 0`)
  win.show()
  const check = (token: number) => {
    if (
      !granted ||
      token !== epoch ||
      win.isDestroyed() ||
      !win.isVisible() ||
      !win.isFocused() ||
      page.isDestroyed() ||
      page.getURL() !== url
    )
      throw Error('测试窗口未授权或画面已失效')
  }
  async function geometry(token: number) {
    check(token)
    const rect = await page.executeJavaScript(`(()=>{
      const r=document.querySelector('main').getBoundingClientRect()
      if(r.x<0||r.y<0||r.right>innerWidth||r.bottom>innerHeight||r.width!==280||r.height!==212) return null
      return [r.x,r.y,window.version,devicePixelRatio]
    })()`)
    check(token)
    if (!rect) throw Error('样例区域不可见')
    const zoom = page.getZoomFactor(),
      display = screen.getDisplayMatching(win.getBounds())
    const area = {
      x: Math.round(rect[0] * zoom),
      y: Math.round(rect[1] * zoom),
      width: Math.round(280 * zoom),
      height: Math.round(212 * zoom),
    }
    return {
      area,
      stamp: JSON.stringify([rect, zoom, display.id, display.scaleFactor, win.getBounds()]),
    }
  }
  return {
    win,
    revoke,
    async grant(firstOnly = false) {
      if (firstOnly) {
        // show 返回时系统可能还未交付首次焦点。只等待，不抢焦点或重置撤权记录。
        for (let i = 0; ; i++) {
          if (epoch !== 0 || win.isDestroyed()) throw Error('测试窗口已变化，请重新发起')
          if (win.isVisible() && win.isFocused()) break
          if (i >= 80) throw Error('测试窗口未获得原生焦点')
          await new Promise((resolve) => setTimeout(resolve, 25))
        }
      }
      revoke()
      previous = ''
      granted = true
      const token = epoch
      try {
        check(token)
        // 缩放后视口尺寸可能先于 resize、scroll 事件更新。等一帧绘制完成再记录授权基准。
        await page.executeJavaScript(`new Promise((resolve,reject)=>{
          const timer=setTimeout(()=>reject(Error('等待画面稳定超时')),2000)
          requestAnimationFrame(()=>requestAnimationFrame(()=>{
            clearTimeout(timer)
            resolve()
          }))
        })`)
        const { stamp } = await geometry(token)
        check(token)
        previous = stamp
      } catch (e) {
        if (token === epoch) revoke()
        throw e
      }
      return epoch
    },
    async capture(token: number) {
      if (busy) throw Error('采集中')
      busy = true
      try {
        const { area, stamp } = await geometry(token)
        check(token)
        if (previous !== stamp) throw Error('画面已改变，请重新授权')
        const time = Date.now()
        const frame = await page.capturePage(area)
        if ((await geometry(token)).stamp !== stamp) throw Error('画面已改变')
        check(token)
        if (frame.isEmpty()) throw Error('画面缺失')
        const scale = Math.max(...frame.getScaleFactors())
        const { width, height } = frame.getSize(scale)
        const result = inspectLines(frame.toBitmap({ scaleFactor: scale }), width, height)
        // 回放只返回冻结的观察记录，不暴露执行动作。
        return Object.freeze({ window: win.id, time, stamp, ...result })
      } catch (e) {
        // 即使画面恢复原尺寸，也不能复用失配的授权或影响并发的新授权。
        if (token === epoch) revoke()
        throw e
      } finally {
        busy = false
      }
    },
  }
}
