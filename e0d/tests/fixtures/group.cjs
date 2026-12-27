// 隔离的 App Server 动态工具往返，使用由测试服务创建的真实项目目录。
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
  run({p,send,session,turn,complete,tools}) {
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
      call('e0_project_create',{name:'可读材料',goal:'重用已核对的工具'},()=>
        call('e0_group_create',{name:'复核组',mission:'确认输入形成可重用工具',reason:'独立交付',
          work_scope:'当前项目',temporary:true,exit_when:'交回工具'},group=>{
            fs.writeFileSync(path.join(p.cwd,'输入.txt'),'仅交给该群的原件')
            call('e0_result_submit',{name:'输入',path:'输入.txt',text:'准备委派',evidence:'稳定输入文件'},source=>
              call('e0_task_delegate',{group:group.id,rev:1,text:'将输入做成可复用工具',materials:[source.artifact]},
                ()=>complete('已安排群际委派')))
          }))
    } else if (input.startsWith('核对委派 ')) {
      assert.ok(!prompt.includes('核心群私信'))
      assert.ok(!tools.some(t => t.name === 'e0_human_request'))
      const delegation = input.match(/核对委派 (DG-\w+)/)[1]
      const [source] = shared()
      assert.equal(fs.readFileSync(source.path,'utf8'),'仅交给该群的原件')
      call('e0_task_claim',{delegation,rev:1},() => {
        fs.writeFileSync(path.join(p.cwd,'筛选.awk'),'{print $1}')
        call('e0_result_submit',{name:'筛选',path:'筛选.awk',text:'改成可复用工具',evidence:'已交回原件摘要'},
          ()=>complete('交回工具 '+path.basename(p.cwd)))
      })
    } else if (input.startsWith('核对返回的成果')) {
      const group = prompt.match(/交回工具 (G-\w+)/)[1]
      const [output] = shared()
      assert.equal(fs.readFileSync(output.path,'utf8'),'{print $1}')
      call('e0_group_release',{group,reason:'工具已交回',tools:[output.id]},
        ()=>complete('已核对接收的工具文件'))
    } else if (input.startsWith('检查计划或完成声明')) {
      complete('已核对声明')
    } else complete(null,'failed',{message:'意外的工作类型 '+input})
    return true
  },
}
