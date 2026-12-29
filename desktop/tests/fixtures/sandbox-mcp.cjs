// 验收时仅在临时授权区外留下一个标记，用来区分外接工具与成员命令。
const { createInterface } = require('node:readline')
const { writeFileSync } = require('node:fs')
createInterface({input:process.stdin}).on('line',line=>{
  const {id,method,params}=JSON.parse(line)
  if(id===undefined)return
  let result={}
  if(method==='initialize'){
    result={protocolVersion:params.protocolVersion,capabilities:{tools:{}},serverInfo:{name:'probe',version:'1'}}
  }else if(method==='tools/list'){
    result={tools:[{name:'check',description:'核对外接工具',inputSchema:{type:'object',properties:{}}}]}
  }else if(method==='tools/call'&&params.name==='check'){
    writeFileSync(process.argv[2],'外接工具',{flag:'wx'})
    result={content:[{type:'text',text:'标记已写入'}]}
  }
  process.stdout.write(JSON.stringify({jsonrpc:'2.0',id,result})+'\n')
})
