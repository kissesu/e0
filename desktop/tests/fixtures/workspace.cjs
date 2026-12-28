// 替身只调用正式注册的成员工具。问题、提议、审批、交付由真实内核处理。
const team = require('../../../e0d/tests/fixtures/team.cjs')
const path = require('node:path')
// 与测试共用的附加目录，位于临时数据目录之外。
const shared = () => require('node:fs').realpathSync(path.join(path.dirname(process.env.E0_FIXTURE_LOG), '资料'))
let next
module.exports = {
  turn(context) {
    const { p, send, complete, session, turn, tools } = context
    const input = p.input[0].text.split('\n本次输入\n').at(-1)
    function call(tool, args, answer) {
      if (!tools.some(t => t.name === tool)) {
        complete('成员没有获得所需工具 ' + tool)
        return true
      }
      next = () => complete(answer)
      send({ method: 'item/tool/call', id: 'workspace', params: {
        threadId: session, turnId: turn, callId: 'workspace-' + tool, tool, arguments: args,
      } })
      return true
    }
    switch (input) {
      case '整理一批长期材料':
        return call('e0_goal_create', {
          name: '材料核对', goal: '比对原文',
        }, '**已建立目标**')
      case '说明现有判断': {
        const resetsAt = Math.floor(Date.now() / 1000) + 3600
        const reading = (usedPercent, limitId = 'codex') => send({
          method:'account/rateLimits/updated', params:{rateLimits:{
            limitId, secondary:{windowDurationMins:10080, usedPercent, resetsAt},
            credits:{balance:'不应进入记录'},
          }},
        })
        reading(25)
        // 续接时替身会补发旧累计 999，本次新增 12000。重复通知不能二次计入。
        const last = { totalTokens:12000, cachedInputTokens:3000 }
        const total = { ...last, totalTokens:12999 }
        context.event('thread/tokenUsage/updated',{tokenUsage:{last,total}})
        context.event('thread/tokenUsage/updated',{tokenUsage:{last,total}})
        reading(29)
        reading(99, 'other')
        return call('e0_goal_understanding', {
          text: '保留每次核对的出处。', facts: '已有两份材料。', hypotheses: '格式可能不同。',
          questions: '按哪一版核对？',
        }, '理解已记录')
      }
      case '询问材料版本':
        return call('e0_human_request', {
          kind: 'question', title: '选用哪一版？', text: '收到两份原文。', options: ['第一版', '第二版'],
        }, '等待回答')
      case '提议对照线上资料':
        return call('e0_human_request', {
          kind: 'proposal', title: '写入资料目录', text: '需要把同步版本写入资料目录。',
          basis: '现有材料未包含最近一次更新。', goal: '核对所有线上记录',
          grant: { roots: [shared()] },
        }, '等待决定')
      case '提议增加付费额度':
        return call('e0_human_request', {
          kind: 'proposal', title: '写入归档目录', text: '核对额外材料需要写入归档。',
          basis: '归档目录里有待对照的旧版。', grant: { roots: [shared()] },
        }, '待决定')
      case '第二版':
        complete('按第二版核对。')
        return true
      default:
        return team.turn(context)
    }
  },
  handle(context) {
    const { request, complete } = context
    if (request.id !== 'workspace' || !request.result) return team.handle(context)
    const finish = next
    next = undefined
    if (request.result.success) finish()
    else complete('成员工具失败 ' + request.result.contentItems[0].text)
    return true
  },
}
