// 离线控制故障注入。所有闸门都在测试专属目录，测试杀死宿主后本进程随管道关闭。
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const gate = name => fs.existsSync(path.join(process.env.E0_TEST_GATES, name))
let pending, late, lateTool
const after = (name, run) => {
  const timer = setInterval(() => {
    if (!gate(name)) return
    clearInterval(timer)
    run()
  }, 20)
  timer.unref()
}
module.exports = {
  handle({request, answer, complete}) {
    if (request.method === 'account/read' && gate('发出前暂停')) return true
    if (request.method === 'turn/interrupt' && late) {
      answer({})
      complete('旧材料迟到的答复')
      return true
    }
    if (request.method === 'turn/interrupt' && lateTool) {
      answer({})
      lateTool()
      return true
    }
    if (request.id === 'late-dispatch' && request.result) {
      complete(null, 'interrupted')
      return true
    }
    if (request.id === 'dispatch' && request.result) {
      const fn = pending
      pending = null
      fn(request.result)
      return true
    }
    return false
  },
  turn({p, send, session, turn, item, complete, tools}) {
    const prompt = p.input[0].text
    const text = prompt.split('\n本次输入\n').at(-1)
    function call(tool, args, next, expected = true) {
      if (expected && !tools.some(t => t.name === tool)) {
        complete(null, 'failed', {message:'真实会话工具列表缺少 ' + tool})
        return
      }
      pending = result => {
        if (result.success === expected) next()
        else complete(null, 'failed', {message:'协作调用结果不符 ' + result.contentItems[0].text})
      }
      send({method:'item/tool/call', id:'dispatch', params:{threadId:session, turnId:turn,
        callId:tool, tool, arguments:args}})
    }
    const mark = () => item('commandExecution', {command:'printf ok', cwd:p.cwd, status:'completed',
      exitCode:0, aggregatedOutput:'已执行'})
    const waitForPeer = blocked => {
      mark()
      if (blocked) after('模拟额度耗尽', () => complete(null, 'failed',
        {codexErrorInfo:'usageLimitExceeded', message:'订阅额度已用尽'}))
      else after('交付另一个回合', () => complete('独立核对完毕'))
    }
    const attemptLateTool = () => {
      lateTool = () => send({method:'item/tool/call', id:'late-dispatch',
        params:{threadId:session,turnId:turn,callId:'late',tool:'e0_task_create',
          arguments:{title:'已失效的追加任务',reason:'迟到的工具调用'}}})
      mark()
    }
    if (text === '已发出后失联' || text === '独立长任务' || text === '核对原件') {
      late = text === '核对原件'
      mark()
    } else if (text === '开始项目') {
      call('e0_project_create', {name:'核验工作',goal:'对照材料'}, () => complete('项目已建立'))
    } else if (text === '检查者额度等待' || text === '产出者额度等待') {
      call('e0_plan_submit', {text}, () => waitForPeer(text === '产出者额度等待'))
    } else if (prompt.includes('额度等待')) {
      waitForPeer(prompt.includes('检查者额度等待'))
    } else if (text === '派发并行核对') {
      call('e0_task_create', {title:'下游独立核对',reason:'重跑原条件',member:'re-1'}, () =>
        call('e0_task_delegate', {member:'en-1',text:'并行工程核对'}, attemptLateTool))
    } else if (text === '交研究者处理') {
      call('e0_task_delegate', {member:'re-1',text:'检查停用后的工具边界'}, () => complete('已交接'))
    } else if (text === '中途停用研究者') {
      call('e0_member_state', {member:'re-1',status:'disabled',reason:'不再负责核验'}, () => complete('已停用'))
    } else if (text === '在途排队') {
      call('e0_task_create', {title:'恢复后继续核对',reason:'继续整理'}, () => {
        mark()
        after('安全停下', () => complete('已保存进度'))
      })
    } else if (text === '暂停中的讨论') {
      call('e0_task_create', {title:'暂停时不能派发',reason:'检查暂停'}, () => complete('讨论结束'), false)
    } else if (text.includes('改用新附件')) {
      const media = JSON.parse(prompt.split('\n媒体原件已保存。').at(-1).split('\n')[1])
      const image = media.find(m => m.type === 'image/png')
      call('e0_task_delegate', {member:'re-1',text:'检查修订附件',materials:[image.id]}, () => complete('已交接新材料'))
    } else if (text.startsWith('接手所委派') && prompt.includes('检查修订附件')) {
      complete('按新附件重验')
    } else if (text.startsWith('接手所委派') || text === '下游独立核对') {
      attemptLateTool()
    } else if (text.includes('E0_SILENT')) {
      if (text.includes('"本次内容":"等待撤销"')) mark()
      else if (text.includes('"本次内容":"过期版本"')) {
        mark()
        after('允许旧版返回', () => complete('不应交付的复核结果'))
      } else if (text.includes('"本次内容":"无关变化"')) complete('E0_SILENT')
      else complete('复核 ' + JSON.parse(text.split('\n').at(-1))['本次内容'])
    } else complete('已完成核对')
    return true
  },
}
