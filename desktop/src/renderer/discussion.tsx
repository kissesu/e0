import { useEffect, useRef, useState } from 'react'
import { Avatar, explain, Feedback, Id, useSubmit } from './common'
import { Icon } from './icons'

// 只在主进程创建的工作区弹层中运行。观测窗口不接触草稿和发送接口。
export function Discussion() {
  const [project, setProject] = useState<string>()
  const [references, setReferences] = useState<string[]>([])
  const [text, setText] = useState('')
  const request = useRef(crypto.randomUUID())
  const { run, busy, error, setError } = useSubmit()
  const close = () => run(() => window.discussion.close())
  useEffect(() => {
    window.discussion.init().then(target => {
      setProject(target.project_id)
      setReferences(target.references)
    }).catch(reason => setError(explain(reason)))
  }, [setError])
  const ready = !!text.trim() && project != null && !busy
  const send = () => ready && run(async () => {
    await window.discussion.send({ request_id: request.current, text, references })
    await window.discussion.close()
  })
  return <section className="pop f1p" role="dialog" aria-label="与核心团队讨论"
    onKeyDown={e => { if (e.key === 'Escape') close() }}>
    <i className="pop-ar"/>
    <div className="pop-h"><Avatar/><div><b>与核心团队讨论</b>
      <small>{project == null ? '' : project ? '发到 ' + project + ' 的对话 · 核心群' : '发到总对话 · 核心群'}</small>
    </div><button className="icb" aria-label="关闭" onClick={close}><Icon name="x"/></button></div>
    {!!references.length && <div className="pop-ref"><span>引用</span>
      {references.map(id => <Id key={id}>{id}</Id>)}
      <button className="icb" aria-label="移除引用" disabled={busy} onClick={() => {
        setReferences([])
        request.current = crypto.randomUUID()
      }}><Icon name="x" size={12}/></button>
    </div>}
    <textarea className="f1-ta" autoFocus aria-label="讨论内容" value={text} readOnly={busy}
      onChange={e => { request.current = crypto.randomUUID(); setText(e.target.value); setError('') }}
      onKeyDown={e => {
        if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing && e.keyCode !== 229) {
          e.preventDefault()
          send()
        }
      }}/>
    <Feedback error={error}/>
    <div className="pop-f">
      <button className="lnk" disabled={busy || project == null} onClick={() =>
        run(() => window.discussion.continue({ text, references }))}>在工作与沟通中继续<Icon name="right" size={12}/></button>
      <button className="btn sm" disabled={busy} onClick={close}>取消</button>
      <button className="btn sm pri" disabled={!ready} onClick={send}><Icon name="send" size={13}/>发送</button>
    </div>
  </section>
}
