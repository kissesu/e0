import { spawn } from 'node:child_process'
import { createInterface } from 'node:readline'
import { once } from 'node:events'
export type Input = { provider: 'codex' | 'claude'; model: string; prompt: string }
type Out =
  { kind: 'accepted'; model: string; turn: string } | { kind: 'delta' | 'final' | 'error'; text: string }
type Sink = (m: Out) => void
const report: Sink = (m) => {
  process.stdout.write(JSON.stringify(m) + '\n')
}
// 分析通道只有一次文字发送权，任何工具请求都不能复用该许可。
function denyTool() {
  return { behavior: 'deny' as const, message: '分析会话没有工具权限' }
}
type Handoff = () => Promise<void>
export async function claude(
  { model, prompt }: Input,
  send: Sink,
  controller: AbortController,
  handoff: Handoff,
) {
  const { query } = await import('@anthropic-ai/claude-agent-sdk')
  await handoff()
  let actual = '',
    session = ''
  const s = query({
    prompt,
    options: {
      model,
      tools: [],
      maxTurns: 1,
      permissionMode: 'dontAsk',
      settingSources: [],
      strictMcpConfig: true,
      mcpServers: {},
      abortController: controller,
      persistSession: false,
      includePartialMessages: true,
      canUseTool: async () => denyTool(),
    },
  })
  for await (const m of s) {
    if (m.type === 'system' && m.subtype === 'init') {
      if (session || !m.session_id?.trim()) throw Error('会话凭据无效')
      session = m.session_id
      actual = m.model
      if (actual !== model) throw Error('实际模型与请求不符')
      send({ kind: 'accepted', model: actual, turn: m.session_id })
    } else if (session && m.session_id !== session) throw Error('会话不一致')
    else if (
      m.type === 'stream_event' &&
      m.event.type === 'content_block_delta' &&
      m.event.delta.type === 'text_delta' &&
      actual
    ) {
      send({ kind: 'delta', text: m.event.delta.text })
    } else if (m.type === 'assistant' && m.message.model !== model) throw Error('响应模型不一致')
    else if (m.type === 'result') {
      if (m.subtype !== 'success' || !actual || !m.result.trim()) throw Error('没有获得有效回复')
      send({ kind: 'final', text: m.result })
      return
    }
  }
  throw Error('会话意外结束')
}
type Json = Record<string, unknown>
function obj(v: unknown): Json {
  return typeof v === 'object' && v !== null ? (v as Json) : {}
}
export async function codex(
  input: Input,
  send: Sink,
  controller: AbortController,
  executable = 'codex',
  handoff: Handoff = async () => {
    throw Error('缺少交接许可')
  },
) {
  const c = spawn(executable, ['app-server', '--listen', 'stdio://'], {
    stdio: 'pipe',
    signal: controller.signal,
  })
  const lines = createInterface({ input: c.stdout })
  c.stderr.resume()
  c.on('error', () => lines.close())
  c.stdin.on('error', () => lines.close())
  const write = (v: unknown) => c.stdin.write(JSON.stringify(v) + '\n')
  let thread = '',
    turn = '',
    answer = '',
    ready = false
  try {
    write({
      id: 1,
      method: 'initialize',
      params: {
        capabilities: null,
        clientInfo: { name: 'rota_preview', title: 'Rota', version: '2.0.0' },
      },
    })
    for await (const line of lines) {
      const m = JSON.parse(line) as Json,
        params = obj(m.params),
        r = obj(m.result)
      if (m.error) throw Error('供应商拒绝请求')
      if (m.method && m.id !== undefined) {
        write({ id: m.id, error: { code: -32601, message: denyTool().message } })
        continue
      }
      if (m.id === 1 && !ready) {
        ready = true
        write({ method: 'initialized', params: {} })
        write({
          id: 2,
          method: 'thread/start',
          params: {
            model: input.model,
            cwd: process.cwd(),
            ephemeral: true,
            sandbox: 'read-only',
            approvalPolicy: 'never',
            config: { web_search: 'disabled' },
            developerInstructions: '只回答本轮问题，不运行工具。',
          },
        })
      } else if (m.id === 2 && !thread) {
        const t = obj(r.thread).id
        if (r.model !== input.model || typeof t !== 'string' || !t) throw Error('模型或线程不匹配')
        thread = t
        await handoff()
        write({
          id: 3,
          method: 'turn/start',
          params: {
            threadId: t,
            input: [{ type: 'text', text: input.prompt, text_elements: [] }],
            model: input.model,
            approvalPolicy: 'never',
            sandboxPolicy: { type: 'readOnly', networkAccess: false },
          },
        })
      } else if (m.id === 3 && !turn && thread) {
        const v = obj(r.turn).id
        if (typeof v !== 'string' || !v) throw Error('缺回合')
        turn = v
        send({ kind: 'accepted', model: input.model, turn })
      } else if (thread && turn && params.threadId === thread) {
        const item = obj(params.item)
        if (m.method === 'model/rerouted') throw Error('模型发生切换')
        if (m.method === 'turn/completed' && obj(params.turn).id === turn) {
          if (obj(params.turn).status !== 'completed' || !answer.trim()) throw Error('缺少最终答复')
          send({ kind: 'final', text: answer })
          return
        }
        if (params.turnId !== turn) continue
        if (m.method === 'item/agentMessage/delta' && typeof params.delta === 'string')
          send({ kind: 'delta', text: params.delta })
        if (
          m.method === 'item/completed' &&
          item.type === 'agentMessage' &&
          typeof item.text === 'string'
        )
          answer = item.text
      }
    }
    throw Error('未获得最终答复')
  } finally {
    lines.close()
    c.stdin.end()
    if (c.exitCode === null) c.kill()
  }
}
async function main() {
  const stream = createInterface({ input: process.stdin })
  const [line] = await once(stream, 'line')
  const input = JSON.parse(line) as Input
  const controller = new AbortController()
  process.on('SIGTERM', () => controller.abort())
  stream.on('close', () => controller.abort())
  const timer = setTimeout(() => controller.abort(), 120000)
  try {
    const handoff = async () => {
      const reply = once(stream, 'line', { signal: controller.signal })
      process.stdout.write('{"kind":"handoff"}\n')
      if ((await reply)[0] !== 'allow' || controller.signal.aborted) throw Error('拒绝发送')
    }
    if (input.provider === 'codex') await codex(input, report, controller, 'codex', handoff)
    else if (input.provider === 'claude') await claude(input, report, controller, handoff)
    else throw Error('未知供应商')
  } finally {
    clearTimeout(timer)
    stream.close()
  }
}
if (require.main === module)
  main().catch(() => {
    report({ kind: 'error', text: '模型没有返回可核实结果。请检查独立凭据、模型名称及网络连接。' })
    process.exitCode = 1
  })
