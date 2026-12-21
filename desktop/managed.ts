import { claude, codex, type Input, type Broker } from './adapter'
import {
  mkdtempSync,
  rmSync,
  closeSync,
  constants,
  fstatSync,
  openSync,
  readFileSync,
  realpathSync,
  lstatSync,
  writeFileSync,
  writeSync,
} from 'node:fs'
import { basename, dirname, join, sep } from 'node:path'
import { tmpdir } from 'node:os'

const before = '{"card":[10,20,120,60],"lineY":40}\n'
const after = before.replace(':40', ':90')
type Scope = Input & { attempt: string; writer: string; cwd: string }
type Action = 'send' | 'layout.json' | 'final'
type Event =
  | { kind: 'accepted'; model: string; turn: string }
  | { kind: 'delta' | 'final' | 'error'; text: string }
  | { kind: 'tool'; call: string; tool: string; state: 'started' | 'denied' | 'completed' | 'failed' }
  | { kind: 'stopped' | 'interrupted'; text: string; changed: boolean }
type Owner = {
  check: (scope: Readonly<Scope>, action: Action) => boolean
  emit: (event: Event & { attempt: string; writer: string }) => void
}
function matches(path: string, value: string) {
  const info = lstatSync(path)
  return (
    info.isFile() &&
    info.nlink === 1 &&
    info.size === Buffer.byteLength(value) &&
    readFileSync(path, 'utf8') === value
  )
}

// 仅由隔离演练宿主调用。模型不提供目录、命令或文件内容，写权不交给供应商。
export async function runManaged(request: Scope, owner: Owner, controller: AbortController) {
  const scope = Object.freeze({ ...request })
  const { cwd, attempt, writer, provider, model } = scope
  const owned = dirname(cwd)
  const marker = join(owned, 'managed-writer')
  const layout = join(cwd, 'layout.json')
  const signal = controller.signal
  const emit = (event: Event) => owner.emit({ ...event, attempt, writer })
  let completed = false,
    accepted = false,
    changed = false,
    closed = false,
    used = false
  let claimed = false,
    answer = ''
  const check = (action: Action) => {
    if (
      closed ||
      signal.aborted ||
      owner.check(scope, action) !== true ||
      signal.aborted ||
      realpathSync(cwd) !== cwd ||
      !matches(join(owned, 'owner'), attempt) ||
      (claimed && !matches(marker, writer))
    )
      throw Error('已停止或许可失效')
  }
  if (
    !attempt.trim() ||
    !writer.trim() ||
    !model.trim() ||
    !['codex', 'claude'].includes(provider) ||
    realpathSync(cwd) !== cwd ||
    !cwd.startsWith(realpathSync(tmpdir()) + sep) ||
    basename(cwd) !== 'worker' ||
    basename(owned) !== attempt
  )
    throw Error('隔离目录或本轮归属无效')
  const home = mkdtempSync(join(tmpdir(), 'rota-managed-'))
  const timer = setTimeout(() => controller.abort(), 120000)
  let onStop!: () => void
  const stopped = new Promise<never>((_, reject) => {
    onStop = () => reject(Error('已停止'))
  })
  const calls = new Set<string>()
  const broker: Broker = {
    cwd,
    env: { HOME: home, CODEX_HOME: home, CLAUDE_CONFIG_DIR: home, PATH: process.env.PATH },
    call(call, tool, args) {
      if (closed || signal.aborted || !call || calls.has(call)) return false
      calls.add(call)
      const event = (state: 'started' | 'denied' | 'completed' | 'failed') =>
        emit({ kind: 'tool', tool, call, state })
      event('started')
      if (
        !accepted ||
        used ||
        tool !== 'apply_layout' ||
        !args ||
        typeof args !== 'object' ||
        Array.isArray(args) ||
        Object.keys(args).length
      ) {
        event('denied')
        return false
      }
      used = true
      try {
        check('layout.json')
        const fd = openSync(layout, constants.O_RDWR | constants.O_NOFOLLOW | constants.O_NONBLOCK)
        try {
          const info = fstatSync(fd)
          if (
            !info.isFile() ||
            info.nlink !== 1 ||
            info.size !== before.length ||
            readFileSync(fd, 'utf8') !== before
          )
            throw Error('样例已变化')
          check('layout.json')
          const current = lstatSync(layout)
          if (
            !matches(layout, before) ||
            info.dev !== current.dev ||
            info.ino !== current.ino ||
            current.nlink !== 1
          )
            throw Error('目录归属已变化')
          changed = true
          if (writeSync(fd, after, 0, 'utf8') !== after.length) throw Error('写入不完整')
        } finally {
          closeSync(fd)
        }
      } catch (e) {
        event('failed')
        throw e
      }
      completed = true
      event('completed')
      return true
    },
  }
  const send = (event: Event) => {
    if (event.kind === 'final') {
      answer = event.text
      return
    }
    check('send')
    if (event.kind === 'accepted') accepted = true
    emit(event)
  }
  const handoff = async () => check('send')
  try {
    check('send')
    // 与 D1 的 owner 同目录。每次尝试只创建一次，异常退出也不自动解封。
    writeFileSync(marker, writer, { flag: 'wx', mode: 0o600 })
    claimed = true
    check('send')
    signal.addEventListener('abort', onStop, { once: true })
    const task =
      provider === 'claude'
        ? claude(scope, send, controller, handoff, broker)
        : codex(scope, send, controller, 'codex', handoff, broker)
    await Promise.race([task, stopped])
    check('final')
    if (!accepted || !completed || !answer.trim() || !matches(layout, after))
      throw Error('缺少本轮工具证据')
    closed = true
    emit({ kind: 'final', text: answer })
    return 'completed'
  } catch (e) {
    closed = true
    const kind = signal.aborted ? 'stopped' : 'interrupted'
    const reason =
      e instanceof Error && /模型|线程|会话/.test(e.message)
        ? '请核对模型和会话'
        : '请核对执行权限和工具记录'
    emit({ kind, changed, text: reason + (changed ? '，保留现场待核对' : '，修复后重新授权新一轮') })
    return kind
  } finally {
    closed = true
    clearTimeout(timer)
    signal.removeEventListener('abort', onStop)
    rmSync(home, { recursive: true, force: true })
  }
}

// 演练宿主在领取交接意图后绑定唯一写者。按产生顺序持久化，失败时停止接收后续事实。
export function sessionReceipts(
  delivery: { session: string; id: string; revision: number; intent: string },
  writer: { attempt: string; writer: string },
  commit: (fact: Record<string, unknown>) => Promise<unknown>,
  controller: AbortController,
) {
  const { session, id, revision, intent } = delivery
  if (!session || !id || !intent || !Number.isSafeInteger(revision) || revision < 1)
    throw Error('缺少本轮交接凭据')
  const target = { session, id, revision, intent }
  const { attempt, writer: expected } = writer
  let turn = '',
    seq = 0,
    pending = 0,
    closed = false
  let tail = Promise.resolve()
  return {
    emit(event: Parameters<Owner['emit']>[0]) {
      if (closed || event.attempt !== attempt || event.writer !== expected || pending >= 128) {
        controller.abort()
        throw Error('会话写者失效或待提交事件过多')
      }
      if (event.kind === 'accepted') turn = event.turn
      const fact: Record<string, unknown> = {
        ...event,
        ...target,
        turn,
        seq: event.kind === 'delta' ? ++seq : undefined,
      }
      if (event.kind === 'final' || event.kind === 'interrupted' || event.kind === 'stopped') {
        closed = true
        if (!turn) fact.kind = 'unknown'
      }
      pending++
      tail = tail.then(async () => {
        await commit(fact)
        pending--
      })
      void tail.catch(() => controller.abort())
    },
    flush: () => tail,
  }
}
