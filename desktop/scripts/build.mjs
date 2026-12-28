import { execFileSync } from 'node:child_process'
import { build } from 'esbuild'
import { existsSync } from 'node:fs'
import { mkdir, copyFile } from 'node:fs/promises'

await mkdir('dist',{recursive:true})
if(existsSync('index.html')) await copyFile('index.html','dist/index.html')
// 从独立源码目录或依赖链接构建时，模块标识均按目标内的原始相对路径生成。
const common={bundle:true,preserveSymlinks:true,logLevel:'warning',legalComments:'eof',target:'es2023'}
const steps=[]
if(existsSync('src/renderer/main.tsx')){
  steps.push(build({...common,entryPoints:['src/renderer/main.tsx'],outfile:'dist/renderer.js',platform:'browser',loader:{'.jpg':'file'},assetNames:'[name]',jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'}}))
}
for(const name of ['main','preload','monitor-preload','discussion-preload','research-preload']){
  if(existsSync('src/'+name+'.ts')) steps.push(build({...common,entryPoints:['src/'+name+'.ts'],outfile:'dist/'+name+'.cjs',platform:'node',format:'cjs',external:['electron']}))
}
await Promise.all(steps)
if (process.platform==='darwin' && existsSync('runtime/Presence.swift')) {
  execFileSync('/usr/bin/xcrun',['swiftc','-O','-module-name','E0Presence','runtime/Presence.swift','-o','dist/e0-presence'])
  execFileSync('/usr/bin/codesign',['--force','--sign','-','--timestamp=none','dist/e0-presence'])
}
