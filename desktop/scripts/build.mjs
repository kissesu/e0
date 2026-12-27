import { build } from 'esbuild'
import { existsSync } from 'node:fs'
import { mkdir, copyFile } from 'node:fs/promises'

await mkdir('dist',{recursive:true})
if(existsSync('index.html')) await copyFile('index.html','dist/index.html')
const common={bundle:true,logLevel:'warning',legalComments:'eof',target:'es2023'}
const steps=[]
if(existsSync('src/renderer/main.tsx')){
  steps.push(build({...common,entryPoints:['src/renderer/main.tsx'],outfile:'dist/renderer.js',platform:'browser',jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'}}))
}
for(const name of ['main','preload','monitor-preload','discussion-preload']){
  if(existsSync('src/'+name+'.ts')) steps.push(build({...common,entryPoints:['src/'+name+'.ts'],outfile:'dist/'+name+'.cjs',platform:'node',format:'cjs',external:['electron']}))
}
await Promise.all(steps)
