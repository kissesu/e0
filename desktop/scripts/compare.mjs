// node scripts/compare.mjs <应用截图目录> <对照目录> [W1 W2 ...]
// 左侧为原画板，右侧为应用内容区。只截 1440×900 首屏，不缩放超高画板。
import { existsSync } from 'node:fs'
import { mkdir, readFile, readdir, realpath, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { chromium } from 'playwright-core'

const [input, output, ...selected] = process.argv.slice(2)
if (!input || !output) throw new Error('用法：node scripts/compare.mjs <应用截图目录> <对照目录> [W1 W2 …]')
const source = await readFile(new URL('../../e0-next-design.html', import.meta.url), 'utf8')
const ids = [...source.matchAll(/^S\.([A-Z]\d+)=\{/gm)].map(match => match[1])
const files = new Set(await readdir(input))
const boards = selected.length ? selected : ids.filter(id => files.has(id + '.png'))
if (!boards.length || boards.some(id => !ids.includes(id))) throw new Error('找不到匹配的画板或同名 PNG 文件')
await mkdir(output, { recursive: true, mode: 0o700 })
if (await realpath(input) === await realpath(output)) throw new Error('应用截图与对照图请分目录存放')

const mac = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
const executablePath = process.env.CHROME_PATH || (existsSync(mac) ? mac : undefined)
const width = 1440
const height = 900
const browser = await chromium.launch({ executablePath, headless: true })
try {
  const board = await browser.newPage({
    viewport: { width, height }, deviceScaleFactor: 1, serviceWorkers: 'block',
  })
  // 设计稿已有 shot 入口，只调用 r()，不显示画板浏览器、热区或编号。
  await board.route('**/*', route => {
    const req = route.request()
    if (req.resourceType() === 'document' && req.url().startsWith('https://design.invalid/?shot=')) {
      return route.fulfill({ status: 200, contentType: 'text/html; charset=utf-8', body: source })
    }
    return route.abort()
  })
  const pair = await browser.newPage({ viewport: { width: 2 * width, height }, deviceScaleFactor: 1 })
  await pair.setContent('<style>body{margin:0;display:flex}img{width:1440px;height:900px}</style><img><img>')
  for (const id of boards) {
    const file = id + '.png'
    const app = await readFile(join(input, file))
    await board.goto('https://design.invalid/?shot=' + id)
    const rendered = await board.locator('#shot').getAttribute('data-screen', { timeout: 4000 })
    if (rendered !== id || await board.locator('#vw, .pin').count()) throw new Error(id + ' 未正确渲染原稿')
    await board.evaluate(() => document.fonts.ready.then(() => true))
    const original = await board.screenshot({ animations: 'disabled', scale: 'css' })
    const sizes = await pair.evaluate(async images => {
      return Promise.all(images.map(async (source, index) => {
        const img = document.images[index]
        img.src = 'data:image/png;base64,' + source
        await img.decode()
        return [img.naturalWidth, img.naturalHeight]
      }))
    }, [original.toString('base64'), app.toString('base64')])
    const [w, h] = sizes[1]
    if ((w !== width && w !== 2 * width) || w * height !== h * width) {
      throw new Error(file + ' 应为 1440×900 内容区或对应的 Retina 截图，实收 ' + w + '×' + h)
    }
    const result = await pair.screenshot({ scale: 'css' })
    await writeFile(join(output, file), result, { mode: 0o600 })
    console.log(id + ' 已并排渲染，左侧设计稿，右侧应用截图，2880×900')
  }
} finally {
  await browser.close()
}
