import { useCallback, useEffect, useRef, useState } from 'react'
import type { Approval, ApprovalStatus, Goal, LiveGroup, MemberActivity, Message, Role, View } from '../api'

export type PhoneGoal=Pick<Goal,'id'|'name'|'status'|'rev'|'progress'>
export type Snapshot=Pick<View,'human_name'|'model_warning'|'goal_id'|'cursor'|'messages'|'has_more'|'tasks'|'decisions'> & {
  details:boolean
  goals:PhoneGoal[]
  cards:LiveGroup[];now:MemberActivity[];roles:Record<string,Role>
  marks:Record<string,number>
  approval:Pick<ApprovalStatus,'pending'|'history'>
}
export type Review=Pick<Approval,'id'|'digest'|'change'|'reason'|'author'|'kind'>&{credential_id:string;challenge:string}
type Signal=Partial<Snapshot>&{changed:string[];known?:Record<string,string>;more_new?:boolean;unavailable?:'sleep'|'stopped'|'revoked'}
type History=Pick<Snapshot,'messages'|'has_more'>
export const time=(ts:number)=>new Date(ts).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',hour12:false})
export const query=new URLSearchParams(location.search)
const headers={'Content-Type':'application/json','X-e0-CSRF':document.querySelector<HTMLMetaElement>('meta[name=csrf]')!.content}

export async function api<T>(op:string,body:object={},signal?:AbortSignal):Promise<T>{
  const abort=new AbortController()
  const cancel=()=>abort.abort()
  let timer=setTimeout(cancel,op==='send'?60000:op==='changes'?55000:14000)
  signal?.addEventListener('abort',cancel)
  try{
    const res=await fetch('/api/'+op,{method:'POST',headers,body:JSON.stringify(body),signal:abort.signal,redirect:'error'})
    if(res.status===401){location.reload();throw Error('登录已过期')}
    if(res.status===409)throw Error(op==='confirm'?'未通过验证，或提议已处理。请重新核对。':
      op==='send'?'未发送，请检查原消息和图片。':'操作未完成，请刷新后核对最新状态。')
    if(!res.ok)throw Error('e0 没在运行或已停止响应')
    if(op!=='changes'||!res.body)return await res.json()
    const reader=res.body.getReader()
    const decode=new TextDecoder()
    let json=''
    for(;;){
      const {value,done}=await reader.read()
      if(done)return JSON.parse(json+decode.decode())
      clearTimeout(timer)
      timer=setTimeout(cancel,55000)
      const fragment=decode.decode(value,{stream:true})
      if(json||fragment.trim())json+=fragment
    }
  }finally{clearTimeout(timer);signal?.removeEventListener('abort',cancel)}
}

function combine(rows:Message[],latest:Message[]){
  const map=new Map(rows.map(r=>[r.id,r]))
  for(const m of latest)map.set(m.id,m)
  return [...map.values()].sort((a,b)=>a.seq-b.seq)
}

export function useSession(goal:string,live:boolean,filter:string,details:boolean){
  const [view,set]=useState<Snapshot>()
  const [offline,disconnect]=useState('')
  const updated=useRef(Date.now())
  const current=useRef<Snapshot|undefined>(undefined)
  const history=useRef(new Map<string,History>())
  const hashes=useRef<Record<string,string>>({})
  const earlierRef=useRef<()=>Promise<void>>(async()=>{})
  const earlier=useCallback(()=>earlierRef.current(),[])
  // 只有第一屏读快照。游标与各类摘要在收到完整响应后一起前进，掉线时从上次成功处补齐。
  useEffect(()=>{
    let retry:number,abort:AbortController
    let reason=''
    const lost=(message:string)=>disconnect(message+' · 停在 '+time(updated.current))
    const healthy=()=>{updated.current=Date.now();reason='';disconnect('')}
    const readOlder=async(before:number,signal:AbortSignal)=>{
      const page=await api<History>('view',{goal_id:goal,before},signal)
      const old=history.current.get(goal)
      if(signal.aborted||!old||!current.current)return
      const rows={messages:combine(page.messages,old.messages),has_more:page.has_more}
      history.current.set(goal,rows)
      current.current={...current.current,...rows}
      set(current.current)
    }
    async function listen(signal:AbortSignal){
      let refresh=true
      try{
        while(!signal.aborted){
          const prior=current.current
          const old=history.current.get(goal)
          const after=old?(old.messages.at(-1)?.seq??0):undefined
          const batch:Signal=await api<Signal>(prior?'changes':'view',{goal_id:goal,live,filter,details,
            cursor:prior?.cursor,known:hashes.current,after,refresh},signal)
          if(signal.aborted)return
          if(batch.unavailable==='revoked'){location.reload();return}
          if(batch.unavailable){
            reason=batch.unavailable==='sleep'?'Mac 睡着了':'e0 没在运行'
            lost(reason)
            break
          }
          const {changed,known,more_new,messages,has_more,...parts}=batch
          if(!live&&messages){
            history.current.set(goal,{messages:old?old.messages.concat(messages):messages,has_more:old?.has_more??!!has_more})
          }
          const rows=history.current.get(goal)??{messages:[],has_more:false}
          Object.assign(hashes.current,known)
          const base=prior??{cards:[],now:[],roles:{},tasks:[]}
          const next={...base,...parts,...rows,goal_id:goal,details} as Snapshot
          current.current=next
          if(refresh||changed.length)set(next)
          healthy()
          refresh=!!more_new
          if(refresh)continue
          const anchor=query.get('message')
          let page=rows
          while(!live&&anchor&&goal===(query.get('goal')||'')&&page.has_more&&page.messages.length&&!page.messages.some(m=>m.id===anchor)){
            await readOlder(page.messages[0].seq,signal)
            if(signal.aborted)return
            page=history.current.get(goal)!
          }
        }
      }catch(e){
        if(signal.aborted)return
        if(!(e instanceof TypeError||e instanceof DOMException))reason='e0 没在运行或未响应'
        lost(!navigator.onLine?'手机没联网':reason||'Mac 可能没联网或睡着了')
      }
      if(!signal.aborted)retry=window.setTimeout(reload,1800)
    }
    function reload(){
      clearTimeout(retry)
      abort?.abort()
      abort=new AbortController()
      void listen(abort.signal)
    }
    earlierRef.current=async()=>{
      const before=history.current.get(goal)?.messages[0]?.seq
      if(!before)return
      abort.abort()
      abort=new AbortController()
      const {signal}=abort
      try{await readOlder(before,signal)}
      finally{if(!signal.aborted)reload()}
    }
    const offline=()=>{abort.abort();clearTimeout(retry);lost('手机没联网')}
    const visible=()=>{if(!document.hidden)reload();else abort.abort()}
    window.addEventListener('online',reload)
    window.addEventListener('offline',offline)
    document.addEventListener('visibilitychange',visible)
    reload()
    return ()=>{
      clearTimeout(retry);abort.abort()
      window.removeEventListener('online',reload)
      window.removeEventListener('offline',offline)
      document.removeEventListener('visibilitychange',visible)
    }
  },[goal,live,filter,details])
  return {view,offline,earlier}
}

const bytes=(text:string)=>Uint8Array.from(atob(text.replaceAll('-','+').replaceAll('_','/')),c=>c.charCodeAt(0))
const encode=(data:ArrayBuffer)=>btoa(String.fromCharCode(...new Uint8Array(data))).replaceAll('+','-').replaceAll('/','_').replace(/=+$/,'')
export async function confirmChange(review:Review){
  const credential=await navigator.credentials.get({publicKey:{
    challenge:bytes(review.challenge),rpId:location.hostname,userVerification:'required',
    allowCredentials:[{id:bytes(review.credential_id),type:'public-key'}],timeout:90000,
  }}) as PublicKeyCredential
  const r=credential.response as AuthenticatorAssertionResponse
  return api('confirm',{id:review.id,digest:review.digest,credential:{
    id:credential.id,rawId:encode(credential.rawId),type:credential.type,
    response:{authenticatorData:encode(r.authenticatorData),clientDataJSON:encode(r.clientDataJSON),
      signature:encode(r.signature),userHandle:r.userHandle?encode(r.userHandle):null},
  }})
}

export function notificationPermission(){
  return 'serviceWorker'in navigator&&'Notification'in window&&'PushManager'in window
    ?Notification.permission:'unsupported'
}

export async function subscribe(){
  const current=notificationPermission()
  const permission=current==='default'?await Notification.requestPermission():current
  if(permission!=='granted')return false
  const {vapid}=await api<{vapid:string}>('phone')
  await navigator.serviceWorker.register(document.querySelector<HTMLMetaElement>('meta[name=worker]')!.content)
  const registration=await navigator.serviceWorker.ready
  const sub=await registration.pushManager.subscribe({userVisibleOnly:true,applicationServerKey:bytes(vapid)})
  await api('subscribe',sub.toJSON())
  return true
}
