const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const vm = require('node:vm')
const { meshMatches, meshCurve, meshGap } = vm.runInNewContext(
  fs.readFileSync('dist/mesh.js', 'utf8') + '\n;({meshMatches,meshCurve,meshGap})',
  {
    Path2D: class {
      moveTo() {}
      bezierCurveTo() {}
    },
  },
)
test('按回合关联对应会话，切换执行器后不继承旧会话动态', () => {
  const card = { id: 't', tasks: ['t'] },
    old = { id: 'a', source: 'a', tasks: ['t'] },
    session = { id: 'b', source: 'b', tasks: ['t', 't2'] }
  const events = [
    { ...old, id: 'e1' },
    { ...session, id: 'e2' },
    { id: 'e3', tasks: ['t'] },
  ]
  const wires = [
    { from: old, to: card },
    { from: session, to: card },
    ...events.map((to) => ({ from: card, to })),
  ].map((w) => ({ ...w, task: 't' }))
  const links = (n) => wires.flatMap((w, i) => (meshMatches(w, n) ? [i] : []))
  assert.deepEqual(links(session), [1, 3])
  assert.deepEqual(links(events[0]), [0, 2])
  assert.deepEqual(links(events[2]), [4])
  assert.deepEqual(links(card), [0, 1, 2, 3, 4])
  assert.deepEqual(links({ id: 't2', tasks: ['t2'] }), [])
})
test('路径借用卡片空隙，无间隙时保持自然曲线，光点按弧长走到端点', () => {
  const a = { x: 20, y: 175 },
    b = { x: 380, y: 225 },
    area = { top: 0, bottom: 400 }
  const tile = { left: 70, right: 330, width: 260, top: 0, bottom: 190 }
  const gap = meshGap(a, b, [tile, { ...tile, top: 210, bottom: 400 }], area, 0)
  assert.ok(gap > 190 && gap < 210)
  assert.equal(meshGap(a, b, [{ ...tile, bottom: 400 }], area, 0), undefined)
  for (const via of [gap, undefined]) {
    const arc = meshCurve(a, b, -32, via)
    assert.equal(arc.at(0).x, a.x)
    assert.equal(arc.at(arc.length).y, b.y)
    const p = arc.at(arc.length / 2)
    if (via) assert.ok(Math.abs(p.y - via) < 1)
    for (let i = 0; i < arc.length - 5; i += 5) {
      const r = arc.at(i),
        s = arc.at(i + 5)
      assert.ok(Math.abs(Math.hypot(s.x - r.x, s.y - r.y) - 5) < 0.25)
    }
  }
})
