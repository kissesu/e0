// 只在离线验收的空白库编排现有三种成员工具场景，记录由 e0d 自行落库。
const social=require('./social.cjs')
const work=require('./workspace.cjs')
const group=require('../../../e0d/tests/fixtures/group.cjs')
let pending
const plans={
  '分别核对记录和原始凭证':[
    ['记录复核群','比对两份材料的记录顺序','指出首处差异'],
    ['回归验证群','独立复核原件和索引','两者的记录摘要相符']],
  '检查导出结果':[['导出核查群','核实导出文件的完整性','比对全量记录后交付']],
  '检查独立验证时的文件名':[['财务结算材料及原始凭证跨群独立复核与回放组','核对报告的每项文件名和对应的历史记录','交付核对明细']],
}
function assign({send,session,turn,complete},input,items) {
  function call(tool,args,next) {
    pending=next
    send({method:'item/tool/call',id:'teams',params:{threadId:session,turnId:turn,callId:tool,tool,arguments:args}})
    return true
  }
  const delegate=items=>{
    const item=items.find(i=>!i.owner)
    if(!item)return call('e0_verify_request',{text:'独立核对清单交回'},()=>complete('等待独立验证'))
    const [name,mission,exit_when]=Object.values(plans).flat().find(([name])=>name===item.title)
    return call('e0_group_create',{item_id:item.item_id,name,mission,exit_when,temporary:true,work_scope:'当前目标'},
      group=>call('e0_task_delegate',{item_id:item.item_id,group:group.id,rev:1,text:mission},()=>{}))
  }
  if(plans[input])return call('e0_work_start',{project:'资料',items:plans[input].map(([name])=>name)},r=>delegate(r.items))
  if(input.startsWith('核对委派 '))return call('e0_task_claim',{delegation:input.match(/核对委派 (DG-\w+)/)[1],rev:1},
    ()=>complete('已核对所派材料，交回结果。'))
  if(input.startsWith('核对返回的成果'))return delegate(items)
  if(input.startsWith('根据交回')){complete('分工已登记，各群已交回核对结果。');return true}
}
module.exports={
  turn(context){
    const prompt=context.p.input[0].text
    const input=prompt.split('\n本次输入\n').at(-1)
    if(input==='核对问题收集群的拒收说明'){
      context.send({method:'item/tool/call',id:'bad-signal',params:{threadId:context.session,turnId:context.turn,callId:'bad-signal',
        tool:'e0_problem_report',arguments:{code:'receipt_failed',receipt:'非有效回执',metric:1,reproduce:'tool',raw_material:'仅限隔离验收的原始材料'}}})
      return true
    }
    if(input==='核对两份材料上的送达日期'){
      context.complete('两份材料上的送达日期一致，都是 12 月 26 日。')
      return true
    }
    if(input.includes('第二份是 12 月 27 日')){
      context.complete('已收到更正。第二份晚一天，已把送达日期列入复核范围。')
      return true
    }
    const list=prompt.split('\n').find(line=>line.startsWith('[{')&&line.includes('"item_id"')&&line.includes('"owner"'))
    const items=list&&JSON.parse(list)
    if(plans[input]||items&&Object.values(plans).flat().some(([name])=>name===items[0]?.title)){
      if(assign(context,input,items))return true
    }
    if(/^(持续整理复核材料|请说明本次引用|请核实这条回复)/.test(input)||
      /^(?:收到|按任务和消息内容判断)/.test(input)&&prompt.includes('本目标的群间资料，'))return social.turn(context)
    if(input==='核心群私信，请完成交接'||items?.some(i=>i.title==='委派复核'))return group.turn(context)
    return work.turn(context)
  },
  handle(context){
    if(context.request.id==='bad-signal'){
      context.complete(context.request.result?.success===false?'宿主已拒收含有多余材料的信号。':'未拒收')
      return true
    }
    if(pending&&context.request.id==='teams'){
      const step=pending
      pending=undefined
      if(context.request.result?.success)step(JSON.parse(context.request.result.contentItems[0].text))
      else context.complete('登记分工失败')
      return true
    }
    return social.handle(context)||group.handle(context)||work.handle(context)
  },
}
