import { execFileSync } from 'node:child_process'
import { build } from 'esbuild'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { mkdir, copyFile, mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { prepareIcons } from './icon.mjs'
import { buildPresence } from './presence.mjs'

await mkdir('dist',{recursive:true})
if(existsSync('index.html')) await copyFile('index.html','dist/index.html')
// 从独立源码目录或依赖链接构建时，模块标识均按目标内的原始相对路径生成。
const common={bundle:true,preserveSymlinks:true,logLevel:'warning',legalComments:'eof',target:'es2023'}
const steps=[]
if(existsSync('src/renderer/main.tsx')){
  steps.push(build({...common,entryPoints:['src/renderer/main.tsx'],outfile:'dist/renderer.js',platform:'browser',loader:{'.jpg':'file'},assetNames:'[name]',jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'}}))
}
async function buildPhone(){
  const outdir='dist/phone'
  await rm(outdir,{recursive:true,force:true})
  await mkdir(outdir)
  const {metafile}=await build({...common,entryPoints:['src/phone/main.tsx'],outdir,format:'esm',splitting:true,metafile:true,
    entryNames:'phone-[hash]',chunkNames:'part-[hash]',platform:'browser',target:'safari16.4',
    minify:true,jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'}})
  const outputs=Object.entries(metafile.outputs)
  const [script,entry]=outputs.find(([,v])=>v.entryPoint==='src/phone/main.tsx')
  const files=outputs.map(([file])=>basename(file))
  function asset(name,ext,bytes){
    const file=name+'-'+createHash('sha256').update(bytes).digest('hex').slice(0,16)+'.'+ext
    writeFileSync(join(outdir,file),bytes)
    files.push(file)
    return file
  }
  const dir=await mkdtemp(join(tmpdir(),'e0-phone-assets-'))
  try{
    const iconset=join(dir,'e0.iconset')
    execFileSync('/usr/bin/iconutil',['-c','iconset','-o',iconset,process.env.E0_REUSE_APP_ICON||'src/e0.icns'])
    const small=join(dir,'small.png'),lake=join(dir,'lake.jpg')
    execFileSync('/usr/bin/sips',['-Z','180',join(iconset,'icon_256x256.png'),'--out',small])
    execFileSync('/usr/bin/sips',['-c','992','640','-s','format','jpeg','-s','formatOptions','65','src/renderer/ice-lake.jpg','--out',lake])
    const icon=asset('icon','png',readFileSync(small))
    const big=asset('home','png',readFileSync(join(iconset,'icon_512x512.png')))
    const background=asset('lake','jpg',readFileSync(lake))
    const manifest=asset('manifest','webmanifest',JSON.stringify({name:'e0',short_name:'e0',start_url:'/',scope:'/',display:'standalone',
      theme_color:'#edf3fa',background_color:'#edf3fa',icons:[{src:'/'+big,sizes:'512x512',type:'image/png'}]}))
    const worker=asset('sw','js',readFileSync('src/phone/sw.js'))
    const preload=entry.imports.filter(i=>i.kind==='import-statement').map(i=>basename(i.path))
    writeFileSync('dist/phone-assets.json',JSON.stringify({preload,script:basename(script),style:basename(entry.cssBundle),icon,background,manifest,worker,files}))
  }finally{await rm(dir,{recursive:true,force:true})}
}
if(existsSync('src/phone/main.tsx'))steps.push(buildPhone())
for(const name of ['main','preload','monitor-preload','research-preload']){
  if(existsSync('src/'+name+'.ts')) steps.push(build({...common,entryPoints:['src/'+name+'.ts'],outfile:'dist/'+name+'.cjs',platform:'node',format:'cjs',external:['electron']}))
}
await Promise.all(steps)
if(process.platform==='darwin' && existsSync('src/main.ts')){
  const source=fileURLToPath(new URL('../runtime/Permissions.m',import.meta.url))
  const bridge='dist/permissions.node'
  execFileSync('/usr/bin/xcrun',['clang','-mmacosx-version-min=13.0','-Os','-fobjc-arc',
    '-bundle','-undefined','dynamic_lookup','-I',join(dirname(process.execPath),'../include/node'),
    '-framework','AppKit','-framework','UserNotifications',source,'-o',bridge],{stdio:'inherit'})
  execFileSync('/usr/bin/codesign',['--force','--sign','-','--timestamp=none',bridge])
}
if (process.platform==='darwin' && existsSync('runtime/Presence.swift')) {
  const stage=await mkdtemp(join(tmpdir(),'e0-icon-'))
  try {
    const icon=prepareIcons('.',stage,'dist')
    const bundle=buildPresence('.','dist',icon)
    execFileSync('/usr/bin/codesign',['--force','--sign','-','--timestamp=none',bundle])
  } finally { await rm(stage,{recursive:true,force:true}) }
}
if(process.platform==='darwin'&&existsSync('runtime/code-build.mjs')){
  const {buildCode}=await import('../runtime/code-build.mjs')
  await buildCode(join(process.cwd(),'dist','code'))
}
