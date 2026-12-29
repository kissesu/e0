import { build } from 'esbuild'
import { execFileSync } from 'node:child_process'
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

export async function buildCode(dir){
  const cwd=fileURLToPath(new URL('.',import.meta.url))
  await mkdir(dir,{recursive:true})
  // SDK 根入口静态导入三个 Workers 基类，本地只用纯 JS 导出。禁止启动云端执行器。
  await build({absWorkingDir:cwd,entryPoints:['codemode.cjs'],outfile:join(dir,'codemode.cjs'),
    preserveSymlinks:true,platform:'node',target:'node22',bundle:true,format:'cjs',minify:true,legalComments:'eof',
    plugins:[{name:'仅本机',setup(b){
      b.onResolve({filter:/^cloudflare:workers$/},()=>({path:'workers',namespace:'local'}))
      b.onLoad({filter:/.*/,namespace:'local'},()=>({contents:
        'class Disabled { constructor(){throw Error("本机不提供 Workers")} } export {Disabled as WorkerEntrypoint,Disabled as DurableObject,Disabled as RpcTarget}'}))
    }}]})
  const lib=join(dir,'seatbelt.node')
  execFileSync('/usr/bin/cc',['-bundle','-Wno-deprecated-declarations',join(cwd,'seatbelt.c'),'-o',lib])
  execFileSync('/usr/bin/codesign',['-f','-s','-','--timestamp=none',lib],{stdio:'pipe'})
}
