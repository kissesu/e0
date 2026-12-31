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
    if (request.method === 'turn/interrupt' && gate('延迟中断回执')) {
      answer({})
      after('允许中断回执', () => complete(null, 'interrupted'))
      return true
    }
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
        if (result.success === expected) next(result)
        else complete(null, 'failed', {message:'协作调用结果不符 ' + result.contentItems[0].text})
      }
      send({method:'item/tool/call', id:'dispatch', params:{threadId:session, turnId:turn,
        callId:tool, tool, arguments:args}})
    }
    const mark = () => item('commandExecution', {command:'printf ok', cwd:p.cwd, status:'completed',
      exitCode:0, aggregatedOutput:'已执行'})
    const start = (title,next) => call('e0_work_start',{project:'资料',items:[title]},r =>
      next(JSON.parse(r.contentItems[0].text).items[0].item_id))
    const dispatch = (member,title,materials) => start(title,item_id=>
      call('e0_task_delegate',{member,text:title,item_id,materials},()=>{}))
    // 外部效果计数独立于会在任务结束时回收的草稿和工作树。
    const append = () => fs.appendFileSync(path.join(process.env.E0_TEST_GATES,'次数.txt'),'执行\n')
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
    const exhausted = () => complete(null, 'failed', {codexErrorInfo:'usageLimitExceeded', message:'订阅额度已用尽'})
    const pendingOnRetry = prompt.includes('续跑时工具发出后出错')
    if (text === '首次回合出错' || text === '连续回合出错' || text === '工具发出后出错' || pendingOnRetry) {
      if (text === '首次回合出错' || text === '续跑时工具发出后出错') mark()
      else if (text === '工具发出后出错' || pendingOnRetry) {
        item('mcpToolCall', {id:'写入',server:'测试',tool:'追加',status:'inProgress'}, 'started')
        append()
      }
      complete(null, 'failed', {codexErrorInfo:'other', message:'failed to load workspace requirements: invalid input parameter'})
    } else if (text === '执行后限额' || text === '等待工具时限额' || text === '后台命令未结束时限额' || text === '命令结果缺失时限额') {
      const data = {id:'实际追加',command:'追加一行',cwd:p.cwd}
      item('commandExecution', {...data,status:'inProgress'}, 'started')
      append()
      if (text === '命令结果缺失时限额') item('commandExecution',data)
      if (text === '执行后限额') item('commandExecution',{...data,status:'completed',exitCode:0,aggregatedOutput:'已追加'})
      if (text === '后台命令未结束时限额') item('commandExecution',{...data,status:'inProgress',backgroundTaskId:'进行中'})
      exhausted()
    } else if (text === '核对用量恢复时间') {
      const reset = Math.ceil(Date.now()/1000)+3600
      send({method:'account/rateLimits/updated',params:{rateLimits:{limitId:'codex',
        primary:{usedPercent:100,resetsAt:reset,windowDurationMins:300},
        secondary:{usedPercent:2,resetsAt:reset+86400,windowDurationMins:10080}}}})
      exhausted()
    } else if (text === '新建子任务后限额') {
      call('e0_task_create', {title:'恢复前创建的子任务',reason:'检查重复创建'},exhausted)
    } else if (text === '恢复研究者' || text === '暂停研究者') {
      call('e0_member_state', {member:'re-1',status:text === '恢复研究者' ? 'active' : 'paused',reason:text}, () => complete('已调整成员'))
    } else if (text === '已发出后失联' || text === '独立长任务' || text === '核对原件') {
      late = text === '核对原件'
      mark()
    } else if (text === '开始目标') {
      call('e0_goal_create', {name:'核验工作',goal:'对照材料'}, () => complete('目标已建立'))
    } else if (text === '检查者先失败') {
      call('e0_check_request', {text}, () => waitForPeer(false))
    } else if (prompt.includes('检查者先失败')) {
      mark()
      after('确认检查失败', () => complete(null, 'failed', {message:'检查工作未通过'}))
    } else if (text === '检查者额度等待' || text === '产出者额度等待') {
      call('e0_check_request', {text}, () => waitForPeer(text === '产出者额度等待'))
    } else if (prompt.includes('额度等待')) {
      waitForPeer(prompt.includes('检查者额度等待'))
    } else if (text === '派发并行核对') {
      // 派活后协调者退出。两名只读检查者可和下游唯一的写入者并行。
      start('下游独立核对',item_id=>call('e0_check_request',{text:'并行草案核对'},()=>
        call('e0_verify_request',{text:'并行原件核对'},()=>
          call('e0_task_create',{item_id,title:'下游独立核对',reason:'重跑原条件',member:'re-1'},()=>{}))))
    } else if (prompt.includes('并行草案核对')||prompt.includes('并行原件核对')) {
      attemptLateTool()
    } else if (text==='检查授权甲'||text==='检查授权乙') {
      dispatch(text.endsWith('甲')?'re-1':'en-1',text)
    } else if (text.includes('授权已收窄')) {
      const items=JSON.parse(prompt.split('宿主清单，按未分配').at(-1).split('\n')[2])
      call('e0_task_delegate',{member:items[0].title.endsWith('甲')?'re-1':'en-1',text:'收窄后重验',item_id:items[0].item_id},()=>{})
    } else if (text === '交研究者处理') {
      dispatch('re-1','检查停用后的工具边界')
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
      dispatch('re-1','检查修订附件',[image.id])
    } else if (text.startsWith('清单项 ')) {
      call('e0_verify_request',{text:'核对清单交回 '+(text.includes('按新附件重验')?'按新附件重验':'已完成核对')},()=>complete('等待核对'))
    } else if (text.startsWith('在自己的草稿区')&&prompt.includes('核对清单交回')) {
      mark()
      call('e0_verification_submit',{method:'回读',expected:'已完成',observed:'已完成',scope:'交回',gaps:'无',verdict:'supported'},
        ()=>complete(prompt.includes('按新附件重验')?'按新附件重验':'已完成核对'))
    } else if (text.startsWith('根据交回')&&prompt.includes('按新附件重验')) {
      complete('按新附件重验')
    } else if (text.startsWith('接手所委派')&&prompt.includes('收窄后重验')) {
      complete('按收窄后的范围重验')
    } else if (text.startsWith('接手所委派') && prompt.includes('检查修订附件')) {
      complete('按新附件重验')
    } else if (text.startsWith('接手所委派') && gate('工具未返回')) {
      item('commandExecution', {id:'实际追加',command:'追加一行',cwd:p.cwd,status:'inProgress'}, 'started')
      append()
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
