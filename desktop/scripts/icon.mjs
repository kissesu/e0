import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

// 标志和渐变直接取自工作区。所有位图都是构建中间文件，不在资源目录留两份标志。
export function createIcon(project, stage, output) {
  const set = join(stage, 'e0.iconset')
  // 隔离复跑只提供 current.icns，用同一份标志生成主屏幕图标。
  if (process.env.E0_REUSE_APP_ICON) {
    copyFileSync(process.env.E0_REUSE_APP_ICON, output)
    execFileSync('/usr/bin/iconutil', ['-c', 'iconset', '-o', set, output])
    return
  }
  const icons = readFileSync(join(project, 'src/renderer/icons.tsx'), 'utf8')
  const page = readFileSync(join(project, 'index.html'), 'utf8')
  const mark = icons.match(/const brandPath='([^']+)'/)?.[1]
  const gradient = page.match(/<linearGradient id="e0g"[^>]*>[\s\S]*?<\/linearGradient>/)?.[0]
  if (!mark || !gradient) throw new Error('无法读取工作区标志或渐变')

  const vector = join(stage, 'e0.svg')
  mkdirSync(set)
  writeFileSync(vector, [
    '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">',
    '<defs>', gradient, '</defs>',
    '<rect x="100" y="100" width="824" height="824" rx="186" fill="#fff"/>',
    '<path transform="translate(197 197) scale(15)" d="',mark,'" fill="none" stroke="url(#e0g)"',
    ' stroke-width="5.45" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  ].join(''))

  const png = join(stage, 'app.png')
  execFileSync('/usr/bin/sips', ['-s', 'format', 'png', vector, '--out', png])
  for (const size of [16, 32, 128, 256, 512]) {
    for (const scale of [1, 2]) {
      const name = 'icon_' + size + 'x' + size + (scale === 2 ? '@2x' : '') + '.png'
      execFileSync('/usr/bin/sips', ['-Z', String(size * scale), png, '--out', join(set, name)])
    }
  }
  execFileSync('/usr/bin/iconutil', ['-c', 'icns', '-o', output, set])
}
