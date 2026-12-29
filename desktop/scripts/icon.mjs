import { execFileSync } from 'node:child_process'
import { copyFileSync } from 'node:fs'
import { join } from 'node:path'

// E₀ 各档尺寸的纤维密度不同。直接取图标集中的原图，避免从最大图缩出模糊的标志。
export function prepareIcons(project, stage, dist) {
  const icon = process.env.E0_REUSE_APP_ICON || join(project, 'src/e0.icns')
  const set = join(stage, 'e0.iconset')
  execFileSync('/usr/bin/iconutil', ['-c', 'iconset', '-o', set, icon])
  copyFileSync(join(set, 'icon_128x128.png'), join(dist, 'icon.png'))
  copyFileSync(join(set, 'icon_512x512.png'), join(dist, 'phone-icon.png'))
  return icon
}
