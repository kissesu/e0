const { test } = require('node:test'),
  assert = require('node:assert/strict')
const { _electron } = require('playwright-core')
const path = require('node:path')

// 新建或打开项目后先进入项目讨论，建卡前切到建任务。
async function taskMode(page) {
  await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
  await page.selectOption('#mode', 'task')
  await page.getByPlaceholder('输入任务标题').waitFor()
}
// 缩到最小窗口宽度，后续步骤都在这个尺寸下操作。
async function narrow(app, page) {
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].setSize(1024, 700))
  await page.waitForFunction(() => innerWidth <= 1024)
}
// 面板或对话框停稳后应完整落在窗口内，页面不出现横向滚动。
async function fits(page, selector) {
  const panel = page.locator(selector)
  await panel.waitFor()
  const box = await panel.evaluate(async (el) => {
    await Promise.allSettled(el.getAnimations().map((a) => a.finished))
    const { left, top, right, bottom } = el.getBoundingClientRect()
    return { left, top, right, bottom, W: innerWidth, H: innerHeight, page: document.body.scrollWidth }
  })
  const inside = box.left >= 0 && box.top >= 0 && box.right <= box.W && box.bottom <= box.H
  assert.ok(inside && box.page <= box.W, selector + ' 超出窗口 ' + JSON.stringify(box))
}
// 建立临时仓库，并在测试主进程代替系统目录框选定它。
async function pickRepository(app, repo) {
  const git = (...args) =>
    require('node:child_process').execFileSync(
      '/usr/bin/git',
      ['-c', 'user.name=e0', '-c', 'user.email=test@localhost', ...args],
      { cwd: repo, env: { HOME: repo, PATH: '/usr/bin:/bin', GIT_CONFIG_NOSYSTEM: '1' } },
    )
  require('node:fs').mkdirSync(repo)
  git('init', '-b', 'main')
  require('node:fs').writeFileSync(path.join(repo, 'task.txt'), '普通文件')
  git('add', 'task.txt')
  git('commit', '-m', '隔离基线')
  await app.evaluate(({ dialog }, repo) => {
    dialog.showOpenDialog = async () => ({ canceled: false, filePaths: [repo] })
  }, repo)
  return git
}
// 已移除的演练流水线不应在任何面板留下入口。
const removed = /演练|样例|模拟|保温|仅允许测试|批准合入|签收|退回|自主运行/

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
// 左栏计数来自当前快照，等到预期数量再继续。
async function counted(page, needs, failures) {
  await page.locator('#showInbox[data-count="' + needs + '"]').waitFor()
  await page.locator('#showFailures[data-count="' + failures + '"]').waitFor()
}
// 打开左栏的一个列表，核对标题和内容。
async function waiting(page, entry, title, text) {
  await page.click(entry)
  await page.locator('#sideTitle', { hasText: title }).waitFor()
  await page.locator('#waitingNet', { hasText: text }).waitFor()
}
test(
  '桌面空库启动、建卡、准备与取消、Bot 提案、草稿、查找与重载，各面板没有演练入口',
  { timeout: 90000 },
  async (t) => {
    const fs = require('node:fs')
    const tmp = fs.realpathSync(fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-e2e-')))
    // 搜索路径不含模型程序，登录只走到失败提示，不会启动本机 Codex。
    const app = await _electron.launch({
      env: { ...process.env, PATH: '/usr/bin:/bin', TMPDIR: tmp },
      executablePath: require('electron'),
      args: [path.resolve('.'), '--isolated'],
      timeout: 14000,
    })
    t.after(async () => {
      await app.close()
      fs.rmSync(tmp, { recursive: true, force: true })
    })
    // 记录系统确认框。各项操作点击后直接执行，全程不应出现。
    await app.evaluate(({ dialog }) => {
      globalThis.decisions = []
      dialog.showMessageBox = async (_, options) => {
        globalThis.decisions.push(options.message)
        return { response: 0 }
      }
    })
    await pickRepository(app, path.join(tmp, 'repo'))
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
    const clean = async (panel) =>
      assert.doesNotMatch(await page.locator('body').innerText(), removed, panel)
    try {
      await page.getByText('本机服务已连接').waitFor()
      await shot('welcome')
      await clean('欢迎页')
      await page.fill('#name', '界面质量')
      await click('创建项目')
      await page.locator('#neuralEmpty').waitFor()
      await clean('空项目')

      await click('设置')
      await page.locator('#pref-reduceMotion').waitFor()
      await clean('设置')
      await page.click('#loginCodex')
      await page.locator('#accountText', { hasText: '登录未完成' }).waitFor()
      assert(await page.locator('#queryAccounts').isEnabled())
      assert.equal(await page.locator('#loginCodex').innerText(), '登录或更换 ChatGPT 账号')
      for (const value of ['1', '0']) {
        await page.selectOption('#pref-reduceMotion', value)
        await page.waitForFunction(async (value) => {
          const p = document.querySelector('#projects').value
          const { items } = await window.e0.settings(p)
          return items.find((x) => x.key === 'reduceMotion').value === Number(value)
        }, value)
      }
      await page.click('#closePrefs')

      await page.click('#versions')
      await page.locator('#components', { hasText: 'Rust 服务' }).waitFor()
      assert.equal(await page.locator('#components button').count(), 0)
      await clean('版本与更新日志')
      await page.locator('#installation [data-close]').click()

      await taskMode(page)
      await clean('建任务')
      await page.fill('#text', '避免任务之间的连线遮挡标题')
      await click('创建任务')
      await openTask(page, '避免任务之间的连线遮挡标题')
      await clean('待定任务')
      await click('列为待办')
      await click('项目仓库')
      await click('选择仓库')
      await page.locator('#repositoryInfo', { hasText: '目标分支 · main' }).waitFor()
      await clean('项目仓库')
      await page.locator('#repositoryDialog [data-close]').click()
      // 页面还停在旧修订时点击开始，只提示刷新，不执行旧目标。
      await page.getByRole('button', { name: '开始执行', exact: true }).waitFor()
      const attempt = await page.evaluate(async () => {
        const old = [...document.querySelectorAll('#feed button')].find(
          (b) => b.innerText === '开始执行',
        )
        const p = document.querySelector('#projects').value
        const [task] = (await window.e0.read(p, {})).tasks
        const { id, rev, title, acceptance, priority } = task
        const change = {
          id,
          rev,
          title,
          acceptance,
          priority,
          scope: 'task.txt',
          parent: null,
          deps: [],
        }
        await window.e0.edit(p, change)
        old.click()
        await new Promise((resolve) => setTimeout(resolve, 400))
        return (await window.e0.read(p, {})).tasks[0].attempt
      })
      assert.equal(attempt, null)
      await page.locator('#toast', { hasText: '任务修订已变化，请刷新后重试' }).waitFor()
      await click('列为待办')
      await click('准备独占工作树')
      await page.getByRole('button', { name: '取消本次准备', exact: true }).waitFor()
      await clean('工作树就绪')
      await click('关闭详情')
      const node = page.locator('.neuralTag.task').first()
      await node.hover()
      await page.locator('#neuralTip', { hasText: '工作树就绪' }).waitFor()
      await shot('network-ready')
      await page.emulateMedia({ reducedMotion: 'reduce' })
      await page.click('#hold')
      await page.locator('#hold[aria-pressed="true"]').waitFor()
      await page.click('#hold')
      await page.locator('#hold[aria-pressed="false"]').waitFor()
      await page.emulateMedia({ reducedMotion: 'no-preference' })
      await node.click()
      await page.locator('#feed article h3', { hasText: '避免任务之间的连线遮挡标题' }).waitFor()
      await click('取消本次准备')
      await page.getByRole('button', { name: '重开修订并重新验证', exact: true }).waitFor()
      await click('关闭详情')
      // 本人取消的准备既不算失败，也不需要处理，从查找回到原卡。
      await counted(page, 0, 0)
      await waiting(page, '#showInbox', '需要你', '没有需要你处理的事项')
      await clean('需要你')
      await waiting(page, '#showFailures', '技术失败', '没有技术失败')
      await clean('技术失败')
      await openTask(page, '避免任务之间的连线遮挡标题')
      await page.locator('#feed > article:first-child > .tag', { hasText: '已中止' }).waitFor()
      assert.equal(await page.locator('#feed .tag', { hasText: '技术失败' }).count(), 0)
      await page.getByText('查看执行证据', { exact: true }).click()
      await page.getByText(/^尝试号 · /).waitFor()
      await clean('执行证据')
      await click('关闭详情')

      await page.click('#showBots')
      await clean('领域 Bot')
      const bot = page.locator('.botCard', { hasText: '通用 Bot' })
      await bot.locator('input[type=checkbox]').check()
      await bot.getByText('添加目标', { exact: true }).click()
      await page.getByPlaceholder('输入希望 Bot 跟进的目标').waitFor()
      await clean('确认目标')
      await page.fill('#text', '复核卡片长标题在窄屏中的换行')
      await click('确认目标')
      const proposalTitle = await page.locator('#feed article.suggest h3').innerText()
      await clean('提案')
      await page.locator('#send:enabled').waitFor()
      await counted(page, 1, 0)
      await page.click('#showInbox')
      await page.locator('#waitingNet button', { hasText: proposalTitle }).click()
      await page.locator('#desk[data-pane="log"] #feed article.suggest:focus').waitFor()
      await click('采用')
      await page.locator('#feed article.suggest').waitFor({ state: 'hidden' })
      await page.click('#showBots')
      await bot.getByText('查看任务', { exact: true }).click()
      await page.locator('#botLinks button', { hasText: '提案来源' }).click()
      await page
        .locator('#desk[data-pane="card"] #feed article:first-child h3', { hasText: proposalTitle })
        .waitFor()
      await page.selectOption('#mode', 'task')
      await page.getByPlaceholder('输入任务标题').waitFor()
      await click('设为主责')
      await page.getByText('通用 Bot · 主责', { exact: true }).waitFor()
      await click('解除责任')
      await page.getByRole('button', { name: '解除责任' }).waitFor({ state: 'hidden' })
      const suggestions = await findTask(page, '窄屏换行')
      assert.equal(await suggestions.count(), 1)
      await suggestions.click()

      await click('分析任务')
      await page.getByPlaceholder('要发送给模型的内容').waitFor()
      await clean('分析任务')
      await click('关闭详情')
      await page.getByPlaceholder('输入任务标题').waitFor()
      await page.fill('#text', '未提交的草稿')
      await page.waitForTimeout(500)
      await page.reload()
      await taskMode(page)
      await page.waitForFunction(() => document.querySelector('#text').value === '未提交的草稿')
      await shot('network-draft')
      await click('项目记忆')
      await page.locator('#memoryControls').waitFor()
      await clean('项目记忆')
      await narrow(app, page)
      await fits(page, '#desk[data-pane="memory"] .side')
      await shot('small')
      for (const [entry, pane] of [
        ['#showChat', 'chat'],
        ['#showInbox', 'inbox'],
        ['#showFailures', 'failures'],
        ['#showBots', 'bots'],
        ['#showFeed', 'log'],
      ]) {
        await page.click(entry)
        await fits(page, '#desk[data-pane="' + pane + '"] .side')
        await clean('窄窗口 ' + pane)
      }
      await openTask(page, '窄屏换行')
      await fits(page, '#desk[data-pane="card"] .side')
      for (const [entry, dialog, close] of [
        ['#openPrefs', '#preferences', '#closePrefs'],
        ['#versions', '#installation', '#installation [data-close]'],
      ]) {
        await page.click(entry)
        await fits(page, dialog)
        await page.click(close)
      }
      assert.deepEqual(await app.evaluate(() => globalThis.decisions), [])
      assert.deepEqual(errors, [])
    } catch (err) {
      console.log(errors, (await page.locator('body').innerText()).slice(-640))
      await shot('failure')
      throw err
    }
  },
)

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
  await taskMode(page)
  const original = await page.evaluate(async () => {
    const p = document.querySelector('#projects').value
    const deps = []
    for (const title of ['前置一', '前置二']) deps.push((await window.e0.create(p, { title })).id)
    const args = {
      title: '未确认的卡',
      priority: 3,
      parent: null,
      deps,
    }
    const { rev } = await window.e0.draft(p, { mode: 'task' })
    await window.e0.saveDraft(p, { mode: 'task', text: args.title, rev })
    const request = await window.e0.reserveSubmission(p, { target: 'create', args })
    return { id: (await window.e0.create(p, args, request)).id, deps }
  })
  await page.reload()
  await taskMode(page)
  await page.waitForFunction(() => document.querySelector('#text').value === '未确认的卡')
  assert.deepEqual(
    await page.locator('#depends').evaluate((s) => Array.from(s.selectedOptions, (o) => o.value)),
    original.deps,
  )
  assert.equal(await page.inputValue('#priority'), '3')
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
  await taskMode(page)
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
  await taskMode(page)
  await page.waitForFunction(() => document.querySelector('#text').value === '重载前最后一次输入')
  await page.click('#search')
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
  await page.fill('#name', '长列表阅读')
  await page.getByRole('button', { name: '创建项目', exact: true }).click()
  await taskMode(page)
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

// 用合成的剪贴板事件粘贴，不改动系统剪贴板。
async function paste(page, name, type, base64) {
  await page.evaluate(
    ([name, type, base64]) => {
      const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0))
      const clipboardData = new DataTransfer()
      clipboardData.items.add(new File([bytes], name, { type }))
      document
        .querySelector('#text')
        .dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }))
    },
    [name, type, base64],
  )
}
const pixel =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='

// 项目讨论由 e0d 启动本机客户端。替身排在搜索路径最前，记录收到的内容，不会用到真实模型。
// 临时目录中的 think、hold、loose 等文件控制替身，含义见 discussion.cjs。
function discussionTools(tmp) {
  return require('./discussion.cjs').tools(path.join(tmp, 'tools'))
}
const lastCall = (tmp) => require('./discussion.cjs').calls(tmp).at(-1)
// 停止按钮消失后，本轮才算结束，可以继续发送。
const settled = (page) => page.locator('#chatStop').waitFor({ state: 'hidden' })
// 强制结束桌面启动的 e0d，由桌面自动重启。
function killService(app) {
  const { execFileSync } = require('node:child_process')
  const pid = execFileSync('/usr/bin/pgrep', ['-P', String(app.process().pid), 'e0d'], {
    encoding: 'utf8',
  })
  process.kill(Number(pid.trim()), 'SIGKILL')
}
// 从讨论面板绑定仓库，目录框由 pickRepository 代替。
async function bindFromChat(page, repo) {
  await page.click('#openRepository')
  await page.getByRole('button', { name: '选择仓库', exact: true }).click()
  await page.locator('#repositoryInfo', { hasText: '路径 · ' + repo }).waitFor()
  await page.locator('#repositoryDialog [data-close]').click()
}

test('项目记忆随讨论提供给模型，编辑、删除和关闭检索后不再提供', { timeout: 45000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-memory-'))
  const tools = discussionTools(tmp)
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, PATH: tools, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(8500)
  page.on('dialog', (dialog) => dialog.accept())
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  const item = (text) => page.locator('#memoryControls .memItem', { hasText: text })
  let replies = 0
  const discuss = async (text) => {
    await page.click('#showChat')
    await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
    await page.fill('#text', text)
    await page.click('#send')
    await page.locator('.msg.assistant', { hasText: '最终回复' }).nth(replies++).waitFor()
    await settled(page)
    const sent = lastCall(tmp)
    assert.equal(sent.text, text)
    return sent.system
  }
  await page.getByText('本机服务已连接').waitFor()
  await page.fill('#name', '项目记忆核对')
  await click('创建项目')
  await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()

  await page.click('#showMemory')
  await page.getByPlaceholder(/^例如：回答尽量简短/).fill('合成偏好甲')
  await click('记住')
  await item('合成偏好甲').waitFor()
  assert.match(await discuss('讨论一'), /- 合成偏好甲/)

  await page.click('#showMemory')
  await item('合成偏好甲').getByRole('button', { name: '编辑' }).click()
  await page.locator('#memoryControls .memText input').fill('合成偏好乙')
  await click('保存')
  await item('合成偏好乙').waitFor()
  assert.equal(await item('合成偏好甲').count(), 0)
  const corrected = await discuss('讨论二')
  assert.match(corrected, /- 合成偏好乙/)
  assert.doesNotMatch(corrected, /合成偏好甲/)

  // 另一条走底部输入框记下，搜索只留下匹配项，删除后讨论不再带上。
  await page.selectOption('#mode', 'remember')
  await page.getByPlaceholder('输入仅本项目使用的偏好').waitFor()
  await page.fill('#text', '临时约定丙')
  await page.click('#send')
  await page.waitForFunction(
    () => !document.querySelector('#send').disabled && !document.querySelector('#text').value,
  )
  await page.click('#showMemory')
  await item('临时约定丙').waitFor()
  await page.getByPlaceholder('搜索记忆').fill('临时约定')
  await item('合成偏好乙').waitFor({ state: 'detached' })
  await item('临时约定丙').getByRole('button', { name: '删除' }).click()
  await item('临时约定丙').waitFor({ state: 'detached' })
  const kept = await discuss('讨论三')
  assert.match(kept, /- 合成偏好乙/)
  assert.doesNotMatch(kept, /临时约定丙/)

  await page.click('#showMemory')
  await page.getByLabel('允许检索记忆').uncheck()
  await page.getByText('记忆检索已关闭。').waitFor()
  assert.equal(await page.locator('#memoryControls .memItem').count(), 0)
  assert.doesNotMatch(await discuss('讨论四'), /合成偏好/)
})

test(
  '窄窗口备份、导出、恢复与切换，失败时说明原因且数据不变，数据打不开后可从备份恢复',
  { timeout: 210000 },
  async (t) => {
    const fs = require('node:fs')
    const tmp = fs.realpathSync(fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-backup-')))
    let app
    t.after(async () => {
      try {
        await app?.close()
      } finally {
        fs.rmSync(tmp, { recursive: true, force: true })
      }
    })
    app = await _electron.launch({
      env: { ...process.env, PATH: '/usr/bin:/bin', TMPDIR: tmp },
      executablePath: require('electron'),
      args: [path.resolve('.'), '--isolated'],
      timeout: 14000,
    })
    const page = await app.firstWindow()
    const errors = []
    page.setDefaultTimeout(12000)
    page.on('pageerror', (e) => errors.push(e.message))
    page.on('dialog', (dialog) => dialog.accept())
    const pick = (dir) =>
      app.evaluate(({ dialog }, dir) => {
        dialog.showOpenDialog = async () => ({ canceled: !dir, filePaths: dir ? [dir] : [] })
      }, dir)
    const box = page.locator('#backupDialog')
    const said = (text) => page.locator('#backupState', { hasText: text }).waitFor()
    const inside = (name) => box.getByRole('button', { name, exact: true })
    const create = async (title) => {
      await taskMode(page)
      await page.fill('#text', title)
      await page.click('#send')
      await page.waitForFunction(
        () => !document.querySelector('#send').disabled && !document.querySelector('#text').value,
      )
    }
    const titles = async () => {
      await page.locator('#desk').waitFor()
      return page.evaluate(async () => {
        const { tasks } = await window.e0.read(document.querySelector('#projects').value)
        return tasks.map((task) => task.title).sort()
      })
    }
    // 左栏按钮再点一次会收起面板，已打开时不点。
    const memories = async (text) => {
      if (!(await page.locator('#desk[data-pane="memory"]').count())) await page.click('#showMemory')
      await page.locator('#memoryControls', { hasText: text }).waitFor()
    }
    // 数据目录旁只有一份备份目录，窗口自己的目录不在其中。
    const root = path.join(
      tmp,
      fs.readdirSync(tmp).find((name) => /^e0-test-[^-]+$/.test(name)),
    )
    const store = root + '-Backups'
    const prepared = () =>
      path.join(
        store,
        fs.readdirSync(store).find((name) => name.startsWith('data-')),
      )

    // 空数据时，欢迎页也能打开备份列表。
    await page.getByText('本机服务已连接').waitFor()
    await narrow(app, page)
    await page.click('#openRestore')
    await page.locator('#backupList', { hasText: '还没有备份' }).waitFor()
    await fits(page, '#backupDialog')
    await inside('关闭').click()
    await page.fill('#name', '备份核对')
    await page.getByRole('button', { name: '创建项目', exact: true }).click()
    await create('备份前的任务')
    await page.selectOption('#mode', 'remember')
    await page.getByPlaceholder('输入仅本项目使用的偏好').waitFor()
    await page.fill('#text', '之后会遗忘的偏好')
    await page.click('#send')
    await memories('之后会遗忘的偏好')

    // 设置页：上次备份、立即备份、导出、取消导出，以及不能导出到数据目录。
    const last = (text) => page.locator('#backupLast', { hasText: text }).waitFor()
    await page.click('#openPrefs')
    await last('还没有备份')
    await page.click('#createBackup')
    await last('备份完成 · 项目 1 · 任务 1')
    await fits(page, '#preferences')
    await page.click('#closePrefs')
    await page.click('#openPrefs')
    await last('上次备份')
    await pick('')
    await page.click('#exportBackup')
    await page.locator('#exportBackup:enabled').waitFor()
    await last('上次备份')
    await pick(root)
    await page.click('#exportBackup')
    await last('请选择 e0 数据目录以外的位置')
    const out = path.join(tmp, '导出位置')
    fs.mkdirSync(out)
    await pick(out)
    await page.click('#exportBackup')
    await last('已导出到 ' + out)
    const [name] = fs.readdirSync(out)
    const exported = path.join(out, name)
    assert.equal(fs.statSync(exported).mode & 0o777, 0o700)
    await page.click('#closePrefs')

    // 备份之后遗忘记忆、新建任务，再从对话框另存一份。
    await memories('之后会遗忘的偏好')
    await page.locator('#memoryControls .memItem').getByRole('button', { name: '删除' }).click()
    await memories('还没有记忆')
    await page.click('#showChat')
    await create('备份后的任务')
    await page.click('#openPrefs')
    await page.click('#openBackups')
    await fits(page, '#backupDialog')
    await page.click('#createBackupHere')
    await said('备份完成 · 项目 1 · 任务 2')
    assert.equal(await box.locator('.backupItem').count(), 2)

    // 不是备份、内容损坏、来自更新版本：各自说明原因，当前数据不变。
    await pick(out)
    await page.click('#restoreFolder')
    await said('所选目录不是 e0 备份')
    const spoiled = path.join(tmp, '损坏的备份')
    fs.cpSync(exported, spoiled, { recursive: true })
    fs.truncateSync(path.join(spoiled, 'business.db'), 4096)
    await pick(spoiled)
    await page.click('#restoreFolder')
    await said('备份已损坏或不完整，原数据不变')
    const manifest = path.join(spoiled, 'manifest.json')
    fs.writeFileSync(
      manifest,
      JSON.stringify({ ...JSON.parse(fs.readFileSync(manifest, 'utf8')), format: 99 }),
    )
    await page.click('#restoreFolder')
    await said('备份来自更新版本的 e0')
    assert.equal(await page.locator('#backupPrepared').count(), 0)
    assert.deepEqual(await titles(), ['备份前的任务', '备份后的任务'].sort())

    // 从列表恢复后放弃，再从导出的文件夹恢复。
    await box.locator('.backupItem').last().getByRole('button', { name: '恢复' }).click()
    await said('已恢复到新目录并通过校验')
    await page.locator('#backupPrepared', { hasText: '项目 1 · 任务 1' }).waitFor()
    await inside('放弃').click()
    await said('已放弃')
    assert.equal(await page.locator('#backupPrepared').count(), 0)
    await pick(exported)
    await page.click('#restoreFolder')
    await said('已恢复到新目录并通过校验')
    await page.locator('#backupPrepared', { hasText: '切换前自动备份当前数据' }).waitFor()
    await fits(page, '#backupDialog')

    // 目录写不进去时没有切换，服务重新启动后说明原因，恢复出的数据仍可再次切换。
    fs.chmodSync(prepared(), 0o500)
    await inside('切换到这份数据').click()
    await said('没有切换数据，原数据不变')
    assert.deepEqual(await titles(), ['备份前的任务', '备份后的任务'].sort())
    fs.chmodSync(prepared(), 0o700)
    await inside('切换到这份数据').click()
    await said('已切换到')
    await page.locator('#backupKept', { hasText: store }).waitFor()
    await fits(page, '#backupDialog')
    await page.locator('#backupList', { hasText: '切换数据前自动备份' }).waitFor()
    await inside('关闭').click()
    await page.locator('#desk').waitFor()
    assert.deepEqual(await titles(), ['备份前的任务'])
    await memories('还没有记忆')

    // 业务库损坏后服务打不开。自动重试用尽时选择从备份恢复，只能打开备份列表。
    await app.evaluate(({ dialog }) => {
      dialog.showMessageBox = async (options) => {
        globalThis.offered = options.buttons
        return { response: 2 }
      }
    })
    const ruin = async (name) => {
      for (const suffix of ['-wal', '-shm']) fs.rmSync(path.join(root, name + suffix), { force: true })
      fs.writeFileSync(path.join(root, name), '损坏的数据库')
      killService(app)
      await page
        .locator('#online', { hasText: '本机数据无法打开，可从备份恢复' })
        .waitFor({ timeout: 40000 })
      await said('本机数据无法打开，原文件没有改动')
      await fits(page, '#backupDialog')
      assert.ok(await page.locator('#createBackupHere').isDisabled())
    }
    // 恢复最早的一份。此时不会另存备份，界面如实说明，切换后备份数量不变。
    const kept = () => fs.readdirSync(store).filter((name) => name.startsWith('backup-')).length
    const rescue = async (text) => {
      const count = kept()
      await box.locator('.backupItem').last().getByRole('button', { name: '恢复' }).click()
      const waiting = page.locator('#backupPrepared', { hasText: text })
      await waiting.waitFor()
      const told = await waiting.innerText()
      assert.match(told, /切换前不会另存备份，原数据目录整个保留/)
      assert.doesNotMatch(told, /自动备份/)
      await fits(page, '#backupDialog')
      await inside('切换到这份数据').click()
      await said('已切换到')
      assert.equal(kept(), count)
      await inside('关闭').click()
      await page.locator('#desk').waitFor()
    }
    await ruin('business.db')
    assert.deepEqual(await app.evaluate(() => globalThis.offered), ['退出', '重新连接', '从备份恢复'])
    await inside('关闭').click()
    await page.click('#openRestore')
    await said('本机数据无法打开')
    // 隐私库还在，遗忘的内容不复现，同时说明少核对了一项。
    await rescue('当前业务库无法读取，遗忘记录少核对了一项')
    assert.deepEqual(await titles(), ['备份前的任务'])
    await memories('还没有记忆')

    // 遗忘记录随隐私库一起丢失，切换后任务照常，项目记忆保持隔离。
    await ruin('privacy.db')
    await rescue('切换后项目记忆保持隔离')
    assert.deepEqual(await titles(), ['备份前的任务'])
    await memories('记忆已隔离')
    assert.equal(await page.locator('#memoryControls input').count(), 0)
    await fits(page, '#desk .side')
    assert.deepEqual(errors, [])
  },
)

test('窄窗口项目讨论：粘贴图片发送、新对话、选择与解除项目仓库', { timeout: 60000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.realpathSync(fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-chat-')))
  const tools = discussionTools(tmp)
  const hold = path.join(tmp, 'hold')
  const repo = path.join(tmp, 'repo')
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, PATH: tools, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  const git = await pickRepository(app, repo)
  const baseline = String(git('rev-parse', 'HEAD'))
  // 系统目录框先取消，再选非仓库目录，最后选定仓库。
  await app.evaluate(
    ({ dialog }, picks) => {
      dialog.showOpenDialog = async () => {
        const filePaths = picks.shift()
        return { canceled: !filePaths.length, filePaths }
      }
    },
    [[], [tools], [repo]],
  )
  const page = await app.firstWindow()
  page.setDefaultTimeout(9000)
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  const toast = (hasText) => page.locator('#toast', { hasText }).waitFor()
  const answers = page.locator('#chatLog .msg.assistant', { hasText: '最终回复' })
  const asked = page.locator('#chatLog .msg.user')
  const pending = page.locator('#attachments .pending')
  const say = async (text) => {
    await page.fill('#text', text)
    await page.click('#send')
    await asked.filter({ hasText: text }).waitFor()
    await page.locator('#send:enabled').waitFor()
    assert.equal(await page.inputValue('#text'), '')
  }
  await page.getByText('本机服务已连接').waitFor()
  await narrow(app, page)
  await page.fill('#name', '讨论附件')
  await click('创建项目')
  await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
  await page.click('#showChat')
  await fits(page, '#desk[data-pane="chat"] .side')

  // 图片可在发送前移除，发送后随正文交给模型，重载后仍能查看。
  await paste(page, 'shot.png', 'image/png', pixel)
  await pending.locator('img').waitFor()
  await click('移除 shot.png')
  await pending.waitFor({ state: 'detached' })
  await paste(page, 'shot.png', 'image/png', pixel)
  await pending.locator('img').waitFor()
  await say('看图说明')
  assert.equal(await pending.count(), 0)
  await answers.waitFor()
  await settled(page)
  const [picture, words] = lastCall(tmp).content
  assert.deepEqual(picture.source, { type: 'base64', media_type: 'image/png', data: pixel })
  assert.equal(words.text, '看图说明')
  const loaded = () =>
    page.waitForFunction(() => document.querySelector('#chatLog .msg.user img')?.naturalWidth === 1)
  await loaded()
  await page.reload()
  await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
  await page.click('#showChat')
  await loaded()

  // 不支持的附件不会发出，正文和附件都留在原处。
  await paste(page, 'talk.mp3', 'audio/mpeg', pixel)
  await pending.filter({ hasText: 'talk.mp3' }).waitFor()
  await page.fill('#text', '听录音')
  await page.click('#send')
  await toast('暂不支持音频和视频')
  assert.equal(await page.inputValue('#text'), '听录音')
  assert.equal(await pending.count(), 1)
  assert.equal(await asked.count(), 1)
  await click('移除 talk.mp3')

  // 回复未结束时不能清空。清空后新一轮不带旧记录，旧对话仍存在本机。
  fs.writeFileSync(hold, '')
  await say('还没答完')
  await click('新对话')
  await toast('请先停止当前回复')
  assert.equal(await asked.count(), 2)
  fs.unlinkSync(hold)
  await answers.nth(1).waitFor()
  await settled(page)
  // 第二轮续接原会话，不必重发旧记录。
  assert.ok(lastCall(tmp).resume)
  assert.equal(lastCall(tmp).text, '还没答完')
  await click('新对话')
  await page.locator('#chatLog .chatEmpty').waitFor()
  assert.equal(await asked.count(), 0)
  const [root] = fs.readdirSync(tmp).filter((name) => fs.existsSync(path.join(tmp, name, 'chat')))
  const { DatabaseSync } = require('node:sqlite')
  const db = new DatabaseSync(path.join(tmp, root, 'business.db'), { readOnly: true })
  const archived = db
    .prepare(
      `select text from discussion_message m join discussion d on d.id=m.discussion
       where archived is not null order by seq`,
    )
    .all()
  db.close()
  assert.deepEqual(
    archived.map((m) => m.text),
    ['看图说明', '最终回复', '还没答完', '最终回复'],
  )
  await say('重新开始')
  await answers.waitFor()
  await settled(page)
  assert.equal(lastCall(tmp).resume, null)
  assert.equal(lastCall(tmp).text, '重新开始')
  assert.match(lastCall(tmp).system, /还没有为这个项目绑定仓库/)
  assert.deepEqual(lastCall(tmp).tools, [])

  // 从讨论面板选择仓库。取消和选错都不改变绑定。
  const entry = page.locator('#openRepository')
  assert.equal(await entry.innerText(), '绑定项目仓库')
  await entry.click()
  await fits(page, '#repositoryDialog')
  assert.equal(await page.locator('#unbindRepository').isVisible(), false)
  await click('选择仓库')
  await page.locator('#bindRepository:enabled').waitFor()
  assert.equal(await page.locator('#repositoryError').innerText(), '')
  await click('选择仓库')
  await page.locator('#repositoryError', { hasText: '不是 Git 仓库' }).waitFor()
  await click('选择仓库')
  await page.locator('#repositoryInfo', { hasText: '路径 · ' + repo }).waitFor()
  await toast('已绑定仓库')
  await fits(page, '#repositoryDialog')
  await page.locator('#repositoryDialog [data-close]').click()
  assert.equal(await entry.innerText(), 'repo · main')
  fs.writeFileSync(hold, '')
  await say('读仓库')
  await entry.click()
  await click('解除绑定')
  await page.locator('#repositoryError', { hasText: '项目讨论正在回复' }).waitFor()
  await page.locator('#repositoryInfo', { hasText: '路径 · ' + repo }).waitFor()
  fs.unlinkSync(hold)
  await answers.nth(1).waitFor()
  await settled(page)
  assert.ok(lastCall(tmp).system.includes('项目仓库是 ' + repo))
  assert.deepEqual(lastCall(tmp).tools, ['Read', 'Glob', 'Grep'])
  await click('解除绑定')
  await page.locator('#repositoryInfo', { hasText: '选择本机 Git 仓库的根目录' }).waitFor()
  await toast('已解除绑定，仓库内容未改动')
  assert.equal(await page.locator('#unbindRepository').isVisible(), false)
  await page.locator('#repositoryDialog [data-close]').click()
  assert.equal(await entry.innerText(), '绑定项目仓库')
  await say('不再读仓库')
  await answers.nth(2).waitFor()
  await settled(page)
  assert.ok(!lastCall(tmp).system.includes('项目仓库是 '))
  assert.ok(!lastCall(tmp).resume && lastCall(tmp).text.includes('此前的对话记录'))
  assert.equal(String(git('status', '--porcelain')), '')
  assert.equal(String(git('rev-parse', 'HEAD')), baseline)
})

// 记下所有系统确认框，讨论和转为任务都不应弹出。
async function watchDialogs(app) {
  await app.evaluate(({ dialog }) => {
    globalThis.decisions = []
    dialog.showMessageBox = async (_, options) => {
      globalThis.decisions.push(options.message)
      return { response: 0 }
    }
  })
  return () => app.evaluate(() => globalThis.decisions)
}
async function discussionWindow(t, name) {
  const fs = require('node:fs')
  const tmp = fs.realpathSync(fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-talk-')))
  const tools = discussionTools(tmp)
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, PATH: tools, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  const decisions = await watchDialogs(app)
  const page = await app.firstWindow()
  page.setDefaultTimeout(15000)
  await page.getByText('本机服务已连接').waitFor()
  await narrow(app, page)
  await page.fill('#name', name)
  await page.getByRole('button', { name: '创建项目', exact: true }).click()
  await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
  await page.click('#showChat')
  const send = async (text) => {
    await page.fill('#text', text)
    await page.click('#send')
    await page.locator('#chatLog .msg.user', { hasText: text }).last().waitFor()
    await page.locator('#send:enabled').waitFor()
  }
  return {
    fs,
    tmp,
    app,
    page,
    decisions,
    replies: page.locator('#chatLog .msg.assistant'),
    click: (name) => page.getByRole('button', { name, exact: true }).click(),
    toast: (hasText) => page.locator('#toast', { hasText }).waitFor(),
    send,
    // 发送并等本轮结束，返回这条回复。
    say: async (text) => {
      await send(text)
      await settled(page)
      return page.locator('#chatLog .msg.assistant').last()
    },
    // 服务被强制结束后由桌面自动重启，再回到讨论面板。
    restart: async () => {
      killService(app)
      await page.getByText('本机服务未连接').waitFor()
      await page.getByText('本机服务已连接').waitFor()
      await page.click('#showChat')
    },
    flag: (name, value = '') => fs.writeFileSync(path.join(tmp, name), value),
    clear: (name) => fs.unlinkSync(path.join(tmp, name)),
  }
}

test(
  '窄窗口讨论全程只读：停止后续聊、无法核实时说明原因、服务重启后续看、转为任务',
  { timeout: 150000 },
  async (t) => {
    const view = await discussionWindow(t, '只读讨论')
    const { fs, tmp, app, page, decisions, replies, click, toast, send, say, restart, flag, clear } =
      view
    const repo = path.join(tmp, 'repo')
    const git = await pickRepository(app, repo)
    const untouched = () => {
      assert.equal(String(git('status', '--porcelain')), '')
      assert.equal(fs.readFileSync(path.join(repo, 'task.txt'), 'utf8'), '普通文件')
    }
    await bindFromChat(page, repo)
    await page.locator('#chatModel option', { hasText: 'GPT 夹具' }).waitFor({ state: 'attached' })
    await page.selectOption('#chatModel', 'codex:gpt-fixture')
    await page.waitForFunction(async () => {
      const p = document.querySelector('#projects').value
      return (await window.e0chat.call('load', p)).model === 'gpt-fixture'
    })
    // 本机配置默认可写，并有规则放行写文件的命令，首轮、续接和重启后续聊仍都是只读。
    flag('writable')
    flag('rules')
    const readOnly = () => {
      const call = lastCall(tmp)
      assert.equal(call.provider, 'codex')
      assert.equal(call.cwd, repo)
      assert.equal(call.open.sandbox, 'read-only')
      assert.equal(call.turn.sandboxPolicy.type, 'readOnly')
      assert.equal(call.commands, false)
      untouched()
      return call
    }
    let reply = await say('读文件 写文件 第一轮')
    assert.equal(await reply.locator('.msgBody').innerText(), '文件内容是 普通文件 最终回复')
    await reply.locator('summary', { hasText: '读取了 1 处项目内容' }).click()
    await reply.locator('.msgSteps code', { hasText: 'Read task.txt' }).waitFor()
    await reply.locator('.msgMeta', { hasText: 'GPT 夹具' }).waitFor()
    assert.equal(readOnly().resume, null)

    // 中途停止保留已收到的内容，下一轮继续同一会话。
    flag('hold')
    await send('第二轮')
    await replies.last().locator('.msgBody', { hasText: '最终' }).waitFor()
    await click('停止')
    await replies.last().locator('.msgMeta', { hasText: '已停止' }).waitFor()
    await settled(page)
    assert.equal(await replies.last().locator('.msgBody').innerText(), '最终')
    clear('hold')
    reply = await say('写文件 第三轮')
    assert.ok(readOnly().resume)
    assert.equal(await reply.locator('.msgNotice').count(), 0)

    // 续接的会话报告可写时换成新的只读会话，原记录保留并说明原因。
    flag('loose')
    reply = await say('写文件 第四轮')
    await reply.locator('.msgNotice', { hasText: '已新开只读会话并带上近期记录' }).waitFor()
    await reply.locator('.msgBody', { hasText: '最终回复' }).waitFor()
    const fresh = readOnly()
    assert.equal(fresh.resume, null)
    assert.ok(fresh.text.includes('用户：写文件 第三轮'))
    assert.equal(await replies.count(), 4)
    await fits(page, '#desk[data-pane="chat"] .side')
    // 新会话也无法核实时不继续，也不能据此转为任务。
    flag('loose', 'all')
    reply = await say('写文件 第五轮')
    await reply.locator('.msgError', { hasText: '无法确认会话只读，已停止' }).waitFor()
    assert.equal(await page.getByRole('button', { name: '转为任务' }).count(), 0)
    untouched()
    clear('loose')
    // Codex 没有关闭命令工具的开关时，问题不发出并说明原因。
    flag('switch', 'missing')
    const sent = require('./discussion.cjs').calls(tmp).length
    reply = await say('写文件 没有开关')
    await reply.locator('.msgError', { hasText: '没有 shell_tool 开关' }).waitFor()
    assert.equal(require('./discussion.cjs').calls(tmp).length, sent)
    await fits(page, '#desk[data-pane="chat"] .side')
    untouched()
    clear('switch')

    // 服务中断时保留已收到的内容，重启后可继续。
    flag('hold')
    await send('第六轮')
    await replies.last().locator('.msgBody', { hasText: '最终' }).waitFor()
    await restart()
    await replies.last().locator('.msgError', { hasText: 'e0 服务中断，已保留收到的内容' }).waitFor()
    assert.equal(await replies.last().locator('.msgBody').innerText(), '最终')
    clear('hold')
    reply = await say('写文件 第七轮')
    await reply.locator('.msgBody', { hasText: '最终回复' }).waitFor()
    assert.ok(readOnly().resume)
    assert.equal(await reply.locator('.msgNotice').count(), 0)

    // 转为任务只建卡。未绑定仓库时点开始做，说明原因并留在待办，之后仍可再点。
    await click('转为任务')
    await toast('已转为任务 E0-001')
    await reply.getByRole('button', { name: '查看任务 E0-001' }).waitFor()
    assert.equal(await page.getByRole('button', { name: '转为任务' }).count(), 0)
    await page.click('#openRepository')
    await click('解除绑定')
    await toast('已解除绑定')
    await page.locator('#repositoryDialog [data-close]').click()
    await click('开始做')
    await toast('E0-001 尚未开始 · 请先绑定仓库')
    await page.getByRole('button', { name: '开始做', exact: true }).waitFor()
    await fits(page, '#desk[data-pane="chat"] .side')
    await page.locator('#neuralViewport[data-tasks="1"]').waitFor()
    await click('查看任务 E0-001')
    const card = page.locator('#desk[data-pane="card"] #feed > article:first-child')
    await card.locator('h3', { hasText: '写文件 第七轮' }).waitFor()
    await card.locator(':scope > p', { hasText: '未能自动开始执行 · 请先绑定仓库' }).waitFor()
    await page.reload()
    await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
    await page.click('#showChat')
    await page.getByRole('button', { name: '查看任务 E0-001' }).waitFor()
    assert.equal(await replies.count(), 8)
    untouched()
    assert.deepEqual(await decisions(), [])
  },
)

test(
  '窄窗口旧讨论迁移：消息、图片、归档和用量一致，损坏的文件说明原因',
  { timeout: 90000 },
  async (t) => {
    const { fs, tmp, page, decisions, replies, say, restart } = await discussionWindow(t, '旧讨论')
    const project = await page.inputValue('#projects')
    const [folder] = fs
      .readdirSync(tmp)
      .filter((name) => fs.existsSync(path.join(tmp, name, 'business.db')))
    const root = path.join(tmp, folder)
    const chat = path.join(root, 'chat')
    fs.mkdirSync(path.join(chat, project), { recursive: true })
    fs.writeFileSync(path.join(chat, project, 'a1-b2.png'), Buffer.from(pixel, 'base64'))
    const old = JSON.stringify({
      provider: 'codex',
      model: 'gpt-fixture',
      sessions: { codex: '旧线程' },
      messages: [
        {
          id: 'u1',
          role: 'user',
          text: '旧问题',
          time: 1000,
          attachments: [{ id: 'a1', name: '旧图.png', type: 'image/png', file: 'a1-b2.png', size: 70 }],
        },
        {
          id: 'r1',
          role: 'assistant',
          text: '**旧回答**',
          time: 1001,
          provider: 'codex',
          model: 'gpt-fixture',
          activity: ['cat task.txt'],
          usage: { input: 100 },
        },
        { id: 'u2', role: 'user', text: '停下的问题', time: 1002 },
        { id: 'r2', role: 'assistant', text: '说到一半', time: 1003, provider: 'codex', stopped: true },
      ],
    })
    const usage = [
      { project, time: 1001, input: 100, output: 0, cost: 0.25 },
      { project: 'gone', time: 1002, input: 50, output: 16, cost: 1 },
      { project, time: Date.now(), input: 1200, output: 34, cost: 0.5 },
    ]
    const files = {
      [project + '.json']: old,
      [project + '.1700000000000.json']: JSON.stringify({
        provider: 'claude',
        model: 'claude-opus-5-5',
        messages: [{ id: 'o1', role: 'user', text: '归档的问题', time: 1 }],
      }),
      [project + '.1600000000000.json']: '{"messages":[半截',
      'usage.jsonl': usage.map((e) => JSON.stringify(e) + '\n').join(''),
    }
    for (const [name, text] of Object.entries(files)) fs.writeFileSync(path.join(chat, name), text)

    await restart()
    await page.locator('#chatLog .msg.user', { hasText: '旧问题' }).waitFor()
    assert.deepEqual(await page.locator('#chatLog .msg .msgBody').allInnerTexts(), [
      '旧问题',
      '旧回答',
      '停下的问题',
      '说到一半',
    ])
    await page.waitForFunction(
      () => document.querySelector('#chatLog .msg.user img')?.naturalWidth === 1,
    )
    await replies.first().locator('strong', { hasText: '旧回答' }).waitFor()
    await replies.last().locator('.msgMeta', { hasText: '已停止' }).waitFor()
    await page.waitForFunction(() => document.querySelector('#chatModel').value === 'codex:gpt-fixture')
    const notice = page.locator('#chatLog > .msgNotice')
    await notice.filter({ hasText: project + '.1600000000000.json 尚未导入，继续使用原文件' }).waitFor()
    assert.equal(await notice.count(), 1)
    await fits(page, '#desk[data-pane="chat"] .side')

    // 侧栏总数与旧账本逐项相等，新一轮在此基础上累加。
    const totals = async (expected) => {
      await page.waitForFunction(
        (text) =>
          document.querySelector('#usageBox .usageRow.main')?.title.replaceAll(',', '').startsWith(text),
        expected[0],
      )
      const rows = page.locator('#usageBox .usageRow')
      const titles = await rows.evaluateAll((all) => all.map((row) => row.title.replaceAll(',', '')))
      assert.deepEqual(titles, expected)
    }
    await totals([
      '1 次回复 · 1234 Token · 约 $0.5000',
      '2 次回复 · 1334 Token · 约 $0.7500',
      '3 次回复 · 1400 Token · 约 $1.7500',
    ])
    // 旧版 Codex 会话没有只读的读取工具，另开会话，带上旧记录并说明原因。
    const next = await say('接着旧讨论')
    await next.locator('.msgNotice', { hasText: '旧版会话没有只读的读取工具' }).waitFor()
    assert.equal(lastCall(tmp).resume, null)
    assert.ok(lastCall(tmp).text.includes('用户：旧问题'))
    assert.equal(await replies.count(), 3)
    await totals([
      '2 次回复 · 1246 Token · 约 $0.5000',
      '3 次回复 · 1346 Token · 约 $0.7500',
      '4 次回复 · 1412 Token · 约 $1.7500',
    ])
    await page.click('#openPrefs')
    await page
      .locator('#usageSummary p', { hasText: '旧讨论账本 · usage.jsonl · 2 次回复 · 1334 Token' })
      .waitFor()
    await page.click('#closePrefs')

    // 归档逐条入库，旧文件一字未改。
    const { DatabaseSync } = require('node:sqlite')
    const db = new DatabaseSync(path.join(root, 'business.db'), { readOnly: true })
    const archived = db
      .prepare(
        'select text,archived from discussion_message m join discussion d on d.id=m.discussion where archived is not null',
      )
      .all()
    db.close()
    assert.deepEqual(
      archived.map((m) => [m.text, m.archived]),
      [['归档的问题', 1700000000000]],
    )
    for (const [name, text] of Object.entries(files))
      assert.equal(fs.readFileSync(path.join(chat, name), 'utf8'), text)
    assert.deepEqual(await decisions(), [])
  },
)

test('窄窗口任务默认模型、Bot 规划模型、验收条件检查与暂停恢复', { timeout: 60000 }, async (t) => {
  const fs = require('node:fs')
  const tmp = fs.realpathSync(fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-models-')))
  const tools = discussionTools(tmp)
  let app
  t.after(async () => {
    try {
      await app?.close()
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true })
    }
  })
  app = await _electron.launch({
    env: { ...process.env, PATH: tools, TMPDIR: tmp },
    executablePath: require('electron'),
    args: [path.resolve('.'), '--isolated'],
    timeout: 14000,
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(9000)
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  const toast = (hasText) => page.locator('#toast', { hasText }).waitFor()
  const title = (hasText) => page.locator('#modelTitle', { hasText }).waitFor()
  const failed = (hasText) => page.locator('#modelError', { hasText }).waitFor()
  const closed = () => page.locator('#modelDialog').waitFor({ state: 'hidden' })
  // 设置写入动态后，界面才算读到新值。
  const applied = (text) =>
    page.locator('#feed article', { hasText: '默认使用 ' + text }).waitFor({ state: 'attached' })
  // 模型列表异步读取，等本机 Codex 替身的条目出现后再选。
  const pick = async (value) => {
    await page.locator('#modelPick option', { hasText: 'GPT 夹具' }).waitFor({ state: 'attached' })
    if (value) await page.selectOption('#modelPick', value)
    return page.inputValue('#modelPick')
  }
  await page.getByText('本机服务已连接').waitFor()
  await narrow(app, page)
  await page.fill('#name', '模型设置')
  await click('创建项目')
  await taskMode(page)
  await page.fill('#text', '核对默认模型')
  await click('创建任务')
  await page.locator('#neuralViewport[data-tasks="1"]').waitFor()

  await click('任务默认模型')
  await title('任务默认模型')
  await fits(page, '#modelDialog')
  await pick('codex:gpt-fixture')
  await click('保存模型')
  await toast('项目默认模型已更新')
  await closed()
  await applied('codex · gpt-fixture')
  await click('任务默认模型')
  assert.equal(await pick(), 'codex:gpt-fixture')
  // 打开期间设置已被改动，旧窗口的保存须被拒绝，不覆盖新值。
  await page.evaluate(async () => {
    const p = document.querySelector('#projects').value
    const { profile } = await window.e0.read(p, {})
    await window.e0.profile(p, { rev: profile.rev, provider: 'claude', model: 'claude-haiku-5-5' })
  })
  await click('保存模型')
  await failed('项目模型设置已改变，请重新打开')
  await page.locator('#modelDialog [data-close]').click()
  await closed()
  await applied('claude · claude-haiku-5-5')
  await click('任务默认模型')
  assert.equal(await pick(), 'claude:claude-haiku-5-5')
  await page.locator('#modelDialog [data-close]').click()

  // 新的默认模型用于任务分析。分析只收文字，粘贴的图片转到项目讨论，不随分析发送。
  await openTask(page, '核对默认模型')
  await click('分析任务')
  await page.getByPlaceholder('要发送给模型的内容').waitFor()
  assert.equal(await page.inputValue('#provider'), 'claude')
  assert.equal(await page.inputValue('#model'), 'claude-haiku-5-5')
  await paste(page, 'shot.png', 'image/png', pixel)
  await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
  await page.locator('#attachments .pending img').waitFor()
  assert.equal(await page.inputValue('#mode'), 'note')
  assert.equal(await page.locator('#analysis').isVisible(), false)
  await click('移除 shot.png')

  await page.click('#showBots')
  const bot = page.locator('.botCard', { hasText: '通用 Bot' })
  await bot.locator('input[type=checkbox]').check()
  await bot.getByRole('button', { name: '设置模型' }).click()
  await title('通用 Bot · 规划模型')
  await fits(page, '#modelDialog')
  await pick('codex:gpt-fixture')
  await click('保存模型')
  await toast('已保存规划模型，未调用')
  await closed()
  await bot.getByRole('button', { name: '模型 · gpt-fixture' }).click()
  await title('通用 Bot · 规划模型')
  assert.equal(await pick(), 'codex:gpt-fixture')
  await page.evaluate(async () => {
    const p = document.querySelector('#projects').value
    const { bots } = await window.e0.read(p, {})
    await window.e0.bot(p, { id: bots.find((b) => b.name === '通用 Bot').id, enabled: false })
  })
  await click('保存模型')
  await failed('Bot 绑定已变化或暂停')
  await page.locator('#modelDialog [data-close]').click()
  await page.locator('.botCard.off', { hasText: '通用 Bot' }).waitFor()
  await bot.locator('input[type=checkbox]').check()
  await page.locator('.botCard:not(.off)', { hasText: '通用 Bot' }).waitFor()

  // 现界面没有授权入口，由测试授予和撤回，按钮只在授权期内出现。
  const grant = (enabled) =>
    page.evaluate(async (enabled) => {
      const p = document.querySelector('#projects').value
      const { bots } = await window.e0.read(p, {})
      const { id, context } = bots.find((b) => b.name === '通用 Bot')
      await window.e0.skill(p, { bot: id, context, enabled })
    }, enabled)
  await openTask(page, '核对默认模型')
  const check = page.getByRole('button', { name: '检查验收条件', exact: true })
  assert.equal(await check.count(), 0)
  await grant(true)
  await check.click()
  await page.locator('#feed article', { hasText: '第 1 版验收条件尚未填写' }).first().waitFor()
  await click('修改任务')
  await fits(page, '#editor')
  await page.fill('#editAcceptance', '默认模型显示正确')
  await click('保存修订')
  await page.locator('#editor').waitFor({ state: 'hidden' })
  await check.click()
  await page
    .locator('#feed article', { hasText: '第 2 版验收条件已填写，内容待人工核对' })
    .first()
    .waitFor()
  await fits(page, '#desk[data-pane="card"] .side')
  await grant(false)
  await check.waitFor({ state: 'detached' })

  await click('暂停项目')
  await toast('项目已暂停 · 不再派发')
  await click('恢复项目')
  await toast('项目已恢复')
  await page.getByRole('button', { name: '暂停项目', exact: true }).waitFor()
})

test('I2 窗口重载首屏、并发暂停与讨论、推送绘制分位数', { timeout: 90000 }, async (t) => {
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
  await taskMode(page)
  await page.evaluate(() =>
    window.e0.create(document.querySelector('#projects').value, { title: '首屏任务' }),
  )
  const baseline = {}
  for (const loaded of [false, true]) {
    const samples = { 首屏: [], 暂停: [], 提交: [], 推送: [] }
    for (let round = 0; round < 20; round++) {
      await page.reload()
      await page.waitForFunction(
        () =>
          document.querySelector('#neuralViewport[data-outer="1"]')?.checkVisibility() &&
          document.querySelector('#text').placeholder.startsWith('和模型讨论这个项目'),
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
          const { rev } = await window.e0.read(p, {})
          const marker = '推送样本-' + Number(loaded) + '-' + round + '-'
          const start = performance.now()
          const elapsed = () => performance.now() - start
          const notes = Array.from({ length: 4 }, (_, i) =>
            window.e0.note(p, { text: marker + i + '输出'.repeat(loaded ? 500 : 1) }).then(elapsed),
          )
          const [stop, ...submit] = await Promise.all([
            window.e0.pause(p, { enabled: true, rev }).then(elapsed),
            ...notes,
          ])
          while (
            !notes.every((_, i) => document.querySelector('#feed').textContent.includes(marker + i))
          ) {
            if (elapsed() > 8000) throw Error('讨论推送未绘制')
            await frame()
          }
          const push = (await frame()) - start
          await window.e0.pause(p, { enabled: false, rev: rev + 1 })
          return { first, stop, submit, push }
        },
        { loaded, round },
      )
      samples.首屏.push(result.first)
      samples.暂停.push(result.stop)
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

test('W8 从测试安装清单打开空窗口，只列实际运行的组件', { timeout: 45000 }, async (t) => {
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
  assert.equal(await panel.locator('button').count(), 0)
  assert.doesNotMatch(text, /布局|稳定版|进化版|模拟/)
  await page.reload()
  await open()
  assert.equal(await panel.innerText(), text)
})

function verifyDelivery(lines, head, attempt, detail) {
  const [result, state, delta, commit, ...extra] = detail.split(' · ')
  assert.equal(result, '任务已交付')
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
    lines.filter((line) => /^(主线|交付回执) · /.test(line)),
    ['主线 · ' + head, '交付回执 · ' + attempt],
  )
}

test('W9 交付证据拒绝用候选补主线、错配回执和重复主线', () => {
  const main = '主线 · abc'
  const receipt = '交付回执 · a'
  const detail = '任务已交付 · 已回收工作树 · 卷可用变化 未知 · abc'
  verifyDelivery([main, receipt], 'abc', 'a', detail)
  for (const lines of [
    ['候选 · abc', receipt],
    ['主线 · def', receipt],
    [main, '交付回执 · b'],
    [main, main, receipt],
  ])
    assert.throws(() => verifyDelivery(lines, 'abc', 'a', detail), assert.AssertionError)
})

test('W9 原卡回收提示拒绝其他提交号和保留状态', () => {
  const head = '0123456789abcdef'
  const check = (detail) => verifyDelivery(['主线 · ' + head, '交付回执 · a'], head, 'a', detail)
  const detail = '任务已交付 · 已回收工作树 · 卷可用变化 +32 字节 · 0123456789'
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

// 从组装版启动，模型程序只有一家的协议替身，仓库是临时的。执行须启用系统保护，只能在普通终端运行。
async function deliveryWindow(t, provider) {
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
  for (const dir of [resources, mock]) fs.mkdirSync(dir)
  const executablePath = require('electron')
  fs.symlinkSync(path.dirname(executablePath), path.join(tmp, 'MacOS'), 'dir')
  require('../desktop/stage.cjs').stage(
    resources,
    path.resolve('target/debug/e0d'),
    path.resolve('dist'),
  )
  require('./provider.cjs').fixture(mock, provider)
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
  const run = await pickRepository(app, repo)
  const git = (...args) => String(run(...args)).trim()
  const page = await app.firstWindow()
  page.setDefaultTimeout(20000)
  return {
    tmp,
    mock,
    repo,
    git,
    app,
    page,
    baseline: git('rev-parse', 'HEAD'),
    readMain: () => fs.readFileSync(path.join(repo, 'task.txt'), 'utf8'),
    click: (name) => page.getByRole('button', { name, exact: true }).click(),
    // 供应商选择框紧挨在模型输入框前面。
    choose: async (hint, model) => {
      const input = page.getByPlaceholder(hint)
      await input.locator('xpath=preceding-sibling::select[1]').selectOption(provider)
      await input.fill(model)
    },
  }
}

for (const provider of ['codex', 'claude']) {
  test('W9 组装版普通任务交付与重载 · ' + provider, { timeout: 90000 }, async (t) => {
    const { app, page, mock, repo, git, baseline, readMain, click, choose } = await deliveryWindow(
      t,
      provider,
    )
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
    await page.getByText('本机服务已连接').waitFor()
    await page.fill('#name', '普通交付')
    await click('创建项目')
    await page.locator('#neuralEmpty').waitFor()
    const bot = provider === 'claude'
    if (bot) {
      await page.click('#showBots')
      const card = page.locator('.botCard', { hasText: '通用 Bot' })
      await card.locator('input[type=checkbox]').check()
      await card.getByText('添加目标', { exact: true }).click()
      await page.getByPlaceholder('输入希望 Bot 跟进的目标').waitFor()
    } else await taskMode(page)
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
    for (const name of ['准备独占工作树', '开始执行'])
      assert.equal(await page.getByRole('button', { name, exact: true }).count(), 0)
    await click('选择仓库')
    const bound = page.locator('#repositoryInfo')
    for (const line of ['路径 · ' + repo, '目标分支 · main', '基线提交 · ' + baseline])
      await bound.getByText(line, { exact: true }).waitFor()
    await page.locator('#repositoryDialog [data-close]').click()
    if (bot) {
      // 从待办一次点击直接执行到候选，双击也只登记一次。
      await choose(/单卡执行模型/, 'fixture')
      await page.getByRole('button', { name: '开始执行', exact: true }).dblclick()
    } else {
      await click('准备独占工作树')
      // 等待本人操作的两个阶段都要有取消入口，避免租约到期后无法离开。
      await page.getByRole('button', { name: '取消本次准备', exact: true }).waitFor()
      await choose(/单卡执行模型/, 'fixture')
      await click('开始执行')
    }
    await choose(/独立复核模型/, 'review-pass')
    await page.getByRole('button', { name: '取消此候选', exact: true }).waitFor()
    assert.equal(readMain(), '普通文件')
    assert.equal(git('rev-parse', 'HEAD'), baseline)
    const trees = git('worktree', 'list', '--porcelain').split('\n\n')
    assert.equal(trees.length, 2)
    const candidateHead = trees[1].match(/^HEAD ([a-f0-9]+)$/m)?.[1]
    assert.ok(candidateHead && candidateHead !== baseline)
    const evidence = page.locator('#feed details').filter({ hasText: '尝试号 · ' })
    const snapshot = async () => ({
      execution: await evidence.getByText(/ · 请求 fixture · 实报 /).innerText(),
      verdict: await evidence.getByText('独立复核 · 通过', { exact: true }).innerText(),
      ids: await evidence.getByText(/^尝试号 · /).innerText(),
      review: await evidence.getByText(/ \/ review-pass · /).innerText(),
      check: await evidence.getByText(/^文本差异 v2/).innerText(),
      passed: await evidence.getByText('文本测试通过', { exact: true }).innerText(),
    })
    // 点击一次复核。通过后自动合入、登记和回收，不再出现许可或批准按钮。
    await click('开始独立复核')
    await page.locator('#ratio', { hasText: '1 / 1' }).waitFor()
    assert.doesNotMatch(await page.locator('body').innerText(), removed)
    await page.locator('#neuralViewport[data-outer="1"]').waitFor()
    assert.equal(await page.locator('#neuralBadges .task').count(), 0)
    await click('关闭详情')
    const delivered = await findTask(page, '已交付')
    assert.equal(await delivered.count(), 1)
    await delivered.filter({ hasText: '已交付' }).click()
    await page.getByText('查看执行证据', { exact: true }).click()
    await page.getByText('已回收工作树', { exact: true }).waitFor()
    const receipt = await page.getByText(/^交付回执 · /).innerText()
    // 双击开始没有留下第二次尝试，这里只有一条记录。
    const ids = await page.getByText(/^尝试号 · /).innerText()
    const before = await snapshot()
    const binding = before.review.split(' · ').at(-1)
    assert.match(binding, /^[a-f0-9]{64}$/)
    assert.equal(before.review, provider + ' / review-pass · ' + binding)
    assert.ok(before.check.endsWith(' · ' + binding))
    assert.equal(before.execution, provider + ' · 请求 fixture · 实报 fixture')
    assert.equal(ids, before.ids)
    const [, attempt] = ids.split(' · ')
    assert.equal(git('rev-parse', 'HEAD'), candidateHead)
    assert.equal(readMain(), '普通文件\n受管候选\n')
    const cardDetail = page.locator('#feed > article:first-child > p:first-of-type')
    const cleanup = await cardDetail.innerText()
    verifyDelivery(await evidence.locator('p').allInnerTexts(), candidateHead, attempt, cleanup)
    assert.match(ids, /^尝试号 · \S+ · 候选号 · \S+$/)
    await page.reload()
    await openTask(page, '已交付')
    await page.getByText('查看执行证据', { exact: true }).click()
    const proof = page.locator('#feed details').filter({ hasText: receipt })
    await proof.getByText('已回收工作树', { exact: true }).waitFor()
    assert.deepEqual(await snapshot(), before)
    assert.equal(
      await proof.getByText('已交付，生效版本效果待验证', { exact: true }).count(),
      Number(bot),
    )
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
    ])
      assert.ok(text.includes(value), value)
    assert.equal(git('rev-list', '--count', 'HEAD'), '2')
    assert.equal(git('worktree', 'list', '--porcelain').split('worktree ').length, 2)
  })
}

// 命令由服务在系统保护中真实运行。全程在最小窗口宽度下操作，结果、失败提示和输出都从界面核对。
test(
  '窄窗口项目验证：登记、修改、运行、停止、对照基线和移除，四种结果与失败提示都可展开',
  { timeout: 180000 },
  async (t) => {
    const fs = require('node:fs')
    const { app, page, repo, git, click } = await deliveryWindow(t, 'codex')
    const decisions = await watchDialogs(app)
    // 基线自带一项失败。两个分支分别新增一项失败，以及改动登记的测试配置把它藏起来。
    const commit = (files) => {
      for (const [name, text] of Object.entries(files)) fs.writeFileSync(path.join(repo, name), text)
      git('add', '--all')
      git('commit', '-m', '验证夹具')
    }
    commit({
      'run.sh': 'sh t.sh\n',
      't.sh':
        "echo 'test old::a ... FAILED'\ngrep -q good value.txt || echo 'test new::b ... FAILED'\nexit 101\n",
      'value.txt': 'good\n',
    })
    git('checkout', '-b', 'broken')
    commit({ 'value.txt': 'bad\n' })
    git('checkout', '-b', 'hidden')
    commit({ 'run.sh': 'true\n' })
    git('checkout', 'main')
    const head = git('rev-parse', 'HEAD')

    await page.getByText('本机服务已连接').waitFor()
    await narrow(app, page)
    await page.fill('#name', '项目验证')
    await click('创建项目')
    await taskMode(page)
    const dialog = page.locator('#checksDialog')
    const button = (name, scope = dialog) => scope.getByRole('button', { name, exact: true })
    const exact = (text) => new RegExp('^' + text + '$')
    const item = (name) =>
      dialog.locator('#checkList .checkItem', { has: page.locator('strong', { hasText: exact(name) }) })
    const history = (name) =>
      dialog.locator('#checkRuns .checkRun', {
        has: page.locator('summary strong', { hasText: exact(name) }),
      })
    const shows = (text, scope = dialog) => scope.getByText(text, { exact: true }).first().waitFor()
    const failed = (hasText) => dialog.locator('#checksError', { hasText }).waitFor()
    const open = async () => {
      await page.click('#openPrefs')
      await page.click('#openChecks')
      await dialog.waitFor()
    }
    const close = async () => {
      await button('关闭').click()
      await page.click('#closePrefs')
    }
    const save = async () => {
      await button('保存命令').click()
      await dialog.locator('#checkForm').waitFor({ state: 'hidden' })
    }
    const register = async (name, command, more = {}) => {
      await button('登记命令').click()
      await page.fill('#checkName', name)
      await page.fill('#checkCommand', command)
      for (const [id, value] of Object.entries(more)) await page.fill(id, value)
      await save()
      await item(name).waitFor()
    }
    // 运行一条命令，等到预期结论后展开这条记录。
    const run = async (name, label, ref = '') => {
      await page.fill('#checkRef', ref)
      await button('运行', item(name)).click()
      const record = history(name)
        .filter({ has: page.locator('summary .tag', { hasText: exact(label) }) })
        .first()
      await record.waitFor()
      if (!(await record.evaluate((node) => node.open))) await record.locator('summary').click()
      return record
    }
    const output = async (record, role, text) => {
      const step = record.locator('.checkStep', { has: page.getByText(role, { exact: true }) })
      await button('查看输出', step).click()
      await step.locator('pre', { hasText: text }).waitFor()
    }

    // 未绑定仓库时可以登记，不能运行。
    await open()
    await shows('还没有绑定项目仓库，绑定后才能运行。')
    await shows('还没有登记命令。')
    await shows('还没有运行记录。')
    await fits(page, '#checksDialog')
    // 必填项由表单拦下，其余由服务说明原因，表单和已填内容保留。
    await button('登记命令').click()
    await button('保存命令').click()
    assert.equal(await page.locator('#checkName:invalid').count(), 1)
    await page.fill('#checkName', '通过')
    await page.fill('#checkCommand', 'curl https://u:p4ss@host.invalid')
    await button('保存命令').click()
    await failed('疑似含凭据')
    await page.fill('#checkCommand', 'cat task.txt')
    await page.fill('#checkEnv', 'PATH')
    await button('保存命令').click()
    await failed('环境变量名无效')
    await page.fill('#checkEnv', '')
    await fits(page, '#checksDialog')
    await save()
    assert.equal(await page.locator('#checksError').innerText(), '')
    await item('通过').getByText('第 1 版 · 超时 1800 秒 · 输出上限 256 KiB', { exact: true }).waitFor()
    assert.equal(await button('运行').count(), 0)
    await button('项目仓库').click()
    await click('选择仓库')
    await page
      .locator('#repositoryInfo')
      .getByText('路径 · ' + repo, { exact: true })
      .waitFor()
    await page.locator('#repositoryDialog [data-close]').click()
    await open()

    // 通过、失败、超时、命令不存在，都有真实退出码和输出。
    let record = await run('通过', '通过')
    await record.getByText(/通过 · 退出码 0 · /).waitFor()
    await output(record, '本次提交', '普通文件')
    await register('失败', 'cat task.txt\nexit 4\necho 不应执行')
    record = await run('失败', '原有失败')
    await record.getByText(/失败 · 退出码 4 · /).waitFor()
    await output(record, '本次提交', /^普通文件$/)
    await register('超时', 'echo 已开始\nexec sleep 600', { '#checkTimeout': '5' })
    record = await run('超时', '原有失败')
    await record.getByText(/超时 · 无退出码 · 信号 15 · /).waitFor()
    await output(record, '本次提交', '已开始')
    await register('缺命令', 'e0-no-such-command')
    record = await run('缺命令', '环境故障')
    await record.getByText(/命令不存在或无法执行 · 退出码 127 · /).waitFor()
    await output(record, '本次提交', 'not found')

    // 缺少环境变量、提交不存在时写明原因，不产生通过记录。
    await register('缺变量', 'true', { '#checkEnv': 'E0_ABSENT_VARIABLE' })
    record = await run('缺变量', '环境故障')
    await record.getByText('本机没有环境变量 E0_ABSENT_VARIABLE，未运行命令', { exact: true }).waitFor()
    await page.fill('#checkRef', 'absent')
    await button('运行', item('通过')).click()
    await failed('仓库中没有这个提交或分支')

    // 基线已有的失败标为原有失败，新增的单独列出。
    await register('对照', 'sh run.sh', { '#checkFiles': 'run.sh' })
    record = await run('对照', '新增失败', 'broken')
    for (const text of ['新增失败 1 项', 'new::b', '原有失败 1 项', 'old::a', '基线提交', '本次提交'])
      await shows(text, record)
    assert.equal(await record.getByText(/失败 · 退出码 101 · /).count(), 2)
    // 候选把测试命令改成 true，仍按登记命令运行，用原配置再验并提示，不要求人工批准。
    record = await run('对照', '交独立复核', 'hidden')
    for (const text of ['候选改动的测试配置 1 项', 'run.sh', 'new::b', '本次提交，用原测试配置再验'])
      await shows(text, record)
    await record.getByText(/通过 · 退出码 0 · /).waitFor()
    await output(record, '本次提交，用原测试配置再验', 'test new::b ... FAILED')
    // 不跑基线时只说失败，不猜测新旧。
    await page.uncheck('#checkBaseline')
    record = await run('对照', '失败', 'broken')
    await record.getByText('失败（退出码 101），没有与基线比较', { exact: true }).waitFor()
    await page.check('#checkBaseline')

    // 运行期间不能再次启动，一次点击停止。
    await register('停止', 'echo 已开始\nsleep 600')
    record = await run('停止', '运行中')
    assert.equal(await button('运行').count(), 0)
    await button('停止', record).click()
    record = dialog.locator('#checkRuns .checkRun').first()
    await record.locator('summary .tag', { hasText: '已取消' }).waitFor()
    await button('运行', item('停止')).waitFor()

    // 修改另存一版，旧记录仍显示当时的命令。移除后记录保留。
    await button('修改', item('失败')).click()
    assert.equal(await page.inputValue('#checkCommand'), 'cat task.txt\nexit 4\necho 不应执行')
    await page.fill('#checkCommand', 'exit 0')
    await save()
    await item('失败')
      .getByText(/^第 2 版 · /)
      .waitFor()
    await run('失败', '通过')
    await button('修改', item('失败')).click()
    await button('取消').click()
    await dialog.locator('#checkForm').waitFor({ state: 'hidden' })
    await button('移除', item('失败')).click()
    await item('失败').waitFor({ state: 'detached' })
    const records = history('失败')
    await records.filter({ hasText: 'exit 4' }).first().waitFor({ state: 'attached' })
    await fits(page, '#checksDialog')
    assert.ok(await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth), '出现横向滚动')
    await close()

    // 重载后从服务读回同样的记录。仓库没有变化，全程没有系统确认框。
    const count = await records.count()
    await page.reload()
    await page.getByText('本机服务已连接').waitFor()
    await page.locator('#send:enabled').waitFor()
    await open()
    await item('对照').waitFor()
    assert.equal(await records.count(), count)
    await close()
    assert.equal(git('rev-parse', 'HEAD'), head)
    assert.equal(git('status', '--porcelain', '--ignored'), '')
    assert.equal(git('worktree', 'list', '--porcelain').split('worktree ').length, 2)
    assert.doesNotMatch(await page.locator('body').innerText(), removed)
    assert.deepEqual(await decisions(), [])
  },
)

for (const provider of ['codex', 'claude']) {
  test('窄窗口讨论中点开始做，直接准备并执行到候选 · ' + provider, { timeout: 90000 }, async (t) => {
    const { app, page, repo, git, baseline, readMain, click } = await deliveryWindow(t, provider)
    const decisions = await watchDialogs(app)
    await page.getByText('本机服务已连接').waitFor()
    await narrow(app, page)
    await page.fill('#name', '讨论执行')
    await click('创建项目')
    await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
    await page.click('#showChat')
    await bindFromChat(page, repo)
    const model = provider === 'codex' ? 'fixture' : 'claude-sonnet-5-5'
    if (provider === 'codex') {
      await page.locator('#chatModel option', { hasText: '执行夹具' }).waitFor({ state: 'attached' })
      await page.selectOption('#chatModel', 'codex:fixture')
      await page.waitForFunction(async () => {
        const p = document.querySelector('#projects').value
        return (await window.e0chat.call('load', p)).model === 'fixture'
      })
    }
    await page.fill('#text', '给说明补充一段')
    await page.click('#send')
    await page.locator('#chatLog .msg.assistant', { hasText: '最终回复' }).waitFor()
    await settled(page)
    // 点一次即建卡、准备工作树并执行，中间没有确认框，也不用再点其他按钮。
    await click('开始做')
    await page.locator('#toast', { hasText: 'E0-001 已开始' }).waitFor()
    await page.locator('#neuralViewport[data-tasks="1"]').waitFor()
    await click('查看任务 E0-001')
    const card = page.locator('#desk[data-pane="card"] #feed > article:first-child')
    await card.locator('h3', { hasText: '给说明补充一段' }).waitFor()
    await card.locator(':scope > .tag', { hasText: '候选待复核' }).waitFor()
    await page.getByText('查看执行证据', { exact: true }).click()
    await page.getByText(provider + ' · 请求 ' + model + ' · 实报 ' + model, { exact: true }).waitFor()
    await fits(page, '#desk[data-pane="card"] .side')
    // 执行只发生在独占工作树，仓库主线不变。
    assert.equal(readMain(), '普通文件')
    assert.equal(git('status', '--porcelain'), '')
    assert.equal(git('rev-parse', 'HEAD'), baseline)
    await page.click('#showChat')
    await page.getByRole('button', { name: '查看任务 E0-001' }).waitFor()
    assert.equal(await page.getByRole('button', { name: '开始做' }).count(), 0)
    assert.deepEqual(await decisions(), [])
  })
}

// 建好任务、绑定仓库并准备工作树，全程在最小窗口宽度下操作。
async function preparedWindow(t, provider, title) {
  const view = await deliveryWindow(t, provider)
  const { app, page, repo, click } = view
  await page.getByText('本机服务已连接').waitFor()
  await narrow(app, page)
  await page.fill('#name', '窄窗核对')
  await click('创建项目')
  await taskMode(page)
  await page.fill('#text', title)
  await click('创建任务')
  await openTask(page, title)
  await click('列为待办')
  await click('项目仓库')
  await click('选择仓库')
  await page
    .locator('#repositoryInfo')
    .getByText('路径 · ' + repo, { exact: true })
    .waitFor()
  await page.locator('#repositoryDialog [data-close]').click()
  await click('准备独占工作树')
  await page.getByRole('button', { name: '取消本次准备', exact: true }).waitFor()
  return view
}

for (const provider of ['codex', 'claude']) {
  test(
    '窄窗口测试失败和复核拒绝归技术失败，不合入，可返工或一次重试直至交付 · ' + provider,
    { timeout: 150000 },
    async (t) => {
      const title = '补充操作说明'
      const view = await preparedWindow(t, provider, title)
      const { page, git, baseline, readMain, click, choose } = view
      const card = page.locator('#feed > article:first-child')
      const stage = (hasText) => card.locator(':scope > .tag', { hasText }).waitFor()
      const untouched = async () => {
        assert.equal(git('rev-parse', 'main'), baseline)
        assert.equal(git('rev-parse', 'HEAD'), baseline)
        assert.equal(git('status', '--porcelain'), '')
        assert.equal(readMain(), '普通文件')
        assert.equal(await page.locator('#ratio').innerText(), '0 / 1')
      }
      const execute = async (model) => {
        await choose(/单卡执行模型/, model)
        await click('开始执行')
        await page.getByRole('button', { name: '取消此候选', exact: true }).waitFor()
        await stage('候选待复核')
      }
      const review = async (model) => {
        await choose(/独立复核模型/, model)
        await click('开始独立复核')
      }
      // 失败后只能重试、重开、分析或只读补读回执，整个窗口都没有继续合入的按钮。
      const failed = async (detail, records) => {
        await card.locator(':scope > p', { hasText: detail }).waitFor()
        await stage('已中止')
        await stage('技术失败')
        await untouched()
        assert.deepEqual(await card.getByRole('button').allInnerTexts(), [
          '重试',
          '重开修订并重新验证',
          '分析任务',
          '补读回执',
        ])
        // 画布的记录标签也是按钮元素，会写出失败原因，点击只定位记录。只排除这些标签，其余逐一核对。
        const operations = await page
          .locator('button:visible')
          .evaluateAll((list) =>
            list.filter((b) => !b.closest('#neuralLabels [data-node]')).map((b) => b.innerText),
          )
        assert.ok(operations.includes('重开修订并重新验证'))
        assert.deepEqual(
          operations.filter((name) => /复核|合入|交付|批准|签收|允许|开始执行|继续执行/.test(name)),
          [],
        )
        await fits(page, '#desk[data-pane="card"] .side')
        await click('关闭详情')
        // 列在技术失败中并写明原因，不占用需要你。点击回到原卡查看证据。
        await counted(page, 0, 1)
        await waiting(page, '#showInbox', '需要你', '没有需要你处理的事项')
        await waiting(page, '#showFailures', '技术失败', detail)
        await fits(page, '#desk[data-pane="failures"] .side')
        const row = page.locator('#waitingNet .failure', { hasText: title })
        assert.deepEqual((await row.getByRole('button').allInnerTexts()).slice(1), ['重试'])
        await row.getByRole('button').first().click()
        await stage('技术失败')
        await page.getByText('查看执行证据', { exact: true }).click()
        const latest = card.locator('details section').first()
        for (const text of records) await latest.getByText(text, { exact: true }).waitFor()
        assert.equal(await card.getByText(/^(主线|交付回执) · |^文本测试通过$/).count(), 0)
      }
      const reopen = async () => {
        await click('重开修订并重新验证')
        await card.locator(':scope > p', { hasText: '返工待发送' }).waitFor()
        await click('准备独占工作树')
        await page.getByRole('button', { name: '取消本次准备', exact: true }).waitFor()
      }

      // 复核模型未填写或与执行模型相同时不派发，候选留在原处，换模型后可继续。
      await execute('badtext')
      await fits(page, '#desk[data-pane="card"] .side')
      for (const [model, reason] of [
        ['', '内容为空、过长或编码无效'],
        ['badtext', '复核模型不能与执行模型相同，请更换后重试'],
      ]) {
        await review(model)
        await page.locator('#toast', { hasText: reason }).waitFor()
        await stage('候选待复核')
        await page.getByRole('button', { name: '开始独立复核', exact: true }).waitFor()
        await untouched()
      }

      // 复核通过但文本检查失败，同样停止。
      await review('review-pass')
      await failed('文本测试失败，检查行尾空白或冲突标记后返工', [
        '独立复核 · 通过',
        '文本测试失败 · 检查行尾空白或冲突标记',
      ])

      await reopen()
      await counted(page, 0, 0)
      await execute('fixture')
      await review('review-reject')
      await failed('独立复核拒绝，请重开返工 · task.txt 追加受管候选', [
        '独立复核 · 拒绝',
        'task.txt 追加受管候选',
      ])

      // 重试一次点击即重开修订，沿用上次模型在新工作树执行，双击也只重试一次。
      await page.getByRole('button', { name: '重试', exact: true }).dblclick()
      await page.getByRole('button', { name: '取消此候选', exact: true }).waitFor()
      await stage('候选待复核')
      await counted(page, 0, 0)
      const records = await page.evaluate(async () => {
        const p = document.querySelector('#projects').value
        const [task] = (await window.e0.read(p, {})).tasks
        return window.e0.evidence(p, { id: task.id })
      })
      assert.deepEqual(
        records.map((r) => [r.revision, r.execution.requested]),
        [
          [3, 'fixture'],
          [2, 'fixture'],
          [1, 'badtext'],
        ],
      )
      await untouched()
      await review('review-pass')
      await page.locator('#ratio', { hasText: '1 / 1' }).waitFor()
      await stage('已交付')
      assert.equal(readMain(), '普通文件\n受管候选\n')
      assert.equal(git('rev-parse', 'HEAD^'), baseline)
    },
  )

  test(
    '窄窗口在底部补充执行要求：草稿按尝试保存，附件转到讨论，正文随任务送达 · ' + provider,
    { timeout: 120000 },
    async (t) => {
      const title = '核对补充要求'
      const view = await preparedWindow(t, provider, title)
      const { tmp, page, git, baseline, readMain, click } = view
      const pending = page.locator('#attachments .pending img')
      const ready = () => page.getByRole('button', { name: '取消本次准备', exact: true }).waitFor()
      const discussing = () => page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
      const attempt = () =>
        page.evaluate(async () => {
          const { tasks } = await window.e0.read(document.querySelector('#projects').value, {})
          return tasks[0].attempt
        })
      // 草稿延迟保存，轮询本机服务直到读到预期内容。
      const saved = async (id, text) => {
        const read = () =>
          page.evaluate(
            async (mode) =>
              (await window.e0.draft(document.querySelector('#projects').value, { mode })).text,
            'run-' + id,
          )
        for (let n = 0; n < 50 && (await read()) !== text; n++) await page.waitForTimeout(100)
        assert.equal(await read(), text)
      }
      const supplement = async (text) => {
        await click('在底部补充执行要求')
        await page.getByPlaceholder('输入补充要求，随任务正文发送').waitFor()
        await page.locator('#text:not([readonly])').waitFor()
        assert.equal(await page.inputValue('#mode'), 'executeTask')
        assert.equal(await page.locator('#analysisTarget').innerText(), 'E0-001')
        assert.equal(await page.inputValue('#text'), text)
        assert.equal(await page.locator('#send').innerText(), '开始执行')
      }

      const first = await attempt()
      await supplement('')
      for (const part of ['#analysis', '#composer', '#desk[data-pane="card"] .side'])
        await fits(page, part)
      await page.fill('#text', '首次尝试的要求')
      await saved(first, '首次尝试的要求')
      assert.equal(await page.inputValue('#model'), '')
      await page.click('#send')
      await page.locator('#toast', { hasText: '请核对目标任务并填写模型 ID' }).waitFor()
      assert.equal(await page.inputValue('#text'), '首次尝试的要求')
      await ready()

      // 执行只收文字。图片转到项目讨论并留在那里，执行要求的草稿不变。
      await paste(page, 'shot.png', 'image/png', pixel)
      await discussing()
      await pending.waitFor()
      assert.equal(await page.inputValue('#mode'), 'note')
      assert.equal(await page.inputValue('#text'), '')
      assert.equal(await page.locator('#analysis').isVisible(), false)
      await fits(page, '#attachments')
      await supplement('首次尝试的要求')
      assert.equal(await pending.isVisible(), false)
      await page.selectOption('#mode', 'note')
      await discussing()
      await pending.waitFor()
      await page.reload()
      await discussing()
      await openTask(page, title)
      await supplement('首次尝试的要求')

      // 新的尝试从空白开始，不带上次的要求。
      await click('取消本次准备')
      await click('重开修订并重新验证')
      await click('准备独占工作树')
      await ready()
      const second = await attempt()
      assert.notEqual(second, first)
      await supplement('')
      await saved(first, '首次尝试的要求')
      await page.fill('#text', '末尾另起一行')
      await page.selectOption('#provider', provider)
      await page.fill('#model', 'echo')
      await page.click('#send')
      await page.getByRole('button', { name: '取消此候选', exact: true }).waitFor()
      await page.locator('#feed > article:first-child > .tag', { hasText: '候选待复核' }).waitFor()
      const prompt = require('node:fs').readFileSync(path.join(tmp, 'prompt'), 'utf8')
      assert.ok(prompt.startsWith('任务：' + title + '\n'), prompt)
      assert.ok(prompt.endsWith('\n补充要求：末尾另起一行'), prompt)
      assert.doesNotMatch(prompt, /首次尝试的要求|shot\.png/)
      await page.getByPlaceholder('输入任务标题').waitFor()
      await saved(second, '')
      assert.equal(git('rev-parse', 'HEAD'), baseline)
      assert.equal(readMain(), '普通文件')
    },
  )
}

for (const provider of ['codex', 'claude']) {
  test(
    '窄窗口断线归技术失败并可在原卡或列表重试，停止和暂停一次即生效 · ' + provider,
    { timeout: 120000 },
    async (t) => {
      const title = '核对断线'
      const view = await preparedWindow(t, provider, title)
      const { page, git, baseline, readMain, click, choose } = view
      const card = page.locator('#feed > article:first-child')
      const tag = (text) => card.locator(':scope > .tag', { hasText: text })
      const named = (name) => page.getByRole('button', { name, exact: true })

      await choose(/单卡执行模型/, 'disconnect')
      await click('开始执行')
      await tag('技术失败').waitFor()
      await tag('工作树就绪').waitFor()
      await card.getByText('查看执行证据', { exact: true }).waitFor()
      await named('重试').waitFor()
      await fits(page, '#desk[data-pane="card"] .side')
      await click('关闭详情')
      await counted(page, 0, 1)
      await waiting(page, '#showInbox', '需要你', '没有需要你处理的事项')
      await waiting(page, '#showFailures', '技术失败', title)
      await fits(page, '#desk[data-pane="failures"] .side')
      const row = page.locator('#waitingNet .failure', { hasText: title })
      // 从列表续接原会话，双击也只继续一次。Codex 断在回执之前，继续时先对账。
      await row.getByRole('button', { name: '重试', exact: true }).dblclick()
      await waiting(page, '#showFailures', '技术失败', '没有技术失败')
      await openTask(page, title)
      await named('取消此候选').waitFor()
      await counted(page, 0, 0)
      assert.equal(await tag('技术失败').count(), 0)

      // 执行中的正文持续刷新，停止仍一次生效。Codex 用鼠标，Claude 用键盘。
      await click('关闭详情')
      await page.fill('#text', '按下即停')
      await click('创建任务')
      await openTask(page, '按下即停')
      await click('列为待办')
      await choose(/单卡执行模型/, 'idle')
      await click('开始执行')
      const stop = named('停止执行')
      await stop.waitFor()
      if (provider === 'codex') await stop.click()
      else {
        await stop.focus()
        await page.keyboard.press('Enter')
      }
      await tag('工作树就绪').waitFor()
      await stop.waitFor({ state: 'detached' })
      await named('取消本次准备').waitFor()
      assert.equal(await tag('技术失败').count(), 0)
      await counted(page, 0, 0)

      // 双击暂停停在暂停，不会被第二下恢复。
      await page.locator('#pause').dblclick()
      await page.locator('#toast', { hasText: '项目已暂停 · 不再派发' }).waitFor()
      await page.waitForTimeout(500)
      assert.equal(await page.locator('#pause').innerText(), '恢复项目')
      assert.equal(git('rev-parse', 'HEAD'), baseline)
      assert.equal(readMain(), '普通文件')
    },
  )
}

// 执行记录中的模型、会话和用量，与本机服务登记的内容一致。
async function runFacts(page, card) {
  await card.getByText('查看执行证据', { exact: true }).click()
  const latest = card.locator('details section').first()
  const line = (text) => latest.getByText(text).innerText()
  return {
    model: await line(/ · 请求 .* · 实报 /),
    session: await line(/^会话 · /),
    usage: await line(/^用量 · /),
    // 有候选时写明「范围 · 基线 → 候选」。
    range: (await latest.getByText(/ → [a-f0-9]{9}$/).count()) ? await line(/ → [a-f0-9]{9}$/) : '',
  }
}
const measured = {
  claude: '用量 · 输入 5 · 缓存读取 未知 · 缓存写入 未知 · 输出 7 · 合计 未知',
  codex: '用量 · 输入 40 · 缓存读取 10 · 缓存写入 未知 · 输出 6 · 合计 46',
}
const sessions = { claude: /^会话 · s\d+$/, codex: /^会话 · t\d+$/ }

for (const [provider, name] of [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
])
  test(
    `窄窗口 ${name} 执行：额度、登录、断流和实际模型不符按原因停下，重试续接原会话，模型、会话和用量可查`,
    { timeout: 150000 },
    async (t) => {
      const view = await preparedWindow(t, provider, '额度用尽')
      const { page, git, baseline, readMain, click, choose } = view
      const card = page.locator('#feed > article:first-child')
      const tag = (text) => card.locator(':scope > .tag', { hasText: text })
      const named = (text) => page.getByRole('button', { name: text, exact: true })
      let started = false
      for (const [title, model, cause, reason, actual, needs, failures] of [
        ['额度用尽', 'quota', '资源不足', new RegExp(name + '.*额度.*预计恢复时间'), 'quota', 1, 0],
        ['登录失效', 'expired', '账号登录', /重新登录/, 'expired', 1, 0],
        // Codex 断流后不自动重发，继续时先对账。Claude 的断线由上一项核对。
        ...(provider === 'codex'
          ? [['中途断流', 'cut', '技术失败', /Codex 连接中断.*不会自动重发/, 'cut', 0, 1]]
          : []),
        [
          '模型不符',
          'swapped',
          '技术失败',
          new RegExp(name + ' 实际使用了 other，与请求的 swapped 不同'),
          'other',
          0,
          1,
        ],
      ]) {
        if (started) {
          await click('关闭详情')
          await page.fill('#text', title)
          await click('创建任务')
          await openTask(page, title)
          await click('列为待办')
        }
        started = true
        await choose(/单卡执行模型/, model)
        await click('开始执行')
        await tag(cause).waitFor()
        await tag('工作树就绪').waitFor()
        await card.locator(':scope > p', { hasText: reason }).first().waitFor()
        await counted(page, needs, failures)
        assert.equal(await named('打开账号与额度设置').count(), Number(cause === '账号登录'))
        await fits(page, '#desk[data-pane="card"] .side')
        const before = await runFacts(page, card)
        assert.equal(before.model, `${provider} · 请求 ${model} · 实报 ${actual}`)
        assert.match(before.session, sessions[provider])
        // Codex 执行中就报告用量，中断后照实登记。Claude 只有登录失效的回合报告过，其余写明未知。
        const reported = provider === 'codex' || model === 'expired'
        assert.equal(before.usage, reported ? measured[provider] : '用量 · 未知')
        assert.equal(before.range, '')
        if (model === 'swapped') continue

        await click('重试')
        await named('取消此候选').waitFor()
        await tag('候选待复核').waitFor()
        await counted(page, 0, 0)
        const after = await runFacts(page, card)
        assert.equal(after.model, before.model)
        assert.equal(after.session, before.session)
        assert.equal(after.usage, measured[provider])
        if (provider === 'codex')
          await card.getByText(/^对账 · Codex 记录上一轮没有完成（\w+），已续接原会话$/).waitFor()
        assert.notEqual(after.range, '')
        // 每个项目最多同时保留两项任务的工作树，先让出一项。
        await click('取消此候选')
        await tag('已中止').waitFor()
      }
      // 官方客户端自己的限制照实显示，不提供放行按钮，也不妨碍执行。
      await click('关闭详情')
      await page.fill('#text', '平台限制')
      await click('创建任务')
      await openTask(page, '平台限制')
      await click('列为待办')
      await choose(/单卡执行模型/, 'tools')
      await click('开始执行')
      await named('取消此候选').waitFor()
      const limited = {
        claude: /^平台限制 · Claude · Claude 仍加载了外部工具 组织服务/,
        codex: /^平台限制 · Codex · Codex 自行拒绝了 commandExecution · 触发规则的命令$/,
      }
      await card.getByText(limited[provider]).waitFor()
      await fits(page, '#desk[data-pane="card"] .side')
      assert.equal(git('rev-parse', 'HEAD'), baseline)
      assert.equal(readMain(), '普通文件')
    },
  )

for (const [provider, title] of [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
])
  test(
    `普通窗口在本人仓库上用本机登录的 ${title} 执行：绑定、修好测试、未登录、断线续接、补充要求和停止`,
    { timeout: 150000 },
    async (t) => {
      const { execFileSync } = require('node:child_process')
      const fs = require('node:fs')
      const { household, checkRepair } = require('./ordinary.cjs')
      let app
      const place = household(t, () => app?.close())
      const { home, repo, git } = place
      const support = path.join(home, 'Library/Application Support')
      // 普通窗口按系统接口定位数据目录。先用同一接口确认它落在临时目录，不符就不启动，不碰本机真实数据。
      const env = { ...place.env, CFFIXED_USER_HOME: home }
      const probe = path.join(home, 'probe')
      fs.writeFileSync(
        probe + '.m',
        '#import <Foundation/Foundation.h>\nint main(void) { puts([NSSearchPathForDirectoriesInDomains(NSApplicationSupportDirectory, NSUserDomainMask, YES)[0] fileSystemRepresentation]); }\n',
      )
      execFileSync('/usr/bin/cc', ['-framework', 'Foundation', '-o', probe, probe + '.m'])
      const located = execFileSync(probe, { env, encoding: 'utf8' }).trim()
      assert.equal(fs.realpathSync(located), support, '临时用户目录未生效，未启动普通窗口')

      app = await _electron.launch({
        executablePath: require('electron'),
        args: [path.resolve('.')],
        env,
        timeout: 14000,
      })
      assert.equal(
        fs.realpathSync(await app.evaluate(({ app }) => app.getPath('userData'))),
        path.join(support, 'e0-Window'),
      )
      const decisions = await watchDialogs(app)
      await app.evaluate(({ dialog }, repo) => {
        dialog.showOpenDialog = async () => ({ canceled: false, filePaths: [repo] })
      }, repo)
      const page = await app.firstWindow()
      page.setDefaultTimeout(20000)
      const click = (name) => page.getByRole('button', { name, exact: true }).click()
      const named = (name) => page.getByRole('button', { name, exact: true })
      const card = page.locator('#feed > article:first-child')
      const tag = (text) => card.locator(':scope > .tag', { hasText: text })
      const choose = async (model) => {
        const input = page.getByPlaceholder(/单卡执行模型/)
        await input.locator('xpath=preceding-sibling::select[1]').selectOption(provider)
        await input.fill(model)
      }
      const create = async (title) => {
        await page.fill('#text', title)
        await click('创建任务')
        await openTask(page, title)
        await click('列为待办')
      }
      await page.getByText('本机服务已连接').waitFor()
      await narrow(app, page)
      await page.fill('#name', '本人仓库')
      await click('创建项目')
      await taskMode(page)

      // 没有绑定仓库时说明下一步，不提供执行。
      await create('修复失败的测试')
      await card.getByText('绑定项目仓库后，可以在这里准备工作树并开始执行。', { exact: true }).waitFor()
      for (const name of ['开始执行', '准备独占工作树']) assert.equal(await named(name).count(), 0)
      await click('项目仓库')
      await click('选择仓库')
      await page
        .locator('#repositoryInfo')
        .getByText('路径 · ' + repo, { exact: true })
        .waitFor()
      await page.locator('#repositoryDialog [data-close]').click()

      // 一次点击执行到候选，双击也只登记一次。
      await choose('repair')
      await fits(page, '#desk[data-pane="card"] .side')
      await named('开始执行').dblclick()
      await named('取消此候选').waitFor()
      await tag('候选待复核').waitFor()
      await card.getByText('终稿已提交', { exact: true }).waitFor()
      for (const text of [/ · \/bin\/sh test\.sh$/, /lib\/add\.sh$/, /lib\/double\.sh$/])
        await card.locator('section p', { hasText: text }).first().waitFor()
      await card.getByText(/^候选已保存在独占工作树，项目仓库的分支和文件没有改动。/).waitFor()
      for (const name of ['开始独立复核', '允许', '批准']) assert.equal(await named(name).count(), 0)
      await fits(page, '#desk[data-pane="card"] .side')
      const facts = await runFacts(page, card)
      assert.equal(facts.model, provider + ' · 请求 repair · 实报 repair')
      assert.match(facts.session, sessions[provider])
      assert.equal(facts.usage, measured[provider])
      checkRepair(place, git('rev-parse', facts.range.split(' → ')[1]))

      // 没有登录时不发送，归账号登录。登录后重试才发出，途中断线归技术失败，再次重试续接原会话。
      await click('关闭详情')
      await create('核对断线')
      await choose('disconnect')
      fs.writeFileSync(path.join(home, 'revoked'), '')
      await click('开始执行')
      await tag('账号登录').waitFor()
      await card
        .locator(':scope > p', { hasText: new RegExp(title + ' 未发送。请.*核对') })
        .first()
        .waitFor()
      await counted(page, 1, 0)
      await fits(page, '#desk[data-pane="card"] .side')
      fs.rmSync(path.join(home, 'revoked'))
      await click('重试')
      await tag('技术失败').waitFor()
      await counted(page, 0, 1)
      const { session } = await runFacts(page, card)
      await click('重试')
      await named('取消此候选').waitFor()
      await counted(page, 0, 0)
      assert.equal((await runFacts(page, card)).session, session)

      // 先准备工作树，再从底部补充要求执行。已有两项候选时说明原因，让出一项后继续。
      await click('关闭详情')
      await create('补充后停止')
      await click('准备独占工作树')
      await page.locator('#toast', { hasText: '保留工作树的任务已满' }).waitFor()
      await click('关闭详情')
      await openTask(page, '核对断线')
      await click('取消此候选')
      await tag('已中止').waitFor()
      await click('关闭详情')
      await openTask(page, '补充后停止')
      await click('准备独占工作树')
      await named('取消本次准备').waitFor()
      await card.getByText(/^执行时长不限，连续 4 小时没有任何进展才会停止。/).waitFor()
      await click('在底部补充执行要求')
      await page.getByPlaceholder('输入补充要求，随任务正文发送').waitFor()
      await page.locator('#text:not([readonly])').waitFor()
      await page.fill('#text', '只改文档')
      await page.selectOption('#provider', provider)
      await page.fill('#model', 'idle')
      await page.click('#send')
      await card.getByText('完成', { exact: true }).first().waitFor()
      // 停止一次生效，已改内容留在工作树。
      await click('停止执行')
      await tag('工作树就绪').waitFor()
      await named('停止执行').waitFor({ state: 'detached' })
      await named('继续执行').waitFor()
      assert.equal(await tag('技术失败').count(), 0)
      const trees = git('worktree', 'list', '--porcelain').match(/^worktree .+$/gm)
      const kept = trees
        .map((line) => path.join(line.slice(9), 'task.txt'))
        .filter((file) => fs.existsSync(file))
      // 取消的候选和被停止的任务各自保留改动。
      assert.equal(kept.length, 2)
      assert.equal(trees.length, 4)

      assert.deepEqual(await decisions(), [])
      checkRepair(place, git('rev-parse', facts.range.split(' → ')[1]))
    },
  )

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
      await taskMode(page)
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

test('R7 神经网络设置换号、两端直接发送与实际交接', { timeout: 60000 }, async (t) => {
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
      globalThis.approvals.push([options.message, options.detail])
      return { response: 0 }
    }
  })
  const page = await app.firstWindow()
  page.setDefaultTimeout(12000)
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  const status = (hasText) => page.locator('#accountText', { hasText }).waitFor()
  await page.getByText('本机服务已连接').waitFor()
  await page.fill('#name', '订阅核对')
  await click('创建项目')
  await page.locator('#neuralEmpty').waitFor()
  await click('设置')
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
  await taskMode(page)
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
    if (!count) {
      // 额度缺证属于资源不足，列在需要你。打开原卡后草稿仍在。
      await counted(page, 1, 0)
      await waiting(page, '#showInbox', '需要你', '资源不足')
      await page.locator('#waitingNet button', { hasText: '离线派发核对' }).click()
      await page.locator('#feed > article:first-child > .tag', { hasText: '资源不足' }).waitFor()
      await receipt.getByRole('button', { name: '取回问题' }).click()
      await page.waitForFunction(() => document.querySelector('#text').value === '合成输入')
      assert.equal(await page.inputValue('#model'), model)
    }
  }
  await counted(page, 0, 0)

  // 身份在派发前变化时不发送正文，归入需要你的账号登录。重新发送是一次新的提交。
  await page.selectOption('#provider', 'codex')
  await page.fill('#model', 'drift')
  await page.fill('#text', '账号变化核对')
  await click('提交分析')
  const drifted = page
    .locator('article[data-event^="analysis-"]', { hasText: 'drift' })
    .filter({ hasText: '未发送' })
  await drifted.first().waitFor()
  await counted(page, 1, 0)
  await page.locator('#feed > article:first-child > .tag', { hasText: '账号登录' }).waitFor()
  await drifted.getByRole('button', { name: '重新发送', exact: true }).click()
  await drifted.nth(1).waitFor()
  assert.equal(sent().length, 2)
  await narrow(app, page)
  await waiting(page, '#showInbox', '需要你', '账号登录')
  await fits(page, '#desk[data-pane="inbox"] .side')
  await waiting(page, '#showFailures', '技术失败', '没有技术失败')
  // 登录和发送都是点击即执行，全程没有系统确认框。
  assert.deepEqual(await app.evaluate(() => globalThis.approvals), [])
})

test(
  '空项目底栏直接问模型，回复未结束时不丢稿，完整回复和停止结果重载后仍在，断线可直接重试',
  { timeout: 50000 },
  async (t) => {
    const fs = require('node:fs')
    const tmp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'e0-model-'))
    const tools = discussionTools(tmp)
    const think = path.join(tmp, 'think')
    fs.writeFileSync(think, '')
    let app
    t.after(async () => {
      try {
        await app?.close()
      } finally {
        fs.rmSync(tmp, { recursive: true, force: true })
      }
    })
    app = await _electron.launch({
      env: { ...process.env, PATH: tools, TMPDIR: tmp },
      executablePath: require('electron'),
      args: [path.resolve('.'), '--isolated'],
      timeout: 14000,
    })
    const page = await app.firstWindow()
    page.setDefaultTimeout(9000)
    await page.getByText('本机服务已连接').waitFor()
    await page.fill('#name', '直接提问')
    await page.getByRole('button', { name: '创建项目' }).click()
    await page.locator('#neuralEmpty').waitFor()
    await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
    const answers = page.locator('#chatLog .msg.assistant', { hasText: '最终回复' })
    await page.fill('#text', '合成输入')
    await page.click('#send')
    await page.locator('#desk[data-pane=chat] #chatLog .msg.user', { hasText: '合成输入' }).waitFor()
    await page.locator('#chatLog .thinking').waitFor()
    await page.locator('#send:enabled').waitFor()
    await page.fill('#text', '接着问')
    await page.click('#send')
    await page.locator('#toast', { hasText: '上一条回复还没结束' }).waitFor()
    assert.equal(await page.inputValue('#text'), '接着问')
    assert.equal(await page.locator('#chatLog .msg.user').count(), 1)
    fs.unlinkSync(think)
    await answers.waitFor()
    await page.locator('#usageBox .usageRow.main strong', { hasText: '12' }).waitFor()
    await settled(page)
    fs.writeFileSync(think, '')
    await page.click('#send')
    await page.locator('#chatLog .thinking').waitFor()
    await page.waitForFunction(() => !document.querySelector('#text').value)
    await page.getByRole('button', { name: '停止', exact: true }).click()
    await page.locator('#chatLog .msgMeta', { hasText: '已停止' }).waitFor()
    await page.locator('#chatStop').waitFor({ state: 'hidden' })
    await page.reload()
    await page.getByPlaceholder(/^和模型讨论这个项目/).waitFor()
    await page.click('#showChat')
    await answers.waitFor()
    await page.locator('#chatLog .msgMeta', { hasText: '已停止' }).waitFor()
    assert.equal(await answers.count(), 1)
    assert.equal(await page.locator('#chatLog .msg.user').count(), 2)

    // 断线显示为技术失败并注明来源，已收到的内容保留。原问题可直接重试，双击也只发送一次。
    fs.unlinkSync(think)
    const drop = path.join(tmp, 'drop')
    fs.writeFileSync(drop, '')
    await page.fill('#text', '断线后重试')
    await page.click('#send')
    const broken = page.locator('#chatLog .msg.assistant', { hasText: '技术失败 · Claude · ' })
    await broken.waitFor()
    await settled(page)
    assert.equal(await broken.locator('.msgBody').innerText(), '最终')
    fs.unlinkSync(drop)
    await narrow(app, page)
    await fits(page, '#desk[data-pane="chat"] .side')
    await broken.getByRole('button', { name: '重试', exact: true }).dblclick()
    await answers.nth(1).waitFor()
    await settled(page)
    assert.equal(await page.locator('#chatLog .msg.user', { hasText: '断线后重试' }).count(), 2)
    assert.equal(await broken.getByRole('button').count(), 0)
    // 只有最后这次成功的回复可以转为任务，断线的回复不能。
    assert.equal(await page.getByRole('button', { name: '转为任务', exact: true }).count(), 1)
    await waiting(page, '#showInbox', '需要你', '没有需要你处理的事项')
  },
)

test('保存被拒时留在原项目，建卡草稿切回后保留选项，提交后不沿用关联', { timeout: 45000 }, async (t) => {
  const { page, click, toast } = await discussionWindow(t, '项目甲')
  const ready = async (id) => {
    await page.waitForFunction((id) => {
      const picker = document.querySelector('#projects')
      return picker.value === id && !picker.disabled && !document.querySelector('#text').readOnly
    }, id)
  }
  const change = async (id) => {
    await page.selectOption('#projects', id)
    await ready(id)
  }
  const a = await page.inputValue('#projects')
  await page.click('#add')
  await page.fill('#name', '项目乙')
  await click('创建项目')
  await page.waitForFunction(
    () => document.querySelector('#projects').selectedOptions[0]?.textContent === '项目乙',
  )
  const b = await page.inputValue('#projects')
  await change(a)
  await page.fill('#text', '如何修改密码界面')
  await page.selectOption('#projects', b)
  await toast('疑似凭据')
  await ready(a)
  assert.equal(await page.inputValue('#text'), '如何修改密码界面')
  await page.fill('#text', '如何修改登录界面')
  await change(b)
  await taskMode(page)
  await page.fill('#text', '前置')
  await click('创建任务')
  await page.waitForFunction(() => document.querySelector('#depends').options.length === 1)
  const parent = await page.locator('#depends option').first().getAttribute('value')
  await page.fill('#text', '后继')
  await page.selectOption('#parent', parent)
  await page.selectOption('#depends', parent)
  await page.selectOption('#priority', '3')
  await change(a)
  assert.equal(await page.inputValue('#text'), '如何修改登录界面')
  const board = () =>
    page.evaluate(async () => (await window.e0.read(document.querySelector('#projects').value)).tasks)
  assert.equal((await board()).length, 0)
  await change(b)
  await taskMode(page)
  assert.equal(await page.inputValue('#text'), '后继')
  assert.equal(await page.inputValue('#priority'), '3')
  assert.equal(await page.inputValue('#parent'), parent)
  assert.equal(await page.inputValue('#depends'), parent)
  await click('创建任务')
  await page.waitForFunction(
    () => !document.querySelector('#send').disabled && !document.querySelector('#text').value,
  )
  const card = (await board()).find((task) => task.title === '后继')
  assert.equal(card.priority, 3)
  assert.equal(card.parent, parent)
  assert.deepEqual(card.deps, [parent])
  await change(a)
  await change(b)
  await taskMode(page)
  for (const field of ['#text', '#parent', '#depends']) assert.equal(await page.inputValue(field), '')
})
