// 仅供隔离测试。三个请求未全部抵达时不返回首个结果，以证明在同一个进程并发核对。
const fs=require('node:fs')
const pending=new Map()
const methods=['account/read','account/rateLimits/read','model/list']
let checked=false
module.exports=({method,answer,reject},path)=>{
  if(!methods.includes(method))return false
  const data=JSON.parse(fs.readFileSync(path,'utf8'))
  if(data.error===method){reject('token=仅供隔离测试的错误标记');return true}
  const account={account:{type:'chatgpt',planType:data.plan},userId:data.who,privateMarker:'禁止入库的私有字段'}
  // 旧程序按顺序调用，新程序并行调用。同一批取景用相同的离线响应时延。
  if(data.screen){
    const result={
      'account/read':account,
      'account/rateLimits/read':{ordinaryUsageAllowed:true,rateLimits:{primary:{usedPercent:data.used,resetsAt:1900000000}}},
      'model/list':{data:[{model:'test',displayName:data.title,isDefault:true,defaultReasoningEffort:'low',
        supportedReasoningEfforts:[{reasoningEffort:'low'},{reasoningEffort:'high'}],inputModalities:['text']}],nextCursor:null}
    }
    setTimeout(()=>answer(result[method]),method==='account/read'?data.userMs:method==='account/rateLimits/read'?data.quotaMs:5)
    return true
  }
  if(checked&&method==='account/read'){answer(account);return true}
  pending.set(method,answer)
  if(pending.size!==methods.length){
    setTimeout(()=>{if(pending.has(method))reject('没有并发核对')},3400).unref()
    return true
  }
  const selected={model:'test',displayName:data.title||'校验模型',isDefault:true,defaultReasoningEffort:'low',
    supportedReasoningEfforts:[{reasoningEffort:'low'},{reasoningEffort:'high'}],inputModalities:['text']}
  const [user,quota,models]=methods.map(key=>pending.get(key))
  pending.clear()
  checked=true
  if(data.gate)fs.writeFileSync(path+'.running','')
  models({data:[selected],nextCursor:null})
  setTimeout(()=>quota({ordinaryUsageAllowed:true,rateLimits:{primary:{usedPercent:data.used,resetsAt:1900000000},
    privateMarker:'禁止入库的私有字段'}}),data.quotaMs??90)
  setTimeout(()=>user(account),data.userMs??240)
  return true
}
