#!/usr/bin/env node
// 离线协议替身。使用真实文件记录会话标识与回合效果，不访问官方客户端。
const {createInterface}=require('node:readline')
const {randomUUID,createHash}=require('node:crypto')
const {join}=require('node:path')
const fs=require('node:fs')
const assert=require('node:assert/strict')
if(process.env.E0_FIXTURE_TRACE){
  const base=process.env.E0_FIXTURE_TRACE
  fs.writeFileSync(base+'/claude.proxy',JSON.stringify([process.env.HTTPS_PROXY,process.env.https_proxy,process.env.HTTP_PROXY]))
}
if(process.argv[2]==='auth'){
  assert.deepEqual(process.argv.slice(2),['auth','login','--claudeai'])
  assert.equal(process.env.ANTHROPIC_API_KEY,undefined)
  assert.ok(process.env.E0_CLAUDE_LOG)
  fs.unlinkSync(process.env.E0_CLAUDE_LOG+'.expired')
  process.exit(0)
}
const send=value=>process.stdout.write(JSON.stringify(value)+'\n')
const emit=(kind,fields={})=>send({kind,...fields})
const changed=process.env.E0_CLAUDE_LOG+'.changed'
const identity=createHash('sha256').update(process.env.E0_CLAUDE_LOG&&fs.existsSync(changed)?'新离线身份':process.env.E0_CLAUDE_USER||'离线用户').digest('hex')
const models=[
  {id:'claude-fixture',name:'Claude 测试模型',default:true,default_effort:'low',inputs:['text','image'],
    efforts:['低','中','高'].map((label,i)=>({id:['low','medium','high'][i],label,description:label+'推理强度'}))},
  {id:'claude-unlisted',name:'原生默认模型',default:false,default_effort:'default',inputs:['text'],
    efforts:[{id:'default',label:'原生默认',description:'由官方客户端选择'}]}
]
let req,session,turn,text
const record=p=>{
  if(process.env.E0_CLAUDE_LOG)fs.appendFileSync(process.env.E0_CLAUDE_LOG,JSON.stringify(p)+'\n')
}
function complete(answer) {
  const usage={delta:{totalTokens:42,cachedInputTokens:5}}
  emit('delta',{text:answer+'\n',session,turn})
  emit('usage',{usage,session,turn})
  emit('result',{session,turn,text:answer,usage,identity})
}
function fail(code,message){emit('failed',{code,message})}
function sessionFile(home,id){
  assert.match(id,/^[0-9a-f-]{36}$/)
  return join(home,id+'.jsonl')
}
createInterface({input:process.stdin}).on('line',line=>{
  const p=JSON.parse(line)
  record(p)
  assert.equal(process.env.ANTHROPIC_API_KEY,undefined)
  assert(!p.cli)
  switch(p.op) {
    case 'catalog':
      if(process.env.E0_CLAUDE_LOG&&fs.existsSync(process.env.E0_CLAUDE_LOG+'.slow')){
        return setTimeout(()=>emit('catalog',{available:true,account:{logged_in:true,plan:'旧订阅',identity},models}),3650)
      }
      if(process.env.E0_CLAUDE_LOG&&fs.existsSync(process.env.E0_CLAUDE_LOG+'.expired')){
        return emit('catalog',{available:true,account:{logged_in:false},models:[]})
      }
      return emit('catalog',{available:true,account:{logged_in:true,plan:'测试订阅',identity},models})
    case 'delete':{
      const file=sessionFile(p.home,p.session)
      if(fs.existsSync(file))fs.unlinkSync(file)
      return emit('deleted',{session:p.session})
    }
    case 'run':{
      req=p
      assert(p.tools&&p.deny_roots)
      text=p.prompt.split('\n本次输入\n').at(-1)
      if(process.env.E0_CLAUDE_LOG&&fs.existsSync(process.env.E0_CLAUDE_LOG+'.expired'))return fail('not_logged_in','登录失效')
      emit('identity',{identity})
      if(p.identity&&p.identity!==identity)return fail('account_changed','身份已变更')
      if(!models.some(m=>(m.id===p.model||(!p.model&&m.default))&&m.efforts.some(e=>e.id===p.effort)))return fail('model_unavailable','模型不可用')
      if(text==='额度不足')return fail('quota','账号额度已用尽，等待恢复')
      session=p.session||randomUUID()
      if(p.session&&!fs.existsSync(sessionFile(p.home,p.session)))return fail('session_missing','会话文件缺失')
      emit('session',{session,model:p.model,effort:p.effort,ephemeral:p.ephemeral,resumed:!!p.session})
      return
    }
    case 'dispatch':{
      assert(req&&!turn)
      turn=randomUUID()
      if(!req.ephemeral)fs.appendFileSync(sessionFile(req.home,session),JSON.stringify({turn,text})+'\n')
      emit('accepted',{session,turn,images:req.images.length,model:req.model,effort:req.effort})
      if(req.compact)emit('compacted',{session,turn})
      if(text==='等待出口恢复'){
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
      if(text.includes('本次会话的校验词'))return setTimeout(()=>complete('已记'),900)
      if(text==='隔离编排')return emit('call',{id:'batch',name:'e0_code',args:{code:`async()=>{
        const r=await codemode.e0_record_search({query:'隔离编排',kind:'message'})
        const original=await codemode.e0_record_read({kind:'message',id:r.records[0].id})
        try{await codemode.e0_member_message({actor:'co-2',member:'re-1',text:'越权'})}
        catch{return original.text+'已核对'}
        throw Error('身份校验失败')
      }`}})
      if(text==='周窗口样本')emit('limits',{session,turn,limits:{primary:{rateLimitType:'seven_day',usedPercent:23,resetsAt:1900000000}}})
      if(text==='核对正式额度'||text==='等候正式额度'){
        const push=()=>{
          if(text==='等候正式额度'&&!fs.existsSync(process.env.E0_CLAUDE_LOG+'.release'))return setTimeout(push,15)
          record({op:'rate_limit_event',at:Date.now()})
          emit('limits',{session,turn,limits:{primary:{status:'allowed',rateLimitType:'five_hour',utilization:0.291,resetsAt:1900001234}}})
          complete('收到额度')
        }
        return push()
      }
      if(text==='等待中断')return
      if(text==='已发出后断开')process.exit(3)
      if(text==='协作委派'||text==='真实落盘')return emit('call',{id:'work',name:'e0_work_start',args:{project:'资料',items:[text]}})
      if(text.startsWith('清单项 '))return emit('call',{id:'ask',name:'e0_verify_request',args:{text:'独立核对交回'}})
      if(text.startsWith('在自己的草稿区')&&req.prompt.includes('独立核对交回')){
        emit('receipt',{session,turn,stage:'completed',action:'check',item:{type:'commandExecution',command:'独立回读',exitCode:0,aggregatedOutput:'核对通过'}})
        return emit('call',{id:'verify',name:'e0_verification_submit',args:{method:'回读',expected:'核对通过',observed:'核对通过',scope:'交回',gaps:'无',verdict:'supported'}})
      }
      if(text.startsWith('根据交回')&&req.prompt.includes('宿主清单，按未分配'))return complete('研究者已复核')
      if(text==='停用研究者')return emit('call',{id:'disable',name:'e0_member_state',args:{member:'re-1',status:'disabled',reason:'工作已完成'}})
      if(text==='主动检查')return emit('call',{id:'check',name:'e0_check_request',args:{text:'核对写入结果'}})
      if(text.startsWith('接手所委派')&&req.prompt.includes('生成真实文件')){
        fs.writeFileSync(join(req.cwd,'result.txt'),'核对通过')
        emit('receipt',{session,turn,stage:'completed',action:'command',item:{type:'commandExecution',command:'写入并回读 result.txt',cwd:req.cwd,exitCode:0,aggregatedOutput:fs.readFileSync(join(req.cwd,'result.txt'),'utf8')}})
        return emit('call',{id:'submit',name:'e0_result_submit',args:{name:'核对结果',path:'result.txt',text:'已保存',evidence:'command'}})
      }
      if(text==='跨片段脱敏'){
        emit('delta',{text:'sk-ant-',session,turn})
        emit('delta',{text:'abcdefghijklmno\n',session,turn})
        return setTimeout(()=>complete('sk-ant-abcdefghijklmno'),300)
      }
      return complete(text.startsWith('接手所委派')?'研究者已复核':'Claude 已接手')
    }
    case 'reply':
      if(p.id==='work'&&p.ok)return emit('call',{id:'h1',name:'e0_task_delegate',
        args:{item_id:p.value.items[0].item_id,member:text==='协作委派'?'re-1':'en-1',text:text==='协作委派'?'核实原始答复':'生成真实文件'}})
      if(p.value?.end_turn)return
      if(p.id==='batch'&&p.ok)return complete(p.value)
      return p.ok?complete(p.id==='disable'?'已停用':'成员已收到结果'):fail('invalid_operation',p.error)
    case 'interrupt':return fail('interrupted','回合已中断')
    default:throw Error('收到未知操作')
  }
})
