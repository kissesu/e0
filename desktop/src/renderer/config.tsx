import { useEffect, useState } from 'react'
import type { Config } from '../api'
import { explain, Feedback, roles, useSubmit, useWorkspace } from './common'
import { Icon } from './icons'
import { roleIcon } from './canvas'
import { Pop, Tile } from './kit'

interface Edit {
  base: Config
  text: string
  conflict?: Config
  // 只关联实际载入编辑区或本次保存产生的草稿。后续查询可能返回另一个窗口的草稿。
  draftId?: string
}

function Editor({ id, name, edits, update }: {
  id: string; name: string; edits: Map<string, Edit>; update: (next: Edit) => void
}) {
  const edit = edits.get(id)
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState('')
  const { busy, run, error, setError } = useSubmit()

  useEffect(() => {
    let live = true
    window.e0.config(id).then(current => {
      if (!live) return
      const saved = edits.get(id)
      if (saved && (saved.text !== saved.base.text || saved.conflict)) {
        if ((saved.conflict ?? saved.base).rev !== current.rev) update({ ...saved, conflict: current })
      } else {
        const conflict = current.draft != null ? current : undefined
        update({ base: current, text: current.draft ?? current.text, conflict, draftId: conflict?.draft_id })
      }
    }).catch(err => { if (live) setLoadError(explain(err)) })
      .finally(() => { if (live) setLoading(false) })
    return () => { live = false }
  }, [id])

  function save(text: string) {
    if (!edit) return
    const rev = (edit.conflict || edit.base).rev
    run(async () => {
      let next: Config
      try {
        next = await window.e0.saveConfig({ member_id: id, text, rev, draft_id: edit.draftId })
      } catch (err) {
        const current = await window.e0.config(id).catch(() => null)
        if (current && current.rev !== rev) update({ ...edit, conflict: current })
        throw err
      }
      if (next.conflict || next.error) {
        if (next.conflict) update({ ...edit, conflict: next, draftId: next.draft_id })
        else setError(next.error ?? '')
        return
      }
      update({ base: next, text: next.text })
    })
  }
  const current = edit?.conflict ?? edit?.base
  const changed = edit?.text !== current?.text || !!edit?.draftId
  if(!current||!edit)return <div className="hint" role="status">{loadError||'正在读取核心群配置'}</div>
  const sections=parts(edit.text)
  const previous=parts(current.text)
  const change=(text:string)=>{setError('');update({...edit,text})}
  const discard=()=>{
    setError('')
    if(edit.draftId)save(current.text)
    else update({base:current,text:current.text})
  }
  const changes=(a:string,b:string)=>{
    const own=a.split('\n'),other=b.split('\n')
    let top=0,end=0
    while(top<own.length&&own[top]===other[top])top++
    while(end<Math.min(own.length,other.length)-top&&own.at(-end-1)===other.at(-end-1))end++
    return own.slice(top,own.length-end).join('\n').trim()||'无新增内容'
  }
  const path='groups/core/'+(id?'members/'+id+'/AGENT.md':'GROUP.md')
  const rev=current.rev.slice(0,8)
  const locked=busy||loading
  return <>
    <div className="cfgrev"><b>{name}</b><span className="mono">{path}</span><span className="sp"/>
      {rev&&<span className="chip" title={current.rev}>修订 {rev}</span>}</div>
    {edit.conflict&&<div className="conf" role="alert"><Icon name="warn"/>
      <div style={{flex:1,minWidth:0}}><b>这份文件在别处改过（{rev}）</b>
        <div>草稿和两边的内容都保留着，选一份为基础再保存。</div>
        <div className="cmp">
          <div><h5>当前文件 · {rev}</h5><pre>{changes(current.text,edit.text)}</pre><details><summary>完整原文</summary><pre>{current.text}</pre></details></div>
          <div><h5>这里的草稿 · 基于 {(current.base_rev||edit.base.rev).slice(0,8)}</h5><pre>{changes(edit.text,current.text)}</pre><details><summary>完整草稿</summary><pre>{edit.text}</pre></details></div></div>
        {edit.base.rev!==current.rev&&<details><summary>编辑前的内容</summary><pre>{edit.base.text}</pre></details>}
        <div className="acts"><button className="btn" disabled={locked} onClick={()=>update({
          base:current,text:current.text,draftId:edit.draftId})}>以 {rev} 为基础继续编辑</button>
          <button className="btn pri" disabled={locked} onClick={()=>save(edit.text)}>把草稿存为新修订</button></div>
      </div>
    </div>}
    {sections?<div className="cdoc">{sections.map(({title,value,start,end},i)=>
      <div className={'secc'+(i===1?' ro':'')+(previous?.[i]?.value!==value?' chg':'')} key={title}>
        <h4><Tile icon={icons[i]} size="xs"/>{title}{i===1&&<small>从群定义生成 · 只是说明，不授予权限</small>}</h4>
        <textarea spellCheck={false} aria-label={title} readOnly={locked||i===1} value={value}
          onChange={e=>change(edit.text.slice(0,start)+e.target.value+edit.text.slice(end))}/></div>)}</div>:
      <div className="secc"><h4>配置原文</h4><textarea spellCheck={false} aria-label="配置内容"
        readOnly={locked} value={edit.text} onChange={e=>change(e.target.value)}/></div>}
    <Feedback error={loadError||error||(edit.conflict?'':current.error)}/>
    <div className="cbar">{changed&&<i className="dirty" aria-hidden="true"/>}<span>{changed?'有未保存的修改':'没有修改'}</span>
      <span className="sp"/><span>保存后从下一项工作开始生效</span>
      <button className="ghost vis" disabled={locked} onClick={()=>change(current.default_text)}>恢复默认</button>
      <button className="ghost danger" disabled={locked||!changed} onClick={discard}>放弃修改</button>
      <button className="btn pri" disabled={locked||!changed||!edit.text.trim()||!!edit.conflict} onClick={()=>save(edit.text)}>保存</button></div>
  </>
}
const icons=['user','hex','target','doc'] as const

// 只替换选中的段落，保留原始标题、空行和换行约定。格式受损时仍可用全文修复。
export function parts(text:string) {
  const sections=Array.from(text.matchAll(/^[ \t]*## (角色|能力|职责|规范)[ \t]*\r?$/gm))
  if(sections.map(m=>m[1]).join()!=='角色,能力,职责,规范')return
  return sections.map((m,i)=>{
    const offset=m.index+m[0].length
    const body=text.slice(offset,sections[i+1]?.index)
    const skip=body.match(/^\n(?:[ \t]*\r?\n)?/)?.[0].length??0
    const value=body.slice(skip).replace(/(?:\r?\n)+$/,'')
    const start=offset+skip
    return {title:m[1],start,end:start+value.length,value}
  })
}

export function ConfigPanel({start='',close}:{start?:string;close:()=>void}) {
  const {view,profile}=useWorkspace()
  const [id,select]=useState(start)
  const [edits,setEdits]=useState(new Map<string,Edit>())
  const [error,setError]=useState('')
  const files=[{id:'',name:'核心群',icon:'hub' as const},...view.members.map(m=>({
    id:m.id,name:roles[m.role]+' '+m.id,icon:roleIcon[m.role]}))]
  const member=view.members.find(m=>m.id===id)
  const name=member?(member.target?roles[view.members.find(m=>m.id===member.target)?.role??'co']+'的':'')+
    roles[member.role]+' · '+id:'核心群'
  const [confirm,ask]=useState(false)
  const dismiss=()=>[...edits.values()].some(e=>e.text!==e.base.text&&e.text!==e.conflict?.draft)?ask(true):close()
  return <Pop id="panel" title="规范与配置" close={dismiss} cls="settings">
    <div className="pnh"><Tile icon="doc"/><div><h2>规范与配置</h2>
      <p>核心群由{profile.name}设立，配置由{profile.name}在这里或本地编辑器里修改。保存后在下一项工作生效，进行中的工作沿用快照。</p></div>
      <button className="btn" style={{margin:'0 0 0 auto'}} onClick={()=>{setError('');window.e0.openConfig(id).catch(err=>setError(explain(err)))}}>
        <Icon name="ext" size={14}/>在本地编辑器打开</button>
      <button className="x" onClick={dismiss} aria-label="关闭"><Icon name="x"/></button></div>
    <div className="pnb">
      {confirm&&<div className="conf" role="alert">还有未保存的修改。
        <button className="lk" onClick={()=>ask(false)}>继续编辑</button>
        <button className="lk danger" onClick={close}>放弃并关闭</button></div>}
      <Feedback error={error}/>
      <div className="cfl">{files.map(f=><button key={f.id} className={id===f.id?'on':''}
        onClick={()=>{select(f.id);setError('');ask(false)}}><Tile icon={f.icon} size="sm"/>{f.name}
        <small className="mono">{f.id?'AGENT.md':'GROUP.md'}</small></button>)}</div>
      <Editor key={id} id={id} name={name} edits={edits} update={edit=>setEdits(latest=>new Map(latest).set(id,edit))}/>
    </div>
  </Pop>
}
