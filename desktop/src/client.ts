import { spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync, realpathSync } from 'node:fs'
import { readFile } from 'node:fs/promises'
import { createConnection } from 'node:net'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

interface Identity {
  version: number
  directory: string
  dataset: string
  instance: string
  build: string
  pid: number
}
export class Service {
  readonly directory: string
  readonly build: string
  private startup?: Promise<void>
  private closed = false
  constructor(data: string, private readonly executable: string) {
    mkdirSync(data, {recursive: true, mode: 0o700})
    this.directory = realpathSync(data)
    this.build = createHash('sha256').update(readFileSync(executable)).digest('hex')
  }
  private async identity(): Promise<Identity> {
    const info: Identity = JSON.parse(await readFile(join(this.directory, 'instance.json'), 'utf8'))
    if (info.version !== 1 || info.directory !== this.directory || info.build !== this.build ||
        !info.dataset || !info.instance || !Number.isSafeInteger(info.pid)) {
      throw new Error('后台版本或数据目录不匹配，请先停止原后台。')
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
      socket.setTimeout(60_000, () => fail(new Error('等待本机后台超时')))
      socket.on('error', fail)
      socket.once('connect', () => send(1, 'hello', expected))
      socket.on('data', part => {
        line += part
        if (line.length > 64 * 1024 * 1024) return fail(new Error('本机响应过大'))
        if (!line.includes('\n')) return
        try {
          const response = JSON.parse(line)
          line = ''
          if (response.error) return fail(new Error(String(response.error)))
          if (!ready) {
            if (response.id !== 1 || Object.entries(expected).some(([k,v]) => response.result?.[k] !== v))
              return fail(new Error('后台握手不匹配'))
            ready = true
            send(2, method, params)
          } else {
            if (response.id !== 2) return fail(new Error('本机请求号不符'))
            resolve(response.result)
            socket.end()
          }
        } catch (err) { fail(err as Error) }
      })
      socket.once('close', () => reject(new Error('本机后台连接已断开')))
    })
  }
  // 正常关停会移除实例文件。进程异常退出留下同构建的身份和失效套接字。
  async reconnect(): Promise<void> {
    const previous=await this.identity()
    try { process.kill(previous.pid,0) }
    catch (err) {
      if ((err as NodeJS.ErrnoException).code!=='ESRCH') throw err
      await this.ensure()
    }
  }
  ensure(): Promise<void> {
    this.startup ??= this.start().finally(() => { this.startup = undefined })
    return this.startup
  }
  private async start(): Promise<void> {
    try { await this.request('status'); return }
    catch (e) {
      if (!['ENOENT','ECONNREFUSED'].includes((e as NodeJS.ErrnoException).code || '')) throw e
    }
    const child = spawn(this.executable, ['serve', '--data', this.directory], {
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
    throw new Error('无法连接本机后台，请核对数据目录和运行版本。')
  }
  close() { this.closed = true }
}
