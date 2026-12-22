const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { randomUUID } = require('node:crypto')
const { temp, start } = require('./client.cjs')
const { fixture } = require('./provider.cjs')

async function setup(t, personal = false) {
  const root = temp(),
    tools = temp()
  t.after(() => {
    for (const dir of [root, tools]) fs.rmSync(dir, { recursive: true, force: true })
  })
  fixture(tools, 'claude')
  const runtime = {
    file: path.join(process.env.CARGO_TARGET_DIR || 'target', 'debug', 'rotad'),
    env: {
      TMPDIR: require('node:os').tmpdir(),
      HOME: root,
      ...(personal ? { ROTA_TEST_CLAUDE_NATIVE: '1' } : { ROTA_TEST_CLAUDE_SUBSCRIPTION: '1' }),
      ANTHROPIC_AUTH_TOKEN: 'synthetic',
    },
  }
  const c = await start(t, root, tools, runtime)
  const p = await c.project()
  const { id } = await c.run('create', { title: '订阅核验' })
  function proof(changes = {}) {
    fs.writeFileSync(
      path.join(root, 'claude-fixture.json'),
      JSON.stringify({
        account: {
          email: 'mock@invalid',
          organization: 'offline',
          subscriptionType: 'max',
          apiProvider: 'firstParty',
          tokenSource: 'claude.ai',
        },
        provider: 'claude',
        model: 'fixture',
        sdk: true,
        remaining: 1,
        extraUsage: false,
        paidFallback: false,
        extraCostCeiling: 0,
        issued: Date.now(),
        expires: Date.now() + 60000,
        ...changes,
      }),
    )
  }
  const body = { id, provider: 'claude', model: 'fixture', question: '合成输入', rev: 1 }
  return { c, p, body, root, tools, runtime, proof }
}

test('Claude 订阅缺报不回退环境密钥', async (t) => {
  const { c, body, root } = await setup(t)
  const v = await c.run('accounts', { ticket: randomUUID() })
  assert.match(v.claudeCheck, /缺报/)
  const round = await c.run('ask', body)
  await c.until((s) => s.feed.some((x) => x.text.includes('费用缺报')))
  assert.equal(fs.existsSync(path.join(root, 'session-' + round.id)), false)
})

test('Claude 订阅在初始化后核对本人身份，恢复后只交接一次', async (t) => {
  const { c, p, body, proof, root, tools, runtime } = await setup(t)
  const sent = () =>
    fs
      .readdirSync(root)
      .filter((name) => name.startsWith('session-') && fs.existsSync(path.join(root, name, 'sent')))
  const other = {
    email: 'other@invalid',
    organization: 'offline',
    subscriptionType: 'max',
    apiProvider: 'firstParty',
    tokenSource: 'claude.ai',
  }
  proof()
  const request = randomUUID()
  const { ticket } = await c.preview('ask', body, request)
  proof({ account: other })
  await assert.rejects(c.raw('ask', body, request, p, { ticket }), /本人账号/)
  for (const [changes, reason] of [
    [{ account: other }, '本人账号'],
    [{ model: 'startup' }, 'SDK 初始化'],
    [{ model: 'sdk-extra' }, '费用缺报'],
    [{ model: 'sdk-missing' }, '费用缺报'],
    [{ sdk: false }, 'SDK 初始化'],
    [{ remaining: 0 }, '额度缺报'],
    [{ expires: 1 }, '额度缺报'],
    [{ paidFallback: true }, '费用缺报'],
    [{ extraUsage: true }, '费用缺报'],
    [{ extraCostCeiling: undefined }, '费用缺报'],
  ]) {
    proof(changes)
    const round = await c.run('ask', { ...body, model: changes.model ?? body.model })
    await c.until((asyncState) => asyncState.feed.some((x) => x.text.includes(reason)))
    for (let n = 0; n < 120; n++) {
      const history = await c.run('history', { id: body.id })
      const row = history.find((x) => x.id === round.id)
      if (row?.delivery === 'cancelled') {
        assert.ok(row.blockedReason.includes(reason))
        break
      }
      assert.ok(n < 119, '应有未发送回执')
      await new Promise((resolve) => setTimeout(resolve, 60))
    }
    assert.deepEqual(sent(), [])
  }
  proof()
  const data = await c.run('accounts', { ticket: randomUUID() })
  assert.match(data.claudeCheck, /离线模拟.*额外用量关闭/)
  assert.ok(!JSON.stringify(data).includes('mock@'))
  const key = randomUUID()
  const result = await c.run('ask', body, key)
  await c.until((s) => s.feed.some((x) => x.text.includes('最终回复')))
  assert.deepEqual(sent(), ['session-' + result.id])
  await c.run('pause', { enabled: true, rev: 1 })
  await assert.rejects(c.run('ask', body))
  await c.close()
  const recovered = await start(t, root, tools, runtime)
  recovered.choose(p)
  await recovered.run('pause', { enabled: false, rev: 2 })
  assert.deepEqual(await recovered.run('ask', body, key), result)
  assert.deepEqual(sent(), ['session-' + result.id])
})

test('R9 本人登录换号与撤权使旧确认失效，SDK 不接收正文', async (t) => {
  const { c, body, root } = await setup(t, true)
  const status = await c.run('accounts', { ticket: randomUUID() })
  assert.match(status.claude.binding, /^[0-9a-f]{12}$/)
  assert.ok(!JSON.stringify(status).includes('mock@'))
  for (const flag of ['changed', 'revoked']) {
    const request = randomUUID()
    const { ticket } = await c.preview('ask', body, request)
    fs.writeFileSync(path.join(root, flag), '')
    await assert.rejects(c.raw('ask', body, request, undefined, { ticket }), /本人账号/)
    fs.unlinkSync(path.join(root, flag))
  }
  assert.ok(!fs.readdirSync(root).some((n) => n.startsWith('session-')))
})

test('Claude SDK 窗口耗尽跨重启保留，恢复后原号仅一次正文', (t) => resume(t, false))
test('R9 本人登录不依赖模拟证明，SDK 限额跨重启后原号收发一次', (t) => resume(t, true))
async function resume(t, personal) {
  const { c, p, body, proof, root, tools, runtime } = await setup(t, personal)
  body.model = 'resume'
  if (!personal) proof({ model: body.model })
  const request = randomUUID()
  const round = await c.run('ask', body, request)
  await c.until((s) => s.feed.some((x) => x.text.includes('用量窗口已耗尽')))
  const sent = () =>
    fs
      .readdirSync(root)
      .filter(
        (name) => name.startsWith('session-' + round.id) && fs.existsSync(path.join(root, name, 'sent')),
      )
  assert.deepEqual(sent(), [])
  await c.close()
  const next = await start(t, root, tools, runtime)
  next.choose(p)
  const [row] = await next.run('history', { id: body.id, request })
  assert.equal(row.status, 'waiting')
  assert.ok(row.resetAt > Date.now())
  if (!personal) proof({ model: body.model })
  fs.writeFileSync(path.join(root, 'restored'), '')
  const check = { id: round.id, request, resetAt: row.resetAt }
  const token = randomUUID()
  await next.run('checkQuota', check, token)
  await next.until((s) => s.feed.some((x) => x.text.includes('最终回复')))
  await next.run('checkQuota', check, token)
  assert.deepEqual(await next.run('ask', body, request), round)
  assert.equal(sent().length, 1)
}
