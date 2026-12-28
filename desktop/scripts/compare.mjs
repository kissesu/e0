// node scripts/compare.mjs <隔离截图目录> <对照目录> [W1 W2 …]
// 只读取应用截图。设计页在独立的离线浏览器加载，应用不导入画板脚本。
import { strict as assert } from 'node:assert'
import { createHash } from 'node:crypto'
import { existsSync } from 'node:fs'
import { mkdir,readFile,readdir,realpath,writeFile } from 'node:fs/promises'
import { join,resolve,dirname } from 'node:path'
import { pathToFileURL } from 'node:url'
import { chromium } from 'playwright-core'
import { notes,extras } from './screen-notes.mjs'

const [input,output,...selected]=process.argv.slice(2)
if(!input||!output)throw new Error('请传入隔离截图目录、对照目录和可选的画面编号')
const root=resolve(import.meta.dirname,'../..')
const entry=join(root,'e0-design.html')
const assets=join(root,'e0-design')
const catalog=await readFile(join(assets,'shots.js'),'utf8')
const shots=[...catalog.matchAll(/\{id:'([AWORD]\d+)',win:'[^']+',[^\n]*?\bt:'([^']+)'/g)].map(m=>({id:m[1],title:m[2]}))
assert.equal(shots.length,58,'设计清单已变动，请重新核对编号')
for(const id of selected)assert(shots.some(s=>s.id===id),'无法识别画面编号 '+id)
const boards=shots.filter(s=>!selected.length||selected.includes(s.id))
const source=(id,folder)=>join(input,folder??(id.startsWith('O')?'mon-actual':id.startsWith('R')?'research-actual':'actual'),id+'.png')
const groups={A:'首次使用',W:'工作区',O:'观测区',R:'研究区',D:'设计规范'}
const special={
  ...Object.fromEntries(['W1','W27','W28','W11','W2'].map(id=>[id,'teams-actual'])),
  ...Object.fromEntries(['O2','O3','O8','O9','O12'].map(id=>[id,'history-actual'])),
  ...Object.fromEntries(['W24','O6','O13','O16'].map(id=>[id,'handoff-actual'])),
}
const width=1600,height=1000
const sha=b=>createHash('sha256').update(b).digest('hex')
const reads=new Map()
async function measure(file,id){
  const dir=dirname(file)
  if(!reads.has(dir)){
    const files=(await readdir(dir)).filter(name=>/^observations-[\w-]+\.json$/.test(name))
    const stats={}
    for(const path of files)Object.assign(stats,JSON.parse(await readFile(join(dir,path),'utf8')))
    reads.set(dir,stats)
  }
  const shot=reads.get(dir)[id]
  assert(shot,id+' 缺少几何测量')
  assert.deepEqual(shot.size,[width,height],id+' 尺寸不符')
  assert(!shot.overlap?.length,id+' 有交叠的群卡')
  return Object.fromEntries(shot.widgets.map(([k,...rect])=>[k.split(' ')[0],...rect]).filter(w=>['frame','stage','card','talk','sheet','sbox','rw','cmd','state','tr','brand','panel','palette','wpop'].includes(w[0])).map(w=>[w[0],w.slice(1)]))
}
const manifest={width,height,groups,design:{'e0-design.html':sha(await readFile(entry))},screens:[]}
// 本人在场的核对记录只属于对应的验收目录，不能根据设计稿或取景结果推断。
const presence=join(output,'presence.json')
if(existsSync(presence))manifest.presence=JSON.parse(await readFile(presence,'utf8'))
for(const name of (await readdir(assets)).sort()){
  if(name!=='设计说明.md'&&!/\.(?:css|js|jpg|png|svg)$/.test(name))continue
  manifest.design['e0-design/'+name]=sha(await readFile(join(assets,name)))
}
await mkdir(output,{recursive:true,mode:0o700})
assert.notEqual(await realpath(input),await realpath(output),'应用截图与对照图请分目录存放')
const dir=join(output,'images')
await mkdir(dir,{recursive:true,mode:0o700})
const mac='/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
const browser=await chromium.launch({executablePath:process.env.CHROME_PATH||(existsSync(mac)?mac:undefined)})
try{
  const context=await browser.newContext({viewport:{width,height},deviceScaleFactor:1,offline:true,reducedMotion:'reduce',serviceWorkers:'block'})
  const page=await context.newPage()
  const encode=await context.newPage()
  const errors=[]
  page.on('pageerror',e=>errors.push(e.message))
  // 本地报告保留原尺寸。原始 PNG 和归档 WebP 分别记录摘要。
  async function save(file,png){
    const data=await encode.evaluate(async base64=>{
      const img=new Image()
      img.src='data:image/png;base64,'+base64
      await img.decode()
      const canvas=document.createElement('canvas')
      canvas.width=img.naturalWidth
      canvas.height=img.naturalHeight
      canvas.getContext('2d').drawImage(img,0,0)
      return {url:canvas.toDataURL('image/webp',.97),width:canvas.width,height:canvas.height}
    },png.toString('base64'))
    assert.equal(data.width,width,file+' 宽度不符')
    assert.equal(data.height,height,file+' 高度不符')
    assert(data.url.startsWith('data:image/webp;base64,'))
    const bytes=Buffer.from(data.url.split(',')[1],'base64')
    await writeFile(join(dir,file+'.webp'),bytes,{mode:0o600})
    return {path:'images/'+file+'.webp',sha256:sha(bytes),png:sha(png)}
  }
  for(const {id,title} of boards){
    const system=id==='W9'||id==='W10'
    const file=system||id==='D1'?undefined:source(id,special[id])
    if(file&&!existsSync(file))throw new Error(id+' 缺少应用截图')
    await page.goto(pathToFileURL(entry).href+'?shot='+id)
    await page.locator('body#shot[data-ready="1"][data-screen="'+id+'"]').waitFor({state:'attached',timeout:8000})
    await page.evaluate(()=>document.fonts.ready.then(()=>true))
    assert.deepEqual(errors,[],id+' 画板渲染报错')
    const geometry=await page.evaluate(()=>Object.fromEntries(
      [...document.querySelectorAll('#frame,#stage,#card,#talk,#sheet,.sbox,.rw,#cmd,#state,#tr,#brand,#panel,#palette,#wpop')]
        .map(el=>[el.id||el.className.split(' ')[0],['x','y','width','height'].map(k=>Math.round(el.getBoundingClientRect()[k]))])))
    const design=await save(id+'-design',await page.screenshot({animations:'disabled',scale:'css'}))
    const actual=file?await save(id,await readFile(file)):null
    const other=[]
    for(const [key,caption,folder] of extras[id]??[]){
      const path=source(key,folder)
      assert(existsSync(path),id+' 缺少补充画面 '+key)
      await measure(path,key)
      other.push({caption,...await save(id+'-'+(other.length+1),await readFile(path))})
    }
    assert(notes[id],id+' 缺少核对说明')
    const boxes=file?await measure(file,id):{}
    const frames=Object.keys(geometry).filter(k=>boxes[k]&&boxes[k][2]&&geometry[k][2]).map(k=>({name:k,design:geometry[k],actual:boxes[k]}))
    manifest.screens.push({id,title,design,actual,frames,other,note:notes[id]})
    console.log(id,actual?'已核对取景尺寸':system?'由 macOS 绘制，未采集系统面板':'仅保留设计稿')
  }
}finally{
  await browser.close()
}
const html=await readFile(join(import.meta.dirname,'screen-report.html'),'utf8')
await writeFile(join(output,'screens.json'),JSON.stringify(manifest,null,2)+'\n',{mode:0o600})
await writeFile(join(output,'index.html'),html.replace('/*画面数据*/',()=>JSON.stringify(manifest).replaceAll('<','\\u003c')),{mode:0o600})
