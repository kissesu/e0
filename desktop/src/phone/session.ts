import { useEffect, useRef, useState } from 'react'
import type { Approval, ApprovalStatus, Goal, LiveGroup, MemberActivity, Message, View } from '../api'

export type PhoneGoal=Pick<Goal,'id'|'name'|'status'|'rev'|'progress'>
export type Snapshot=Pick<View,'goal_id'|'cursor'|'messages'|'has_more'|'tasks'|'decisions'> & {
  goals:PhoneGoal[]
  collaboration:{cards:LiveGroup[];now:MemberActivity[]}
  approval:Pick<ApprovalStatus,'pending'|'history'>
}
export type Review=Pick<Approval,'id'|'digest'|'change'|'reason'|'author'|'kind'>&{credential_id:string;challenge:string}
type Signal={changed:boolean;unavailable?:'sleep'|'stopped'}
export const time=(ts:number)=>new Date(ts).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',hour12:false})
export const query=new URLSearchParams(location.search)
const headers={'Content-Type':'application/json','X-e0-CSRF':document.querySelector<HTMLMetaElement>('meta[name=csrf]')!.content}

export async function api<T>(op:string,body:object={},signal?:AbortSignal):Promise<T>{
  const abort=new AbortController()
  const cancel=()=>abort.abort()
  const timer=setTimeout(cancel,op==='send'?60000:op==='changes'?18000:14000)
  signal?.addEventListener('abort',cancel)
  try{
    const res=await fetch('/api/'+op,{method:'POST',headers,body:JSON.stringify(body),signal:abort.signal,redirect:'error'})
    if(res.status===401){location.reload();throw Error('登录已过期')}
    if(res.status===409)throw Error(op==='confirm'?'未通过验证，或提议已处理。请重新核对。':
      op==='send'?'未发送，请检查原消息和图片。':'操作未完成，请刷新后核对最新状态。')
    if(!res.ok)throw Error('e0 没在运行或已停止响应')
    return await res.json()
  }finally{clearTimeout(timer);signal?.removeEventListener('abort',cancel)}
}

function combine(rows:Message[],latest:Message[]){
  const map=new Map(rows.map(r=>[r.id,r]))
  for(const m of latest)map.set(m.id,m)
  return [...map.values()].sort((a,b)=>a.seq-b.seq)
}

export function useSession(goal:string){
  const [view,set]=useState<Snapshot>()
  const [offline,disconnect]=useState('')
  const updated=useRef(Date.now())
  const current=useRef<Snapshot|undefined>(undefined)
  // 先读完快照和断线缺口，再按该快照的游标等待下一次变更。连续回执不会取消正在补读的页面。
  useEffect(()=>{
    let retry:number,abort:AbortController
    let reason=''
    const lost=(message:string)=>disconnect(message+' · 停在 '+time(updated.current))
    const healthy=()=>{updated.current=Date.now();reason='';disconnect('')}
    async function sync(signal:AbortSignal){
      const read=(p:object)=>api<Snapshot>('view',{goal_id:goal,...p},signal)
      const newest=await read({})
      if(signal.aborted)return
      const last=current.current?.goal_id===goal?current.current:undefined
      const anchor=query.get('message')
      let rows=newest.messages,more=newest.has_more
      const prior=last?.messages.at(-1)?.seq
      while(more&&rows.length&&(prior!=null?(rows[0].previous_seq??0)>prior:
        anchor&&goal===(query.get('goal')||'')&&!rows.some(m=>m.id===anchor))){
        const page=await read({before:rows[0].seq})
        if(signal.aborted)return
        more=page.has_more
        if(!page.messages.length)break
        rows=combine(page.messages,rows)
      }
      const old=current.current?.goal_id===goal?current.current:undefined
      if(old?.messages.length&&rows[0]?.seq>=old.messages[0].seq)more=old.has_more
      current.current={...newest,messages:combine(old?.messages??[],rows),has_more:more}
      set(current.current)
      healthy()
    }
    async function listen(signal:AbortSignal){
      try{
        await sync(signal)
        while(!signal.aborted){
          const batch=await api<Signal>('changes',{cursor:current.current!.cursor},signal)
          if(signal.aborted)return
          if(batch.unavailable){
            reason=batch.unavailable==='sleep'?'Mac 睡着了':'e0 没在运行'
            lost(reason)
            break
          }
          if(batch.changed)await sync(signal)
          else healthy()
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
    const offline=()=>{abort.abort();clearTimeout(retry);lost('手机没联网')}
    const visible=()=>{if(!document.hidden)reload()}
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
  },[goal])
  async function earlier(){
    const page=await api<Snapshot>('view',{goal_id:goal,before:view?.messages[0].seq})
    const old=current.current
    if(!old||old.goal_id!==goal)return
    current.current={...old,messages:combine(page.messages,old.messages),has_more:page.has_more}
    set(current.current)
  }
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
  await navigator.serviceWorker.register('/sw.js')
  const registration=await navigator.serviceWorker.ready
  const sub=await registration.pushManager.subscribe({userVisibleOnly:true,applicationServerKey:bytes(vapid)})
  await api('subscribe',sub.toJSON())
  return true
}
