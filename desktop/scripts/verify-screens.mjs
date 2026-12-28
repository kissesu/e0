// 对照页只使用本地归档。在无网络环境逐屏检查内容、键盘导航、图层和原寸视图。
import assert from 'node:assert/strict'
import {createHash} from 'node:crypto'
import {existsSync} from 'node:fs'
import {readFile,readdir} from 'node:fs/promises'
import {join,resolve} from 'node:path'
import {pathToFileURL} from 'node:url'
import {chromium} from 'playwright-core'

const root=resolve(process.argv[2]??'../evidence/round2')
const manifest=JSON.parse(await readFile(join(root,'screens.json'),'utf8'))
const {screens,width,height}=manifest
assert.equal(screens.length,58)
assert.equal(new Set(screens.map(s=>s.id)).size,58)
// 历史归档保留当时的 D1 实屏，现行产品不再提供规范页。
assert.deepEqual(screens.filter(s=>!s.actual&&s.id!=='D1').map(s=>s.id),['W9','W10'])
const proof=join(root,'presence.json')
if(existsSync(proof)||manifest.presence){
  const checks=JSON.parse(await readFile(proof,'utf8'))
  assert.deepEqual(manifest.presence,checks)
  assert.deepEqual(Object.keys(checks.runs),['W9','W10'])
  assert.match(checks.helperSha256,/^[a-f0-9]{64}$/)
  for(const [id,run] of Object.entries(checks.runs)){
    assert.equal(run.method,id==='W9'?'Touch ID':'Mac 登录密码')
    assert.equal(run.exitCode,0)
    assert.equal(run.cleaned,true)
    assert.deepEqual(run.steps.map(s=>s.generation),id==='W9'?[1,2,3]:[1])
    for(const step of run.steps)assert.equal(step.keyChangeEvents,step.generation)
  }
}
const files=screens.flatMap(s=>[s.design,s.actual,...s.other].filter(Boolean))
const digest=path=>readFile(path).then(bytes=>createHash('sha256').update(bytes).digest('hex'))
for(const item of files){
  assert.match(item.path,/^images\/[AWORD]\d+(?:-(?:design|\d+))?\.webp$/)
  assert.equal(await digest(join(root,item.path)),item.sha256,item.path+' 文件已改变')
  assert.match(item.png,/^[a-f0-9]{64}$/)
}
assert.equal(files.length,(await readdir(join(root,'images'))).length,'图片目录中存在旧文件')
for(const [path,sha] of Object.entries(manifest.design)){
  assert.match(path,/^e0-design(?:\.html|\/[^/]+)$/)
  assert.equal(await digest(resolve(import.meta.dirname,'../..',path)),sha,path+' 设计稿已经更新')
}
const chrome='/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
const browser=await chromium.launch({executablePath:process.env.CHROME_PATH||(existsSync(chrome)?chrome:undefined)})
try{
  const errors=[]
  const page=await browser.newPage({offline:true,viewport:{width:1512,height:982}})
  page.setDefaultTimeout(6000)
  page.on('pageerror',e=>errors.push(e.message))
  page.on('request',r=>{if(!r.url().startsWith('file:'))errors.push('请求了外部地址')})
  const loc=id=>page.locator('#'+id)
  const wait=async id=>{
    await page.waitForFunction(id=>document.querySelector('#number').textContent===id,id)
    await page.evaluate(async([width,height])=>{
      for(const img of document.images){
        if(img.hasAttribute('src')){
          await img.decode()
          if(img.naturalWidth!==width||img.naturalHeight!==height)throw new Error('尺寸错误 '+img.id)
        }
      }
      if(document.documentElement.scrollWidth>innerWidth)throw new Error('页面横向溢出')
    },[width,height])
  }
  await page.goto(pathToFileURL(join(root,'index.html')).href)
  assert.deepEqual(errors,[])
  assert.deepEqual(await loc('manifest').evaluate(el=>JSON.parse(el.textContent)),manifest)
  for(const s of screens){
    await wait(s.id)
    assert.equal(await loc('name').textContent(),s.title)
    assert.equal(await loc('left').getAttribute('src'),s.design.path)
    assert.equal(await loc('absent').isVisible(),!s.actual)
    assert.equal(await loc('right').getAttribute('src'),s.actual?.path??null)
    const check=manifest.presence?.runs[s.id]
    assert.equal(await loc('proofFile').isVisible(),!!check)
    if(check){
      assert.equal(await loc('method').textContent(),check.method+' · 验证通过')
      assert.deepEqual(await page.locator('#steps b').allTextContents(),check.steps.map(s=>s.action))
      assert.equal(await loc('appFile').isVisible(),false)
      assert(await page.locator('button[data-mode=app]').isDisabled())
      await page.locator('button[data-mode=ref]').click()
      assert.equal(await loc('absent').isVisible(),false)
      await page.locator('button[data-mode=both]').click()
      assert.equal(await loc('absent').isVisible(),true)
      if(process.env.E0_REPORT_PREVIEW)await page.screenshot({path:join(process.env.E0_REPORT_PREVIEW,s.id+'.png')})
    }
    for(const [i,extra] of s.other.entries()){
      await loc('extra').selectOption(String(i+1))
      await wait(s.id)
      assert.equal(await loc('right').getAttribute('src'),extra.path)
    }
    if(screens.at(-1)!==s)await loc('next').click()
  }
  await page.keyboard.press('ArrowLeft')
  await wait('R4')
  await page.keyboard.press('/')
  await loc('filter').fill('W24')
  await loc('filter').press('Enter')
  await wait('W24')
  await page.locator('[data-mode=split]').click()
  await loc('value').press('Home')
  assert.equal(await loc('amount').textContent(),'0%')
  const box=await loc('left').boundingBox()
  await page.mouse.click(box.x+box.width*.7,box.y+85)
  assert.equal(await loc('amount').textContent(),'70%')
  await page.locator('button[data-mode=onion]').click()
  assert.equal(await loc('over').evaluate(el=>getComputedStyle(el).opacity),'0.7')
  await loc('zoom').click()
  assert.equal((await loc('left').boundingBox()).width,width)
  await loc('zoom').click()
  await page.locator('button[data-mode=both]').click()
  await loc('filter').fill('')
  await page.locator('#nav a[href="#W1"]').click()
  await wait('W1')
  if(process.env.E0_REPORT_PREVIEW)await page.screenshot({path:join(process.env.E0_REPORT_PREVIEW,'wide.png')})
  await page.setViewportSize({width:375,height:800})
  await wait('W1')
  await loc('drawer').click()
  await page.locator('#nav a[href="#R2"]').click()
  await wait('R2')
  assert.equal(await loc('side').isVisible(),false)
  if(process.env.E0_REPORT_PREVIEW)await page.screenshot({path:join(process.env.E0_REPORT_PREVIEW,'narrow.png'),fullPage:true})
  if(manifest.presence){
    await loc('drawer').click()
    await page.locator('#nav a[href="#W10"]').click()
    await wait('W10')
    assert.equal(await loc('method').textContent(),'Mac 登录密码 · 验证通过')
    assert.match(await loc('checkSource').textContent(),/未实测无指纹传感器/)
    assert.equal(await loc('absent').evaluate(el=>el.scrollWidth<=el.clientWidth),true)
    if(process.env.E0_REPORT_PREVIEW)await page.screenshot({path:join(process.env.E0_REPORT_PREVIEW,'password-narrow.png'),fullPage:true})
  }
  assert.deepEqual(errors,[])
  console.log(screens.length+' 屏、'+files.length+' 张图的摘要与尺寸一致。翻页、搜索、补充画面、滑动、叠图、原寸与窄窗检查通过。')
}finally{
  await browser.close()
}
