import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

// 系统验证窗口按辅助程序所在的包显示应用名、图标和语言。裸可执行文件只能显示文件名、通用图标和系统默认语言。
export const presenceBundle = 'e0-presence.app'
export const presenceProgram = presenceBundle + '/Contents/MacOS/e0-presence'

export function buildPresence(project, directory, icon) {
  const bundle = join(directory, presenceBundle)
  rmSync(bundle, { recursive: true, force: true })
  const contents = join(bundle, 'Contents')
  mkdirSync(join(contents, 'MacOS'), { recursive: true })
  mkdirSync(join(contents, 'Resources/zh-Hans.lproj'), { recursive: true })
  writeFileSync(join(contents, 'Info.plist'), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>local.e0.next.presence</string>
<key>CFBundleName</key><string>e0 Next</string>
<key>CFBundleDisplayName</key><string>e0 Next</string>
<key>CFBundleExecutable</key><string>e0-presence</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleDevelopmentRegion</key><string>zh-Hans</string>
<key>CFBundleLocalizations</key><array><string>zh-Hans</string></array>
<key>CFBundleIconFile</key><string>e0.icns</string>
<key>LSUIElement</key><true/>
</dict></plist>
`)
  writeFileSync(join(contents, 'Resources/zh-Hans.lproj/InfoPlist.strings'), '"CFBundleDisplayName" = "e0 Next";\n"CFBundleName" = "e0 Next";\n')
  if (icon) copyFileSync(icon, join(contents, 'Resources/e0.icns'))
  execFileSync('/usr/bin/xcrun', ['swiftc', '-O', '-module-name', 'E0Presence',
    join(project, 'runtime/Presence.swift'), '-o', join(contents, 'MacOS/e0-presence')], { stdio: 'inherit' })
  return bundle
}
