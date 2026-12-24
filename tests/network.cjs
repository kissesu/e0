const { test } = require('node:test')
const assert = require('node:assert/strict')
const { _electron } = require('playwright-core')
const { anchors } = require('./canvas.cjs')
const fs = require('node:fs'),
  path = require('node:path'),
  os = require('node:os')
// 直接执行原稿外围函数，取得与原稿同视角下的点击坐标，测试中不另写投影公式。
const original = fs.readFileSync('desktop/neural/network.html', 'utf8')
const orbit = new (require('node:vm').Script)(
  original.split('\n').slice(1319, 1372).join('\n') + '\npaintOuter(0,0,1,false);outskirts',
)
async function pendingPoint(page, id) {
  // 数据到达时只安排下一帧绘制，等原稿投影和拾取表一同更新。
  await page.evaluate(
    () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
  )
  const { x, y, width: W, height: H } = await page.locator('#graph').boundingBox()
  const [point] = orbit.runInNewContext({
    W,
    H,
    gpu: true,
    sceneIds: [],
    disk() {},
    parent: { taskOrbit: () => [{ id, bot: id % 3, state: 0 }] },
  })
  return [Math.round(point.x + x), Math.round(point.y + y)]
}
test(
  '神经网络主视图：真实建卡、跨任务追溯、缩放、用量、窗口回溯、隔离与重载',
  { timeout: 60000 },
  async (t) => {
    const tmp = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'e0-net-')))
    const repo = path.join(tmp, 'repo')
    fs.mkdirSync(repo)
    for (const args of [
      ['init', '-b', 'main'],
      ['commit', '--allow-empty', '-m', '隔离基线'],
    ])
      require('node:child_process').execFileSync(
        '/usr/bin/git',
        ['-c', 'user.name=e0', '-c', 'user.email=test@localhost', ...args],
        { cwd: repo, env: { HOME: tmp, PATH: '/usr/bin:/bin', GIT_CONFIG_NOSYSTEM: '1' } },
      )
    t.after(() => fs.rmSync(tmp, { recursive: true, force: true }))
    const app = await _electron.launch({
      env: { ...process.env, TMPDIR: tmp, HOME: tmp },
      executablePath: require('electron'),
      args: [path.resolve('.'), '--isolated'],
      timeout: 13000,
    })
    t.after(() => app.close())
    const page = await app.firstWindow(),
      errors = []
    page.on('pageerror', (e) => {
      console.error(e.stack)
      errors.push(e.message)
    })
    page.on('console', (e) => {
      if (e.type() === 'error') console.error(e.text())
    })
    page.setDefaultTimeout(5000)
    const shot = async (n) => {
      if (process.env.E0_SHOTS)
        await page.screenshot({ path: path.join(process.env.E0_SHOTS, n + '.png'), scale: 'css' })
    }
    const click = (name) => page.getByRole('button', { name, exact: true }).click()
    const create = async (name) => {
      await page.fill('#name', name)
      await click('创建项目')
      await page.locator('#neuralEmpty').waitFor()
    }
    try {
      await page.getByText('本机服务已连接').waitFor()
      assert.equal(await app.evaluate(({ app }) => app.getName()), 'e0')
      assert.equal(await page.title(), 'e0')
      assert.equal(await page.evaluate(() => typeof window.e0.create), 'function')
      await page.emulateMedia({ reducedMotion: 'reduce' })
      await page.locator('#pulseArt img:visible').waitFor()
      assert.ok(await page.locator('#pulseArt img').evaluate((img) => img.naturalWidth > 0))
      await page.emulateMedia({ reducedMotion: 'no-preference' })
      await create('神经网络实验室')
      await page.waitForFunction(() => document.querySelector('#pulse').hidden)
      assert.equal(await page.locator('.brand').innerText(), 'e0')
      assert.ok(await page.locator('.brand img').evaluate((img) => img.naturalWidth > 0))
      // 旧窗口可能记着切换过的视图，重载后也只加载神经网络。
      await page.evaluate(() =>
        sessionStorage.setItem('rota.view.' + document.querySelector('#projects').value, 'manage'),
      )
      await page.reload()
      await page.locator('#desk.neural #neuralEmpty').waitFor()
      assert.equal(
        await page
          .locator('#adminMode, #board, #sessionTower, #meshToggle, script[src="mesh.js"]')
          .count(),
        0,
      )
      await shot('empty')
      const sky = page.locator('#sky')
      assert.ok(
        await sky.evaluate((el) =>
          el
            .getContext('2d')
            .getImageData(0, 0, el.width, el.height)
            .data.some((v, i) => i % 4 === 3 && v > 0),
        ),
        '没有任务时也应绘制原稿星尘',
      )
      const backdrop = original.split('\n')[302].replace('body.atlas #view', '#neuralViewport')
      assert.ok(fs.readFileSync('dist/network.css', 'utf8').includes(backdrop))
      assert.equal(await page.locator('#searchResults:visible,.side:visible').count(), 0)
      // 工作树就绪的任务会让画面缓慢转动。原稿坐标按静止画面计算，先暂停动效再核对位置和拾取。
      await page.click('#hold')
      await page.locator('#hold[aria-pressed="true"]').waitFor()
      await page.selectOption('#mode', 'task')
      await page.getByPlaceholder('输入任务标题').waitFor()
      await page.fill('#text', '恢复离线消息')
      await click('创建任务')
      await page.locator('#neuralViewport[data-outer="1"]').waitFor()
      assert.equal(await page.locator('#neuralBadges .task').count(), 0)
      const first = await pendingPoint(page, 1)
      await page.mouse.move(...first)
      await page.locator('#outerHint', { hasText: '恢复离线消息' }).waitFor()
      await page.mouse.click(...first)
      await page.locator('#outerHint').waitFor({ state: 'hidden' })
      await click('列为待办')
      await page.locator('#feed button', { hasText: '项目仓库' }).waitFor()
      assert.equal(await page.locator('#neuralBadges .task').count(), 0)
      // 由测试主进程代替系统目录框，准备一个真实工作树，让任务进入主链。
      await app.evaluate(({ dialog }, repo) => {
        dialog.showOpenDialog = async () => ({ canceled: false, filePaths: [repo] })
      }, repo)
      await page.evaluate(() => window.e0.bindRepository(document.querySelector('#projects').value))
      await click('准备独占工作树')
      await page.locator('#feed button', { hasText: '取消本次准备' }).waitFor()
      await click('关闭详情')
      const ids = await page.evaluate(async () => {
        const p = document.querySelector('#projects').value
        const id = document.querySelector('.neuralTag.task').dataset.task
        const second = (await window.e0.create(p, { title: '重传失败的附件', deps: [id] })).id
        const third = (
          await window.e0.create(p, { title: '清理临时文件 <svg onload=bad()>', parent: id })
        ).id
        return [id, second, third]
      })
      await page.locator('#neuralViewport[data-tasks="3"]').waitFor()
      await page.waitForTimeout(350)
      assert.equal(await page.locator('#neuralLabels svg').count(), 0)
      await shot('network')
      assert.equal(await page.locator('#neuralBadges .task').count(), 1)
      await page.locator('#neuralViewport[data-outer="2"]').waitFor()
      const active = page.locator('#neuralBadges .task')
      const before = await active.boundingBox()
      const second = await pendingPoint(page, 2)
      await page.mouse.move(...second)
      await page.locator('#outerHint', { hasText: '重传失败的附件' }).waitFor()
      await page.mouse.click(...second)
      await page.locator('#desk.leftPane .side').waitFor()
      assert.deepEqual(await active.boundingBox(), before)
      await page.getByText(/交付依赖 · 1 个前置/).waitFor()
      assert.equal(await page.locator('#neuralLines .prereq').count(), 0)
      await page
        .locator('#neuralLines .outerDependency[data-done="false"]')
        .waitFor({ state: 'attached' })
      await page.getByText(/交付依赖 · 1 个前置/).click()
      await page.locator('#feed details[data-trace] button', { hasText: '阻塞源' }).click()
      await page
        .locator('#feed details[data-trace] button', { hasText: '直接下游' })
        .waitFor({ state: 'attached' })
      await page.locator('#feed details[data-trace] summary').click()
      await page.locator('#feed details[data-trace] button', { hasText: '直接下游' }).click()
      await page.locator('#feed article h3', { hasText: '重传失败的附件' }).waitFor()
      const side = await page.locator('#desk .side').boundingBox()
      const footer = await page.locator('footer').boundingBox()
      assert.ok(side.y + side.height <= footer.y)
      await shot('detail')
      await click('全部动态')
      await page.locator('#desk[data-pane="log"]').waitFor()
      await click('关闭详情')
      await click('图例说明')
      await page.keyboard.press('Escape')
      await page.click('#resetNet')
      await page.locator('#neuralViewport[data-detail="2"]').waitFor()
      const point = page.locator('#neuralBadges .task').first()
      const p = await point.boundingBox()
      await page.mouse.move(Math.round(p.x + p.width / 2), Math.round(p.y + p.height / 2))
      await page.mouse.wheel(0, -250)
      await page.locator('#neuralViewport[data-detail="3"]').waitFor()
      await page.waitForTimeout(120)
      const q = await point.boundingBox()
      assert.ok(Math.abs(p.x - q.x) < 2 && Math.abs(p.y - q.y) < 2)
      await page.click('#resetNet')
      await page.click('#meter')
      await page
        .getByText(/未上报/)
        .first()
        .waitFor()
      // 用量模式下点微光点，设置里的项目用量直接定位到这项任务。
      assert.equal(await page.locator('#meter').getAttribute('aria-pressed'), 'true')
      await page.mouse.click(...(await pendingPoint(page, 2)))
      await page
        .locator('#usageSummary option:checked', { hasText: '重传失败的附件' })
        .waitFor({ state: 'attached' })
      await page.click('#closePrefs')
      await page.click('#meter')
      assert.equal(await page.locator('#meter').getAttribute('aria-pressed'), 'false')
      await page.click('#hold')
      await page.locator('#hold[aria-pressed="false"]').waitFor()
      await click('设置')
      await page.selectOption('#usagePeriod', 'range')
      await page.fill('#usageStart', '2026-01-01')
      await page.fill('#usageEnd', '2026-01-02')
      await page.click('#applyDates')
      await page.locator('#usageSummary strong', { hasText: '项目 · 0 回合' }).waitFor()
      await page.click('#closePrefs')
      await page.fill('#search', '重传附件')
      await page.locator('#searchResults .taskResult').click()
      await page.locator('#feed article h3', { hasText: '重传失败的附件' }).waitFor()
      assert.equal(await page.locator('#neuralLabels [data-task="' + ids[1] + '"].task').count(), 0)
      await page.keyboard.press('Escape')
      await page.click('#rewind')
      await page.waitForFunction(() => document.querySelector('#trailEvents').options.length >= 4)
      await page.locator('#seek').press('Home')
      await page.locator('#trailTime', { hasText: '项目建立' }).waitFor()
      await page.locator('#neuralViewport[data-tasks="0"]').waitFor()
      assert.ok(await page.locator('footer').evaluate((n) => n.inert))
      await click('返回当前')
      await page.locator('#neuralViewport[data-tasks="3"]').waitFor()
      await page.click('#showBots')
      await page.locator('#botControls').waitFor()
      await page.click('#showMemory')
      await page.locator('#memoryControls').waitFor()
      await page.click('#homeNet')
      await page.reload()
      await page.locator('#neuralViewport[data-tasks="3"]').waitFor()
      await page.click('#rewind')
      await page.waitForFunction(() => document.querySelector('#trailEvents').options.length >= 4)
      await page.locator('#trailEvents').selectOption({ index: 1 })
      await page.locator('#neuralViewport[data-tasks="1"]').waitFor()
      await click('返回当前')
      await page.locator('#neuralViewport[data-tasks="3"]').waitFor()
      await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].setSize(1024, 700))
      await page.waitForTimeout(300)
      await shot('narrow')
      // 5 号微光点在原稿初始裁剪范围外。键盘选中后由真实鼠标验证拾取。
      await page.evaluate(async () => {
        const p = document.querySelector('#projects').value
        await window.e0.create(p, { title: '小窗对照' })
        await window.e0.create(p, { title: '视野外的微光点' })
      })
      await page.locator('#neuralViewport[data-tasks="5"]').waitFor()
      await page.click('#hold')
      await page.locator('#hold[aria-pressed="true"]').waitFor()
      await page.click('#resetNet')
      await page.fill('#search', '视野外的微光点')
      await page.press('#search', 'Enter')
      await page.locator('#feed article h3', { hasText: '视野外的微光点' }).waitFor()
      // 详情滑入到位后再量可见区域。界面按布局位置居中，两者应当一致。
      await page
        .locator('#desk .side')
        .evaluate((side) => Promise.all(side.getAnimations().map((a) => a.finished)))
      const graph = await page.locator('#graph').boundingBox()
      const detail = await page.locator('#desk .side').boundingBox()
      const cx = (graph.x + detail.x) / 2,
        cy = graph.y + graph.height / 2
      await page.evaluate(
        () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
      )
      await page.mouse.move(cx, cy)
      await page.locator('#outerHint', { hasText: '视野外的微光点' }).waitFor()
      await page.keyboard.press('Escape')
      await page.locator('#desk .side').waitFor({ state: 'hidden' })
      await page.mouse.click(cx, cy)
      await page.locator('#feed article h3', { hasText: '视野外的微光点' }).waitFor()
      await click('关闭详情')
      await page.click('#hold')
      await page.locator('#hold[aria-pressed="false"]').waitFor()
      await page.click('#add')
      await click('返回项目')
      await page.locator('#desk.neural #neuralViewport[data-tasks="5"]').waitFor()
      await page.click('#add')
      await create('空白项目')
      assert.equal(await page.locator('#neuralLabels .task').count(), 0)
      assert.equal(await page.locator('#neuralViewport').getAttribute('data-tasks'), '0')
      assert.deepEqual(errors, [])
      // 原稿的同一份数据，独立执行 network.html 第 465–544 行及原投影函数。
      // t=0，视角为零，原点和缩放归一化。用 Electron 的实际图标坐标做回归。
      const src = original
      assert.equal(
        require('node:crypto').createHash('sha256').update(src).digest('hex'),
        '76a867bc215d7b075a77f668649c9282ebd1132865cc94fd0ef9a8c4b830df29',
      )
      const runtime = await page.evaluate(() => installNeuralCanvas.toString())
      for (const [a, b] of [
        [465, 478],
        [480, 485],
        [486, 500],
        [501, 536],
        [538, 850],
        [990, 1023],
        [1097, 1115],
        [1320, 1372],
        [1373, 1377],
        [1379, 1383],
      ])
        assert.ok(
          runtime.includes(
            src
              .split('\n')
              .slice(a - 1, b)
              .join('\n')
              .replace(
                '  if(X<2||X>W-2||Y<2||Y>H-2)continue',
                'if (!visibleOuter(t, X, Y, d)) continue',
              ),
          ),
          '桌面缺少原稿代码 ' + a + '–' + b,
        )
      assert.ok(!runtime.includes('断线后接着读'))
      const positions = await page.evaluate(async (input) => {
        const old = document.getElementById('neuralViewport'),
          root = old.cloneNode(true)
        for (const name of ['neuralBadges', 'neuralLines', 'neuralLabels'])
          root.querySelector('#' + name).replaceChildren()
        old.replaceWith(root)
        document.getElementById('neuralEmpty').hidden = true
        const engine = installNeuralCanvas(root, () => {})
        engine.enable(true)
        engine.pause(true)
        engine.render('神经网络实验室', input, 'row-1', false)
        await new Promise((resolve) => requestAnimationFrame(resolve))
        if (!root.querySelector('#neuralLines .prereq')) throw Error('主链任务未显示依赖')
        engine.focus('')
        await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
        const { x, y } = root.getBoundingClientRect(),
          w = root.clientWidth,
          h = root.clientHeight,
          z = Math.min(w / 490, h / 373)
        return Array.from(root.querySelectorAll('#neuralBadges .medal'), (el) => {
          const r = el.getBoundingClientRect()
          return [(r.x + r.width / 2 - x - w * 0.5) / z, (r.y + r.height / 2 - y - h * 0.456) / z]
        })
      }, anchors.input)
      assert.equal(positions.length, anchors.expected.length)
      const error = Math.max(
        ...positions.flatMap((p, i) => p.map((v, k) => Math.abs(v - anchors.expected[i][k]))),
      )
      t.diagnostic('原稿与桌面端八个锚点最大坐标偏差（归一化） ' + error)
      assert.ok(error < 0.01)
      await page.locator('#neuralViewport[data-outer="187"]').waitFor()
      await shot('same')
      const scene = page.locator('#neuralViewport')
      for (const [delta, level] of [
        [550, 0],
        [-200, 1],
        [-350, 2],
        [-250, 3],
        [-250, 4],
        [-350, 5],
      ]) {
        await scene.evaluate((root, dy) => {
          const target = root.querySelector('#neuralBadges .task').getBoundingClientRect()
          root.dispatchEvent(
            new WheelEvent('wheel', {
              deltaY: dy,
              clientX: target.x + target.width / 2,
              clientY: target.y + target.height / 2,
              cancelable: true,
            }),
          )
        }, delta)
        await page.locator('#neuralViewport[data-detail="' + level + '"]').waitFor()
        if (level >= 3) assert.ok((await page.locator('#neuralLabels .extraStep:visible').count()) > 0)
        if (level === 5) await page.locator('.extraStep:visible .step-record').first().waitFor()
      }
      assert.deepEqual(errors, [])
    } finally {
      await shot('last')
    }
  },
)
