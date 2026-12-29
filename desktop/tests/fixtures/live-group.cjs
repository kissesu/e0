// 复用群间通信夹具，保留宿主建群、分派、工具回执和回复。两个文件只用于安排替身回执时序。
'use strict'
const fs=require('node:fs')
const social=require('./social.cjs')
const control=process.env.E0_FIXTURE_LOG
function wait(key,next,fail){
  const start=Date.now()
  const timer=setInterval(()=>{
    if(fs.existsSync(control+key)){
      clearInterval(timer)
      next()
    }else if(Date.now()-start>45000){
      clearInterval(timer)
      fail(null,'failed',{message:'等待隔离检查超时'})
    }
  },25)
}
module.exports={
  handle:social.handle,
  turn(context){
    const messages=context.p.input[0].text.split('\n本目标的群间资料，')[1]?.split('\n')[1]
    if(!messages||!messages.startsWith('['))return social.turn(context)
    const [message]=JSON.parse(messages)
    if(message?.kind!=='direct'||message.from_group!=='core')return social.turn(context)
    for(let n=1;n<=6;n++){
      context.item('commandExecution',{id:'review-'+n,command:'核对第 '+n+' 份材料',status:'completed',exitCode:0})
    }
    fs.writeFileSync(control+'.ready','已接手')
    wait('.go',()=>{
      context.item('reasoning',{summary:['先比对来源清单，再逐件核实附件。']})
      context.item('commandExecution',{id:'receipt-check',command:'cargo test --test delivery',status:'inProgress'},'started')
      context.event('item/commandExecution/outputDelta',{itemId:'receipt-check',delta:'正在执行第 2 轮\n'})
      context.event('item/commandExecution/outputDelta',{itemId:'receipt-check',delta:'已通过 18 项，正在核对第 19 项\n'})
      const usage={totalTokens:28450,inputTokens:26100,outputTokens:2350,cachedInputTokens:4200}
      context.event('thread/tokenUsage/updated',{tokenUsage:{last:usage,total:usage}})
      wait('.end',()=>{
        context.item('commandExecution',{id:'receipt-check',command:'cargo test --test delivery',status:'completed',exitCode:0})
        social.turn(context)
      },context.complete)
    },context.complete)
    return true
  },
}
