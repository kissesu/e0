import { memo, useLayoutEffect, useRef, useState } from 'react'
import type { Decision, Media, Message } from '../api'
import { confirmed } from '../live/diff'
import { Elapsed, roleIcon } from '../live/activity'
import { Body, plainLine } from '../renderer/body'
import { memberSuffix, pending } from '../renderer/common'
import { Icon } from '../renderer/icons'
import { Tile } from '../renderer/kit'
import { canRequireWork, foldTurns, stateText, type Row, type Turn } from '../renderer/turns'
import { api, query, time, type Snapshot } from './session'

type Run=(action:()=>Promise<unknown>)=>void
type ChatActions={
  view:Snapshot;run:Run;review:(subject:string|Decision)=>Promise<void>;reply:(message:Message)=>void
}
type Picture={name:string;type:string;data:string}
export type Draft={text:string;reply?:Message;images:Picture[]}

export const Now=memo(function Now({now,roles}:Pick<Snapshot,'now'|'roles'>){
  const [open,toggle]=useState(false)
  const rows=now.slice()
    .sort((a,b)=>b.since-a.since)
  if(!rows.length)return <div className="now"><div className="idle"><b className="lb">此刻</b>没有成员在做</div></div>
  return <button className={'now'+(open?' open':'')} aria-expanded={open} onClick={()=>toggle(!open)}>
    {rows.map((a,i)=><span className="row" key={a.member_id}>
      {!i&&<b className="lb">此刻</b>}<Tile size="xs" icon={roleIcon[roles[a.member_id]??'co']}/>
      <b>{memberSuffix(a.group_id,a.member_id)}</b><span className="d">{a.action}</span><Elapsed activity={a}/>
      {!i&&rows.length>1&&<span className="mo">{open?'收起':'+'+(rows.length-1)}</span>}
    </span>)}
  </button>
})

function Image({media:m}:{media:Media}){
  const [src,set]=useState('')
  const [error,fail]=useState(false)
  useLayoutEffect(()=>{
    let disposed=false
    api<Picture>('image',{id:m.id}).then(p=>{if(!disposed)set('data:'+p.type+';base64,'+p.data)}).catch(()=>fail(true))
    return ()=>{disposed=true}
  },[m.id])
  return src?<img className="picture" src={src} loading="lazy" alt={m.name}/>:<small>{error?'图片读取失败':m.name}</small>
}

function Proposal({row,actions:a}:{row:Exclude<Row,Message>;actions:ChatActions}){
  return <div className={'dec '+(!row.state?'prop':row.state==='applied'?'done':'void')} data-proposal={row.id}>
    <div className="q">{row.reason}</div>
    {row.state?<div className={row.state==='applied'?'done-l':'void-l'}>{row.state==='applied'?confirmed(row):row.state==='rejected'?'已不采纳':'已作废'}</div>:
      <><small>{row.author==='human'?a.view.human_name:row.author} · {time(row.created_at)} · 需确认后生效</small>
      <div className="ops"><button className="op pri" onClick={()=>a.run(()=>a.review(row.id))}><Icon name="scan" size={15}/>去确认</button>
        <button className="op plain" onClick={()=>a.run(()=>api('reject',{id:row.id}))}>不采纳</button></div></>}
  </div>
}
function DecisionCard({d,m,actions:a}:{d:Decision;m:Message;actions:ChatActions}){
  const decide=(action:'review'|'reject')=>a.run(async()=>{
    const review=a.view.approval.pending.find(p=>p.decision_id===d.id)
    if(review){
      if(action==='review')await a.review(review.id)
      else await api('reject',{id:review.id})
      return
    }
    const result=await api<{pending?:boolean;id?:string}>('control',{request_id:crypto.randomUUID(),action,id:d.id,rev:d.rev})
    if(action==='review')await a.review(result.pending?result.id!:d)
  })
  const question=d.kind==='question'
  const applied=a.view.approval.history?.find(row=>row.decision_id===d.id&&row.state==='applied')
  return <div className={'dec '+(!pending(d.status)?'done':question?'':'prop')}>
    <div className="q">{d.title||d.text}</div>
    {d.title&&d.title!==d.text&&<small>{d.text}</small>}
    {d.basis&&<small>{d.basis}</small>}
    {d.changes?.map((c,i)=><div className="dif" key={i}><div><span>{c.label}</span><span>{c.before} → {c.after}</span></div></div>)}
    {!pending(d.status)?<div className="done-l">{applied?confirmed(applied):d.status} {d.answer!==d.status&&d.answer}</div>:
      <div className="ops">{question?<>{d.options?.map((o,i)=><button key={i} className={'op'+(!i?' pri':'')} onClick={()=>a.run(()=>api('send',{
        request_id:crypto.randomUUID(),goal_id:m.goal_id,reply_to:m.id,text:o}))}>{o}</button>)}
        <button className="op plain" onClick={()=>a.reply(m)}>回复…</button></>:<>
        <button className="op pri" onClick={()=>decide('review')}>去确认</button>
        <button className="op plain" onClick={()=>decide('reject')}>不采纳</button></>}</div>}
  </div>
}

function Entry({row:m,actions:a}:{row:Row;actions:ChatActions}){
  if(!('seq'in m))return <Proposal row={m} actions={a}/>
  const {view}=a
  const source=m.reply_to&&view.messages.find(row=>row.id===m.reply_to)
  const decision=view.decisions.find(d=>d.message_id===m.id)
  const role=m.member_id&&view.roles[m.member_id]
  const me=m.author==='human'
  return <article className={'m'+(me?' me':'')} data-message={m.id}>
    {!me&&<div className="mh"><span className="ri"><Icon name={role?roleIcon[role]:'hub'}/></span>
      <b>{m.member_id||(m.author==='host'?'宿主':'核心群')}</b>{time(m.created_at)}
      <button aria-label="引用回复" onClick={()=>a.reply(m)}><Icon name="quote" size={14}/></button></div>}
    {me&&source&&<div className="qt">{plainLine(source.text)}</div>}
    {decision?<DecisionCard m={m} d={decision} actions={a}/>:m.text&&<div className={me?'bub':'tx'}>{me?m.text:<Body text={m.text}/>}</div>}
    {m.media?.filter(p=>p.type.startsWith('image/')).map(p=><Image key={p.id} media={p}/>)}
    {!decision&&canRequireWork(m,view.tasks.find(t=>t.id===m.task_id))&&
      <button className="op" onClick={()=>a.run(()=>api('control',{request_id:crypto.randomUUID(),action:'require_work',id:m.id}))}>要动手处理</button>}
    {me&&<div className="rc">{m.status||'已收到'} · {time(m.created_at)}</div>}
  </article>
}

function Round({turn:t,latest,actions:a,anchor}:{turn:Turn;latest:boolean;actions:ChatActions;anchor?:string}){
  const [show,toggle]=useState<boolean>()
  const [process,steps]=useState(false)
  const targeted=!!anchor&&(t.first.id===anchor||t.visible.some(r=>r.id===anchor)||t.process.some(r=>r.id===anchor))
  const open=show??(latest||targeted)
  const status=stateText(t,true,Date.now())
  return <section data-round={t.id} data-target={targeted||undefined}>
    {(!latest||!open)&&<button className={'round'+(open?' open':'')} aria-expanded={open} onClick={()=>toggle(!open)}>
      <span className="l1"><b>{t.human?a.view.human_name:'核心群'}</b><span>{plainLine(t.first.text)||'图片'}</span></span>
      <span className="l2"><Icon name={open?'down':'right'} size={13}/>{t.replies} 条回复 · <span className={t.state==='done'?'ok':''}>{status}</span> · {time(t.first.created_at)}</span>
    </button>}
    {open&&<>
      {t.human&&<Entry row={t.human} actions={a}/>}
      {t.human&&latest&&!t.process.length&&<div className="rc">{stateText(t,false,Date.now())}</div>}
      {!!t.process.length&&<><button className={'proc'+(process?' open':'')} onClick={()=>steps(!process)} aria-expanded={process}>
        <Icon name="route" size={14}/>{t.members[0]||'核心群'} · {t.process.length} 步 <span className="cur">{status}</span><span className="chev">›</span>
      </button>{process&&<div className="steps show">{t.process.map(m=><div key={m.id} data-message={m.id}><b>{m.member_id||'核心群'}</b>
        <span>{plainLine(m.text)}</span><small>{time(m.created_at)}</small></div>)}</div>}</>}
      {t.visible.map(row=><Entry key={row.id} row={row} actions={a}/>)}
    </>}
  </section>
}

export const Conversation=memo(function Conversation({actions:a,earlier}:{actions:ChatActions;earlier:()=>Promise<void>}){
  const feed=useRef<HTMLDivElement>(null)
  const {view}=a
  const messages=new Set(view.messages.map(m=>m.id))
  const decisions=new Set(view.decisions.filter(d=>messages.has(d.message_id)).map(d=>d.id))
  const separate=(p:{decision_id?:string})=>!p.decision_id||!decisions.has(p.decision_id)
  const {turns,lead}=foldTurns({...view,approval:{
    pending:view.approval.pending.filter(separate),history:view.approval.history?.filter(separate)}})
  const last=turns.at(-1)?.id
  const anchor=query.get('goal')===view.goal_id?query.get('message')||undefined:undefined
  useLayoutEffect(()=>{
    const el=feed.current!
    const target=el.querySelector<HTMLElement>('[data-target]')??el.querySelector<HTMLElement>('section:last-child')
    if(target)el.scrollTop=target.offsetTop-14
  },[last,anchor])
  return <div className="feed" ref={feed}>
    {view.has_more&&<button className="older" onClick={()=>a.run(earlier)}>查看更早的对话</button>}
    {lead.map(row=><Entry key={row.id} row={row} actions={a}/>)}
    {turns.map(t=><Round turn={t} key={t.id} latest={t.id===last} anchor={anchor} actions={a}/>)}
    {!turns.length&&!lead.length&&<div className="empty"><Tile icon="hub" c="#2b64fa"/>和核心群说说要做的事</div>}
  </div>
},(before,after)=>{
  const a=before.actions,b=after.actions
  return a.run===b.run&&a.reply===b.reply&&a.review===b.review&&before.earlier===after.earlier&&
    a.view.human_name===b.view.human_name&&a.view.messages===b.view.messages&&a.view.tasks===b.view.tasks&&a.view.has_more===b.view.has_more&&
    a.view.decisions===b.view.decisions&&a.view.approval===b.view.approval&&a.view.roles===b.view.roles
})

function picture(f:File):Promise<Picture>{
  return new Promise((resolve,reject)=>{
    const reader=new FileReader()
    reader.onerror=()=>reject(Error('图片读取失败'))
    reader.onload=()=>resolve({name:f.name,type:f.type,data:String(reader.result).split(',')[1]})
    reader.readAsDataURL(f)
  })
}

export function Compose({draft:d,change,run,locked,send,placeholder}:{draft:Draft;change:(d:Draft)=>void;run:Run;locked:boolean;send:()=>Promise<void>;placeholder:string}){
  const input=useRef<HTMLTextAreaElement>(null),file=useRef<HTMLInputElement>(null)
  useLayoutEffect(()=>{
    const el=input.current!
    el.style.height='40px';el.style.height=Math.min(120,el.scrollHeight)+'px'
  },[d.text])
  return <div className={'compose'+(d.reply?' reply':'')}>
    <button className="clipb" aria-label="添加图片" disabled={locked} onClick={()=>file.current?.click()}><Icon name="image" size={21}/></button>
    <input type="file" multiple accept="image/*" hidden ref={file} onChange={e=>{
      const files=Array.from(e.target.files??[])
      e.target.value=''
      if(files.length)run(async()=>{
        if(files.length+d.images.length>6||files.reduce((s,f)=>s+f.size,0)+d.images.reduce((s,f)=>s+f.data.length*.75,0)>32*1024*1024)
          throw Error('每次最多 6 张图片，共 32 MB。')
        change({...d,images:d.images.concat(await Promise.all(files.map(picture)))})
      })
    }}/>
    <div className="in">
      {d.reply&&<div className="rep"><i/><span>{plainLine(d.reply.text)||'引用图片'}</span>
        <button aria-label="取消回复" onClick={()=>change({...d,reply:undefined})}><Icon name="x" size={14}/></button></div>}
      {!!d.images.length&&<div className="pictures">{d.images.map((p,i)=><button key={i} className="danger" aria-label={'移除 '+p.name}
        onClick={()=>change({...d,images:d.images.filter((_,j)=>i!==j)})}><img src={'data:'+p.type+';base64,'+p.data} alt={p.name}/><Icon name="x" size={13}/></button>)}</div>}
      <textarea rows={1} disabled={locked} placeholder={placeholder} ref={input} aria-label="消息" value={d.text} onChange={e=>change({...d,text:e.target.value})}/>
    </div>
    <button className="send" aria-label="发送" disabled={locked||(!d.text.trim()&&!d.images.length)} onClick={()=>run(send)}><Icon name="send" size={20}/></button>
  </div>
}
