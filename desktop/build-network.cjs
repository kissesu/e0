// 只在构建期读原稿。完整源文件和示例数据不进入安装包。
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const load = (name) => fs.readFileSync(path.join(__dirname, name), 'utf8')
function checked(file, hash) {
  const source = load('neural/' + file)
  if (createHash('sha256').update(source).digest('hex') !== hash)
    throw new Error('神经网络原稿发生变化，需核对提取范围后再更新摘要 ' + file)
  const lines = source.split('\n')
  return (start, end = start) => lines.slice(start - 1, end).join('\n')
}
const net = checked('network.html', '76a867bc215d7b075a77f668649c9282ebd1132865cc94fd0ef9a8c4b830df29')
const bridge = checked('bridge.js', '9795ca6c9f226c85b66be4e862f460ee9375e07a81c4beb04bfd32205041fb8a')
const skin = checked('skin.css', 'cfda4707b1a54377f1e6f565bbcb27d42546c05aa91c138f752d8dfc768a6d62')
const parts = {
  scene: [net(442), net(457), net(465, 478), net(501, 536)],
  // 不调用原稿第 537 行的样例初始化。在收到项目视图后才运行 compile。
  draw: [
    net(538, 850),
    net(990, 1023),
    // 原稿在平移前裁剪。保留投影，改在桥接层的屏幕坐标上裁剪。
    net(1320, 1334),
    'if (!visibleOuter(t, X, Y, d)) continue',
    net(1336, 1372),
  ],
  anchors: [net(479), 'if(j>=lanes.length) break', net(480, 485)],
  growth: [net(486, 500)],
  // 宿主保留浮动工具区域，用文本节点显示用户数据，禁止拼接 innerHTML。
  labels: [
    net(881, 883),
    'const rects=[[0,0,W,82],[0,H-60,W,H]]',
    net(885, 915),
    'fillTag(el,n,action)',
    net(917, 961),
  ],
  captions: [bridge(10, 13), bridge(48, 50), bridge(59, 162)],
  density: [bridge(166, 167)],
  interactions: [
    // 沿用原稿外围命中和提示定位。编号与状态来自当前项目，不能使用演示前缀。
    net(1373, 1377),
    '  const row=byNumber.get(n.id)',
    '  if(!row){hint.hidden=true;return}',
    "  hint.textContent=row.code+' · '+row.status+'　'+(row.meter?row.more:row.title)",
    net(1379, 1383),
    net(1097, 1115),
    bridge(304),
    bridge(306, 313),
    bridge(339, 368),
  ],
}
let code = load('network.js')
for (const [name, blocks] of Object.entries(parts)) {
  const marker = '/* @original ' + name + ' */'
  if (code.split(marker).length !== 2) throw Error('原稿接入点缺失或重复 ' + name)
  code = code.replace(marker, () => blocks.join('\n'))
}
if (code.includes('innerHTML') || code.includes('@original')) throw Error('原稿接入检查失败')
const css = [
  net(25, 28),
  net(72, 85),
  net(128, 130),
  net(199, 204),
  net(251, 252),
  net(296, 300),
  net(303).replace('#view', '#neuralViewport'),
  skin(1, 200).slice(skin(1, 200).indexOf('#labels .quiet')),
]
  .join('\n')
  .replaceAll('body.atlas ', '')
  .replaceAll('#badges', '#neuralBadges')
  .replaceAll('#labels', '#neuralLabels')
  .replaceAll('#pointers', '#neuralLines')
const out = (file, text) => fs.writeFileSync(path.join(__dirname, '../dist', file), text)
out('network.js', code)
out('network.css', css + '\n' + load('network.css'))
