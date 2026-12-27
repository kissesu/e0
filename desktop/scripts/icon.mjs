import { execFileSync } from 'node:child_process'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

// 标志和渐变直接取自工作区。所有位图都是构建中间文件，不在资源目录留两份标志。
export function createIcon(project, stage, output) {
  const icons = readFileSync(join(project, 'src/renderer/icons.tsx'), 'utf8')
  const page = readFileSync(join(project, 'index.html'), 'utf8')
  const mark = icons.match(/className="logo"[^>]*>([\s\S]*?)<\/svg>/)?.[1]
  const gradient = page.match(/<linearGradient id="e0g"[^>]*>[\s\S]*?<\/linearGradient>/)?.[0]
  if (!mark || !gradient) throw new Error('无法读取工作区标志或渐变')

  const vector = join(stage, 'e0.svg')
  const set = join(stage, 'e0.iconset')
  mkdirSync(set)
  writeFileSync(vector, [
    '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">',
    '<defs>', gradient, '</defs>',
    '<rect x="100" y="100" width="824" height="824" rx="184" fill="#fff" stroke="#e3e9f7" stroke-width="2"/>',
    '<g transform="translate(218 218) scale(14)">', mark, '</g></svg>',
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
