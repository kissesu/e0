// 数据备份与恢复面板。设置页显示上次备份，完整列表、恢复和切换在单独的对话框里。
type BackupCounts = {
  projects: number
  tasks: number
  dependencies: number
  drafts: number
  messages: number
}
type BackupItem = {
  name: string
  created: number
  reason?: string
  counts?: BackupCounts
  bytes?: number
  lost?: number
  path?: string
  shared?: boolean
  error?: string
}
type RestoredData = {
  name: string
  source: BackupItem
  isolated: boolean
  why: string | null
  // 恢复时当前业务库读不出来，遗忘记录少核对了一项。
  unverified?: boolean
  unlinked?: number
}
type BackupProgress = {
  running: string | null
  last: { kind: string; data?: BackupItem | RestoredData; error?: string } | null
}
type BackupStatus = {
  backups: BackupItem[]
  used: number
  limit: { count: number; bytes: number }
  prepared: RestoredData | null
  kept: string[]
  restored: RestoredData | null
  failed: { at: number; error: string } | null
  broken: string | null
  progress: BackupProgress
}
const vault = (
  window as unknown as { e0backup: { call: (op: string, name?: string) => Promise<unknown> } }
).e0backup
const backupDialog = el<HTMLDialogElement>('backupDialog')
const backupReasons: Record<string, string> = {
  manual: '手动备份',
  upgrade: '升级前自动备份',
  switch: '切换数据前自动备份',
  export: '导出的备份',
}
const backupWork: Record<string, string> = {
  create: '正在备份并核对',
  export: '正在导出并核对',
  restore: '正在恢复到新目录并校验，当前数据不变',
}
const backupTime = (at: number) => new Date(at).toLocaleString('zh-CN', { hour12: false })
const backupSize = (n = 0) =>
  n >= 1 << 30 ? (n / 2 ** 30).toFixed(1) + ' GB' : (n / 2 ** 20).toFixed(1) + ' MB'
const backupError = (e: unknown) => String(e).split('Error: ').at(-1) ?? '操作未完成'
function backupTotals(c?: BackupCounts) {
  return c
    ? `项目 ${c.projects} · 任务 ${c.tasks} · 依赖 ${c.dependencies} · 草稿 ${c.drafts} · 讨论 ${c.messages}`
    : ''
}
// 设置页和对话框共用一行进展和结果，两处始终一致。
function backupNote(text: string, bad = false) {
  for (const id of ['backupState', 'backupLast']) {
    el(id).textContent = text
    el(id).classList.toggle('bad', bad)
  }
}
function backupBusy(on: boolean) {
  document
    .querySelectorAll<HTMLButtonElement>('[data-backup], #backupDialog .backupItem button')
    .forEach((b) => (b.disabled = on))
}

let backupTurn = 0
async function refreshBackups(): Promise<BackupStatus | undefined> {
  const turn = ++backupTurn
  let view: BackupStatus
  try {
    view = (await vault.call('status')) as BackupStatus
  } catch (e) {
    if (turn === backupTurn) backupNote('无法读取备份 · ' + backupError(e), true)
    return
  }
  if (turn !== backupTurn) return
  paintBackups(view)
  if (view.progress.running) await followBackup(view.progress.running)
  return view
}
// 操作在服务后台进行，关闭对话框也会继续，重新打开时接着显示。
async function followBackup(kind: string) {
  const turn = ++backupTurn
  backupBusy(true)
  backupNote(backupWork[kind] ?? '正在处理')
  let state: BackupProgress
  try {
    do {
      await new Promise((next) => setTimeout(next, 300))
      if (turn !== backupTurn) return
      state = (await vault.call('progress')) as BackupProgress
    } while (state.running)
  } catch (e) {
    if (turn === backupTurn) {
      backupBusy(false)
      backupNote('进展未知，请重新打开查看 · ' + backupError(e), true)
    }
    return
  }
  if (turn !== backupTurn) return
  const { last } = state
  await refreshBackups()
  if (last?.error) return backupNote(last.error, true)
  if (kind === 'restore') return backupNote('已恢复到新目录并通过校验，当前数据没有变化')
  const saved = last?.data as BackupItem
  const lost = saved.lost ? ` · ${saved.lost} 个附件早已丢失或被改动，没有备份` : ''
  if (kind === 'create') return backupNote('备份完成 · ' + backupTotals(saved.counts) + lost)
  backupNote(
    '已导出到 ' +
      saved.path +
      lost +
      (saved.shared ? ' · 这个磁盘不区分文件所有者，本机其他用户也能读取' : ''),
    !!saved.shared,
  )
}
async function startBackup(op: string, name?: string) {
  backupBusy(true)
  try {
    const state = (await vault.call(op, name)) as BackupProgress | null
    if (state?.running || state?.last) return await followBackup(state.running ?? state.last!.kind)
  } catch (e) {
    backupBusy(false)
    return backupNote(backupError(e), true)
  }
  backupBusy(false)
}
async function switchBackup(next: RestoredData) {
  // 离开前保存正在写的内容，切换前的自动备份会包含它。
  await save().catch(() => {})
  backupBusy(true)
  try {
    await vault.call('switch', next.name)
    backupTurn++
    backupNote('正在切换数据，完成后自动连接')
  } catch (e) {
    backupBusy(false)
    backupNote(backupError(e), true)
  }
}
async function discardBackup() {
  await vault.call('discard')
  await refreshBackups()
  backupNote('已放弃恢复出的数据，当前数据和备份不变')
}

const backupFailure = (failed: { at: number; error: string }) =>
  backupTime(failed.at) + ' 没有切换数据，原数据不变 · ' + failed.error
function backupPrepared(next: RestoredData, broken: boolean) {
  const box = make('div', '', 'backupItem')
  box.id = 'backupPrepared'
  box.append(
    make('strong', '已恢复，等待切换'),
    make('p', backupTime(next.source.created) + ' 的备份 · ' + backupTotals(next.source.counts)),
  )
  if (next.isolated)
    box.append(
      make(
        'p',
        next.why +
          '。为避免已遗忘的内容重新出现，切换后项目记忆保持隔离，不能检索、收录和引用。任务、讨论和草稿不受影响。',
        'bad',
      ),
    )
  if (next.unverified)
    box.append(
      make(
        'p',
        '当前业务库无法读取，遗忘记录少核对了一项，只确认隐私库完整且不少于现有备份中的记录。如果隐私库曾被换回旧版本，此前遗忘的内容可能重新出现。',
        'bad',
      ),
    )
  box.append(
    make(
      'p',
      '切换时会重启本机服务。' +
        (broken
          ? '当前数据无法打开，切换前不会另存备份，原数据目录整个保留。'
          : '切换前自动备份当前数据，原数据目录整个保留。') +
        '没有完成的执行需要重开，工作树留在原目录。',
    ),
  )
  const tools = make('div', '', 'row')
  tools.append(
    button('放弃', () => discardBackup().catch((e) => backupNote(backupError(e), true))),
    button('切换到这份数据', () => switchBackup(next), 'primary'),
  )
  box.append(tools)
  return box
}
function paintBackups(view: BackupStatus) {
  const { backups, limit } = view
  const [latest] = backups
  backupNote(
    view.broken
      ? '本机数据无法打开，原文件没有改动 · ' + view.broken
      : latest
        ? '上次备份 ' +
          backupTime(latest.created) +
          ' · ' +
          (latest.error ?? backupTotals(latest.counts))
        : '还没有备份',
    !!(view.broken || latest?.error),
  )
  el('backupLimit').textContent =
    `现有 ${backups.length} 份，共 ${backupSize(view.used)}。最多保留 ${limit.count} 份、${backupSize(limit.bytes)}，超出后从最早的开始清理，最新一份始终保留。`
  const items = view.prepared ? [backupPrepared(view.prepared, !!view.broken)] : []
  for (const item of backups) {
    const row = make('div', '', 'backupItem')
    const text = make('div')
    text.append(
      make('strong', backupTime(item.created)),
      make(
        'small',
        item.error ? '不可用' : `${backupReasons[item.reason!]} · ${backupSize(item.bytes)}`,
      ),
      make('p', item.error ?? backupTotals(item.counts), item.error ? 'bad' : ''),
    )
    row.append(text)
    if (!item.error) row.append(button('恢复', () => startBackup('prepare', item.name)))
    items.push(row)
  }
  if (!backups.length)
    items.push(make('p', '还没有备份。升级数据格式前，以及在数据能正常打开时切换前，会自动备份。'))
  el('backupList').replaceChildren(...items)
  const notes = []
  if (view.failed) notes.push(make('p', backupFailure(view.failed), 'bad'))
  if (view.restored) {
    notes.push(make('p', '当前数据来自 ' + backupTime(view.restored.source.created) + ' 的备份。'))
    if (view.restored.unlinked)
      notes.push(
        make('p', `${view.restored.unlinked} 个原工作树没能重新登记到仓库，文件仍在原数据目录。`, 'bad'),
      )
  }
  if (view.kept.length)
    notes.push(
      make('p', '切换后保留的原数据目录，e0 不会自动删除。确认不再需要后可自行移到废纸篓：'),
      ...view.kept.map((path) => make('code', path)),
    )
  el('backupKept').replaceChildren(...notes)
  backupBusy(false)
  // 数据打不开时没有可供备份的内容。
  for (const b of document.querySelectorAll<HTMLButtonElement>('[data-backup="save"]'))
    b.disabled = !!view.broken
}
async function showBackups() {
  if (!backupDialog.open) backupDialog.showModal()
  return refreshBackups()
}

for (const id of ['createBackup', 'createBackupHere']) el(id).onclick = () => startBackup('create')
el('exportBackup').onclick = () => startBackup('export')
el('restoreFolder').onclick = () => startBackup('prepare')
for (const id of ['openBackups', 'openRestore']) el(id).onclick = () => showBackups()
new MutationObserver(() => {
  if (panel.open) void refreshBackups()
}).observe(panel, { attributeFilter: ['open'] })
// 切换后说明结果。数据打不开时，连接失败可能早于这段脚本就绪，这里补上。
void vault
  .call('arrived')
  .then(async (arrived) => {
    if (!arrived && !document.body.dataset.broken) return
    const view = await showBackups()
    if (!arrived || !view) return
    // 恢复出的目录还在等待，说明没有切换成。
    if (view.failed) backupNote(backupFailure(view.failed), true)
    else if (view.prepared) backupNote('没有切换数据，原数据不变，请重试', true)
    else if (view.restored)
      backupNote('已切换到 ' + backupTime(view.restored.source.created) + ' 的备份，原数据目录已保留')
  })
  .catch(() => {})
