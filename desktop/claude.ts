// 只在 Rust 启动的独立 Electron 子进程内运行。普通任务使用官方工具，整个进程树由 Rust 施加系统保护。
// 布局样例的写入仍须宿主回执。
import { createInterface } from 'node:readline'
import { isDeepStrictEqual } from 'node:util'
import {
  createSdkMcpServer,
  query,
  tool,
  type Options,
  type SDKMessage,
  type SDKResultSuccess,
  type SDKUserMessage,
} from '@anthropic-ai/claude-agent-sdk'
import { z } from 'zod'

const send = (kind: string, data: Record<string, unknown> = {}) =>
  process.stdout.write(JSON.stringify({ kind, ...data }) + '\n')
const controller = new AbortController()
// 工具对象只取一项，供记录展示。内容不在这里截短，由宿主先脱敏再截短。
function target(input: unknown) {
  const v = (input ?? {}) as Record<string, unknown>
  const key = [
    'command',
    'file_path',
    'notebook_path',
    'path',
    'url',
    'query',
    'pattern',
    'description',
  ].find((k) => typeof v[k] === 'string')
  return key ? String(v[key]) : ''
}
function invalid(): never {
  controller.abort()
  throw Error('回合证据不完整')
}
async function run() {
  if (!process.versions.electron || process.env.ELECTRON_RUN_AS_NODE !== '1') invalid()
  const [, , cli, model, mode, channel = 'key', tree, guide, resume] = process.argv
  if (!['subscription', 'key'].includes(channel)) invalid()
  if (!cli?.startsWith('/') || !model || !['managed', 'analysis', 'native'].includes(mode)) invalid()
  const native = mode === 'native'
  if (native && (!tree?.startsWith('/') || !guide)) invalid()
  const managed = mode === 'managed'
  const name = 'layout'
  const qualified = 'mcp__e0__' + name
  const input = createInterface({ input: process.stdin })
  input.on('close', () => controller.abort())
  const lines = input[Symbol.asyncIterator]()
  async function read() {
    const line = await lines.next()
    if (line.done || Buffer.byteLength(line.value) > 524288) invalid()
    return JSON.parse(line.value)
  }
  let turn = '',
    requested = false,
    done = false
  let pending: { id: string; input: unknown } | undefined
  let notify: () => void
  const available = new Promise<void>((resolve) => {
    notify = resolve
  })
  const server = managed
    ? createSdkMcpServer({
        name: 'e0',
        tools: [
          tool(name, '调整演练连线位置', { lineY: z.literal(90) }, async (args) => {
            if (requested) invalid()
            requested = true
            // MCP 请求与助手事件由 SDK 分开调度，必须等到这次调用的原始凭据。
            const timer = setTimeout(() => controller.abort(), 5000)
            try {
              await Promise.race([
                available,
                new Promise<void>((resolve) =>
                  controller.signal.addEventListener('abort', () => resolve(), { once: true }),
                ),
              ])
            } finally {
              clearTimeout(timer)
            }
            if (!pending || controller.signal.aborted || !isDeepStrictEqual(pending.input, args))
              invalid()
            send('invoke', { turn, call: pending.id, tool: name, args })
            if (!isDeepStrictEqual(await read(), { ok: true, call: pending.id })) invalid()
            done = true
            return { content: [{ type: 'text', text: '已由宿主写入并核验' }] }
          }),
        ],
      })
    : undefined
  async function* messages(): AsyncGenerator<SDKUserMessage> {
    const { prompt } = await read()
    if (typeof prompt !== 'string' || !prompt.trim()) invalid()
    yield {
      type: 'user',
      session_id: '',
      message: { role: 'user', content: prompt },
      parent_tool_use_id: null,
    }
  }
  function finish(m: SDKResultSuccess) {
    send('final', {
      turn,
      text: m.result,
      usage: {
        input_tokens: m.usage?.input_tokens,
        output_tokens: m.usage?.output_tokens,
        cache_read_input_tokens: m.usage?.cache_read_input_tokens,
        cache_creation_input_tokens: m.usage?.cache_creation_input_tokens,
        // 续接会话上报的费用含以前的回合，无法拆出本轮。
        usdMicro:
          !resume && Number.isFinite(m.total_cost_usd) ? Math.round(m.total_cost_usd * 1e6) : undefined,
      },
    })
  }
  const open = new Map<string, string>()
  const denied = new Set<string>()
  function refuse(id: string, tool: string, reason: string) {
    if (denied.has(id)) return
    denied.add(id)
    send('limit', { turn, call: id, text: `Claude 自行拒绝了 ${tool} · ${reason}` })
  }
  // 官方工具的开始、结束和拒绝。返回真时回合已经结束。
  function report(m: SDKMessage): boolean {
    if (m.type === 'system' && m.subtype === 'init') {
      if (turn) {
        if (m.session_id !== turn || m.model !== model) invalid()
        return false
      }
      if (!m.session_id?.trim() || m.model !== model) invalid()
      turn = m.session_id
      send('accepted', { turn, model: m.model })
      if (m.permissionMode !== 'bypassPermissions')
        send('limit', {
          turn,
          text: `Claude 使用了 ${m.permissionMode} 权限模式，可能来自所在组织的受管设置，部分操作会被 Claude 拒绝`,
        })
      return false
    }
    if (m.type === 'system' && m.subtype === 'permission_denied') {
      refuse(m.tool_use_id, m.tool_name, m.decision_reason ?? m.message)
      return false
    }
    if (m.type !== 'assistant' && m.type !== 'user' && m.type !== 'stream_event' && m.type !== 'result')
      return false
    if (!turn) invalid()
    // 子代理的工具照常登记，文字只属于内部过程。
    const child = 'parent_tool_use_id' in m && m.parent_tool_use_id != null
    if (m.type === 'stream_event') {
      const e = m.event
      if (!child && e.type === 'content_block_delta' && e.delta.type === 'text_delta')
        send('delta', { turn, text: e.delta.text })
    } else if (m.type === 'assistant') {
      // 接口错误以合成消息出现，随后由结果说明。
      if (m.error || m.message.model === '<synthetic>') return false
      if (!child && (m.session_id !== turn || m.message.model !== model)) invalid()
      for (const b of m.message.content) {
        if (b.type === 'tool_use' && !open.has(b.id)) {
          open.set(b.id, b.name.slice(0, 128))
          send('tool', {
            turn,
            call: b.id,
            tool: open.get(b.id),
            target: target(b.input),
            state: 'started',
          })
        } else if (!child && b.type === 'text' && b.text.trim()) {
          send('delta', { turn, text: '\n' })
          send('proof', { turn, model: m.message.model })
        }
      }
    } else if (m.type === 'user') {
      if (!Array.isArray(m.message.content)) return false
      for (const b of m.message.content) {
        if (b.type !== 'tool_result') continue
        const tool = open.get(b.tool_use_id)
        if (!tool) continue
        open.delete(b.tool_use_id)
        send('tool', {
          turn,
          call: b.tool_use_id,
          tool,
          state: denied.has(b.tool_use_id) ? 'denied' : b.is_error ? 'failed' : 'completed',
          output:
            typeof b.content === 'string'
              ? b.content
              : b.content?.map((c) => (c.type === 'text' ? c.text : `[${c.type}]`)).join('\n'),
        })
      }
    } else {
      if (m.session_id !== turn) invalid()
      for (const d of m.permission_denials ?? []) refuse(d.tool_use_id, d.tool_name, '未经询问直接拒绝')
      if (m.subtype === 'success' && !m.is_error) finish(m)
      else
        send('failed', {
          turn,
          text: m.subtype === 'success' ? m.result : m.errors.join('\n') || m.subtype,
        })
      return true
    }
    return false
  }
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  const common: Options = {
    pathToClaudeCodeExecutable: cli,
    model,
    env,
    strictMcpConfig: true,
    settingSources: [],
    includePartialMessages: true,
    extraArgs: channel === 'key' ? { bare: null } : {},
    plugins: [],
    abortController: controller,
  }
  const stream = query({
    prompt: messages(),
    options: native
      ? {
          ...common,
          // 首次和续接使用同一组选项，只作用于本次会话，不改用户设置。
          // Claude 自带沙箱按目录限制写入，且不能嵌套，因此关闭，由外层系统保护负责。
          cwd: tree,
          resume,
          tools: { type: 'preset', preset: 'claude_code' },
          // 向本人提问没有应答界面，另建工作树会让改动脱离候选。
          disallowedTools: ['AskUserQuestion', 'EnterWorktree'],
          permissionMode: 'bypassPermissions',
          allowDangerouslySkipPermissions: true,
          // Claude 对个别目录仍会询问宿主。e0 不增加许可步骤，边界由系统保护执行。
          canUseTool: async (_tool, args) => ({ behavior: 'allow', updatedInput: args }),
          systemPrompt: { type: 'preset', preset: 'claude_code', append: guide },
          settings: { disableAllHooks: true, sandbox: { enabled: false } },
          mcpServers: {},
          persistSession: true,
        }
      : {
          ...common,
          tools: [],
          maxTurns: managed ? 2 : 1,
          permissionMode: 'dontAsk',
          settings: { disableAllHooks: true },
          mcpServers: server ? { e0: server } : {},
          allowedTools: server ? [qualified] : [],
          persistSession: false,
        },
  })
  try {
    const { account } = await stream.initializationResult()
    if (channel === 'subscription') {
      const { email, organization, subscriptionType, apiProvider, tokenSource, apiKeySource } =
        account ?? {}
      const usage = await stream.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET({
        skipBehaviors: true,
      })
      const limits = usage.rate_limits
      const window = (
        value: { utilization: number | null; resets_at: string | null } | null | undefined,
      ) => ({
        used: value?.utilization,
        reset:
          value?.resets_at === null
            ? null
            : typeof value?.resets_at === 'string' &&
                Number.isFinite(Date.parse(value.resets_at)) &&
                /^\d{4}-\d{2}-\d{2}T.*(?:Z|[+-]\d{2}:\d{2})$/.test(value.resets_at)
              ? Date.parse(value.resets_at)
              : -1,
      })
      send('ready', {
        plan: usage.subscription_type,
        available: usage.rate_limits_available,
        extraUsage: limits?.extra_usage?.is_enabled,
        primary: window(limits?.five_hour),
        secondary: window(limits?.seven_day),
        scoped: limits?.model_scoped?.map(window),
        oauth: limits?.seven_day_oauth_apps && window(limits.seven_day_oauth_apps),
        opus: limits?.seven_day_opus && window(limits.seven_day_opus),
        sonnet: limits?.seven_day_sonnet && window(limits.seven_day_sonnet),
        account: { email, organization, subscriptionType, apiProvider, tokenSource, apiKeySource },
      })
    } else send('ready')
    for await (const m of stream) {
      if (controller.signal.aborted) invalid()
      if (native) {
        if (report(m)) return
      } else if (m.type === 'system' && m.subtype === 'init') {
        if (turn || !m.session_id?.trim() || m.model !== model) invalid()
        turn = m.session_id
        send('accepted', { turn, model: m.model })
      } else if (m.type === 'assistant' || m.type === 'stream_event' || m.type === 'result') {
        if (
          !turn ||
          m.session_id !== turn ||
          ('parent_tool_use_id' in m && m.parent_tool_use_id != null)
        )
          invalid()
        if (m.type === 'stream_event') {
          const e = m.event
          if (e.type === 'content_block_delta' && e.delta.type === 'text_delta')
            send('delta', { turn, text: e.delta.text })
          if (
            e.type === 'content_block_start' &&
            e.content_block.type === 'tool_use' &&
            (!managed || e.content_block.name !== qualified)
          )
            invalid()
        } else if (m.type === 'assistant') {
          if (m.error || m.message.model !== model) invalid()
          const calls = m.message.content.filter((b) => b.type === 'tool_use')
          if (calls.length) {
            if (
              !managed ||
              pending ||
              calls.length !== 1 ||
              calls[0].name !== qualified ||
              !calls[0].id?.trim()
            )
              invalid()
            pending = calls[0]
            notify!()
          } else if (m.message.content.some((b) => b.type === 'text' && b.text.trim()))
            send('proof', { turn, model: m.message.model })
        } else {
          if ((managed && !done) || m.is_error || m.subtype !== 'success') invalid()
          finish(m)
          return
        }
      }
    }
    invalid()
  } finally {
    input.close()
    stream.close()
  }
}
run().catch(() => {
  send('invalid')
  process.exitCode = 1
  process.stdin.destroy()
  controller.abort()
})
