import { useEffect, useRef, useState } from 'react'
import type { Media } from '../api'
import { Feedback, useSubmit, useWorkspace } from './common'
import { Icon } from './icons'
import { Sheet, SheetBrand } from './kit'
import { accept, Files, stage } from './media'

export function Establish({close}:{close:()=>void}) {
  const {pick,chat,refresh,report}=useWorkspace()
  const {busy,run,error}=useSubmit()
  const [text,write]=useState('')
  const [name,title]=useState('')
  const input=useRef<HTMLInputElement>(null)
  const [files,show]=useState<Media[]>([])
  const pending=useRef<Media[]>([])
  const request=useRef<string>('')
  const changed=()=>{request.current=''}
  const remember=(next:Media[])=>{pending.current=next;show(next);changed()}
  useEffect(()=>()=>{
    // 已经提交的原件归属第一条消息，只有留在这里的暂存件需要回收。
    for(const file of pending.current)void window.e0.discard(file.id).catch(report)
  },[report])
  const attach=(selected:FileList|null)=>{
    if(!selected?.length||busy)return
    const items=Array.from(selected)
    void run(async()=>{
      for(const file of items){
        const added=await stage(file,pending.current)
        remember([...pending.current,added])
      }
    })
  }
  const remove=(id:string)=>run(async()=>{
    await window.e0.discard(id)
    remember(pending.current.filter(f=>f.id!==id))
  })
  const submit=()=>run(async()=>{
    request.current||=crypto.randomUUID()
    const {goal_id,message_id}=await window.e0.send({request_id:request.current,goal_id:'',intent:'work',
      new_goal:{name:name.trim()},text,media:files.map(f=>f.id)})
    if(!goal_id)throw new Error('没有收到目标回执，请重试')
    pending.current=[]
    pick('goal',goal_id)
    chat({goal_id,message_id})
    await refresh().catch(report)
  })
  return <Sheet title="新目标" size="mid" close={close} lock={busy}>
    <SheetBrand extra="工作区"/><h1>新目标</h1>
    <div className="establish" onDragOver={e=>e.preventDefault()} onDrop={e=>{e.preventDefault();attach(e.dataTransfer.files)}}>
      <label>想做成什么
        <textarea className="inp" data-focus required aria-label="想做成什么" rows={5} disabled={busy} value={text}
          onChange={e=>{write(e.target.value);changed()}} onPaste={e=>{
            if(e.clipboardData.files.length){e.preventDefault();attach(e.clipboardData.files)}
          }}/>
      </label>
      {files.length>0&&<div className="goal-files"><Files files={files} remove={remove} busy={busy}/></div>}
      <div className="acts">
        <input ref={input} type="file" hidden multiple accept={accept} aria-label="选择附件"
          onChange={e=>{attach(e.target.files);e.target.value=''}}/>
        <button className="btn" disabled={busy||files.length===6} onClick={()=>input.current?.click()}><Icon name="clip" size={15}/>添加附件</button>
        <span className="hint">最多 6 件，合计 32 MiB 以内</span>
      </div>
      <label>名称 <small>选填</small>
        <input className="inp" aria-label="名称" placeholder="留空由核心群拟定" disabled={busy} value={name}
          onChange={e=>{title(e.target.value);changed()}}/>
      </label>
    </div>
    <Feedback error={error}/>
    <div className="sact"><button className="secondary" disabled={busy} onClick={close}>取消</button>
      <button className="primary" disabled={busy||!text.trim()} onClick={submit}>建立目标</button></div>
  </Sheet>
}
