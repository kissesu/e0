// 只组合已有的对话和群间通信替身；真实宿主负责创建工作和写入回执。
'use strict'
const live=require('./live-group.cjs')
const workspace=require('./workspace.cjs')
module.exports={
  handle(ctx){return live.handle(ctx)||workspace.handle(ctx)},
  turn(ctx){
    const text=ctx.p.input[0].text
    const input=text.split('\n本次输入\n').at(-1)
    const raw=text.split('\n本目标的群间资料，')[1]?.split('\n')[1]
    if(input==='持续整理复核材料'||raw?.startsWith('[{'))return live.turn(ctx)
    return workspace.turn(ctx)
  },
}
