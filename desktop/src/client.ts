import { spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, realpathSync } from 'node:fs'
import { readFile } from 'node:fs/promises'
import { createConnection } from 'node:net'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

interface Identity {
  version: number
  directory: string
  dataset: string
  instance: string
  build: string
  pid: number
}

// 在主进程装载时固定入口内容。运行中目录被原子换版后，旧进程不能认领新版桌面。
const loadedMain = process.versions.electron && typeof __filename === 'string'
  ? {path:__filename, hash:createHash('sha256').update(readFileSync(__filename)).digest('hex')}
  : undefined

export class Service {
  readonly directory: string
  readonly build: string
  private startup?: Promise<void>
  private closed = false
  private loadedInstance?: string
  constructor(data: string, private readonly executable: string) {
    mkdirSync(data, {recursive: true, mode: 0o700})
    this.directory = realpathSync(data)
    this.build = createHash('sha256').update(readFileSync(executable)).digest('hex')
  }
  private async confirmDesktop() {
    const resources=dirname(this.executable)
    if (!loadedMain || loadedMain.path!==join(resources,'app/dist/main.cjs')) return
    const current=await this.identity()
    if (this.loadedInstance===current.instance) return
    const manifest=JSON.parse(await readFile(join(resources,'release.json'),'utf8'))
    if (manifest.build!==this.build || manifest.main_hash!==loadedMain.hash)
      throw new Error('已加载的桌面与应用包不匹配，请重新打开应用。')
    await this.request('desktop.loaded',{instance:current.instance,build:this.build,
      main_hash:loadedMain.hash,desktop_hash:manifest.desktop_hash})
    this.loadedInstance=current.instance
  }
  private async identity(): Promise<Identity> {
    const info: Identity = JSON.parse(await readFile(join(this.directory, 'instance.json'), 'utf8'))
    if (info.version !== 1 || info.directory !== this.directory || info.build !== this.build ||
        !info.dataset || !info.instance || !Number.isSafeInteger(info.pid)) {
      throw new Error('宿主版本或数据目录不匹配，请先停止原宿主。')
    }
    return info
  }
  async request<T>(method: string, params: unknown = {}): Promise<T> {
    if (this.closed) throw new Error('桌面已退出')
    const expected = await this.identity()
    return new Promise<T>((resolve, reject) => {
      const socket = createConnection(join(this.directory, 'e0.sock'))
      let line = ''
      let ready = false
      const fail = (error: Error) => { reject(error); socket.destroy() }
      const send = (id: number, op: string, input: unknown) => {
        socket.write(JSON.stringify({ id, method: op, params: input }) + '\n')
      }
      socket.setEncoding('utf8')
      socket.setTimeout(60_000, () => fail(new Error('等待宿主超时')))
      socket.on('error', fail)
      socket.once('connect', () => send(1, 'hello', expected))
      socket.on('data', part => {
        line += part
        if (line.length > 64 * 1024 * 1024) return fail(new Error('宿主响应过大'))
        if (!line.includes('\n')) return
        try {
          const response = JSON.parse(line)
          line = ''
          if (response.error) return fail(new Error(String(response.error)))
          if (!ready) {
            if (response.id !== 1 || Object.entries(expected).some(([k,v]) => response.result?.[k] !== v))
              return fail(new Error('宿主握手不匹配'))
            ready = true
            send(2, method, params)
          } else {
            if (response.id !== 2) return fail(new Error('本机请求号不符'))
            resolve(response.result)
            socket.end()
          }
        } catch (err) { fail(err as Error) }
      })
      socket.once('close', () => reject(new Error('与宿主的连接已断开 · 正在重连')))
    })
  }
  // 宿主异常由同包守护进程恢复，旧窗口不能用失效的进程号决定重新启动。
  async reconnect(): Promise<void> {
    await this.request('status')
    await this.confirmDesktop()
  }
  ensure(): Promise<void> {
    this.startup ??= this.start().then(()=>this.confirmDesktop()).finally(() => { this.startup = undefined })
    return this.startup
  }
  private async start(): Promise<void> {
    const pending=existsSync(join(this.directory,'upgrade.json'))
    if (!pending) {
      try { await this.request('status'); return }
      catch (e) {
        if (!['ENOENT','ECONNREFUSED'].includes((e as NodeJS.ErrnoException).code || '')) throw e
      }
    }
    const child = spawn(this.executable, ['guard', '--data', this.directory], {
      stdio: 'ignore', detached: true, cwd: this.directory
    })
    let failed: Error | undefined
    child.once('error', err => { failed = err })
    child.unref()
    for (let i=0; i<150 && !this.closed; ++i) {
      if (failed) throw failed
      await sleep(100)
      try { await this.request('status'); return } catch { /* 另一个窗口可能先持有目录锁 */ }
    }
    throw new Error('无法连接宿主，请核对数据目录和运行版本。')
  }
  close() { this.closed = true }
}
