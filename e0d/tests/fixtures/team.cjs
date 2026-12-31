// 离线 App Server 的对话脚本。模型不参与验收判定。
const fs = require('node:fs')
const assert = require('node:assert/strict')
const path = require('node:path')
let pending
module.exports = {
  turn({p,send,session,turn,complete,item,event,tools,run}) {
    const text=p.input[0].text
    const input=text.split('\n本次输入\n').at(-1)
    function call(tool,args,done,callId=tool) {
      pending={done,callId}
      send({method:'item/tool/call',id:'pair',params:{threadId:session,turnId:turn,callId,tool,arguments:args}})
      return true
    }
    if(input.includes('并发换号')||input.includes('并发额度')){
      const base=process.env.E0_FIXTURE_LOG
      fs.writeFileSync(base+'.ready','')
      const gate=setInterval(()=>{
        if(!fs.existsSync(base+'.go'))return
        clearInterval(gate)
        if(input.includes('并发额度')){
          event('account/rateLimits/updated',{rateLimits:{primary:{usedPercent:43,resetsAt:1900000000}}})
          complete('额度已更新')
        }else{
          fs.writeFileSync(base+'.catalog',JSON.stringify({who:'新身份',plan:'team',used:8}))
          event('account/updated',{})
          setTimeout(()=>complete('旧身份不得继续'),250)
        }
      },15)
      return true
    }
    if(input.includes('演练额度通知')){
      event('account/rateLimits/updated',{rateLimits:{primary:{usedPercent:43,resetsAt:1900000000}}})
      complete('额度已更新');return true
    }
    if(input.includes('演练登录通知')){
      fs.writeFileSync(process.env.E0_FIXTURE_LOG+'.catalog',JSON.stringify({who:'新身份',plan:'enterprise',used:8}))
      event('account/updated',{})
      setTimeout(()=>complete('旧身份不得继续'),250)
      return true
    }
    if(input.startsWith('独立体检。')){complete('[]');return true}
    if(input==='等待出口恢复'){
      const dir=process.env.E0_FIXTURE_TRACE
      fs.writeFileSync(dir+'/running','')
      const timer=setInterval(()=>{
        if(!fs.existsSync(dir+'/finish'))return
        clearInterval(timer)
        fs.writeFileSync(dir+'/completed','')
        complete('出口恢复后继续')
      },40)
      return true
    }
    if(input.includes('本次会话的校验词')){setTimeout(()=>complete('已记'),900);return true}
    if(input==='隔离编排')return call('e0_code',{code:`async()=>{
        const r=await codemode.e0_record_search({query:'隔离编排',kind:'message'})
        const original=await codemode.e0_record_read({kind:'message',id:r.records[0].id})
        try{await codemode.e0_member_message({actor:'co-2',member:'re-1',text:'越权'})}
        catch{return original.text+'已核对'}
        throw Error('身份校验失败')
      }`},r=>complete(JSON.parse(r.contentItems[0].text)))
    if(['命令限时验收','短命令验收','累计命令验收'].includes(input)){
      assert(!tools.some(t=>t.name==='e0_command'))
      assert(tools.some(t=>t.name==='e0_read')&&tools.some(t=>t.name==='e0_check'))
      assert.notEqual(run('/bin/sh','-c','exit 0').status,0)
      return call('e0_work_start',{project:'资料',items:[input]},r=>{
        const {items}=JSON.parse(r.contentItems[0].text)
        call('e0_task_delegate',{item_id:items[0].item_id,member:'en-1',text:input},()=>{})
      })
    }
    if(input.startsWith('接手所委派')&&text.includes('累计命令验收')){
      const check=r=>{
        assert(r.success)
        assert.equal(JSON.parse(r.contentItems[0].text).exitCode,124)
      }
      const runNext=n=>call('e0_command',{command:'sh -c "sleep 300"'},r=>{
        check(r)
        if(n<5)return runNext(n+1)
        call('e0_command',{command:'printf 不应运行'},reply=>{
          assert.equal(reply.success,false)
          assert.match(reply.contentItems[0].text,/15m/)
          complete('确认额度耗尽，回合继续')
        },'refused')
      },'direct-'+n)
      return call('e0_code',{code:"async()=>codemode.e0_command({command:'sleep 300'})"},r=>{
        check(r)
        runNext(2)
      })
    }
    if(input.startsWith('接手所委派')&&/命令限时验收|短命令验收/.test(text)){
      assert(tools.some(t=>t.name==='e0_command'))
      const next=()=>call('e0_command',{command:'printf 回合继续'},r=>{
        const data=JSON.parse(r.contentItems[0].text)
        assert.equal(data.exitCode,0)
        assert.equal(data.aggregatedOutput,'回合继续')
        complete('短命令通过')
      },'short')
      if(text.includes('短命令验收'))return next()
      return call('e0_command',{command:'sleep 300'},r=>{
        const data=JSON.parse(r.contentItems[0].text)
        assert.equal(data.exitCode,124)
        assert.equal(data.aggregatedOutput,'命令被终止，长时间检查请用 e0_check')
        next()
      },'long')
    }
    if(input==='挂起长任务')return true
    if(input==='停用研究成员')return call('e0_member_state',{member:'re-1',status:'disabled',reason:'验收结束'},()=>complete('已停用'))
    if(input==='长期工作')return call('e0_goal_create',{name:'测试目标',goal:'核对进度'},()=>complete('目标已建立'))
    if(input==='交接'||input==='真实文件操作'||input.includes('指定这件事要动手处理。请按原话调用 e0_work_start')){
      const file=input==='真实文件操作'
      return call('e0_work_start',{project:'资料',items:[file?'生成文件':'查证原文']},r=>{
        const {items}=JSON.parse(r.contentItems[0].text)
        call('e0_task_delegate',{item_id:items[0].item_id,member:file?'en-1':'re-1',text:file?'生成真实文件':'查证原文'},()=>{})
      })
    }
    if(input.startsWith('清单项 '))return call('e0_verify_request',{text:'独立核对清单交回'},()=>complete('研究者独立答复'))
    if(input.startsWith('在自己的草稿区')&&text.includes('独立核对清单交回')){
      item('commandExecution',{status:'completed',exitCode:0,command:'独立回读',aggregatedOutput:'一致'})
      return call('e0_verification_submit',{method:'回读',expected:'一致',observed:'一致',scope:'清单交回',gaps:'无',verdict:'supported'},()=>complete('已复测'))
    }
    if(input==='复核')return call('e0_verify_request',{text:'复核可执行结果'},()=>complete('等待复核'))
    if(input==='完成声明')return call('e0_result_submit',{text:'已实际运行',evidence:'输出'},()=>complete('提交完成'))
    if(input==='关联提议')return call('e0_human_request',{kind:'proposal',title:'调整目标',text:'是否改为先核对出处',basis:'需要先核对出处',goal:'先核对出处'},()=>complete('待你决定'))
    if(input==='核对同一会话') {
      if(fs.readFileSync(path.join(text.match(/本人草稿区为 (.*?)。/)[1],'NOTES.md'),'utf8')!=='协调者本人记录')throw Error('笔记未恢复')
      complete('恢复成功');return true
    }
    if(input==='制造原生断线')process.exit(1)
    const draft=text.match(/本人草稿区为 (.*?)。/)?.[1]
    if(input==='写入原文'){
      fs.writeFileSync(path.join(draft,'NOTES.md'),'协调者本人记录')
      item('commandExecution',{id:'verify',command:'printf abc',cwd:p.cwd,status:'completed',exitCode:0,aggregatedOutput:'abc'})
      event('thread/tokenUsage/updated',{tokenUsage:{last:{totalTokens:92},total:{totalTokens:500},modelContextWindow:100}})
      complete('条目已写入')
      return true
    }
    if(input==='协调者挂起'){return true}
    if(input.startsWith('接手所委派') && text.includes('生成真实文件')){
      const file=path.join(p.cwd,'sample.txt')
      fs.writeFileSync(file,'资料')
      item('fileChange',{status:'completed',changes:[{path:file,diff:'+资料',kind:{type:'add'}}]})
      return call('e0_result_submit',{text:'产生文件',path:'sample.txt',name:'资料',evidence:'回读内容'},()=>complete('交付原件'))
    }
    if(input.includes('E0_SILENT')){complete('E0_SILENT');return true}
    if(input.startsWith('接手所委派')){
      if(fs.existsSync(path.join(draft,'NOTES.md')) && fs.readFileSync(path.join(draft,'NOTES.md'),'utf8')!=='独立研究笔记')throw Error('研究者读到了其他成员笔记')
      fs.writeFileSync(path.join(draft,'NOTES.md'),'独立研究笔记')
      complete('研究者独立答复');return true
    }
    if(input.startsWith('在自己的草稿区')){complete('已复核');return true}
    if(input.startsWith('根据交回')){complete('已处理反馈');return true}
    complete('处理完成')
    return true
  },
  handle({request,complete}){
    if(request.id==='pair' && request.result) {
      // 只有额度验收的第六条预期被拒，由该回调核对错误内容并继续同一回合。
      if(request.result.success||pending?.callId==='refused')pending?.done(request.result)
      else complete('协作接口失败 '+request.result.contentItems[0].text,'failed',{message:request.result.contentItems[0].text})
      return true
    }
    return false
  }
}
