const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const vm = require('node:vm')
const { meshMatches, meshCurve, meshSeed } = vm.runInNewContext(
  fs.readFileSync('dist/mesh.js', 'utf8') + '\n;({meshMatches,meshCurve,meshSeed})',
  {
    Path2D: class {
      moveTo() {}
      segments = []
      bezierCurveTo(...args) {
        this.segments.push(args)
      }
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
test('跨度变化时保持一条连续曲线，主线和细丝在两端收束', () => {
  const a = { x: 20, y: 175 }
  for (const b of [
    { x: 380, y: 225 },
    { x: 890, y: 70 },
    { x: 130, y: 175 },
    { x: 48, y: 555 },
  ]) {
    const arc = meshCurve(a, b, meshSeed('任务甲'))
    assert.equal(arc.fibers.length, b.x - a.x > 90 ? 2 : 0)
    for (const path of [arc.path, ...arc.fibers]) {
      assert.equal(path.segments.length, 1)
      const [x1, , x2, , x, y] = path.segments[0]
      assert.ok(a.x < x1 && x1 < x2 && x2 < b.x)
      assert.deepEqual([x, y], [b.x, b.y])
    }
    assert.equal(arc.at(0).x, a.x)
    assert.equal(arc.at(arc.length).y, b.y)
    for (let i = 0; i < arc.length - 5; i += 5) {
      const r = arc.at(i),
        s = arc.at(i + 5)
      assert.ok(Math.abs(Math.hypot(s.x - r.x, s.y - r.y) - 5) < 0.25)
    }
  }
})
test('同一关系重绘保持形态，滚动跨过水平线不反向跳变', () => {
  const id = '会话:任务:动态',
    seed = meshSeed(id)
  assert.equal(seed, meshSeed(id))
  assert.notEqual(seed, meshSeed(id + '2'))
  const arc = (y) => meshCurve({ x: 20, y: 100 }, { x: 300, y }, seed).path.segments[0]
  const before = arc(99),
    after = arc(101)
  assert.deepEqual(before, arc(99))
  assert.ok(before.every((x, i) => Math.abs(x - after[i]) <= 2.001))
})
