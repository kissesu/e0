// 只替换模型输出，宿主负责生成目标、群、投递、读取、回复和人类消息的全部编号。
'use strict'
const assert = require('node:assert/strict')
let pending
let sequence = 0
const original = '内部原件标记为静态记录'
const direct = '仅交给目标群的核对请求'
const reply = '内部核对已接收'

function run({ p, send, session, turn, complete, tools }) {
  const prompt = p.input[0].text
  const input = prompt.split('\n本次输入\n').at(-1)
  const call = (tool, args, next) => {
    assert(tools.some(row => row.name === tool), '当前成员未获准操作 ' + tool)
    const id = 'social-' + ++sequence
    pending = { id, next }
    send({ method: 'item/tool/call', id, params: {
      threadId: session, turnId: turn, callId: id, tool, arguments: args,
    } })
  }
  if (input === '持续整理复核材料') {
    call('e0_goal_create', { name: '材料复核', goal: '核对材料来源' }, () =>
      call('e0_group_create', { name: '材料调查群', mission: '整理原件的来源', exit_when: '交付记录', temporary: false,
        reason: '独立核查', work_scope: '当前目标' }, group => {
        assert.match(group.id, /^G-/)
        call('e0_group_message', { group: group.id, text: direct }, () =>
          call('e0_board_post', { type: 'discovery', groups: [group.id], text: original }, post => {
            assert.equal(post.deliveries.length, 1)
            complete('已建立材料复核目标')
          }))
      }))
    return
  }
  if (input === '请说明本次引用' || input === '请核实这条回复') {
    assert.ok(prompt.includes('人类附上的业务引用'))
    assert.ok(!prompt.includes(original) && !prompt.includes(reply) && !prompt.includes(direct))
    complete(input === '请说明本次引用' ? '已收到讨论引用' : '已核对回复编号')
    return
  }
  if (input.startsWith('检查计划或完成声明')) return complete('已核对声明')
  const raw = prompt.split('\n本目标的群间资料，').at(-1).split('\n')[1]
  assert.ok(raw?.startsWith('['), '意外输入 ' + input)
  const [message] = JSON.parse(raw)
  if (message.from_group === 'core') {
    assert.ok(!prompt.includes('持续整理复核材料'))
    assert.ok(!tools.some(t => t.name === 'e0_human_request'))
    if (message.kind === 'direct') {
      assert.equal(message.text, direct)
      call('e0_group_message', { group: 'core', text: reply, reply_to: message.id },
        () => complete('内部回信已送交核心群'))
    } else {
      assert.equal(message.kind, 'board')
      call('e0_board_read', { post: message.post_id }, post => {
        assert.equal(post.text, original)
        complete('内部原件已读')
      })
    }
    return
  }
  assert.equal(message.text, reply)
  assert.ok(message.reply_to)
  complete('内部回信已归档')
}

module.exports = {
  turn(context) {
    try { run(context) }
    catch (error) { context.complete(null, 'failed', { message: String(error.stack) }) }
    return true
  },
  handle({ request, complete }) {
    if (!pending || request.id !== pending.id) return false
    const { next } = pending
    pending = undefined
    const body = request.result?.contentItems?.[0]?.text
    try {
      assert.ok(request.result?.success, body)
      next(JSON.parse(body))
    } catch (error) { complete(null, 'failed', { message: String(error.stack) }) }
    return true
  },
}
