const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const ts = require('typescript')
const js = ts.transpile(require('node:fs').readFileSync('desktop/renderer.ts', 'utf8'), {
  target: ts.ScriptTarget.ES2022,
})

// 每次新建页面上下文，只保留模拟服务。真实数据库重启由 Rust 测试覆盖。
function page(e0, kind, project) {
  const nodes = {}
  const el = (id) =>
    (nodes[id] ??= { value: '', checked: false, selectedOptions: [], options: [], focus() {} })
  const ctx = vm.createContext({
    installWorkspace: () => ({ start() {}, reset() {}, update() {}, close() {} }),
    // 由讨论脚本提供，这里不验证附件和多轮对话。
    paintFiles() {},
    talk: undefined,
    window: { e0, addEventListener() {}, setTimeout() {} },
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
 project=scope; select('projects').value=scope; selected='t'; tasks.set(selected,{rev:1})
 if(kind==='executeTask'){isolatedWindow=true;tasks.set(selected,{rev:1,stage:'workspace',attempt:'a'})}
 draftKey=kind==='ask'?'ask-t':kind==='executeTask'?'run-a':kind
 select('mode').value=kind; inp('model').value='fixture';select('provider').value='codex'
 textBox.value='相同内容';refresh=async()=>{};paint=()=>{}
 `,
    ctx,
  )
  return {
    run: (code) => vm.runInContext(code, ctx),
    model: el('model'),
    provider: el('provider'),
    open: () => vm.runInContext("changeMode('ask')", ctx),
    send: () => el('send').onclick(),
    text: el('text'),
    switchProject: () => vm.runInContext("serial++;project='乙';textBox.value='乙的输入'", ctx),
  }
}
for (const kind of ['task', 'ask', 'executeTask']) {
  test(kind + ' 丢响应重载与切换项目，确认后允许新提交', async () => {
    const pending = new Map(),
      keys = []
    let after
    const e0 = {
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
      draft: async () => ({ rev: 0, text: '' }),
      [kind === 'task' ? 'create' : kind]: async (p, b, r) => {
        keys.push(r)
        after?.()
      },
    }
    after = () => {
      throw Error('模拟丢响应')
    }
    await page(e0, kind, '甲').send()
    const second = page(e0, kind, '甲')
    after = second.switchProject
    await second.send()
    assert.equal(second.text.value, '乙的输入')
    after = null
    await page(e0, kind, '乙').send()
    await page(e0, kind, '甲').send()
    assert.equal(keys.length, 4)
    assert.equal(keys[0], keys[1])
    assert.notEqual(keys[0], keys[2])
    assert.equal(keys[0], keys[3])
    assert.equal(pending.size, 0)
    await page(e0, kind, '甲').send()
    assert.notEqual(keys[0], keys[4])
  })
}

test('分析草稿读取期间模型尚未就绪，恢复后优先使用未决请求的选项', async () => {
  for (const options of [undefined, { model: '原请求', provider: 'codex' }]) {
    const { resolve, promise } = Promise.withResolvers()
    const started = Promise.withResolvers()
    const view = analysisPage(() => {
      started.resolve()
      return promise
    })
    const loading = view.open()
    await started.promise
    assert.equal(view.model.value, '')
    resolve({ text: '保留原文', rev: 1, options })
    await loading
    assert.equal(view.model.value, options?.model ?? 'fixture')
    assert.equal(view.provider.value, options?.provider ?? 'claude')
    assert.equal(view.text.value, '保留原文')
  }
})

function analysisPage(draft) {
  const view = page(
    {
      projects: () => new Promise(() => {}),
      onChange() {},
      saveDraft: async () => ({ rev: 1 }),
      draft,
    },
    'task',
    '甲',
  )
  view.run(
    "data={profile:{provider:'claude',model:'fixture'}};inp('model').value=textBox.value='';el('citation').replaceChildren=()=>{}",
  )
  return view
}

test('保存期间切换任务，原任务的分析提示不得写入新任务', async () => {
  const reads = []
  const view = analysisPage(async (_, { mode }) => {
    reads.push(mode)
    return { text: '', rev: 0 }
  })
  const loading = view.open()
  view.run("selected='u';tasks.set(selected,{n:2})")
  await loading
  assert.deepEqual(reads, [])
  assert.equal(view.text.value, '')
})

test('同一任务两次打开分析，迟到的旧草稿不能覆盖新正文和模型', async () => {
  const started = Promise.withResolvers()
  const first = Promise.withResolvers()
  let calls = 0
  const view = analysisPage(() => {
    if (++calls === 1) {
      started.resolve()
      return first.promise
    }
    return { text: '新正文', rev: 2 }
  })
  const old = view.open()
  await started.promise
  await view.open()
  first.resolve({ text: '旧正文', rev: 1, options: { model: '旧模型', provider: 'codex' } })
  assert.equal(await old, false)
  assert.equal(view.text.value, '新正文')
  assert.equal(view.model.value, 'fixture')
})

test('输入未到保存时间即重启，按项目与模式恢复，保存确认后清理', async () => {
  const cache = new Map()
  const localStorage = {
    getItem: (k) => cache.get(k) ?? null,
    setItem: (k, v) => cache.set(k, v),
    removeItem: (k) => cache.delete(k),
  }
  const e0 = {
    localStorage,
    onChange() {},
    projects: () => new Promise(() => {}),
    draft: async () => ({ rev: 0, text: '' }),
    saveDraft: async () => ({ rev: 1 }),
  }
  const load = (p) => {
    const view = page(e0, 'task', p)
    view.run("window.localStorage=bridge.localStorage;el('citation').replaceChildren=()=>{}")
    return view
  }
  const first = load('甲')
  first.text.value = '尚未提交'
  first.text.oninput()
  for (const [p, mode, want] of [
    ['乙', 'task', ''],
    ['甲', 'note', ''],
    ['甲', 'task', '尚未提交'],
  ]) {
    const next = load(p)
    await next.run("draftKey='';changeMode('" + mode + "')")
    assert.equal(next.text.value, want)
    if (want) await next.run('save()')
  }
  assert.equal(cache.size, 0)
})

test('保存已落库但回执未到时重载保留后续输入，较新修订优先', async () => {
  const cache = new Map()
  const pending = Promise.withResolvers()
  let rev = 1
  const e0 = {
    onChange() {},
    projects: () => new Promise(() => {}),
    saveDraft: () => pending.promise,
    draft: async () => ({ text: '旧输入', rev }),
    storage: {
      getItem: (k) => cache.get(k),
      setItem: (k, v) => cache.set(k, v),
      removeItem: (k) => cache.delete(k),
    },
  }
  const load = () => {
    const view = page(e0, 'task', '甲')
    view.run("window.localStorage=bridge.storage;el('citation').replaceChildren=()=>{}")
    return view
  }
  const first = load()
  first.text.value = '旧输入'
  const saving = first.run('save()')
  await new Promise((resolve) => setImmediate(resolve))
  first.text.value = '最新输入'
  first.text.oninput()
  for (rev of [1, 2]) {
    const view = load()
    await view.run("draftKey='';changeMode('task')")
    assert.equal(view.text.value, rev === 1 ? '最新输入' : '旧输入')
  }
  pending.resolve({ rev: 1 })
  await saving
  first.text.value = '模拟密钥'
  first.text.oninput()
  assert.equal(cache.size, 0)
})

test('暂停先显示等待，回执到达即提示，不等待整板刷新', async () => {
  const stop = Promise.withResolvers(),
    paint = Promise.withResolvers()
  const view = page(
    {
      onChange() {},
      projects: () => new Promise(() => {}),
      pause: (_, body) => {
        assert.equal(body.enabled, true)
        assert.equal(body.rev, 5)
        return stop.promise
      },
      paint: () => paint.promise,
    },
    'task',
    '甲',
  )
  const action = view.run("data={paused:false,rev:5};refresh=bridge.paint;el('pause').onclick()")
  assert.equal(view.run("el('toast').textContent"), '正在暂停')
  stop.resolve()
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(view.run("el('toast').textContent"), '项目已暂停 · 不再派发')
  paint.resolve()
  await action
})

test('第二次保存排队后继续输入，第二次已落库未回执时重载保留第三次输入', async () => {
  const cache = new Map()
  const first = Promise.withResolvers()
  const second = Promise.withResolvers()
  const started = Promise.withResolvers()
  let saved = { rev: 0, text: '' }
  const e0 = {
    onChange() {},
    projects: () => new Promise(() => {}),
    storage: {
      getItem: (k) => cache.get(k),
      setItem: (k, v) => cache.set(k, v),
      removeItem: (k) => cache.delete(k),
    },
    draft: async () => saved,
    saveDraft: (_, { rev, text }) => {
      assert.equal(rev, saved.rev)
      saved = { rev: rev + 1, text }
      if (!rev) return first.promise
      started.resolve()
      return second.promise
    },
  }
  const load = () => {
    const view = page(e0, 'task', '甲')
    view.run("window.localStorage=bridge.storage;el('citation').replaceChildren=()=>{}")
    return view
  }
  const view = load()
  const input = (text) => {
    view.text.value = text
    view.text.oninput()
  }
  input('第一版')
  const a = view.run('save()')
  await new Promise((resolve) => setImmediate(resolve))
  input('第二版')
  const b = view.run('save()')
  input('第三版')
  first.resolve({ rev: 1 })
  await started.promise
  const next = load()
  await next.run("draftKey='';changeMode('task')")
  second.resolve({ rev: 2 })
  await Promise.all([a, b])
  assert.equal(next.text.value, '第三版')
})

test('添加目标读取期间不接受串到旧草稿的输入，成功和失败均恢复编辑', async () => {
  for (const fail of [false, true]) {
    const started = Promise.withResolvers(),
      saved = Promise.withResolvers()
    const view = analysisPage(() => {
      started.resolve()
      return saved.promise
    })
    const loading = view.run("changeMode('goal')")
    assert.equal(view.text.readOnly, true)
    await started.promise
    assert.equal(view.text.readOnly, true)
    if (fail) {
      saved.reject(Error('读取失败'))
      await assert.rejects(loading, /读取失败/)
    } else {
      saved.resolve({ rev: 0, text: '目标草稿' })
      await loading
      assert.equal(view.text.value, '目标草稿')
    }
    assert.equal(view.text.readOnly, false)
  }
})

test('切项目等待保存时禁止提交，保存被拒后仍显示原项目并保留输入', async () => {
  const pending = Promise.withResolvers()
  const writes = []
  const view = page(
    {
      projects: () => new Promise(() => {}),
      onChange() {},
      saveDraft: () => pending.promise,
      reserveSubmission: async (p) => writes.push(p),
    },
    'task',
    '甲',
  )
  const changing = view.run("select('projects').value='乙';select('projects').onchange()")
  assert.equal(view.run("select('projects').value"), '甲')
  await view.send()
  pending.reject(Error('未能保存草稿'))
  await changing
  assert.equal(view.run("select('projects').value"), '甲')
  assert.equal(view.run('project'), '甲')
  assert.equal(view.run("select('projects').disabled"), false)
  assert.equal(view.text.readOnly, false)
  assert.equal(view.text.value, '相同内容')
  assert.equal(view.run("el('toast').textContent"), '未能保存草稿')
  assert.deepEqual(writes, [])
})

test('只改建卡选项，早于保存回执的重载也能恢复最新关联', async () => {
  const cache = new Map()
  const pending = Promise.withResolvers()
  const started = Promise.withResolvers()
  const load = () => {
    const view = page(
      {
        projects: () => new Promise(() => {}),
        onChange() {},
        storage: {
          getItem: (key) => cache.get(key),
          setItem: (key, value) => cache.set(key, value),
          removeItem: (key) => cache.delete(key),
        },
        saveDraft: (_, body) => {
          started.resolve(body)
          return pending.promise
        },
        draft: async () => ({
          rev: 1,
          text: '相同内容',
          options: { priority: 2, parent: null, deps: [] },
        }),
      },
      'task',
      '甲',
    )
    view.run(`
      window.localStorage=bridge.storage;el('citation').replaceChildren=()=>{}
      select('priority').value='2'
      select('depends').options=[{value:'t',selected:false}]
      Object.defineProperty(select('depends'),'selectedOptions',{get(){return this.options.filter(x=>x.selected)}})
    `)
    return view
  }
  const view = load()
  const saving = view.run('save()')
  const body = await started.promise
  assert.equal(body.options.priority, 2)
  view.run(`
    select('priority').value='3';select('parent').value='t'
    select('depends').options[0].selected=true;select('depends').onchange()
  `)
  const before = load()
  await before.run("draftKey='';changeMode('task')")
  pending.resolve({ rev: 1 })
  await saving
  const after = load()
  await after.run("draftKey='';changeMode('task')")
  for (const restored of [before, after]) {
    assert.equal(restored.run("select('priority').value"), '3')
    assert.equal(restored.run("select('parent').value"), 't')
    assert.equal(restored.run("select('depends').options[0].selected"), true)
  }
})

test('同名未决请求不覆盖较新的草稿选项，越项目关联整次拒绝', async (t) => {
  const { start, temp } = require('./client.cjs')
  const dir = temp()
  t.after(() => require('node:fs').rmSync(dir, { recursive: true, force: true }))
  const c = await start(t, dir)
  const p = await c.project('甲')
  const { id } = await c.run('create', { title: '前置' })
  const text = '同名任务'
  const options = { priority: 3, parent: id, deps: [id] }
  await c.run('reserveSubmission', {
    target: 'create',
    args: { title: text, priority: 1, parent: null, deps: [] },
  })
  const draft = { mode: 'task', text, options }
  await c.run('saveDraft', { ...draft, rev: 0 })
  await c.project('乙')
  await assert.rejects(c.run('saveDraft', { ...draft, rev: 0 }), /前置任务/)
  assert.deepEqual(await c.run('draft', { mode: 'task' }), { text: '', rev: 0 })
  c.choose(p)
  await assert.rejects(c.run('saveDraft', { ...draft, text: '冲突', rev: 0 }), /另一窗口/)
  assert.deepEqual(await c.run('draft', { mode: 'task' }), { text, options, rev: 1 })
  await c.close()
})
