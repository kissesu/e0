// 只在离线验收的空白库编排现有三种成员工具场景，记录由 e0d 自行落库。
const social=require('./social.cjs')
const work=require('./workspace.cjs')
const group=require('../../../e0d/tests/fixtures/group.cjs')
let pending
function assign({send,session,turn,complete},groups) {
  let index=0
  const next=()=>{
    if(index===groups.length)return complete('分工已登记，各群按完成条件独立交付。')
    const [name,mission,exit_when]=groups[index++]
    pending=next
    send({method:'item/tool/call',id:'teams',params:{threadId:session,turnId:turn,callId:'group-'+index,
      tool:'e0_group_create',arguments:{name,mission,exit_when,temporary:true,work_scope:'当前目标'}}})
  }
  next()
  return true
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
    if(input==='分别核对记录和原始凭证')return assign(context,[
      ['记录复核群','比对两份材料的记录顺序','指出首处差异'],
      ['回归验证群','独立复核原件和索引','两者的记录摘要相符']])
    if(input==='检查导出结果')return assign(context,[['导出核查群','核实导出文件的完整性','比对全量记录后交付']])
    if(input==='检查独立验证时的文件名')return assign(context,[['财务结算材料及原始凭证跨群独立复核与回放组','核对报告的每项文件名和对应的历史记录','交付核对明细']])
    if(/^(持续整理复核材料|请说明本次引用|请核实这条回复)/.test(input)||
      /^(?:收到|按任务和消息内容判断)/.test(input)&&prompt.includes('本目标的群间资料，'))return social.turn(context)
    if(/^(核心群私信，请完成交接|核对委派 |核对返回的成果)/.test(input))return group.turn(context)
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
      if(context.request.result?.success)step()
      else context.complete('登记分工失败')
      return true
    }
    return social.handle(context)||group.handle(context)||work.handle(context)
  },
}
