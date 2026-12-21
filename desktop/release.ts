// 仅由隔离测试宿主加载。安装包是声明式卡片布局，不运行候选代码。
import { DatabaseSync } from 'node:sqlite'
import { createHash } from 'node:crypto'
import { realpathSync, readdirSync, lstatSync, readFileSync, writeFileSync, renameSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, dirname, join } from 'node:path'

export function digest(value: string) {
  return createHash('sha256').update(value).digest('hex')
}

type Channel = 'stable' | 'trial'
type Layout = { version: string; schema: number; spacing: number; actions: string[] }
type Receipt = {
  candidate: string
  card: string
  finding: string
  project: string
  impact: string
  author: string
  reviewer: string
  test: string
  passed: boolean
  hash: string
}
type Build = { layout: Layout; evidence: Receipt }
type Scope = {
  hash: string
  project: string
  change: 'spacing' | 'major'
  epoch: number
  expires: number
}
type Health = { errors: number; latency: number }
type State = {
  slot: 0 | 1
  stable: Build
  trial?: Build
  checkpoint?: Build
  active: Channel
  epoch: number
  paused: boolean
  phase: 'ready' | 'prepared' | 'observing' | 'blocked'
  effects: string[]
  busy: string[]
  before: Health
  grant?: Scope
  seen: string[]
}
const baseline: Layout = { version: '1', schema: 3, spacing: 1, actions: ['查看', '签收'] }
const initial: Build = {
  layout: baseline,
  evidence: {
    candidate: '初始',
    card: '样例卡',
    finding: '初始安装',
    project: '样例',
    impact: '原布局',
    author: '样例',
    reviewer: '夹具',
    test: '基线',
    passed: true,
    hash: digest(JSON.stringify(baseline)),
  },
}
function intact(build: Build) {
  return digest(JSON.stringify(build.layout)) === build.evidence.hash
}
function change(s: State) {
  return JSON.stringify(s.trial?.layout.actions) === JSON.stringify(s.stable.layout.actions)
    ? 'spacing'
    : 'major'
}
function display(build: Build) {
  if (!intact(build)) throw Error('构建摘要不符')
  const { version, actions, spacing } = build.layout
  return { version, hash: build.evidence.hash, scene: actions.join(' '.repeat(spacing)) }
}
function healthy(h: Health) {
  return Number.isFinite(h.latency) && h.latency > 0 && h.errors === 0
}

// 同一事务提交活动指针、恢复点和原卡事件。两个通道的布局互不共享可写状态。
export class Installation {
  private db: DatabaseSync
  private dir: string
  constructor(
    root: string,
    private readonly trusted: readonly string[],
  ) {
    const dir = realpathSync(root)
    if (dirname(dir) !== realpathSync(tmpdir()) || !/^rota-p6-[\w-]+$/.test(basename(dir)))
      throw Error('仅允许临时测试安装')
    this.dir = dir
    const file = join(dir, 'release.sqlite')
    const entries = readdirSync(dir)
    if (entries.length && !entries.includes('release.sqlite')) throw Error('缺少测试安装')
    for (const name of entries) {
      const stat = lstatSync(join(dir, name))
      if (
        ![
          'release.sqlite',
          'release.sqlite-journal',
          'stable-0.json',
          'stable-1.json',
          'trial.json',
          'pending.json',
        ].includes(name) ||
        !stat.isFile() ||
        stat.nlink !== 1
      )
        throw Error('测试目录异常')
    }
    this.db = new DatabaseSync(file)
    try {
      this.db.exec('PRAGMA locking_mode=EXCLUSIVE; PRAGMA synchronous=FULL; BEGIN EXCLUSIVE')
      if (!entries.length) {
        this.db.exec(
          'CREATE TABLE installation(id INTEGER PRIMARY KEY CHECK(id=1), body TEXT NOT NULL); CREATE TABLE history(seq INTEGER PRIMARY KEY, entry TEXT NOT NULL)',
        )
        this.install('stable-0', initial)
        const s: State = {
          slot: 0,
          stable: initial,
          active: 'stable',
          epoch: 0,
          paused: false,
          phase: 'ready',
          effects: [],
          busy: [],
          before: { errors: 0, latency: 100 },
          seen: [],
        }
        this.db.prepare('INSERT INTO installation VALUES(1,?)').run(JSON.stringify(s))
      }
      this.db.exec('COMMIT')
      this.update((s) => {
        s.epoch++
        delete s.grant
        if (s.phase === 'prepared' || s.phase === 'observing') return this.restore(s, '切换中断')
        if (s.active === 'trial' && (!s.trial || !this.matches('trial', s.trial))) {
          s.active = 'stable'
          s.paused = true
          return '进化版损坏，停止试用'
        }
        return '启动'
      })
    } catch (error) {
      this.close()
      throw error
    }
  }
  // 只覆盖非活动槽。指针提交前退出时，未引用的文件不会被加载。
  private install(name: string, build: Build) {
    const file = join(this.dir, name + '.json')
    const staging = join(this.dir, 'pending.json')
    writeFileSync(staging, JSON.stringify(build.layout), { mode: 0o600, flush: true })
    renameSync(staging, file)
    if (!this.matches(name, build)) throw Error('安装校验失败')
  }
  private matches(name: string, build: Build) {
    try {
      const file = join(this.dir, name + '.json')
      const stat = lstatSync(file)
      return (
        stat.isFile() &&
        stat.nlink === 1 &&
        intact(build) &&
        digest(readFileSync(file, 'utf8')) === build.evidence.hash
      )
    } catch {
      return false
    }
  }
  close() {
    if (this.db.isOpen) this.db.close()
  }
  private read(): State {
    const row = this.db.prepare('SELECT body FROM installation WHERE id=1').get()
    return JSON.parse(String(row?.body))
  }
  private update(fn: (s: State) => string) {
    this.db.exec('BEGIN EXCLUSIVE')
    try {
      const s = this.read()
      const target = s.trial ?? s.stable
      const event = fn(s)
      const entry = {
        event,
        time: Date.now(),
        epoch: s.epoch,
        phase: s.phase,
        active: s.active,
        running: (s.active === 'trial' ? s.trial : s.stable)?.layout.version,
        stable: s.stable.evidence.hash,
        trial: s.trial?.evidence.hash,
        checkpoint: s.checkpoint?.evidence.hash,
        evidence: (s.trial ?? target).evidence,
        version: (s.trial ?? target).layout.version,
      }
      this.db.prepare('UPDATE installation SET body=? WHERE id=1').run(JSON.stringify(s))
      this.db.prepare('INSERT INTO history(entry) VALUES(?)').run(JSON.stringify(entry))
      this.db.exec('COMMIT')
      return event
    } catch (error) {
      this.db.exec('ROLLBACK')
      throw error
    }
  }
  view() {
    const s = this.read()
    if (!this.matches('stable-' + s.slot, s.stable)) throw Error('稳定版损坏')
    return {
      active: s.active,
      stable: display(s.stable),
      trial: s.trial && this.matches('trial', s.trial) ? display(s.trial) : undefined,
      checkpoint: s.checkpoint?.layout.version,
      paused: s.paused,
      phase: s.phase,
      epoch: s.epoch,
      history: this.db
        .prepare('SELECT entry FROM history ORDER BY seq')
        .all()
        .map((r) => JSON.parse(String(r.entry))),
    }
  }
  receive(layout: Layout, receipt: Receipt) {
    return this.update((s) => {
      if (s.paused || s.phase !== 'ready' || s.trial) throw Error('已暂停或候选未处理')
      const build = { layout, evidence: receipt }
      if (
        !this.trusted.includes(digest(JSON.stringify(receipt))) ||
        !intact(build) ||
        layout.schema !== 3 ||
        typeof layout.version !== 'string' ||
        !/^\d+$/.test(layout.version) ||
        layout.version === s.stable.layout.version ||
        !Number.isInteger(layout.spacing) ||
        layout.spacing < 1 ||
        layout.spacing > 8 ||
        !Array.isArray(layout.actions) ||
        !layout.actions.length ||
        !layout.actions.every((a) => typeof a === 'string' && a.trim()) ||
        ![
          receipt.candidate,
          receipt.card,
          receipt.finding,
          receipt.impact,
          receipt.author,
          receipt.reviewer,
          receipt.test,
        ].every((v) => typeof v === 'string' && v.trim()) ||
        receipt.project !== s.stable.evidence.project ||
        receipt.author === receipt.reviewer ||
        receipt.passed !== true ||
        s.seen.includes(receipt.candidate) ||
        s.seen.includes(receipt.hash)
      )
        throw Error('来源、独立验收、兼容性或去重检查失败')
      s.seen.push(receipt.candidate, receipt.hash)
      this.install('trial', build)
      s.trial = build
      return '接收进化版'
    })
  }
  pause(value: boolean) {
    return this.update((s) => {
      if (!value && s.phase !== 'ready') throw Error('需先恢复')
      s.epoch++
      s.paused = value
      delete s.grant
      return value ? '暂停' : '继续'
    })
  }
  // 占用由模拟宿主按所有项目汇总。副作用意图只增不减。
  occupancy(items: string[]) {
    return this.update((s) => {
      s.busy = items
      return '核对占用 ' + items.join('、')
    })
  }
  intent(reason: string) {
    return this.update((s) => {
      s.effects.push(reason)
      return '副作用意图 ' + reason
    })
  }
  private idle(s: State) {
    if (s.busy.length) throw Error('切换中止 ' + s.busy.join('、'))
  }
  switchTo(channel: Channel) {
    return this.update((s) => {
      this.idle(s)
      if (
        s.phase !== 'ready' ||
        (channel === 'trial' && (!s.trial || s.paused || !this.matches('trial', s.trial)))
      )
        throw Error('通道不可切换')
      s.active = channel
      s.epoch++
      delete s.grant
      return '切换通道'
    })
  }
  decide(scope: Scope, action: 'auto' | 'approve' | 'reject' | 'revoke') {
    return this.update((s) => {
      if (
        !s.trial ||
        (s.phase !== 'ready' && !(s.phase === 'prepared' && action === 'revoke')) ||
        scope.epoch !== s.epoch ||
        scope.hash !== s.trial.evidence.hash ||
        scope.project !== s.trial.evidence.project ||
        scope.change !== change(s) ||
        !Number.isSafeInteger(scope.expires) ||
        scope.expires <= Date.now()
      )
        throw Error('授权范围或时效不符')
      if (action === 'reject') {
        this.idle(s)
        s.active = 'stable'
        s.epoch++
        delete s.trial
        delete s.grant
        return '拒绝改动'
      }
      if (action === 'revoke' && s.phase === 'prepared') return this.restore(s, '撤销授权')
      if (action === 'revoke') {
        s.epoch++
        delete s.grant
        return '撤销授权'
      }
      if (s.paused || (action !== 'approve' && (action !== 'auto' || change(s) !== 'spacing')))
        throw Error('暂停或需本人批准')
      s.grant = scope
      return (action === 'auto' ? '低风险预授权 ' : '模拟本人批准 ') + JSON.stringify(scope)
    })
  }
  private authorized(s: State) {
    this.idle(s)
    if (
      s.paused ||
      !s.grant ||
      s.grant.expires <= Date.now() ||
      !s.trial ||
      !this.matches('trial', s.trial) ||
      !this.matches('stable-' + s.slot, s.stable) ||
      s.effects.length
    )
      throw Error('授权失效或无法安全恢复')
  }
  // 测试宿主提供独立健康探针，异常或缺失结果按失败处理。
  promote(before: Health, probe: (scene: ReturnType<typeof display>) => Health) {
    this.prepare(before)
    try {
      this.activate()
      return this.observe(probe(this.view().stable))
    } catch {
      return this.rollback('升级或健康检查失败')
    }
  }
  prepare(before: Health) {
    return this.update((s) => {
      if (s.phase !== 'ready' || !healthy(before)) throw Error('无法建立健康基线')
      this.authorized(s)
      s.before = before
      s.checkpoint = s.stable
      s.phase = 'prepared'
      return '已建立恢复点 ' + JSON.stringify(before)
    })
  }
  activate() {
    return this.update((s) => {
      if (s.phase !== 'prepared' || !s.trial) throw Error('未准备')
      this.authorized(s)
      s.slot = s.slot === 0 ? 1 : 0
      this.install('stable-' + s.slot, s.trial)
      s.stable = s.trial
      s.active = 'stable'
      s.epoch++
      delete s.grant
      s.phase = 'observing'
      return '晋级观察'
    })
  }
  observe(after: Health) {
    return this.update((s) => {
      if (s.phase !== 'observing') throw Error('未在观察')
      if (
        !this.matches('stable-' + s.slot, s.stable) ||
        s.paused ||
        !healthy(after) ||
        after.latency > s.before.latency * 1.5
      )
        return this.restore(s, '健康退化 ' + JSON.stringify(after))
      s.phase = 'ready'
      delete s.trial
      return '晋级通过 ' + JSON.stringify(after)
    })
  }
  rollback(reason: string) {
    return this.update((s) => {
      if (!s.checkpoint || s.phase === 'blocked' || (s.phase === 'ready' && s.trial))
        throw Error('无可用恢复点')
      return this.restore(s, reason)
    })
  }
  private restore(s: State, reason: string) {
    s.paused = true
    delete s.grant
    const previous = s.phase === 'prepared' ? s.slot : s.slot === 0 ? 1 : 0
    if (
      s.effects.length ||
      s.busy.length ||
      !s.checkpoint ||
      !this.matches('stable-' + previous, s.checkpoint)
    ) {
      s.phase = 'blocked'
      return '禁止回退，需向前修复 ' + reason
    }
    s.slot = previous
    s.stable = s.checkpoint
    s.active = 'stable'
    s.epoch++
    s.phase = 'ready'
    delete s.trial
    delete s.checkpoint
    return '已恢复并暂停 ' + reason
  }
}
