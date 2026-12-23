// 真实交付一张卡后强杀服务，在稳定包与试用包之间切换和回退，核对原卡、凭证与神经网络。
// deliver 决定交付哪种任务，见 ordinary.cjs。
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
  assert.equal(row.done, true)
  const canvas = project(undefined, join(pkg.app, 'dist/network.js'))
  canvas.render('隔离项目', rows, id, true)
  canvas.locate(380)
  canvas.draw()
  const point = canvas.other(180, 275)
  assert.equal(point?.id, row.number)
  assert.equal(point.status, '已交付')
}

async function switched(t, deliver) {
  const { stable, trial, recover, activate } = installation(t)
  await deliver(
    t,
    recover(),
    async ({ c, project: projectId, delivered, approval, request, body, git, root, mock }) => {
      const { id } = body
      const initial = await c.run('read')
      const { instance } = await c.run('projects', {}, undefined, 'global')
      assert.equal(delivered.effect, '生效版本效果待验证')
      assert.equal(delivered.candidate, body.candidate)
      assert.equal(delivered.attempt, body.attempt)
      async function check(client, pkg) {
        assert.equal(client.hello.build, digest(pkg.file))
        assert.equal((await client.run('projects', {}, undefined, 'global')).instance, instance)
        client.choose(projectId)
        const view = await client.run('read')
        assert.equal(view.project, projectId)
        assert.equal(view.tasks.length, 1)
        const [card] = view.tasks
        assert.equal(card.n, initial.tasks[0].n)
        assert.equal(card.stage, 'done')
        assert.equal(card.rev, body.rev)
        assert.equal(card.title, '修改文档')
        assert.deepEqual(await client.run('evidence', { id }), [delivered])
        assert.equal(git('rev-parse', 'HEAD').toString().trim(), delivered.merged)
        checkCanvas(pkg, view, id, delivered.delivery)
        t.diagnostic(
          JSON.stringify({
            version: pkg.version,
            epoch: client.hello.epoch,
            id,
            delivery: delivered.delivery,
            merged: delivered.merged,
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
          const receipt = await client.preview('approve', body, request)
          assert.deepEqual(receipt, { cached: approval })
          await assert.rejects(
            client.run('approve', { ...body, candidate: 'other' }, request),
            /同一请求内容已改变/,
          )
          assert.deepEqual(await client.run('approve', body, request), receipt.cached)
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
