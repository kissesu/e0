#!/bin/bash
# 本机开发包。只在构建目录组装，不安装、不发布、不修改 Electron 依赖。
set -euo pipefail
cd "$(dirname "$0")/.."
test "$(uname -s)" = Darwin
pnpm build
cargo build --locked --release
out="$PWD/target/release/e0.app"
tmp="$(mktemp -d "$PWD/target/release/.package-XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
app="$tmp/e0.app"
res="$app/Contents/Resources"
plist="$app/Contents/Info.plist"
ditto node_modules/electron/dist/Electron.app "$app"
rm "$res/default_app.asar" "$res/electron.icns"
mv "$app/Contents/MacOS/Electron" "$app/Contents/MacOS/e0"
node desktop/stage.cjs "$res"
version="$(node -p "require('./package.json').version.split('-')[0]")"
for field in CFBundleName CFBundleDisplayName CFBundleExecutable; do
  plutil -replace "$field" -string e0 "$plist"
done
plutil -replace CFBundleIdentifier -string local.e0.desktop "$plist"
plutil -replace CFBundleIconFile -string e0.icns "$plist"
plutil -replace CFBundleShortVersionString -string "$version" "$plist"
plutil -replace CFBundleVersion -string "$version" "$plist"
mkdir "$tmp/e0.iconset"
for size in 16 32 128 256 512; do
  source=desktop/brand/e0.png
  if [ "$size" -le 32 ]; then source=desktop/brand/mark.png; fi
  for factor in 1 2; do
    pixels=$((size * factor))
    suffix=''
    if [ "$factor" = 2 ]; then suffix='@2x'; fi
    sips -z "$pixels" "$pixels" "$source" --out "$tmp/e0.iconset/icon_${size}x${size}${suffix}.png" >/dev/null
  done
done
iconutil -c icns "$tmp/e0.iconset" -o "$res/e0.icns"
# 仅为副本中的内嵌程序和框架重建本地签名，最后验证整个包。
for part in "$app"/Contents/Frameworks/*.framework "$app"/Contents/Frameworks/*.app; do
  codesign --force --sign - "$part"
done
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
if [ -e "$out" ] || [ -L "$out" ]; then
  if [ -L "$out" ] || [ "$(plutil -extract CFBundleIdentifier raw "$out/Contents/Info.plist")" != local.e0.desktop ]; then
    echo '目标不是本地生成的 e0 应用，保留原文件。' >&2
    exit 1
  fi
  mv "$out" "$tmp/previous.app"
fi
mv "$app" "$out"
echo "已组装本机预览 $out"
