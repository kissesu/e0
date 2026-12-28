// 保持真实的宿主、模型目录查询和快照验证，只改变离线官方客户端的回答。
const {existsSync}=require('node:fs')
const base=require('./workspace.cjs')
module.exports={
  ...base,
  turn(context){
    const {p,session,turn,send}=context
    const text=p.input[0].text
    if(!text.includes('请核对这张截图，录屏和样本留在本机。'))return base.turn(context)
    const line=text.split('\n').find(s=>s.startsWith('[{')&&s.includes('核对截图.png'))
    const pic=JSON.parse(line).find(m=>m.type==='image/png')
    send({method:'item/tool/call',id:'check-pic',params:{threadId:session,turnId:turn,callId:'pic',
      tool:'e0_media_analysis',arguments:{media_id:pic.id,result:'截图中可以看到核心群和右侧的卡片。'}}})
    return true
  },
  handle(context){
    const {request,answer}=context
    if(request.id==='check-pic'){
      context.complete(request.result?.success?'已核对图片，录屏和样本只收到了元数据。':'没有取得图片交付回执。')
      return true
    }
    const log=process.env.E0_FIXTURE_LOG
    if(request.method==='account/read'&&existsSync(log+'.expired')){
      answer({account:null,requiresOpenaiAuth:true})
      return true
    }
    if(request.method==='model/list'){
      const old=existsSync(log+'.deprecated')
      const data=['test','test-vision','test-code','test-fast'].map((model,i)=>({
        id:model,model,displayName:['通用推理 · 离线验收','图片与文档理解','代码分析与修改','短任务与快速答复'][i],
        isDefault:i===0,defaultReasoningEffort:'low',inputModalities:i<2?['text','image']:['text'],
        supportedReasoningEfforts:['low','medium','high','xhigh',...old?[]:['max'],'persistent'].map(reasoningEffort=>({reasoningEffort})),
      }))
      answer({data,nextCursor:null})
      return true
    }
    return base.handle(context)
  }
}
