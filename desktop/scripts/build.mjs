import { execFileSync } from 'node:child_process'
import { build } from 'esbuild'
import { existsSync } from 'node:fs'
import { mkdir, copyFile, mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { createIcon } from './icon.mjs'
import { buildPresence } from './presence.mjs'

await mkdir('dist',{recursive:true})
if(existsSync('index.html')) await copyFile('index.html','dist/index.html')
// 从独立源码目录或依赖链接构建时，模块标识均按目标内的原始相对路径生成。
const common={bundle:true,preserveSymlinks:true,logLevel:'warning',legalComments:'eof',target:'es2023'}
const steps=[]
if(existsSync('src/renderer/main.tsx')){
  steps.push(build({...common,entryPoints:['src/renderer/main.tsx'],outfile:'dist/renderer.js',platform:'browser',loader:{'.jpg':'file'},assetNames:'[name]',jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'}}))
}
if(existsSync('src/phone/main.tsx')){
  steps.push(build({...common,entryPoints:['src/phone/main.tsx'],outfile:'dist/phone.js',platform:'browser',target:'safari16.4',external:['/ice-lake.jpg'],
    minify:true,jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'}}))
}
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
    // 宿主离线复跑沿用已安装的图标。sips 自行写入系统临时区，不使用本回合的 TMPDIR。
    const icon=join(stage,'e0.icns')
    createIcon('.',stage,icon)
    await copyFile(join(stage,'e0.iconset/icon_512x512.png'),'dist/phone-icon.png')
    const bundle=buildPresence('.','dist',icon)
    execFileSync('/usr/bin/codesign',['--force','--sign','-','--timestamp=none',bundle])
  } finally { await rm(stage,{recursive:true,force:true}) }
}
if(process.platform==='darwin'&&existsSync('runtime/code-build.mjs')){
  const {buildCode}=await import('../runtime/code-build.mjs')
  await buildCode(join(process.cwd(),'dist','code'))
}
