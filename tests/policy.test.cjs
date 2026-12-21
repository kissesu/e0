const { test } = require('node:test')
const assert = require('node:assert/strict')
const ts = require('typescript')
const fs = require('node:fs')
const vm = require('node:vm')
const { PassThrough } = require('node:stream')

const js = ts.transpileModule(fs.readFileSync('desktop/adapter.ts', 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText

// 运行适配器入口，替换供应商和父进程管道。没有外部程序、模型账户或网络。
async function exercise(provider, allow, proof) {
  const requests = [],
    events = [],
    denied = []
  const stdin = new PassThrough()
  const tools = ['fileChange', 'commandExecution']
  async function* query({ prompt, options }) {
    requests.push(prompt)
    assert.equal(options.tools.length, 0)
    for (const tool of tools)
      denied.push((await options.canUseTool(tool, { path: '../other' })).behavior)
    yield { type: 'system', subtype: 'init', model: proof ? 'fixture' : undefined, session_id: 's' }
    yield { type: 'result', subtype: 'success', result: '完成', session_id: 's' }
  }
  function spawn() {
    const stdout = new PassThrough()
    const send = (v) => setImmediate(() => stdout.write(JSON.stringify(v) + '\n'))
    return {
      stdout,
      on() {},
      stderr: new PassThrough(),
      kill: () => stdout.end(),
      exitCode: null,
      stdin: {
        end() {},
        on() {},
        write(line) {
          const m = JSON.parse(line)
          if (m.id === 1) send({ id: 1, result: {} })
          if (m.id === 2)
            send({ id: 2, result: { thread: { id: 's' }, model: proof ? 'fixture' : undefined } })
          if (m.id === 3) {
            requests.push(m.params.input[0].text)
            send({ id: 3, result: { turn: { id: 't' } } })
            tools.forEach((tool, i) =>
              send({
                id: i + 4,
                method: 'item/' + tool + '/requestApproval',
                params: { path: '../other' },
              }),
            )
          }
          if (m.error) denied.push('deny')
          if (m.id === 5) {
            send({
              method: 'item/completed',
              params: { threadId: 's', turnId: 't', item: { type: 'agentMessage', text: '完成' } },
            })
            send({
              method: 'turn/completed',
              params: { threadId: 's', turn: { id: 't', status: 'completed' } },
            })
          }
        },
      },
    }
  }
  const proc = {
    stdin,
    cwd: () => '/模拟',
    on() {},
    stdout: {
      write(line) {
        const event = JSON.parse(line)
        events.push(event.kind)
        if (event.kind === 'handoff') stdin.write(allow ? 'allow\n' : 'deny\n')
      },
    },
  }
  const run = vm.runInNewContext(js + '\nmain()', {
    exports: {},
    module: {},
    process: proc,
    AbortController,
    setTimeout,
    clearTimeout,
    require(name) {
      if (name === 'node:child_process') return { spawn }
      if (name === '@anthropic-ai/claude-agent-sdk') return { query }
      if (['node:readline', 'node:events'].includes(name)) return require(name)
      throw Error('未模拟依赖')
    },
  })
  stdin.write(JSON.stringify({ provider, model: 'fixture', prompt: '问题' }) + '\n')
  if (allow && proof) {
    await run
    assert.deepEqual(events, ['handoff', 'accepted', 'final'])
    assert.deepEqual(requests, ['问题'])
    assert.deepEqual(denied, ['deny', 'deny'])
  } else {
    await assert.rejects(run, proof ? /拒绝发送/ : /模型/)
    assert.ok(!events.includes('final'))
    if (!allow) assert.deepEqual(requests, [])
  }
}
for (const provider of ['claude', 'codex']) {
  test(provider + ' 合成协议只交接一次，拒绝越界写入和敏感工具，撤权不发送，缺证不交付', async () => {
    await exercise(provider, true, true)
    await exercise(provider, false, true)
    await exercise(provider, true, false)
  })
}
