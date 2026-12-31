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
    if(p.input[0].text.includes('直接建立，无需再次创建。先调用 e0_goal_understanding')){
      const requested=p.input[0].text.includes('用 name 拟定')
      const original=p.input[0].text.split(/\n[^\n]{1,24}原话\n/)[1]?.split('\n')[0]
      if(input==='仅首轮漏交理解'||input==='始终仅发普通回复'||original==='始终仅发普通回复'){
        complete('只有普通回复，未提交任何理解。')
        return true
      }
      if(input==='首轮只填理解正文')return call('e0_goal_understanding',{text:'漏填三项。'},'未交齐资料。')
      return call('e0_goal_understanding',{
        text:'核对材料并保留每一处出处。',facts:'收到了清单。',hypotheses:'格式可能不同。',questions:'需要逐行核对吗？',
        name:requested?'材料复核':'不会覆盖人的命名',
      },'**已记录理解**。我会先核对材料。')
    }
    switch (input) {
      case '说明系统弹窗':
        if (!p.input[0].text.includes('共同规范 · 系统授权')) throw Error('缺少共同规范')
        return call('e0_human_request',{
          kind:'system',title:'核对资料目录',text:'系统会询问文件夹权限。只读核对清单，点允许继续，取消则跳过。',
        },'已送达授权说明')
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
      case '提议缩小核对范围':
        return call('e0_human_request', {
          kind:'proposal',title:'只比对第二轮',text:'缩小本次对照范围。',basis:'第一轮已经复核。',goal:'只核对第二轮的导出记录',
        }, '等待决定')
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
