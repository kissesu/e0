const { test } = require('node:test'),
  assert = require('node:assert/strict')
const { _electron } = require('playwright-core')
const path = require('node:path')

async function findTask(page, query) {
  await page.locator('#desk.neural #neuralViewport').waitFor()
  await page.locator('#send:enabled').waitFor()
  await page.click('#search')
  await page.fill('#search', query)
  const results = page.locator('#desk.neural[data-pane="search"] #searchResults .taskResult')
  await results.first().waitFor()
  return results
}
async function openTask(page, query) {
  await (await findTask(page, query)).click()
  await page.locator('#desk.neural[data-pane="card"] #feed > article:first-child > h3').waitFor()
}
test('桌面空库启动、建卡、复核、实时事件、草稿、查找与重载', { timeout: 55000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-e2e-'))
  const app = await _electron.launch({
    env: { ...process.env, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  t.after(async () => {
    await app.close()
    fs.rmSync(tmp, { recursive: true, force: true })
  })
  // 仅在测试主进程模拟系统按钮，页面没有批准入口。
  await app.evaluate(({ dialog }) => {
    globalThis.decisions = []
    dialog.showMessageBox = async (_, options) => {
      globalThis.decisions.push(options.message)
      return { response: 2 }
    }
  })
  const page = await app.firstWindow()
  const errors = []
  page.setDefaultTimeout(8500)
  page.on('pageerror', (e) => errors.push(e.message))
  page.on('console', (e) => {
    if (e.type() === 'error') console.log(e.text())
  })
  const click = (s) => page.getByRole('button', { name: s, exact: true }).click()
  const shot = (n) =>
    process.env.E0_SHOTS
      ? page.screenshot({ path: path.join(process.env.E0_SHOTS, n + '.png'), scale: 'css' })
      : Promise.resolve()
  try {
    await page.getByText('本机服务已连接').waitFor()
    await shot('welcome')
    await page.fill('#name', '界面质量')
    await click('创建项目')
    await page.locator('#neuralEmpty').waitFor()
    await click('应用与项目设置')
    await page.click('#loginCodex')
    await page.locator('#accountText', { hasText: '已取消登录' }).waitFor()
    assert.equal(await app.evaluate(() => globalThis.decisions.pop()), '为 e0 登录 ChatGPT？')
    assert(await page.locator('#queryAccounts').isEnabled())
    await page.locator('#warmPreview', { hasText: '已关闭' }).waitFor()
    const row = page.locator('.prefLine', { has: page.locator('#pref-warmEnabled') })
    await page.selectOption('#pref-warmEnabled', '1')
    await row.getByText('保存', { exact: true }).click()
    await page.locator('#warmPreview', { hasText: '300 Token' }).waitFor()
    await page.selectOption('#warmScenario', 'message')
    await page.locator('#warmPreview', { hasText: '优先处理用户消息' }).waitFor()
    await page.selectOption('#warmScenario', 'tool')
    await page.locator('#warmPreview', { hasText: '拒绝工具请求' }).waitFor()
    await row.getByText('恢复继承').click()
    await page.locator('#warmPreview', { hasText: '已关闭' }).waitFor()
    await app.evaluate(({ systemPreferences }) => {
      systemPreferences.getMediaAccessStatus = () => 'denied'
      systemPreferences.isTrustedAccessibilityClient = (prompt) => {
        if (prompt !== false) throw Error('禁止申请')
        return false
      }
    })
    await page.click('#checkMac')
    await page
      .locator('#macResult', { hasText: process.platform === 'darwin' ? '未信任' : '不适用' })
      .waitFor()
    await page.keyboard.press('Escape')
    await page.fill('#text', '避免任务之间的连线遮挡标题')
    await page.check('#sample')
    await page.check('#protected')
    await click('创建任务')
    await openTask(page, '避免任务之间的连线遮挡标题')
    await click('列为待办')
    await click('开始演练')
    await page.locator('#feed button', { hasText: '仅允许测试' }).waitFor()
    await click('关闭详情')
    const waiting = page.locator('.neuralTag.task', { hasText: '待允许测试' })
    await waiting.hover()
    await page.locator('#neuralTip', { hasText: '待允许测试' }).waitFor()
    await shot('network-waiting')
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await page.click('#hold')
    await page.locator('#hold[aria-pressed="true"]').waitFor()
    await page.click('#hold')
    await page.locator('#hold[aria-pressed="false"]').waitFor()
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await waiting.click()
    await page.locator('#feed article h3', { hasText: '避免任务之间的连线遮挡标题' }).waitFor()
    await click('关闭详情')
    await page.click('#showInbox')
    await page.locator('#waitingNet button', { hasText: '待允许测试' }).click()
    await click('仅允许测试')
    await click('批准样例合入与签收')
    await page
      .getByText(/布局演练通过/)
      .first()
      .waitFor()
    await page.locator('summary').click()
    await page.getByText(/交付回执 · /).waitFor()
    const pixels = await page.locator('.compare canvas').evaluateAll((nodes) =>
      nodes.map((n) => {
        const ctx = n.getContext('2d')
        return [40, 90].map((y) => Array.from(ctx.getImageData(100, 2 * y, 1, 1).data.slice(0, 3)))
      }),
    )
    assert.deepEqual(pixels[0][0], [252, 169, 104])
    assert.deepEqual(pixels[1][0], [201, 216, 206])
    assert.deepEqual(pixels[1][1], [189, 238, 156])
    await shot('compare')
    await click('关闭详情')
    await click('分析模型设置')
    await page.selectOption('#modelProvider', 'claude')
    await page.fill('#modelName', 'fixture')
    await click('保存模型')
    await page.waitForFunction(() => window.document.querySelector('#modelDialog').open === false)
    await page.click('#showBots')
    await click('启用 Bot')
    await click('规划模型 · 未设置')
    await page.fill('#modelName', 'planner-fixture')
    await click('保存模型')
    await page.getByText('规划模型 · codex / planner-fixture', { exact: true }).waitFor()
    await click('授权验收检查 v1（24 小时）')
    await click('添加目标')
    await page.fill('#text', '复核卡片长标题在窄屏中的换行')
    await click('确认目标')
    const proposalTitle = await page.locator('#feed article.suggest h3').innerText()
    await page.locator('#send:enabled').waitFor()
    await page.click('#showInbox')
    await page.locator('#waitingNet button', { hasText: proposalTitle }).click()
    await page.locator('#desk[data-pane="log"] #feed article.suggest:focus').waitFor()
    await click('采用')
    await page.locator('#feed article.suggest').waitFor({ state: 'hidden' })
    await page.click('#showBots')
    await click('查看任务与提案 · 通用 Bot')
    await page.locator('#botLinks button', { hasText: '提案来源' }).click()
    await page
      .locator('#desk[data-pane="card"] #feed article:first-child h3', { hasText: proposalTitle })
      .waitFor()
    const suggestions = await findTask(page, '窄屏换行')
    assert.equal(await suggestions.count(), 1)
    await suggestions.click()
    await page.selectOption('#mode', 'task')
    await page.getByPlaceholder('输入任务标题').waitFor()
    await click('设为主责')
    await page.getByText('通用 Bot · 主责', { exact: true }).waitFor()
    await click('检查验收条件')
    await page
      .getByText(/本地检查 v1/)
      .first()
      .waitFor()
    await page.click('#showBots')
    await click('暂停 Bot')
    await page.getByText('恢复 Bot', { exact: true }).waitFor()
    await openTask(page, '窄屏换行')
    await page.getByText('通用 Bot · 主责 · 已暂停', { exact: true }).waitFor()
    await click('解除责任')
    await page.getByRole('button', { name: '解除责任' }).waitFor({ state: 'hidden' })
    await page.click('#showBots')
    await click('恢复 Bot')
    await page.getByText('授权验收检查 v1（24 小时）', { exact: true }).waitFor()
    await openTask(page, '窄屏换行')
    await click('分析任务')
    await page.getByPlaceholder('要发送给模型的内容').waitFor()
    assert.equal(await page.inputValue('#model'), 'fixture')
    assert.equal(await page.inputValue('#provider'), 'claude')
    await click('关闭详情')
    await page.getByPlaceholder('输入任务标题').waitFor()
    await page.fill('#text', '未提交的草稿')
    await page.waitForTimeout(500)
    await page.reload()
    await page.waitForFunction(() => document.querySelector('#text').value === '未提交的草稿')
    await shot('network-draft')
    await page.click('#showBots')
    await click('添加目标')
    await page.check('#goalFixture')
    await page.fill('#text', '连线不要覆盖卡片文字')
    await click('确认目标')
    await page.locator('.suggest canvas').waitFor()
    await click('采用为布局演练')
    await openTask(page, '连线不要覆盖卡片文字')
    await click('列为待办')
    await click('开启自主运行')
    await page.locator('#progress').filter({ hasText: '本次观察' }).waitFor()
    await click('收起')
    await page.locator('#progress').waitFor({ state: 'hidden' })
    await page
      .getByText(/布局演练通过/)
      .first()
      .waitFor()
    await click('停止自主运行')
    await page.getByRole('button', { name: '开启自主运行', exact: true }).waitFor()
    await page.getByText('查看演练证据', { exact: true }).click()
    await page.getByText('布局样例已复验').waitFor()
    await click('关闭详情')
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].setSize(1024, 700))
    await page.waitForTimeout(240)
    await shot('small')
    assert.equal(await page.evaluate(() => document.body.scrollWidth <= innerWidth), true)
    assert.deepEqual(await app.evaluate(() => globalThis.decisions), [
      '仅允许测试当前样例候选，不授权合入',
      '批准当前样例快进合入与签收，随后检查回收',
      '开启自主运行，自动推进本项目的隔离演练待办',
    ])
    assert.deepEqual(errors, [])
  } catch (err) {
    console.log(errors, (await page.locator('body').innerText()).slice(-640))
    await shot('failure')
    throw err
  }
})

test('建卡已落库但窗口未确认，重载恢复选项并重试只得到原卡', { timeout: 30000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-b1-'))
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(8000)
  await page.getByText('本机服务已连接').waitFor()
  await page.fill('#name', '未决建卡')
  await page.getByRole('button', { name: '创建项目', exact: true }).click()
  await page.getByPlaceholder('输入任务标题').waitFor()
  const original = await page.evaluate(async () => {
    const p = document.querySelector('#projects').value
    const deps = []
    for (const title of ['前置一', '前置二']) deps.push((await window.e0.create(p, { title })).id)
    const args = {
      title: '未确认的卡',
      priority: 3,
      parent: null,
      deps,
      exercise: true,
      protected: true,
    }
    const { rev } = await window.e0.draft(p, { mode: 'task' })
    await window.e0.saveDraft(p, { mode: 'task', text: args.title, rev })
    const request = await window.e0.reserveSubmission(p, { target: 'create', args })
    return { id: (await window.e0.create(p, args, request)).id, deps }
  })
  await page.reload()
  await page.waitForFunction(() => document.querySelector('#text').value === '未确认的卡')
  assert.deepEqual(
    await page.locator('#depends').evaluate((s) => Array.from(s.selectedOptions, (o) => o.value)),
    original.deps,
  )
  assert.equal(await page.inputValue('#priority'), '3')
  assert.equal(await page.isChecked('#sample'), true)
  assert.equal(await page.isChecked('#protected'), true)
  await page.getByRole('button', { name: '创建任务', exact: true }).click()
  await page.waitForFunction(
    () => !document.querySelector('#send').disabled && !document.querySelector('#text').value,
  )
  const ids = await page.evaluate(async () => {
    const board = await window.e0.read(document.querySelector('#projects').value, { after: -1 })
    return board.tasks.map((t) => t.id)
  })
  assert.deepEqual(ids.sort(), [original.id, ...original.deps].sort())
  await openTask(page, '未确认的卡')
  await page.getByText('交付依赖 · 2 个前置 · 0 个直接下游').click()
  await page.getByRole('button', { name: /阻塞源 .*前置一/ }).waitFor()
  await page.click('#closePane')
  const staged = await page.evaluate(() => {
    const box = document.querySelector('#text')
    box.value = '重载前最后一次输入'
    box.dispatchEvent(new Event('input'))
    const key = JSON.stringify(['e0-draft', 'local', document.querySelector('#projects').value, 'task'])
    return JSON.parse(localStorage.getItem(key))?.text
  })
  assert.equal(staged, '重载前最后一次输入')
  // 主进程拦截页面主动导航，由测试端触发真实重载。
  await page.reload()
  await page.waitForFunction(
    () =>
      document.querySelector('#text')?.value === '重载前最后一次输入' &&
      document.querySelector('#text').placeholder === '输入任务标题',
  )
  // 留下可执行的页面但移除所有可见控件，不主动调用 reload。
  await page.evaluate(() => document.body.replaceChildren())
  await page.getByText('本机服务已连接').waitFor({ timeout: 14000 })
  await page.locator('#neuralViewport[data-tasks="3"]').waitFor()
  await page.click('#search')
  await page.locator('.taskResult', { hasText: '未确认的卡' }).waitFor()
  await page.waitForFunction(() => document.querySelector('#text').value === '重载前最后一次输入')
  assert.equal(await page.locator('.taskResult').count(), 3)
  assert.equal(await page.locator('.taskResult', { hasText: '未确认的卡' }).count(), 1)
})

test('实时动态超过百条，正在阅读的条目保留像素位置', { timeout: 45000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-b2-'))
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(10000)
  await page.getByText('本机服务已连接').waitFor()
  await page.fill('#name', '阅读演练')
  await page.getByRole('button', { name: '创建项目', exact: true }).click()
  await page.getByPlaceholder('输入任务标题').waitFor()
  await page.click('#showFeed')
  const notes = async (start, end) => {
    await page.evaluate(
      async ([first, last]) => {
        const p = document.querySelector('#projects').value
        for (let i = first; i <= last; i++) await window.e0.note(p, { text: '动态样本 ' + i })
      },
      [start, end],
    )
    await page.getByText('动态样本 ' + end, { exact: true }).waitFor()
  }
  await notes(1, 16)
  await page.fill('#text', '阅读锚点原卡')
  await page.getByRole('button', { name: '创建任务', exact: true }).click()
  await page.locator('#send:enabled').waitFor()
  await page.click('#showFeed')
  const link = page.locator('#feed button', { hasText: '查看原卡 · E0-001' }).first()
  await link.waitFor()
  await notes(17, 35)
  await link.scrollIntoViewIfNeeded()
  const top = await link.evaluate((x) => x.getBoundingClientRect().top)
  const eventId = await link.evaluate((x) => x.closest('article').dataset.event)
  await link.click()
  await page.locator('#desk[data-pane="card"] #feed h3', { hasText: '阅读锚点原卡' }).waitFor()
  assert.equal(await page.evaluate(() => document.activeElement.dataset.event), eventId)
  await page.click('#exit')
  await link.waitFor()
  assert.ok(Math.abs((await link.evaluate((x) => x.getBoundingClientRect().top)) - top) <= 1)
  const position = await page.evaluate(() => {
    const feed = document.querySelector('#feed')
    const event = feed.querySelectorAll('[data-event]')[18]
    feed.scrollTop += event.getBoundingClientRect().top - feed.getBoundingClientRect().top + 8
    return { id: event.dataset.event, top: event.getBoundingClientRect().top }
  })
  await notes(36, 145)
  const anchor = page.locator('[data-event="' + position.id + '"]')
  assert.equal(await anchor.count(), 1)
  assert.ok(Math.abs((await anchor.evaluate((x) => x.getBoundingClientRect().top)) - position.top) <= 1)
})

test('项目讨论只引用本次选择，纠正后原引用不可用', { timeout: 35000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-memory-'))
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  await app.evaluate(({ dialog }) => {
    dialog.showMessageBox = async () => ({ response: 2 })
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(8500)
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  await page.getByText('本机服务已连接').waitFor()
  await page.fill('#name', '记忆演练')
  await click('创建项目')
  await page.click('#showMemory')
  await page.locator('#bot').getByText('记住偏好', { exact: true }).click()
  await page.getByPlaceholder('输入仅本项目使用的偏好').fill('合成偏好甲')
  await page.click('#send')
  await page.waitForFunction(
    () => !document.querySelector('#send').disabled && !document.querySelector('#text').value,
  )
  await page.click('#showMemory')
  const old = page.locator('#bot summary', { hasText: '合成偏好甲' })
  await old.click()
  await click('本轮讨论引用')
  await click('本次不用')
  await page.locator('#citation').waitFor({ state: 'hidden' })
  await click('本轮讨论引用')
  await page.locator('#citation').waitFor()
  await page.fill('#text', '合成讨论')
  await page.click('#send')
  await page.waitForFunction(
    () => !document.querySelector('#send').disabled && !document.querySelector('#text').value,
  )
  await page.locator('#citation').waitFor({ state: 'hidden' })
  await click('查看本轮引用')
  await page.locator('#feed small', { hasText: '合成偏好甲' }).waitFor()
  await page.click('#showMemory')
  await old.click()
  await page.getByLabel('纠正偏好').fill('合成偏好乙')
  await click('纠正')
  await page.locator('#bot summary', { hasText: '合成偏好乙' }).waitFor()
  await page.click('#showFeed')
  await click('查看本轮引用')
  await page.getByText('无可用引用').waitFor()
  await page.click('#showMemory')
  await click('搜原话')
  await page.locator('#bot summary', { hasText: '合成讨论' }).waitFor()
  await click('关闭检索')
  await page.getByText('检索已关闭，讨论不会引用记忆').waitFor()
  assert.equal(await page.locator('#bot summary').count(), 0)
})

test(
  '隔离桌面按编号打开原卡，底部粘贴媒体和说明后按序回读、修订与取消',
  { timeout: 35000 },
  async (t) => {
    const fs = require('node:fs')
    const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-h1-'))
    let app
    t.after(async () => {
      try {
        await app?.close()
      } finally {
        fs.rmSync(tmp, { recursive: true, force: true })
      }
    })
    app = await _electron.launch({
      env: { ...process.env, TMPDIR: tmp },
      executablePath: require('electron'),
      args: [path.resolve('.'), '--isolated'],
      timeout: 14000,
    })
    const page = await app.firstWindow()
    page.setDefaultTimeout(8500)
    const click = (name) => page.getByRole('button', { name, exact: true }).click()
    await page.getByText('本机服务已连接').waitFor()
    await page.fill('#name', '混合粘贴')
    await click('创建项目')
    await page.getByPlaceholder('输入任务标题').waitFor()
    await page.fill('#text', '阅读样本')
    await click('创建任务')
    await findTask(page, '阅读样本')
    const number = await page.locator('.taskResult .code').innerText()
    await page.fill('#search', number)
    await page.locator('.taskResult').click()
    await page.getByRole('button', { name: '混合消息演练' }).waitFor()
    await page.locator('#text').evaluate((box) => {
      const dt = new DataTransfer()
      dt.items.add('来自剪贴板', 'text/plain')
      for (const type of ['image/png', 'audio/wav', 'video/mp4'])
        dt.items.add(new File([new Uint8Array([0, 255])], type, { type }))
      box.dispatchEvent(
        new ClipboardEvent('paste', { clipboardData: dt, cancelable: true, bubbles: true }),
      )
    })
    await click('模拟入队')
    await click('查看消息')
    await page.getByText(/来自剪贴板【image】【audio】【video】/).waitFor()
    await click('编辑片段')
    await page.locator('#fixture textarea').fill('补充')
    await click('保存修订')
    await page.locator('#fixture article').filter({ hasText: '修订 2' }).waitFor()
    await click('取消排队')
    await page.locator('#fixture article').filter({ hasText: '已取消' }).waitFor()
  },
)

test('I2 窗口重载首屏、并发停派与讨论、推送绘制分位数', { timeout: 90000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-i2-'))
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(10000)
  await page.getByText('本机服务已连接').waitFor()
  await page.fill('#name', '窗口时延')
  await page.getByRole('button', { name: '创建项目', exact: true }).click()
  await page.getByPlaceholder('输入任务标题').waitFor()
  await page.evaluate(() =>
    window.e0.create(document.querySelector('#projects').value, { title: '首屏样例' }),
  )
  const baseline = {}
  for (const loaded of [false, true]) {
    const samples = { 首屏: [], 停派: [], 提交: [], 推送: [] }
    for (let round = 0; round < 20; round++) {
      await page.reload()
      await page.waitForFunction(
        () =>
          document.querySelector('#neuralViewport[data-outer="1"]')?.checkVisibility() &&
          document.querySelector('#text').placeholder === '输入任务标题',
      )
      const result = await page.evaluate(
        async ({ loaded, round }) => {
          const frame = () =>
            new Promise((resolve) =>
              requestAnimationFrame(() => requestAnimationFrame(() => resolve(performance.now()))),
            )
          const first = await frame()
          document.querySelector('#showFeed').click()
          if (document.querySelector('#desk').dataset.pane !== 'log') throw Error('动态面板未打开')
          const p = document.querySelector('#projects').value
          const marker = '推送样本-' + Number(loaded) + '-' + round + '-'
          const start = performance.now()
          const elapsed = () => performance.now() - start
          const notes = Array.from({ length: 4 }, (_, i) =>
            window.e0.note(p, { text: marker + i + '输出'.repeat(loaded ? 500 : 1) }).then(elapsed),
          )
          const [stop, ...submit] = await Promise.all([
            window.e0.pilot(p, { enabled: false, rev: 1 }).then(elapsed),
            ...notes,
          ])
          while (
            !notes.every((_, i) => document.querySelector('#feed').textContent.includes(marker + i))
          ) {
            if (elapsed() > 8000) throw Error('讨论推送未绘制')
            await frame()
          }
          return { first, stop, submit, push: (await frame()) - start }
        },
        { loaded, round },
      )
      samples.首屏.push(result.first)
      samples.停派.push(result.stop)
      samples.提交.push(...result.submit)
      samples.推送.push(result.push)
    }
    for (const [name, values] of Object.entries(samples)) {
      values.sort((a, b) => a - b)
      for (const q of [50, 95]) {
        const ms = values[Math.ceil((values.length * q) / 100) - 1]
        const key = name + ' P' + q
        if (!loaded) baseline[key] = ms
        t.diagnostic(
          (loaded ? '长讨论 ' : '短讨论 ') +
            key +
            ' ' +
            ms.toFixed(2) +
            ' 毫秒，差值 ' +
            (ms - baseline[key]).toFixed(2),
        )
      }
    }
  }
})

// firstWindow 可能早于 openExercise 完成。只在首次授权前激活隔离应用。
async function focusSample({ app }) {
  const end = Date.now() + 4000
  let requested = false
  while (Date.now() < end) {
    const win = globalThis.exercise?.win
    if (win?.isVisible()) {
      if (win.isFocused()) return
      if (!requested) {
        app.focus({ steal: true })
        win.focus()
        requested = true
      }
    }
    await new Promise((resolve) => setTimeout(resolve, 25))
  }
  throw Error(requested ? '样例窗口未获得原生焦点' : '样例窗口未就绪或不可见')
}

test('W9 样例窗口延迟就绪且没有初始焦点时，激活后仍须核对原生焦点', async () => {
  const calls = []
  let now = 0
  const context = {
    Date: { now: () => now },
    app: { focus: (options) => calls.push(options.steal) },
    setTimeout(resolve, delay) {
      now += delay
      context.exercise = { win }
      resolve()
    },
  }
  const win = {
    isVisible: () => true,
    isFocused: () => {
      calls.push('检查')
      return calls.includes('聚焦')
    },
    focus: () => calls.push('聚焦'),
  }
  const run = () => require('node:vm').runInNewContext(`(${focusSample})({ app })`, context)
  await run()
  assert.deepEqual(calls, ['检查', true, '聚焦', '检查'])
  calls.length = 0
  win.isFocused = () => false
  await assert.rejects(run(), /未获得原生焦点/)
  assert.deepEqual(calls, [true, '聚焦'])
})

test('P4 独立测试窗口合成像素、滚动、缩放、接管与失焦', { timeout: 30000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-vision-'))
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('tests/vision.cjs')],
    timeout: 10000,
  })
  const page = await app.firstWindow({ timeout: 5000 })
  page.setDefaultTimeout(4000)
  // Playwright 会模拟页面焦点，授权和失焦都以主进程的原生窗口为准。
  const waitForFocus = (target) =>
    app.evaluate(async (_, target) => {
      const end = Date.now() + 4000
      while (Date.now() < end) {
        const win = globalThis.exercise?.win
        if (win?.isFocused() && target === '样例') return
        if (win && !win.isFocused() && globalThis.other?.isFocused() && target === '对照') return
        await new Promise((resolve) => setTimeout(resolve, 25))
      }
      throw Error(target + '窗口未获得原生焦点')
    }, target)
  await app.evaluate(focusSample)
  const grant = () => app.evaluate(() => globalThis.exercise.grant())
  const capture = (token) => app.evaluate((_, token) => globalThis.exercise.capture(token), token)
  await assert.rejects(capture(0), /未授权/)
  // 启动时窗口可能只短暂获得焦点。完成未授权反例后，在同一次主进程调用中确认焦点并首次授权。
  const first = await app.evaluate(async () => {
    const { win, grant } = globalThis.exercise
    win.focus()
    const end = Date.now() + 4000
    let since = 0
    while (Date.now() < end) {
      if (!win.isVisible() || !win.isFocused()) since = 0
      else if (!since) since = Date.now()
      else if (Date.now() - since >= 150) return grant()
      await new Promise((resolve) => setTimeout(resolve, 25))
    }
    throw Error('样例窗口未稳定获得原生焦点')
  })
  const before = await capture(first)
  assert.equal(before.upperCovered, true)
  assert.equal(before.lowerCovered, false)
  await page.evaluate(() => window.scrollTo(0, 16))
  await page.waitForFunction(() => window.scrollY === 16)
  await assert.rejects(capture(first), /改变|失效/)
  const second = await grant()
  assert.equal((await capture(second)).lowerCovered, false)
  await app.evaluate(() => globalThis.exercise.win.webContents.setZoomFactor(1.25))
  await page.waitForFunction(() => window.innerWidth < 420)
  await assert.rejects(capture(second), /改变|失效/)
  // 视口先于原生缩放事件更新，等待缩放和页面版本稳定后再授权一次。
  await page.evaluate(async () => {
    const end = performance.now() + 2500
    let stamp = '',
      since = performance.now()
    while (performance.now() < end) {
      await new Promise((resolve) => requestAnimationFrame(resolve))
      const current = [window.version, innerWidth, innerHeight, devicePixelRatio, scrollY].join('/')
      if (stamp !== current) {
        stamp = current
        since = performance.now()
      } else if (performance.now() - since >= 250) return
    }
    throw Error('缩放后画面未稳定')
  })
  await waitForFocus('样例')
  const third = await grant()
  assert.equal((await capture(third)).upperCovered, true)
  await page.mouse.click(45, 45)
  await assert.rejects(capture(third), /失效|改变/)
  await page.evaluate(() => {
    document.querySelector('article').style.height = '154px'
    return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())))
  })
  assert.equal((await capture(await grant())).lowerCovered, true)
  const last = await grant()
  await app.evaluate(({ BrowserWindow }) => {
    globalThis.other = new BrowserWindow({ width: 300, height: 220 })
    globalThis.other.focus()
  })
  await waitForFocus('对照')
  await assert.rejects(capture(last), /失效/)
  await app.evaluate(() => globalThis.exercise.win.focus())
  await waitForFocus('样例')
  await assert.rejects(capture(last), /失效/)
  const closing = await grant()
  await app.evaluate(() => globalThis.exercise.win.destroy())
  await assert.rejects(capture(closing), /失效/)
})

test('W7 从隔离原卡授权一次并回看窗口读数', { timeout: 30000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-w7-'))
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(8500)
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  await page.getByText('本机服务已连接').waitFor()
  await page.fill('#name', '画面演练')
  await click('创建项目')
  await page.getByPlaceholder('输入任务标题').waitFor()
  await page.fill('#text', '隔离观察')
  await click('创建任务')
  const card = await findTask(page, '隔离观察')
  const task = await card.getAttribute('data-task-ids')
  assert.ok(task)
  await card.click()
  await app.evaluate(({ app, dialog }) => {
    const trace = (globalThis.w7 = { approvals: 0, windows: [] })
    app.on('browser-window-created', (_, win) => trace.windows.push(win.id))
    dialog.showMessageBox = async (_, options) => {
      if (!options.detail?.includes('连线区域一次')) return { response: 0 }
      trace.approvals++
      return { response: trace.approvals === 1 ? 2 : 0 }
    }
  })
  // 模拟确认框不会像系统对话框一样激活所属应用。仅在发起授权前激活原卡。
  await app.evaluate(async ({ app, BrowserWindow }) => {
    const [owner] = BrowserWindow.getAllWindows()
    app.focus({ steal: true })
    owner.focus()
    for (let i = 0; i < 80; i++) {
      if (owner.isFocused()) return
      await new Promise((resolve) => setTimeout(resolve, 25))
    }
    throw Error('原卡窗口未获得原生焦点')
  })
  await click('授权验证隔离样例画面')
  const readings = page.locator('article[data-event] p').filter({ hasText: '隔离样例画面 ·' })
  try {
    await readings.first().waitFor()
  } catch (error) {
    const hint = await page.locator('#toast').textContent({ timeout: 1000 })
    const trace = await app.evaluate(() => globalThis.w7)
    throw Error('原卡读数未出现，最近提示为 ' + (hint || '空') + '，窗口记录 ' + JSON.stringify(trace), {
      cause: error,
    })
  }
  const { approvals, windows } = await app.evaluate(() => globalThis.w7)
  assert.equal(approvals, 1)
  assert.equal(windows.length, 1)
  assert.equal(await readings.count(), 1)
  assert.equal(await readings.locator('..').getAttribute('data-task-ids'), task)
  const text = await readings.innerText()
  assert.ok(
    text.startsWith(
      '隔离样例画面 · 上线遮挡 · 下线正常 · 修订 1 · 候选 无 · 窗口 ' + windows[0] + ' · ',
    ),
    text,
  )
})

test('W8 从测试安装清单打开空窗口，核对组件、双通道和回退日志', { timeout: 45000 }, async (t) => {
  const fs = require('node:fs')
  const { stage } = require('../desktop/stage.cjs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-w8-'))
  t.after(() => fs.rmSync(tmp, { recursive: true, force: true }))
  const resources = path.join(tmp, 'Resources')
  const entry = path.join(resources, 'app')
  const executablePath = require('electron')
  fs.mkdirSync(resources)
  fs.symlinkSync(path.dirname(executablePath), path.join(tmp, 'MacOS'), 'dir')
  const service = stage(resources, path.resolve('target/debug/e0d'), path.resolve('dist'))
  const digest = (file) =>
    require('node:crypto').createHash('sha256').update(fs.readFileSync(file)).digest('hex')
  const app = await _electron.launch({
    executablePath,
    args: [entry, '--isolated'],
    env: { ...process.env, HOME: tmp, TMPDIR: tmp },
    timeout: 14000,
  })
  t.after(() => app.close())
  const page = await app.firstWindow()
  page.setDefaultTimeout(8000)
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  const open = async () => {
    await page.getByText('本机服务已连接').waitFor()
    await click('版本与更新日志')
    await page.getByText(digest(service), { exact: false }).waitFor()
  }
  await open()
  const panel = page.locator('#components')
  const text = await panel.innerText()
  assert.ok(text.includes('桌面 ' + require(path.join(entry, 'package.json')).version))
  assert.ok(text.includes('Electron ' + require('electron/package.json').version))
  assert.ok(
    text.includes(
      'Claude Agent SDK ' +
        require('../node_modules/@anthropic-ai/claude-agent-sdk/package.json').version,
    ),
  )
  assert.ok(text.includes(digest(path.join(entry, 'runtime/claude.mjs'))))
  await click('试用进化版 2')
  await click('按模拟授权晋级 2')
  const stable = panel.getByText('稳定布局 SHA-256')
  const before = await stable.textContent()
  await click('试用进化版 3')
  await panel.getByText(/进化版 3\s+签收\s+查看/).waitFor()
  await click('拒绝换位')
  assert.equal(await stable.textContent(), before)
  await click('试用进化版 4')
  await click('模拟健康检查失败')
  await panel.getByText(/已回退至稳定版 2/).waitFor()
  await page.reload()
  await open()
  assert.equal(await stable.textContent(), before)
  assert.equal(await panel.locator('li').count(), 6)
  assert.match(await panel.innerText(), /本人拒绝[\s\S]*已回退至稳定版 2/)
  assert.equal(await panel.locator('button').count(), 0)
})

// 传给 Electron 主进程执行，保持函数自包含。意外弹窗一律中止。
function installW9Dialogs({ dialog }) {
  const approve = '快进临时仓库 main 并签收，随后检查回收'
  const steps = [
    ['在临时仓库登记独占工作树，保留现场和预留额度，不启动模型', 2],
    ['发送任务至所选模型，在独占工作树内执行并生成候选，不合入', 2],
    ['发送候选差异至独立模型，只读复核，通过后进行文本测试', 2],
    [approve, 0],
    [approve, 2],
  ]
  dialog.decisions = []
  dialog.showMessageBox = async (_, { message, detail }) => {
    const step = steps.shift()
    if (!step || message !== step[0]) {
      steps.length = 0
      throw Error('普通卡确认顺序异常 · ' + message)
    }
    if (!detail || (step[1] === 2 && message === approve && detail !== dialog.decisions.at(-1))) {
      steps.length = 0
      throw Error('普通卡确认详情缺失或已变化')
    }
    dialog.decisions.push(detail)
    return { response: step[1] }
  }
}

test('W9 模拟确认拒绝错序、额外授权和失败后续跑', async () => {
  const dialog = {}
  const execute = '发送任务至所选模型，在独占工作树内执行并生成候选，不合入'
  const setup = [
    '在临时仓库登记独占工作树，保留现场和预留额度，不启动模型',
    execute,
    '发送候选差异至独立模型，只读复核，通过后进行文本测试',
  ]
  const approve = { message: '快进临时仓库 main 并签收，随后检查回收', detail: '临时基线' }
  const prepare = async () => {
    installW9Dialogs({ dialog })
    for (const message of setup)
      assert.deepEqual(await dialog.showMessageBox(null, { message, detail: '详情' }), { response: 2 })
  }
  await prepare()
  assert.deepEqual(await dialog.showMessageBox(null, approve), { response: 0 })
  assert.deepEqual(await dialog.showMessageBox(null, approve), { response: 2 })
  await assert.rejects(dialog.showMessageBox(null, approve), /确认顺序异常/)
  await assert.rejects(dialog.showMessageBox(null, { message: execute }), /确认顺序异常/)
  assert.equal(dialog.decisions.length, 5)
  await prepare()
  await dialog.showMessageBox(null, approve)
  await assert.rejects(
    dialog.showMessageBox(null, { ...approve, detail: '另一基线' }),
    /详情缺失或已变化/,
  )
  assert.equal(dialog.decisions.length, 4)
})

function digest(value) {
  return require('node:crypto').createHash('sha256').update(value).digest('hex')
}

function verifyReview(detail, binding, expected) {
  const { proof, changes, binding: sent } = JSON.parse(detail.split('\n').at(-1))
  assert.equal(sent, binding)
  assert.equal(digest(JSON.stringify(proof)), binding)
  assert.ok(changes.startsWith('diff --git a/task.txt b/task.txt\n'))
  const added = changes.split('\n').filter((line) => /^\+(?!\+\+ )/.test(line))
  assert.deepEqual(added, ['+普通文件', '+受管候选'])
  assert.equal(proof.diff, digest(changes))
  assert.deepEqual(proof.files, ['task.txt'])
  for (const [key, value] of Object.entries(expected)) assert.deepEqual(proof[key], value, key)
}

test('W9 模拟确认拒绝摘要相同但候选错配或差异内容被替换', () => {
  const changes =
    'diff --git a/task.txt b/task.txt\n--- a/task.txt\n+++ b/task.txt\n@@ -1 +1,2 @@\n-普通文件\n+普通文件\n+受管候选\n'
  const proof = { candidate: '甲', diff: digest(changes), files: ['task.txt'] }
  const binding = digest(JSON.stringify(proof))
  const detail = JSON.stringify({ proof, changes, binding })
  verifyReview(detail, binding, { candidate: '甲' })
  assert.throws(() => verifyReview(detail, binding, { candidate: '乙' }), assert.AssertionError)
  assert.throws(
    () => verifyReview(detail.replace('受管候选', '其他'), binding, {}),
    assert.AssertionError,
  )
  assert.throws(() => verifyReview(detail.replace('甲', '乙'), binding, {}), assert.AssertionError)
})

function verifyDelivery(lines, head, attempt, detail) {
  const [result, state, delta, commit, ...extra] = detail.split(' · ')
  assert.equal(result, '文本任务交付通过')
  assert.equal(state, '已回收工作树')
  if (delta !== '卷可用变化 未知') {
    const match = /^卷可用变化 (\+0|[+-][1-9]\d{0,18}) 字节$/.exec(delta)
    assert.ok(match, delta)
    const bytes = BigInt(match[1])
    assert.equal(BigInt.asIntN(64, bytes), bytes)
  }
  assert.equal(commit, head.slice(0, 10))
  assert.deepEqual(extra, [])
  assert.deepEqual(
    lines.filter((line) => /^(临时主线|交付回执) · /.test(line)),
    ['临时主线 · ' + head, '交付回执 · ' + attempt],
  )
}

test('W9 交付证据拒绝用候选补主线、错配回执和重复主线', () => {
  const main = '临时主线 · abc'
  const receipt = '交付回执 · a'
  const detail = '文本任务交付通过 · 已回收工作树 · 卷可用变化 未知 · abc'
  verifyDelivery([main, receipt], 'abc', 'a', detail)
  for (const lines of [
    ['候选 · abc', receipt],
    ['临时主线 · def', receipt],
    [main, '交付回执 · b'],
    [main, main, receipt],
  ])
    assert.throws(() => verifyDelivery(lines, 'abc', 'a', detail), assert.AssertionError)
})

test('W9 原卡回收提示拒绝其他提交号和保留状态', () => {
  const head = '0123456789abcdef'
  const check = (detail) => verifyDelivery(['临时主线 · ' + head, '交付回执 · a'], head, 'a', detail)
  const detail = '文本任务交付通过 · 已回收工作树 · 卷可用变化 +32 字节 · 0123456789'
  check(detail)
  check(detail.replace('+32', '-32'))
  check(detail.replace('+32', '+0'))
  check(detail.replace('+32', '-9223372036854775808'))
  check(detail.replace('+32', '+9223372036854775807'))
  for (const delta of ['-0', '+032', '+9223372036854775808', '-9223372036854775809'])
    assert.throws(() => check(detail.replace('+32', delta)), assert.AssertionError, delta)
  assert.throws(
    () => check(detail.replace('卷可用变化', '工作树已保留 · 卷可用变化')),
    assert.AssertionError,
  )
  assert.throws(() => check(detail.replace('0123456789', '9876543210')), assert.AssertionError)
  assert.throws(() => check(detail.replace('已回收工作树', '工作树已保留')), assert.AssertionError)
})

for (const provider of ['codex', 'claude']) {
  test('W9 组装版普通任务交付与重载 · ' + provider, { timeout: 90000 }, async (t) => {
    const fs = require('node:fs')
    const tmp = fs.realpathSync(require('./client.cjs').temp())
    let app
    t.after(async () => {
      try {
        await app?.close()
      } finally {
        fs.rmSync(tmp, { recursive: true, force: true })
      }
    })
    const resources = path.join(tmp, 'Resources')
    const mock = path.join(tmp, 'mock')
    const repo = path.join(tmp, 'repo')
    for (const dir of [resources, mock, repo]) fs.mkdirSync(dir)
    const executablePath = require('electron')
    fs.symlinkSync(path.dirname(executablePath), path.join(tmp, 'MacOS'), 'dir')
    require('../desktop/stage.cjs').stage(
      resources,
      path.resolve('target/debug/e0d'),
      path.resolve('dist'),
    )
    require('./provider.cjs').fixture(mock, provider)
    const git = (...args) =>
      require('node:child_process')
        .execFileSync(
          '/usr/bin/git',
          [
            '-c',
            'user.name=e0',
            '-c',
            'user.email=test@localhost',
            '-c',
            'core.hooksPath=/dev/null',
            ...args,
          ],
          {
            cwd: repo,
            env: { HOME: tmp, PATH: '/usr/bin:/bin', GIT_CONFIG_NOSYSTEM: '1' },
            encoding: 'utf8',
          },
        )
        .trim()
    git('init', '-b', 'main')
    fs.writeFileSync(path.join(repo, 'task.txt'), '普通文件')
    git('add', 'task.txt')
    git('commit', '-m', '隔离基线')
    app = await _electron.launch({
      executablePath,
      cwd: tmp,
      args: [path.join(resources, 'app'), '--isolated'],
      env: {
        HOME: tmp,
        TMPDIR: tmp,
        PATH: mock,
        [provider === 'codex' ? 'OPENAI_API_KEY' : 'ANTHROPIC_API_KEY']: 'fixture-not-a-credential',
      },
      timeout: 14000,
    })
    await app.evaluate(installW9Dialogs)
    // 系统目录框先取消，再选非仓库目录，最后选定仓库。
    await app.evaluate(
      ({ dialog }, picks) => {
        dialog.showOpenDialog = async () => {
          const filePaths = picks.shift()
          return { canceled: !filePaths.length, filePaths }
        }
      },
      [[], [mock], [repo]],
    )
    const decisions = () => app.evaluate(({ dialog }) => dialog.decisions)
    const baseline = git('rev-parse', 'HEAD')
    const page = await app.firstWindow()
    page.setDefaultTimeout(20000)
    const click = (name) => page.getByRole('button', { name, exact: true }).click()
    await page.getByText('本机服务已连接').waitFor()
    await page.fill('#name', '普通交付')
    await click('创建项目')
    await page.locator('#neuralEmpty').waitFor()
    const bot = provider === 'claude'
    if (bot) {
      await page.click('#showBots')
      await click('启用 Bot')
      await click('添加目标')
    }
    await page.fill('#text', '补充操作说明')
    await click(bot ? '确认目标' : '创建任务')
    if (bot) await click('采用')
    await page.locator('#neuralViewport[data-outer="1"]').waitFor()
    await openTask(page, '补充操作说明')
    await click('修改任务')
    await page.fill('#editScope', 'task.txt')
    await page.fill('#editAcceptance', '增加一段')
    await click('保存修订')
    await page.locator('#editor').waitFor({ state: 'hidden' })
    await click('列为待办')
    await click('项目仓库')
    await click('选择仓库')
    await page.locator('#bindRepository:enabled').waitFor()
    assert.equal(await page.locator('#repositoryError').innerText(), '')
    await page.getByText(/^选择本机 Git 仓库的根目录/).waitFor()
    await click('选择仓库')
    await page.locator('#repositoryError', { hasText: '不是 Git 仓库' }).waitFor()
    assert.equal(await page.getByRole('button', { name: '准备独占工作树' }).count(), 0)
    await click('选择仓库')
    const bound = page.locator('#repositoryInfo')
    for (const line of ['路径 · ' + repo, '目标分支 · main', '基线提交 · ' + baseline])
      await bound.getByText(line, { exact: true }).waitFor()
    await page.locator('#repositoryDialog [data-close]').click()
    await click('准备独占工作树')
    const choose = async (hint, model) => {
      const input = page.getByPlaceholder(hint)
      await input.locator('xpath=preceding-sibling::select[1]').selectOption(provider)
      await input.fill(model)
    }
    await choose(/单卡执行模型/, 'fixture')
    // 等待本人操作的两个阶段都要有取消入口，避免租约到期后无法离开。
    await page.getByRole('button', { name: '取消本次准备', exact: true }).waitFor()
    await click('确认受管执行')
    await choose(/独立复核模型/, 'review-pass')
    await page.getByRole('button', { name: '取消此候选', exact: true }).waitFor()
    await click('确认独立复核')
    const approve = page.getByRole('button', { name: '批准合入与签收', exact: true })
    await approve.waitFor()
    await page.locator('#toast').waitFor({ state: 'hidden' })
    const initial = await decisions()
    assert.equal(initial.length, 3)
    assert.ok(initial[0].endsWith('仓库 "' + repo + '"\n基线 ' + baseline))
    const summary = page.getByText('查看受管执行证据', { exact: true })
    const evidence = page.locator('#feed details').filter({ hasText: '尝试号 · ' })
    const snapshot = async () => ({
      execution: await evidence.getByText(/ · 请求 fixture · 实报 /).innerText(),
      verdict: await evidence.getByText('独立复核 · 通过', { exact: true }).innerText(),
      ids: await evidence.getByText(/^尝试号 · /).innerText(),
      review: await evidence.getByText(/ \/ review-pass · /).innerText(),
      check: await evidence.getByText(/^文本差异 v2/).innerText(),
      passed: await evidence.getByText('文本测试通过', { exact: true }).innerText(),
    })
    const pending = async () => {
      await summary.click()
      const proof = await snapshot()
      assert.equal(await evidence.getByText(/^(交付回执|临时主线) · /).count(), 0)
      return proof
    }
    const before = await pending()
    const binding = before.review.split(' · ').at(-1)
    assert.match(binding, /^[a-f0-9]{64}$/)
    assert.equal(before.review, provider + ' / review-pass · ' + binding)
    assert.ok(before.check.endsWith(' · ' + binding))
    assert.match(before.ids, /^尝试号 · \S+ · 候选号 · \S+$/)
    const [, attempt, , candidate] = before.ids.split(' · ')
    await summary.click()
    assert.equal(before.execution, provider + ' · 请求 fixture · 实报 fixture')
    assert.ok(initial[1].includes('执行尝试 "' + attempt + '" · "' + provider + '" / "fixture"'))
    assert.ok(initial[2].includes('独立复核 · "' + provider + '" / "review-pass"'))
    assert.ok(initial[2].includes(binding))
    await approve.click()
    await page.locator('#toast', { hasText: '已拒绝操作' }).waitFor()
    assert.equal(git('rev-parse', 'HEAD'), baseline)
    const trees = git('worktree', 'list', '--porcelain').split('\n\n')
    assert.equal(trees.length, 2)
    const candidateHead = trees[1].match(/^HEAD ([a-f0-9]+)$/m)?.[1]
    assert.ok(candidateHead && candidateHead !== baseline)
    const readMain = () => fs.readFileSync(path.join(repo, 'task.txt'), 'utf8')
    assert.equal(readMain(), '普通文件')
    verifyReview(initial[2], binding, {
      attempt,
      candidate,
      base: baseline,
      head: candidateHead,
      tree: git('rev-parse', candidateHead + '^{tree}'),
      file: 'task.txt',
      reviewer: [provider, 'review-pass'],
      test: before.check.split(' · ')[0],
    })
    // 重载清除已展开过的证据缓存，重新向服务读取拒绝后的状态。
    const [detail] = (await decisions()).slice(initial.length)
    assert.ok(detail.includes('执行 ' + attempt + '\n候选 ' + candidate + '\n'))
    assert.ok(detail.includes(baseline + ' → ' + candidateHead))
    await page.reload()
    await page.locator('.neuralTag.task').click()
    await approve.waitFor()
    assert.ok(detail.includes('task.txt 追加受管候选'))
    assert.deepEqual(await pending(), before)
    assert.equal(readMain(), '普通文件')
    assert.equal(git('rev-parse', 'HEAD'), baseline)
    await approve.click()
    await page.locator('#ratio', { hasText: '1 / 1' }).waitFor()
    await page.locator('#neuralViewport[data-outer="1"]').waitFor()
    assert.equal(await page.locator('#neuralBadges .task').count(), 0)
    await click('关闭详情')
    const delivered = await findTask(page, '已交付')
    assert.equal(await delivered.count(), 1)
    await delivered.filter({ hasText: '已交付' }).click()
    await page.getByText('查看受管执行证据', { exact: true }).click()
    await page.getByText('已回收工作树', { exact: true }).waitFor()
    const receipt = await page.getByText(/^交付回执 · /).innerText()
    const ids = await page.getByText(/^尝试号 · /).innerText()
    assert.deepEqual(await decisions(), [...initial, detail, detail])
    assert.deepEqual(await snapshot(), before)
    assert.equal(ids, before.ids)
    assert.equal(git('rev-parse', 'HEAD'), candidateHead)
    assert.equal(readMain(), '普通文件\n受管候选\n')
    const cardDetail = page.locator('#feed > article:first-child > p:first-of-type')
    const cleanup = await cardDetail.innerText()
    verifyDelivery(await evidence.locator('p').allInnerTexts(), candidateHead, attempt, cleanup)
    assert.match(ids, /^尝试号 · \S+ · 候选号 · \S+$/)
    await page.reload()
    await openTask(page, '已交付')
    await page.getByText('查看受管执行证据', { exact: true }).click()
    const proof = page.locator('#feed details').filter({ hasText: receipt })
    await proof.getByText('已回收工作树', { exact: true }).waitFor()
    assert.deepEqual(await snapshot(), before)
    assert.equal(
      await proof.getByText('普通文本已交付，生效版本效果待验证', { exact: true }).count(),
      Number(bot),
    )
    await proof.getByText('生效版本效果待验证', { exact: true }).waitFor()
    await proof.getByText('task.txt 追加受管候选', { exact: true }).waitFor()
    const restored = await cardDetail.innerText()
    assert.equal(restored, cleanup)
    assert.equal(git('rev-parse', 'HEAD'), candidateHead)
    assert.equal(readMain(), '普通文件\n受管候选\n')
    verifyDelivery(await proof.locator('p').allInnerTexts(), candidateHead, attempt, restored)
    const text = await proof.innerText()
    for (const value of [
      ids,
      provider + ' · 请求 fixture · 实报 fixture',
      provider + ' / review-pass · ' + binding,
      '文本测试通过',
      git('rev-parse', 'HEAD'),
      '生效版本效果待验证',
    ])
      assert.ok(text.includes(value), value)
    assert.equal(git('rev-list', '--count', 'HEAD'), '2')
    assert.equal(git('worktree', 'list', '--porcelain').split('worktree ').length, 2)
  })
}

// 神经网络使用真实 Electron 窗口，交给桌面验收进程串行运行。
require('./network.cjs')

// 父进程桌面复测。每次启动仍由 --isolated 创建空根，禁止向主进程注入已有数据目录。
test('J2b 整包窗口核对运行版本、服务、桥、样式及新卡重载', { timeout: 120000 }, async (t) => {
  const fs = require('node:fs')
  const { join } = path
  const { digest, installation } = require('./j2b-install.cjs')
  const { stable, trial, activate, recover } = installation(t)
  async function open(pkg) {
    const app = await _electron.launch({
      executablePath: join(pkg.root, 'Contents/MacOS/Electron'),
      args: [pkg.app, '--isolated'],
      env: { ...pkg.env, TMPDIR: pkg.cwd },
      timeout: 15000,
    })
    try {
      const page = await app.firstWindow()
      page.setDefaultTimeout(8000)
      await page.getByText('本机服务已连接').waitFor()
      assert.equal(
        fs.realpathSync(require('node:url').fileURLToPath(page.url())),
        fs.realpathSync(join(pkg.app, 'dist/index.html')),
      )
      await page.fill('#name', '隔离安装')
      await page.getByRole('button', { name: '创建项目', exact: true }).click()
      await page.locator('#neuralEmpty').waitFor()
      await page.fill('#text', '核对切换')
      await page.getByRole('button', { name: '创建任务', exact: true }).click()
      const point = page.locator('#neuralViewport[data-outer="1"][data-tasks="1"]')
      async function readCard() {
        await point.waitFor()
        const result = await findTask(page, '核对切换')
        assert.equal(await result.count(), 1)
        assert.match(await result.innerText(), /核对切换/)
        const id = await result.getAttribute('data-task-ids')
        assert.ok(id)
        await page.keyboard.press('Escape')
        return id
      }
      const id = await readCard()
      await page.reload()
      assert.equal(await readCard(), id)
      assert.equal(
        await page.evaluate(() =>
          getComputedStyle(document.documentElement).getPropertyValue('--installation').trim(),
        ),
        pkg === trial ? 'trial' : '',
      )
      await page.click('#versions')
      await page.getByText(digest(pkg.file), { exact: false }).waitFor()
      const info = await page.locator('#components').innerText()
      for (const component of [
        '桌面 ' + pkg.version,
        'Electron ' + require('electron/package.json').version,
        digest(join(pkg.app, 'runtime/claude.mjs')),
      ])
        assert.ok(info.includes(component), component)
      t.diagnostic('窗口重载通过 ' + pkg.version + ' ' + pkg.sha)
    } finally {
      await app.close()
    }
  }
  await open(recover())
  await activate(open)
  assert.equal(recover(), trial)
  fs.appendFileSync(join(trial.app, 'dist/main.css'), '/* 损坏 */')
  assert.equal(recover(), stable)
  await open(recover())
})

test('R7 神经网络设置换号、双端审批与实际交接', { timeout: 60000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-r7-'))
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  const home = path.join(tmp, 'home')
  fs.mkdirSync(home)
  const bin = path.join(tmp, 'tools')
  fs.mkdirSync(bin)
  for (const provider of ['codex', 'claude']) require('./provider.cjs').fixture(bin, provider)
  app = await _electron.launch({
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    env: {
      HOME: home,
      TMPDIR: tmp,
      PATH: bin,
      E0_TEST_CLAUDE_SUBSCRIPTION: '1',
      OPENAI_API_KEY: 'synthetic',
      ANTHROPIC_API_KEY: 'synthetic',
      ANTHROPIC_AUTH_TOKEN: 'synthetic',
    },
  })
  await app.evaluate(({ dialog }) => {
    globalThis.approvals = []
    dialog.showMessageBox = async (_, options) => {
      globalThis.approvals.push(options.detail)
      return { response: options.buttons.indexOf('继续登录') >= 0 ? 1 : 2 }
    }
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(12000)
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  const status = (hasText) => page.locator('#accountText', { hasText }).waitFor()
  await page.getByText('本机服务已连接').waitFor()
  await page.fill('#name', '订阅演练')
  await click('创建项目')
  await page.locator('#neuralEmpty').waitFor()
  await click('应用与项目设置')
  await page.click('#loginCodex')
  await status(/ChatGPT 已登录.*plus/)
  const roots = fs
    .readdirSync(tmp)
    .filter((name) => fs.existsSync(path.join(tmp, name, 'codex-account')))
  assert.equal(roots.length, 1)
  const root = path.join(tmp, roots[0])
  const sent = () =>
    fs
      .readdirSync(root)
      .filter((name) => name.startsWith('session-') && fs.existsSync(path.join(root, name, 'sent')))
  const changed = path.join(root, 'codex-account', 'changed')
  fs.writeFileSync(changed, '1')
  await page.click('#queryAccounts')
  await status('账号已变')
  fs.unlinkSync(changed)
  await page.click('#loginCodex')
  await status('登录完成')
  fs.writeFileSync(
    path.join(root, 'claude-fixture.json'),
    JSON.stringify({
      provider: 'claude',
      account: {
        email: 'mock@invalid',
        organization: 'offline',
        subscriptionType: 'max',
        apiProvider: 'firstParty',
        tokenSource: 'claude.ai',
      },
      model: 'fixture',
      sdk: true,
      remaining: 1,
      extraUsage: false,
      paidFallback: false,
      extraCostCeiling: 0,
      issued: Date.now(),
      expires: Date.now() + 90000,
    }),
  )
  await page.click('#queryAccounts')
  await status(
    /ChatGPT 已登录 · plus[\s\S]*已用 42%[\s\S]*终端 Codex[\s\S]*已用 87%[\s\S]*Claude 本机 已登录 · max[\s\S]*剩余 1/,
  )
  assert.doesNotMatch(await page.innerText('#accountText'), /mock@|synthetic/)
  assert.equal(sent().length, 0)
  await page.click('#closePrefs')
  await page.fill('#text', '离线派发核对')
  await click('创建任务')
  await openTask(page, '离线派发核对')
  await click('分析任务')
  await page.getByPlaceholder('要发送给模型的内容').waitFor()
  for (const [provider, model, count] of [
    ['codex', 'missing-window', 0],
    ['codex', 'fixture', 1],
    ['claude', 'fixture', 2],
  ]) {
    await page.selectOption('#provider', provider)
    await page.fill('#model', model)
    await page.fill('#text', '合成输入')
    await click('提交分析')
    const receipt = page
      .locator('article[data-event^="analysis-"]', { hasText: provider + ' · ' })
      .filter({ hasText: count ? '已完成' : '用量窗口缺失' })
    await receipt.first().waitFor()
    assert.match(await receipt.first().innerText(), /入队收据/)
    assert.equal(sent().length, count)
  }
  const approvals = await app.evaluate(() => globalThis.approvals)
  assert.equal(approvals.length, 5)
  assert.doesNotMatch(JSON.stringify(approvals), /mock@|synthetic/)
})

test('神经网络空项目底栏直接问模型，拒绝不丢稿，确认后显示完整回复', { timeout: 30000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-model-'))
  const tools = fs.mkdtempSync(path.join(tmp, 'provider-'))
  require('./provider.cjs').fixture(tools, 'codex')
  const app = await _electron.launch({
    env: { ...process.env, PATH: tools, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
  })
  t.after(async () => {
    await app.close()
    fs.rmSync(tmp, { recursive: true, force: true })
  })
  await app.evaluate(({ dialog }) => {
    let first = true
    dialog.showMessageBox = async (_, options) => {
      if (!options.detail.includes('项目提问') || !options.detail.includes('合成输入'))
        throw Error('确认内容缺失')
      if (first) {
        first = false
        return { response: 0 }
      }
      return { response: 2 }
    }
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(9000)
  await page.fill('#name', '直接提问')
  await page.getByRole('button', { name: '创建项目' }).click()
  await page.locator('#neuralEmpty').waitFor()
  await page.click('#quickAsk')
  await page.locator('#desk[data-pane=log] #analysis').waitFor()
  await page.fill('#model', 'fixture')
  await page.fill('#text', '合成输入')
  await page.click('#send')
  await page.locator('#toast', { hasText: '已拒绝' }).waitFor()
  assert.equal(await page.inputValue('#text'), '合成输入')
  await page.click('#send')
  await page.locator('#feed .thread .answer', { hasText: '最终回复' }).waitFor()
  assert.equal(await page.locator('#feed .thread .answer').count(), 1)
  assert.equal(await page.inputValue('#text'), '')
  await page.selectOption('#mode', 'note')
  await page.locator('#analysis').waitFor({ state: 'hidden' })
  await page.click('#quickAsk')
  await page.locator('#feed .thread .answer', { hasText: '最终回复' }).waitFor()
})
