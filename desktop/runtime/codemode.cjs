// 一次性进程。Node 只负责官方 SDK 和管道，成员代码只在 QuickJS 的独立堆中解释。
const fs=require('node:fs')
const {runCode,resolveProvider,generateTypesFromJsonSchema}=require('@cloudflare/codemode')
const {newQuickJSWASMModuleFromVariant}=require('quickjs-emscripten-core')
const variant=require('@jitl/quickjs-singlefile-cjs-release-sync').default
const limit=8*1024*1024
function send(value){
  const data=Buffer.from(JSON.stringify(value)+'\n')
  if(data.length>limit)throw Error('结果过大，请筛选或分批直调')
  for(let offset=0;offset<data.length;)offset+=fs.writeSync(1,data,offset,data.length-offset)
}
function receive(){
  const parts=[]
  for(let length=0;length<limit;){
    const chunk=Buffer.allocUnsafe(65536)
    const size=fs.readSync(0,chunk)
    if(!size)throw Error('管道已关闭')
    length+=size
    parts.push(chunk.subarray(0,size))
    if(chunk[size-1]===10&&length<=limit)return JSON.parse(Buffer.concat(parts).toString())
  }
  throw Error('回执过大，请分批直接读取')
}

// 官方 Executor 接口。每个函数同步等待后台完成核验，向成员提供 Promise。
class LocalExecutor {
  constructor(module){this.module=module}
  async execute(code,providers){
    const vm=this.module.newContext()
    vm.runtime.setMemoryLimit(32*1024*1024)
    vm.runtime.setMaxStackSize(512*1024)
    let output
    function bind(name,fn){
      const handle=vm.newFunction(name,fn)
      vm.setProp(vm.global,name,handle)
      handle.dispose()
    }
    try{
      const [{name,fns}]=providers
      bind('__call',(key,data)=>{
        const tool=vm.getString(key)
        if(!Object.hasOwn(fns,tool))throw Error('工具不可用')
        const reply=fns[tool](JSON.parse(vm.getString(data)))
        return vm.newString(JSON.stringify(reply))
      })
      bind('__finish',value=>{output=JSON.parse(vm.getString(value))})
      const script=`
        const ${name}=Object.create(null);
        for(const key of ${JSON.stringify(Object.keys(fns))}){
          ${name}[key]=async(args={})=>{
            const r=JSON.parse(__call(key,JSON.stringify(args)));
            if(!r.ok)throw Error(r.error);
            return r.value;
          }
        }
        Promise.resolve().then(()=> (${code})()).then(
          result=>__finish(JSON.stringify({result:result??null})),
          e=>__finish(JSON.stringify({error:String(e).slice(0,1024)}))
        )
      `
      vm.unwrapResult(vm.evalCode(script)).dispose()
      while(vm.runtime.hasPendingJob())vm.unwrapResult(vm.runtime.executePendingJobs())
      return output??{error:'代码没有返回可序列化的结果'}
    }catch{return {error:'执行失败，请检查语法、资源上限或直接调用'}}
    finally{vm.dispose()}
  }
}

async function main(){
  const module=await newQuickJSWASMModuleFromVariant(variant)
  require(__dirname+'/seatbelt.node')
  send({ready:true})
  const {tools,code,query}=receive()
  if(query){
    const selected=tools.filter(t=>t.name===query)
    if(selected.length)return send({result:generateTypesFromJsonSchema({[query]:selected[0]})})
    return send({result:tools.filter(t=>(t.name+t.description).includes(query)).map(t=>[t.name,t.description])})
  }
  const provider=resolveProvider({tools:Object.fromEntries(tools.map(({name})=>
    [name,{execute:args=>{send({tool:name,args});return receive()}}]))})
  const response=await runCode({code,executor:new LocalExecutor(module),providers:[provider]})
  send(response)
}
function stop(code){for(const n of [0,1,2])fs.closeSync(n);process.exit(code)}
main().then(()=>stop(0),error=>{
  send({error:String(error).slice(0,1500)})
  stop(1)
})
