const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const ts = require('typescript')
const js = ts.transpile(require('node:fs').readFileSync('desktop/renderer.ts', 'utf8'), {
  target: ts.ScriptTarget.ES2022,
})

// 每次新建页面上下文，只保留模拟服务。真实数据库重启由 Rust 测试覆盖。
function page(rota, kind, project) {
  const nodes = {}
  const el = (id) => (nodes[id] ??= { value: '', checked: false, focus() {} })
  const ctx = vm.createContext({
    window: { rota, addEventListener() {}, setTimeout() {} },
    document: {
      body: { dataset: {} },
      getElementById: el,
      addEventListener() {},
      querySelectorAll: () => [],
    },
    clearTimeout,
    crypto,
    kind,
    scope: project,
  })
  vm.runInContext(
    js +
      `
 project=scope; selected='t'; tasks.set(selected,{rev:1})
 draftKey=kind==='ask'?'ask-t':kind
 select('mode').value=kind; inp('model').value='fixture';select('provider').value='codex'
 textBox.value='相同内容';refresh=async()=>{};paint=()=>{}
 `,
    ctx,
  )
  return {
    send: () => el('send').onclick(),
    text: el('text'),
    switchProject: () => vm.runInContext("serial++;project='乙';textBox.value='乙的输入'", ctx),
  }
}
for (const kind of ['task', 'ask']) {
  test(kind + ' 丢响应重载与切换项目，确认后允许新提交', async () => {
    const pending = new Map(),
      keys = []
    let after
    const rota = {
      onChange() {},
      projects: () => new Promise(() => {}),
      saveDraft: async () => ({ rev: 1 }),
      reserveSubmission: async (p, b) => {
        const signature = JSON.stringify([p, b])
        if (!pending.has(signature)) pending.set(signature, crypto.randomUUID())
        return pending.get(signature)
      },
      ackSubmission: async (p, b) => {
        for (const [k, v] of pending) if (v === b.request) pending.delete(k)
      },
      [kind === 'task' ? 'create' : 'ask']: async (p, b, r) => {
        keys.push(r)
        after?.()
      },
    }
    after = () => {
      throw Error('模拟丢响应')
    }
    await page(rota, kind, '甲').send()
    const second = page(rota, kind, '甲')
    after = second.switchProject
    await second.send()
    assert.equal(second.text.value, '乙的输入')
    after = null
    await page(rota, kind, '乙').send()
    await page(rota, kind, '甲').send()
    assert.equal(keys.length, 4)
    assert.equal(keys[0], keys[1])
    assert.notEqual(keys[0], keys[2])
    assert.equal(keys[0], keys[3])
    assert.equal(pending.size, 0)
    await page(rota, kind, '甲').send()
    assert.notEqual(keys[0], keys[4])
  })
}
