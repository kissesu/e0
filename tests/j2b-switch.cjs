// 真实任务推进后强杀服务，在稳定包与试用包之间切换和回退，核对原卡、凭证与神经网络。
// advance 决定任务推进到哪一步，见 ordinary.cjs。
const assert = require('node:assert/strict')
const { join } = require('node:path')
const fs = require('node:fs')
const { spawnSync } = require('node:child_process')
const { once } = require('node:events')
const { runInNewContext } = require('node:vm')
const { start } = require('./client.cjs')
const { project } = require('./canvas.cjs')
const { digest, installation } = require('./j2b-install.cjs')

function checkCanvas(pkg, view, id, delivery) {
  const rows = runInNewContext(
    fs.readFileSync(join(pkg.app, 'dist/workspace.js'), 'utf8') + ';neuralProjection',
    {
      phase: (t) => t.stage,
      needs: () => false,
      labels: {},
      numberOf: String,
      tasks: new Map(view.tasks.map((t) => [t.id, t])),
    },
  )(view, view.tasks)
  assert.equal(rows.length, 1)
  const [row] = rows
  assert.equal(row.id, id)
  assert.equal(row.delivery, delivery)
  assert.equal(row.done, !!delivery)
  const canvas = project(undefined, join(pkg.app, 'dist/network.js'))
  canvas.render('隔离项目', rows, id, true)
  canvas.locate(380)
  canvas.draw()
  if (!delivery) return assert.equal(canvas.nearest(180, 275)?.task, id)
  const point = canvas.other(180, 275)
  assert.equal(point?.id, row.number)
  assert.equal(point.status, '已交付')
}

async function switched(t, advance) {
  const { stable, trial, recover, activate } = installation(t)
  await advance(
    t,
    recover(),
    async ({ c, project: projectId, record, cmd, receipt: saved, request, body, git, root, mock }) => {
      const { id } = body
      const initial = await c.run('read')
      const { instance } = await c.run('projects', {}, undefined, 'global')
      const [origin] = initial.tasks
      const head = git('rev-parse', 'HEAD').toString().trim()
      if (body.candidate) assert.equal(record.candidate, body.candidate)
      if (record.merged) assert.equal(head, record.merged)
      async function check(client, pkg) {
        assert.equal(client.hello.build, digest(pkg.file))
        assert.equal((await client.run('projects', {}, undefined, 'global')).instance, instance)
        client.choose(projectId)
        const view = await client.run('read')
        assert.equal(view.project, projectId)
        assert.equal(view.tasks.length, 1)
        const [card] = view.tasks
        assert.equal(card.n, origin.n)
        assert.equal(card.stage, record.delivery ? 'done' : 'workspace')
        assert.equal(card.attempt, origin.attempt)
        assert.equal(card.rev, body.rev)
        assert.equal(card.title, '修改文档')
        assert.deepEqual(await client.run('evidence', { id }), [record])
        assert.equal(git('rev-parse', 'HEAD').toString().trim(), head)
        checkCanvas(pkg, view, id, record.delivery)
        t.diagnostic(
          JSON.stringify({
            version: pkg.version,
            epoch: client.hello.epoch,
            id,
            delivery: record.delivery,
            merged: record.merged,
          }),
        )
      }
      await check(c, stable)
      const duplicate = spawnSync(trial.file, [root, '--isolated'], {
        env: trial.env,
        input: '\n',
        encoding: 'utf8',
        timeout: 5000,
      })
      assert.match(duplicate.stderr, /该实例已在使用/)
      const exit = once(c.child, 'exit')
      c.child.kill('SIGKILL')
      assert.equal((await exit)[1], 'SIGKILL')
      let epoch = c.hello.epoch
      async function reload(pkg) {
        const client = await start(t, root, mock, pkg)
        try {
          assert.equal(client.hello.epoch, ++epoch)
          client.choose(projectId)
          const receipt = await client.preview(cmd, body, request)
          assert.deepEqual(receipt, { cached: saved })
          await assert.rejects(client.run(cmd, { ...body, rev: 2 }, request), /同一请求内容已改变/)
          assert.deepEqual(await client.run(cmd, body, request), receipt.cached)
          await check(client, pkg)
        } finally {
          await client.close()
        }
      }
      await activate(reload)
      await reload(recover())
      fs.unlinkSync(join(trial.app, 'runtime/claude.mjs'))
      assert.equal(recover(), stable)
      await reload(recover())
    },
  )
}

module.exports = { checkCanvas, switched }
