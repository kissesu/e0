// 只构建 SDK 桥。Claude Code 由用户本机提供，不分发二进制或 Node 运行时。
import { build } from 'esbuild'
import { isBuiltin } from 'node:module'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { isAbsolute, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const dir = process.argv[2]
if (!dir || !isAbsolute(dir)) throw new Error('请提供桥接程序的绝对输出目录')
const root = fileURLToPath(new URL('..', import.meta.url))
const pkg = join(root,'node_modules/@anthropic-ai/claude-agent-sdk')
const sdk = JSON.parse(await readFile(join(pkg,'package.json'),'utf8'))
const app = JSON.parse(await readFile(join(root,'package.json'),'utf8'))
if(sdk.version !== app.dependencies[sdk.name]) throw new Error('Claude SDK 与锁定版本不符')
const file = join(dir,'claude.mjs')
const result = await build({
  absWorkingDir:root,entryPoints:['runtime/claude.mjs'],outfile:file,write:false,
  platform:'node',target:'node22',format:'esm',bundle:true,minify:true,
  legalComments:'eof',metafile:true,
  banner:{js:"import {createRequire as e0Require} from 'node:module';const require=e0Require(import.meta.url);"}
})
const other = Object.values(result.metafile.outputs).flatMap(o=>o.imports).filter(i=>!isBuiltin(i.path))
if (other.length || result.outputFiles.length!==1) throw new Error('桥接程序含有未打包的依赖')
await mkdir(dir,{recursive:true})
await (await import('../runtime/code-build.mjs')).buildCode(dir)
await writeFile(file,result.outputFiles[0].contents)
const notices = await Promise.all([join(pkg,'LICENSE.md'),join(root,'node_modules/zod/LICENSE'),...['@cloudflare/codemode','quickjs-emscripten-core','@jitl/quickjs-singlefile-cjs-release-sync','acorn'].map(p=>join(root,'node_modules',p,'LICENSE'))].map(f=>readFile(f,'utf8')))
await writeFile(join(dir,'LICENSES'),notices.join('\n'))
console.log('已构建 Claude 桥接程序，SDK',sdk.version)
