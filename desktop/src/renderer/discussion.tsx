import { useEffect, useRef, useState } from 'react'
import { explain, Feedback, useSubmit } from './common'
import { Icon } from './icons'
import { Tile } from './kit'

// 由主进程单独创建。引用由宿主核对，搜索词只会预填草稿，观测端没有发送通道。
export function Discussion() {
  const [destination,set]=useState<Awaited<ReturnType<typeof window.discussion.init>>>()
  const [references, setReferences] = useState<string[]>([])
  const [text, setText] = useState('')
  const request = useRef(crypto.randomUUID())
  const { run, busy, error, setError } = useSubmit()
  const close = () => run(() => window.discussion.close())
  useEffect(() => {
    window.discussion.init().then(target => {
      set(target)
      setReferences(target.references)
      setText(target.draft??'')
    }).catch(reason => setError(explain(reason)))
  }, [setError])
  const panel=useRef<HTMLElement>(null)
  const send = () => {
    if(!destination||busy)return
    if(!text.trim()){
      const el=panel.current
      if(el){
        el.classList.remove('shake')
        void el.offsetWidth
        el.classList.add('shake')
        el.querySelector('textarea')?.focus()
      }
      return
    }
    void run(async () => {
      await window.discussion.send({ request_id: request.current, text, references })
      await window.discussion.close()
    })
  }
  return <section id="wpop" ref={panel} onAnimationEnd={()=>panel.current?.classList.remove('shake')} className="show" role="dialog" aria-label="和核心群讨论"
    onKeyDown={e=>{if(!busy&&!e.nativeEvent.isComposing&&e.key==='Escape')close()}}>
    <div className="wh"><Tile icon="chat" solid size="sm"/>
      <div><b>和核心群讨论</b><small>工作区弹层 · 发到「{destination?.name||destination?.goal_id||'总对话'}」</small></div>
      <button className="x" aria-label="关闭" disabled={busy} onClick={close}><Icon name="x"/></button></div>
    <div className="refs">
      {references.map(id=><span className="rf" key={id} title={id}><Icon name="link" size={13}/>
        <span>{destination?.labels?.[id]??id}</span>
        <button aria-label="移除引用" disabled={busy} onClick={()=>{
          setReferences(references.filter(key=>key!==id));request.current=crypto.randomUUID()
        }}><Icon name="x" size={11}/></button></span>)}
      {!references.length&&<small>没有引用</small>}
    </div>
    <textarea id="wtx" autoFocus aria-label="讨论内容" placeholder="想让核心群看什么、做什么…" value={text} readOnly={busy||!destination}
      onChange={e=>{request.current=crypto.randomUUID();setText(e.target.value);setError('')}}
      onKeyDown={e=>{
        if(e.key==='Enter'&&(e.metaKey||e.ctrlKey)&&!e.nativeEvent.isComposing&&e.keyCode!==229){e.preventDefault();send()}
      }}/>
    <Feedback error={error}/>
    <div className="wf"><small>宿主会逐条核对引用的归属 · 监控标注不能作为引用</small><span className="sp"/>
      <button className="ghost" disabled={busy||!destination} onClick={()=>
        run(()=>window.discussion.continue({text,references}))}><Icon name="ext" size={14}/>转到工作与沟通</button>
      <button className="btn solid" style={{margin:0}} disabled={busy||!destination} onClick={send}>发送</button>
    </div>
  </section>
}
