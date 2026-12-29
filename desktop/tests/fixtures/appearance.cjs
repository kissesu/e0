// 仅用于本地验收的客户端替身。
const observer=require('./observer.cjs')
module.exports={...observer,handle({request:{method},answer}){
 if(method==='model/list'){
  const ids=['gpt-6.3-astra','gpt-6.3','gpt-5.6-sol','gpt-5.6-luna','gpt-5.4','gpt-5.4-mini','gpt-5.3-codex','gpt-5.2','gpt-5.1']
  const levels=['low','medium','high','xhigh','max','ultra','persistent']
  const descriptions=['快速处理简单问题','均衡速度与推理','深入分析复杂问题','适合需要多步核对的任务','用于长时间推理','充分探索复杂问题','持续跟进当前任务']
  answer({data:ids.map((model,i)=>({id:model,model,displayName:['日常工作','复杂推理','通用','轻量','通用','快速响应','编程','通用','基础'][i],isDefault:!i,defaultReasoningEffort:'medium',supportedReasoningEfforts:levels.slice(0,i?3:7).map((reasoningEffort,j)=>({reasoningEffort,description:descriptions[j]})),inputModalities:['text','image']})),nextCursor:null})
  return true
 }
}}
