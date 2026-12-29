// 安全隔区引用只由同包的签名程序读写。恢复码不交给辅助程序，也不经过事件广播。
import { spawn } from 'node:child_process'
import { join } from 'node:path'
import { app } from 'electron'
import type { Service } from './client'
import type { Approval, ApprovalStatus, KeyResult } from './api'

type Action = 'enroll' | 'recover' | 'rotate'
type Challenge = {id:string; payload:string; signer:string; rejected?:boolean; retry_at?:number}
type Output = {publicKey:string; signature:string; available?:string; biometry?:string}

function invoke(service:Service, request:Record<string,string>, signal?:AbortSignal):Promise<Output> {
  signal?.throwIfAborted()
  // 放在独立的包里，系统验证窗口才会显示 e0 的名称、图标和中文。
  const program = join(app.isPackaged ? join(process.resourcesPath,'runtime') : __dirname,'e0-presence.app/Contents/MacOS/e0-presence')
  return new Promise((resolve,reject)=>{
    const child=spawn(program,[],{stdio:['pipe','pipe','pipe'],env:{PATH:'/usr/bin:/bin'}})
    const cancel=()=>{ child.kill() }
    signal?.addEventListener('abort',cancel,{once:true})
    let reply=''
    child.stdout.setEncoding('utf8').on('data',chunk=>{reply+=chunk})
    child.stderr.resume()
    child.stdin.on('error',()=>reject(new Error('本机签名程序没有接收请求。')))
    child.on('error',()=>reject(new Error('无法启动本机签名程序，请检查应用安装。')))
    child.on('close',code=>{
      signal?.removeEventListener('abort',cancel)
      if(signal?.aborted||code!==0) return reject(new Error('未完成系统验证。可重试，密钥失效时请使用恢复码。'))
      try { resolve(JSON.parse(reply)) }
      catch { reject(new Error('未取得本机签名回执。')) }
    })
    child.stdin.end(JSON.stringify({...request,directory:join(service.directory,'approval-keys')}))
  })
}

export async function device(service:Service,key:string) {
  const value=await invoke(service,key?{operation:'available',publicKey:key}:{operation:'check'}).catch(()=>undefined)
  return {verification:value?.biometry,keyAvailable:key ? value?.available==='yes' : undefined}
}

export async function presence(service:Service, p:Record<string,unknown>, signal:AbortSignal) {
  if(p.action==='phone'){
    const {id,public_key,payload}=await service.request<{id:string;public_key:string;payload:string}>('phone.challenge',{enable_only:p.enable_only===true})
    try{
      const {signature}=await invoke(service,{operation:'sign',action:'phone',publicKey:public_key,payload,proposal:p.enable_only?'enable':'add'},signal)
      signal.throwIfAborted()
      return await service.request('phone.confirm',{id,signature})
    }catch(e){
      await service.request('phone.cancel',{})
      throw e
    }
  }
  if(p.action==='approve') {
    if(typeof p.id!=='string'||typeof p.digest!=='string') throw new Error('缺少已展示的提议。')
    const entry=await service.request<Approval>('approval.detail',{id:p.id})
    if(entry.id!==p.id || entry.digest!==p.digest || !entry.public_key) throw new Error('密钥或内容有变，请重新核对。')
    const {signature}=await invoke(service,{operation:'sign',action:'approve',proposal:entry.id,publicKey:entry.public_key,payload:entry.payload},signal)
    signal.throwIfAborted()
    return await service.request('approval.confirm',{id:p.id,digest:p.digest,signature})
  }
  const action=p.action as Action
  if (!['enroll','rotate','recover'].includes(action)) throw new Error('不支持的操作。')
  const {key}=await service.request<ApprovalStatus>('approval.status')
  if ((action==='enroll') !== !key.public_key) throw new Error('登记状态已改变，请重新核对。')
  signal.throwIfAborted()
  const {publicKey}=await invoke(service,{operation:'generate'})
  let retain=false
  try {
    signal.throwIfAborted()
    const start=await service.request<Challenge>('approval.key_start',{action,public_key:publicKey})
    if(start.rejected) return start
    if(start.signer!==(action==='rotate'?key.public_key:publicKey)) throw new Error('目标密钥已改变，请重试。')
    const {signature}=await invoke(service,{operation:'sign',publicKey:start.signer,payload:start.payload,action},signal)
    signal.throwIfAborted()
    // 送达后若连接丢失，不能误删可能已经登记成功的新密钥。
    retain=true
    const result=await service.request<KeyResult>('approval.key_finish',{
      id:start.id,signature,...(action==='recover'?{recovery_code:p.recovery_code}:{})
    })
    retain=!result.rejected
    if(retain && key.public_key) await invoke(service,{operation:'retire',publicKey:key.public_key}).catch(()=>undefined)
    return result
  } finally {
    if(!retain) await invoke(service,{operation:'retire',publicKey}).catch(()=>undefined)
  }
}
