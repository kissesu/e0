// 按锁定依赖构建独立入口，应用不从用户目录解析 SDK 和工具依赖。
require('esbuild').buildSync({
  entryPoints: ['desktop/claude.ts'],
  outfile: 'dist/claude.mjs',
  bundle: true,
  platform: 'node',
  format: 'esm',
  target: 'node24',
  legalComments: 'inline',
  banner: {
    js: "import {createRequire as rotaRequire} from 'node:module';const require=rotaRequire(import.meta.url);",
  },
})
