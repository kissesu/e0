// 每个测试进程只通过隔离 app-server 的正常请求返回模型、回执与工具调用。
const fs=require('node:fs')
const workspace=require('./workspace.cjs')
const name='gpt-6.3-astra'

exports.handle=context=>{
  if(context.request.method!=='model/list')return workspace.handle(context)
  context.answer({data:[{model:name,displayName:'计价模型',isDefault:true,defaultReasoningEffort:'low',
    supportedReasoningEfforts:[{reasoningEffort:'low'}],inputModalities:['text','image']}],nextCursor:null})
  return true
}

exports.turn=context=>{
  const {p,complete,event}=context
  const text=p.input[0].text
  const incoming=text.split('\n本次输入\n').at(-1)
  const gate=process.env.E0_FIXTURE_LOG+'.await-name'
  if(fs.existsSync(gate)){
    const wait=setInterval(()=>{
      if(!fs.existsSync(gate)){clearInterval(wait);workspace.turn(context)}
    },30)
    return true
  }
  if(incoming==='核对自动选型和用量'){
    const total={inputTokens:101000000,cachedInputTokens:98800000,outputTokens:218000,totalTokens:101218000}
    event('thread/tokenUsage/updated',{tokenUsage:{last:total,total,modelContextWindow:210000000,billing:'subscription'}})
    complete('自动选型已核实')
    return true
  }
  if(text.includes('直接建立，无需再次创建。先调用 e0_goal_understanding')&&text.includes('核对清单')){
    const first=process.env.E0_FIXTURE_LOG+'.first'
    if(!fs.existsSync(first)){
      fs.writeFileSync(first,'已经交付原答复')
      setTimeout(()=>complete('第十项缺少日期，其他条目齐全。'),1900)
      return true
    }
    return workspace.turn({...context,complete:()=>complete('已补交理解。')})
  }
  return workspace.turn(context)
}
