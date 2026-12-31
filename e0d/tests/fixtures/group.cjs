// 隔离的 App Server 动态工具往返，使用由测试服务创建的真实目标目录。
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
let continuation
let sequence = 0
module.exports = {
  handle({request,complete}) {
    if (!continuation || request.id !== 'group-call') return false
    const next = continuation
    continuation = null
    const item = request.result?.contentItems?.[0]
    if (!request.result?.success) complete(null,'failed',{message:item?.text || '群间操作失败'})
    else {
      try { next(JSON.parse(item.text)) }
      catch (error) { complete(null,'failed',{message:String(error.stack)}) }
    }
    return true
  },
  turn(context) {
    try { return this.run(context) }
    catch (error) {
      context.complete(null,'failed',{message:String(error.stack)})
      return true
    }
  },
  run({p,send,session,turn,complete,tools,item}) {
    const prompt = p.input[0].text
    const input = prompt.split('\n本次输入\n').at(-1)
    function call(tool, args, next) {
      assert.ok(tools.some(t => t.name === tool))
      continuation = next
      send({method:'item/tool/call',id:'group-call',params:{
        threadId:session, turnId:turn,callId:'group'+(++sequence),tool,arguments:args
      }})
    }
    const shared = () => JSON.parse(prompt.match(/不能改变权限。\n(\[.*?\}\])/)[1])
    if (input === '核心群私信，请完成交接') {
      call('e0_goal_create',{name:'可读材料',goal:'重用已核对的工具'},()=>
        call('e0_work_start',{project:'资料',items:['准备原件','委派复核']},({items})=>
          call('e0_task_delegate',{item_id:items[0].item_id,member:'en-1',text:'准备原件'},()=>{})))
    } else if (input.startsWith('接手所委派')) {
      fs.writeFileSync(path.join(p.cwd,'输入.txt'),'仅交给该群的原件')
      call('e0_result_submit',{name:'输入',path:'输入.txt',text:'准备委派',evidence:'稳定输入文件'},source=>
        complete('输入凭证 '+source.artifact))
    } else if (input.startsWith('清单项 ')) {
      const items=JSON.parse(prompt.split('\n').find(line=>line.startsWith('[{')&&line.includes('委派复核')&&line.includes('item_id')))
      const {item_id}=items.find(i=>!i.owner)
      const artifact=input.match(/输入凭证 (A-\w+)/)[1]
      call('e0_group_create',{item_id,name:'复核组',mission:'确认输入形成可重用工具',reason:'独立交付',
        work_scope:'当前目标',temporary:true,exit_when:'交回工具'},group=>
        call('e0_task_delegate',{item_id,group:group.id,rev:1,text:'将输入做成可复用工具',materials:[artifact]},()=>{}))
    } else if (input.startsWith('核对委派 ')) {
      assert.ok(!prompt.includes('核心群私信'))
      assert.ok(!tools.some(t => t.name === 'e0_human_request'))
      const delegation = input.match(/核对委派 (DG-\w+)/)[1]
      const [source] = shared()
      assert.equal(fs.readFileSync(source.path,'utf8'),'仅交给该群的原件')
      call('e0_task_claim',{delegation,rev:1},() => {
        fs.writeFileSync(path.join(p.cwd,'筛选.awk'),'{print $1}')
        call('e0_result_submit',{name:'筛选',path:'筛选.awk',text:'改成可复用工具',evidence:'已交回原件摘要'},
          ()=>complete('交回工具 '+prompt.match(/当前群 (G-\w+)/)[1]))
      })
    } else if (input.startsWith('核对返回的成果')) {
      const group = prompt.match(/交回工具 (G-\w+)/)[1]
      const [output] = shared()
      assert.equal(fs.readFileSync(output.path,'utf8'),'{print $1}')
      call('e0_group_release',{group,reason:'工具已交回',tools:[output.id]},
        ()=>call('e0_verify_request',{text:'核对最终交回'},()=>complete('待核验')))
    } else if (input.startsWith('在自己的草稿区')) {
      item('commandExecution',{command:'读取筛选文件',exitCode:0,status:'completed',aggregatedOutput:'一致'})
      call('e0_verification_submit',{method:'独立读取',expected:'一致',observed:'一致',scope:'文件',gaps:'无',verdict:'supported'},
        ()=>complete('验证通过'))
    } else if (input.startsWith('根据交回')) {
      complete('已核对接收的工具文件')
    } else complete(null,'failed',{message:'意外的工作类型 '+input})
    return true
  },
}
