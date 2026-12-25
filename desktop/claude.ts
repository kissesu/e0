// 只在 Rust 启动的独立 Electron 子进程内运行。执行任务使用官方工具，整个进程树由 Rust 施加系统保护。
// 分析和复核不提供任何工具，项目讨论只提供读取工具。
import { readFile } from 'node:fs/promises'
import { createInterface } from 'node:readline'
import {
  query,
  type Options,
  type SDKMessage,
  type SDKResultMessage,
  type SDKResultSuccess,
  type SDKUserMessage,
} from '@anthropic-ai/claude-agent-sdk'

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
// 说明会随中断原因显示在原卡，由宿主先脱敏。
function invalid(text = ''): never {
  controller.abort()
  throw Error(text)
}
const reason = (e: unknown) => (e instanceof Error ? e.message : String(e))

type Talk = {
  cwd: string
  note: string
  resume?: string | null
  read: boolean
  prompt: string
  files: { name: string; type: string; path: string }[]
}
type Content = Exclude<SDKUserMessage['message']['content'], string>
const READ = ['Read', 'Glob', 'Grep']
async function attachments(files: Talk['files']): Promise<Content> {
  return Promise.all(
    files.map(async ({ name, type, path }): Promise<Content[number]> => {
      const data = await readFile(path)
      if (type === 'image/png' || type === 'image/jpeg' || type === 'image/gif' || type === 'image/webp')
        return {
          type: 'image',
          source: { type: 'base64', media_type: type, data: data.toString('base64') },
        }
      if (type === 'application/pdf')
        return {
          type: 'document',
          source: { type: 'base64', media_type: type, data: data.toString('base64') },
          title: name,
        }
      return { type: 'text', text: `附件 ${name}：\n${data.toString('utf8').slice(0, 200000)}` }
    }),
  )
}
// 项目讨论。首轮和续接使用同一组只读选项，并核对 Claude 实际报告的工具和权限。
// 续接前没有得到只读确认时报告 unverified，由宿主新开会话。
async function discuss(talk: Talk, base: Options, closed: () => void) {
  const tools = talk.read ? READ : []
  const resume = talk.resume ?? undefined
  let content: Content
  try {
    content = [...(await attachments(talk.files)), { type: 'text', text: talk.prompt }]
  } catch (e) {
    return send('failed', { text: '读取附件失败：' + reason(e) })
  }
  async function* messages(): AsyncGenerator<SDKUserMessage> {
    yield { type: 'user', session_id: '', message: { role: 'user', content }, parent_tool_use_id: null }
  }
  const stream = query({
    prompt: messages(),
    options: {
      ...base,
      cwd: talk.cwd,
      resume,
      tools,
      allowedTools: tools,
      permissionMode: 'dontAsk',
      systemPrompt: { type: 'preset', preset: 'claude_code', append: talk.note },
      // 不读取用户和仓库的设置，仓库自带的钩子、插件和外部工具都不加载。
      settings: { disableAllHooks: true },
      mcpServers: {},
      persistSession: true,
    },
  })
  let turn = '',
    said = false,
    gap = false
  const open = new Map<string, string>()
  const say = (text: string) => {
    if (!text) return
    send('delta', { text: gap ? '\n\n' + text : text })
    said = true
    gap = false
  }
  const lost = (text: string) =>
    send(resume && !turn ? 'unverified' : 'failed', {
      text: (resume && !turn ? 'Claude 无法续接 · ' : '') + text,
    })
  try {
    for await (const m of stream) {
      if (m.type === 'system' && m.subtype === 'init') {
        const extra = m.tools.filter((name) => !tools.includes(name))
        if (extra.length || !['dontAsk', 'default', 'plan'].includes(m.permissionMode)) {
          const text = extra.length
            ? '带有非只读工具 ' + extra.join('、')
            : '权限模式是 ' + m.permissionMode
          return send('unverified', { text: 'Claude ' + text })
        }
        if (turn) continue
        turn = m.session_id
        send('accepted', { turn, model: m.model })
      } else if (m.type === 'result') {
        const u = m.usage
        const usage = {
          input_tokens: u?.input_tokens,
          output_tokens: u?.output_tokens,
          cache_read_input_tokens: u?.cache_read_input_tokens,
          cache_creation_input_tokens: u?.cache_creation_input_tokens,
          // 续接时是整个会话的累计费用，由宿主减去上次的累计。
          totalMicro: Number.isFinite(m.total_cost_usd) ? Math.round(m.total_cost_usd * 1e6) : undefined,
        }
        const text = m.subtype === 'success' ? m.result : m.errors.join('\n') || m.subtype
        if (!turn) return lost(text)
        if (m.subtype !== 'success' || m.is_error)
          return send('failed', { usage, text: text || '模型返回错误' })
        if (!said) say(text)
        return send('final', { usage })
      } else if (!('parent_tool_use_id' in m) || m.parent_tool_use_id != null || !turn) continue
      else if (m.type === 'stream_event') {
        const e = m.event
        if (e.type === 'message_start') gap = said
        if (e.type === 'content_block_delta' && e.delta.type === 'text_delta') say(e.delta.text)
      } else if (m.type === 'assistant') {
        for (const b of m.message.content) {
          if (b.type !== 'tool_use' || open.has(b.id)) continue
          open.set(b.id, b.name.slice(0, 128))
          send('tool', { call: b.id, tool: open.get(b.id), target: target(b.input), state: 'started' })
        }
      } else if (m.type === 'user' && Array.isArray(m.message.content)) {
        for (const b of m.message.content) {
          if (b.type !== 'tool_result' || !open.has(b.tool_use_id)) continue
          const tool = open.get(b.tool_use_id)
          open.delete(b.tool_use_id)
          send('tool', { call: b.tool_use_id, tool, state: b.is_error ? 'failed' : 'completed' })
        }
      }
    }
    lost('Claude 没有返回结果')
  } catch (e) {
    lost(reason(e))
  } finally {
    closed()
    stream.close()
  }
}
async function run() {
  if (!process.versions.electron || process.env.ELECTRON_RUN_AS_NODE !== '1') invalid()
  const [, , cli, model, mode, channel = 'key', tree, guide, resume] = process.argv
  // 讨论沿用本机 Claude 自己的登录。
  const talk = mode === 'discussion'
  if (!(talk ? ['login'] : ['subscription', 'key']).includes(channel)) invalid()
  if (!cli?.startsWith('/') || !model || !['analysis', 'native', 'discussion'].includes(mode)) invalid()
  const native = mode === 'native'
  if (native && (!tree?.startsWith('/') || !guide)) invalid()
  const input = createInterface({ input: process.stdin })
  input.on('close', () => controller.abort())
  const lines = input[Symbol.asyncIterator]()
  async function read() {
    const line = await lines.next()
    if (line.done || Buffer.byteLength(line.value) > (talk ? 2097152 : 524288)) invalid()
    return JSON.parse(line.value)
  }
  let turn = ''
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
  const spent = (m: SDKResultMessage) => ({
    input_tokens: m.usage?.input_tokens,
    output_tokens: m.usage?.output_tokens,
    cache_read_input_tokens: m.usage?.cache_read_input_tokens,
    cache_creation_input_tokens: m.usage?.cache_creation_input_tokens,
    // 续接会话上报的费用含以前的回合，无法拆出本轮。
    usdMicro:
      !resume && Number.isFinite(m.total_cost_usd) ? Math.round(m.total_cost_usd * 1e6) : undefined,
  })
  const finish = (m: SDKResultSuccess) => send('final', { turn, text: m.result, usage: spent(m) })
  const open = new Map<string, string>()
  const denied = new Set<string>()
  function refuse(id: string, tool: string, reason: string) {
    if (denied.has(id)) return
    denied.add(id)
    send('limit', { turn, call: id, text: `Claude 自行拒绝了 ${tool} · ${reason}` })
  }
  // 没有可登记的内容时也定期说明回合仍在进行，宿主据此续租和显示心跳。
  let told = 0
  function alive(text = '') {
    if (!text && Date.now() - told < 10000) return
    told = Date.now()
    send('alive', { turn: turn || undefined, text })
  }
  let trouble = ''
  // 官方工具的开始、结束和拒绝。返回真时回合已经结束。请求与实际模型是否相符由宿主核对。
  function report(m: SDKMessage): boolean {
    if (m.type === 'rate_limit_event') {
      // 订阅额度用尽，或开始使用额外付费用量，都由宿主停止。恢复时间原为秒。
      const { status, isUsingOverage, overageInUse, resetsAt } = m.rate_limit_info
      if (status === 'rejected' || isUsingOverage || overageInUse)
        send('quota', { reset: resetsAt && resetsAt * 1000 })
      return false
    }
    if (m.type === 'system' && m.subtype === 'api_retry') {
      if (m.usage_limit) send('quota', { reset: m.usage_limit.resets_at * 1000 })
      else
        alive(`Claude 接口暂不可用（${m.error}），正在第 ${m.attempt} 次重试，最多 ${m.max_retries} 次`)
      return false
    }
    if (m.type === 'system' && m.subtype === 'init') {
      if (turn) {
        if (m.session_id !== turn) invalid('Claude 中途换了会话')
        return false
      }
      if (!m.session_id?.trim()) invalid('Claude 没有给出会话号')
      turn = m.session_id
      send('accepted', { turn, model: m.model })
      // 已要求不加载外部工具。仍然出现的只能来自受管设置，如实登记。
      if (m.mcp_servers?.length)
        send('limit', {
          turn,
          text: `Claude 仍加载了外部工具 ${m.mcp_servers.map((v) => v.name).join('、')}，可能来自所在组织的受管设置`,
        })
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
    if (
      m.type !== 'assistant' &&
      m.type !== 'user' &&
      m.type !== 'stream_event' &&
      m.type !== 'result'
    ) {
      alive()
      return false
    }
    if (!turn) invalid('Claude 在接收之前就有输出')
    // 子代理的工具照常登记，文字只属于内部过程。
    const child = 'parent_tool_use_id' in m && m.parent_tool_use_id != null
    if (m.type === 'stream_event') {
      const e = m.event
      if (!child && e.type === 'content_block_delta' && e.delta.type === 'text_delta')
        send('delta', { turn, text: e.delta.text })
      else alive()
    } else if (m.type === 'assistant') {
      // 接口错误以合成消息出现，随后由结果说明。
      if (m.error) trouble = m.error
      if (m.error || m.message.model === '<synthetic>') return false
      trouble = ''
      if (!child) {
        if (m.session_id !== turn) invalid('Claude 中途换了会话')
        send('proof', { turn, model: m.message.model })
      }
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
        } else if (!child && b.type === 'text' && b.text.trim()) send('delta', { turn, text: '\n' })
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
      if (m.session_id !== turn) invalid('Claude 中途换了会话')
      for (const d of m.permission_denials ?? []) refuse(d.tool_use_id, d.tool_name, '未经询问直接拒绝')
      if (m.subtype === 'success' && !m.is_error) finish(m)
      else
        send('failed', {
          turn,
          error: trouble,
          usage: spent(m),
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
  if (talk) return discuss(await read(), common, () => input.close())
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
          settings: {
            disableAllHooks: true,
            // 订阅账号在 claude.ai 上连接的外部服务与任务无关。
            disableClaudeAiConnectors: true,
            sandbox: { enabled: false },
          },
          mcpServers: {},
          persistSession: true,
        }
      : {
          ...common,
          tools: [],
          maxTurns: 1,
          permissionMode: 'dontAsk',
          settings: { disableAllHooks: true },
          mcpServers: {},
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
          if (e.type === 'content_block_start' && e.content_block.type === 'tool_use') invalid()
        } else if (m.type === 'assistant') {
          if (m.error || m.message.model !== model) invalid()
          if (m.message.content.some((b) => b.type === 'tool_use')) invalid()
          if (m.message.content.some((b) => b.type === 'text' && b.text.trim()))
            send('proof', { turn, model: m.message.model })
        } else {
          if (m.is_error || m.subtype !== 'success') invalid()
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
run().catch((e) => {
  const text = reason(e)
  send('invalid', text ? { text } : {})
  process.exitCode = 1
  process.stdin.destroy()
  controller.abort()
})
