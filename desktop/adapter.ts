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
export type Broker = {
  env: NodeJS.ProcessEnv
  cwd: string
  call: (id: string, tool: string, args: unknown) => boolean
}
type Handoff = () => Promise<void>
export async function claude(
  { model, prompt }: Input,
  send: Sink,
  controller: AbortController,
  handoff: Handoff,
  broker?: Broker,
) {
  const { query, createSdkMcpServer, tool } = await import('@anthropic-ai/claude-agent-sdk')
  await handoff()
  controller.signal.throwIfAborted()
  let seq = 0,
    responseModel = false
  const server = broker
    ? createSdkMcpServer({
        name: 'rota',
        tools: [
          tool('apply_layout', '仅修复内置样例 layout.json', {}, async (args) => {
            const ok = !!session && broker.call(String(++seq), 'apply_layout', args)
            return { isError: !ok, content: [{ type: 'text', text: ok ? '已修改' : '拒绝工具' }] }
          }),
        ],
      })
    : undefined
  let actual = '',
    session = ''
  const s = query({
    prompt,
    options: {
      model,
      tools: [],
      maxTurns: broker ? 3 : 1,
      permissionMode: 'dontAsk',
      settingSources: [],
      strictMcpConfig: true,
      mcpServers: server ? { rota: server } : {},
      ...(broker ? { cwd: broker.cwd, env: broker.env, allowedTools: ['mcp__rota__apply_layout'] } : {}),
      abortController: controller,
      persistSession: false,
      includePartialMessages: true,
      canUseTool: async (name, args) => {
        broker?.call(String(++seq), 'native/' + name, args)
        return denyTool()
      },
    },
  })
  for await (const m of s) {
    controller.signal.throwIfAborted()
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
    } else if (m.type === 'assistant') {
      if (!session || m.message.model !== model) throw Error('响应模型不一致')
      responseModel = true
    } else if (m.type === 'result') {
      if (broker && !responseModel) throw Error('缺少响应模型证据')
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
  broker?: Broker,
) {
  controller.signal.throwIfAborted()
  const c = spawn(executable, ['app-server', '--listen', 'stdio://'], {
    stdio: 'pipe',
    cwd: broker?.cwd,
    env: broker?.env,
    signal: controller.signal,
  })
  const lines = createInterface({ input: c.stdout })
  const frames = lines[Symbol.asyncIterator]()
  const stop = () => lines.close()
  controller.signal.addEventListener('abort', stop, { once: true })
  c.stderr.resume()
  c.on('error', () => lines.close())
  c.stdin.on('error', () => lines.close())
  const write = (v: unknown) => c.stdin.write(JSON.stringify(v) + '\n')
  let thread = '',
    actual = '',
    turn = '',
    answer = '',
    ready = false
  try {
    write({
      id: 1,
      method: 'initialize',
      params: {
        capabilities: broker ? { experimentalApi: true } : null,
        clientInfo: { name: 'rota_preview', title: 'Rota', version: '2.0.0' },
      },
    })
    for await (const line of frames) {
      controller.signal.throwIfAborted()
      const m = JSON.parse(line) as Json,
        params = obj(m.params),
        r = obj(m.result)
      if (m.method === 'model/rerouted' && thread && params.threadId === thread)
        throw Error('模型发生切换')
      if (m.error) throw Error('供应商拒绝请求')
      if (m.method && m.id !== undefined) {
        if (
          broker &&
          thread &&
          turn &&
          params.threadId === thread &&
          params.turnId === turn &&
          typeof params.callId === 'string' &&
          m.method === 'item/tool/call'
        ) {
          const ok = broker.call(
            params.callId,
            typeof params.tool === 'string' ? params.tool : '',
            params.arguments,
          )
          write({
            id: m.id,
            result: {
              success: ok,
              contentItems: [{ type: 'inputText', text: ok ? '已修改' : '拒绝工具' }],
            },
          })
          continue
        }
        if (broker && thread && turn && params.threadId === thread && params.turnId === turn)
          broker.call('rpc/' + String(m.id), 'native/' + String(m.method), params)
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
            cwd: broker?.cwd ?? process.cwd(),
            ...(broker
              ? {
                  dynamicTools: [
                    {
                      name: 'apply_layout',
                      description: '仅修复内置样例 layout.json',
                      inputSchema: { type: 'object', properties: {}, additionalProperties: false },
                    },
                  ],
                }
              : {}),
            ephemeral: true,
            sandbox: 'read-only',
            approvalPolicy: 'never',
            config: {
              web_search: 'disabled',
              ...(broker ? { features: { shell_tool: false, hooks: false } } : {}),
            },
            developerInstructions: broker
              ? '仅调用一次 apply_layout 修复内置样例。'
              : '只回答本轮问题，不运行工具。',
          },
        })
      } else if (m.id === 2 && ready && !thread) {
        const t = obj(r.thread).id
        if (r.model !== input.model || typeof t !== 'string' || !t.trim())
          throw Error('模型或线程不匹配')
        actual = r.model
        thread = t
        await handoff()
        controller.signal.throwIfAborted()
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
        if (typeof v !== 'string' || !v.trim()) throw Error('缺回合')
        turn = v
        send({ kind: 'accepted', model: actual, turn })
      } else if (thread && turn && params.threadId === thread) {
        const item = obj(params.item)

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
    controller.signal.removeEventListener('abort', stop)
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
