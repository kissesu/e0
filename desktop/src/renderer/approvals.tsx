import { useRef, useState } from 'react'
import type { Approval, ApprovalStatus } from '../api'
import { Dialog, Feedback, useSubmit, useWorkspace } from './common'

const kinds: Record<string,string> = {
  grant:'放宽授权', core_config:'核心群配置', monitor:'监控记录与可见性',
  evaluation:'评测用例与判据', kernel:'宿主内核', source:'指定 e0 源代码目录',
}
const original=(value:unknown)=>typeof value==='string'?value:JSON.stringify(value,null,2)

export function Approvals({state,close}:{state:ApprovalStatus;close:()=>void}) {
  const { refresh }=useWorkspace()
  const {busy,error,run,setError}=useSubmit()
  const [review,show]=useState<Approval>()
  const [issued,issue]=useState('')
  const [mode,select]=useState<'rotate'|'recover'>()
  const recovery=useRef<HTMLInputElement>(null)
  const enrolled=!!state.key.public_key
  const submit=(action:'enroll'|'rotate'|'recover')=>run(async()=>{
    const input=recovery.current
    const code=input?.value.trim().toUpperCase()
    if(input) input.value=''
    if(action==='recover'&&!code) throw new Error('请输入恢复码。')
    const result=await window.e0.confirm({action,recovery_code:code})
    if(result.rejected) {
      const at=result.retry_at??0
      setError(at>Date.now()?'尝试次数过多，请在 '+new Date(at).toLocaleTimeString()+' 后重试。':'恢复码或新密钥验证未通过。')
    } else {
      issue(result.recovery_code??'')
      select(undefined)
      show(undefined)
    }
    await refresh()
  })
  const leave=()=>{if(!busy&&!issued) close()}
  const source=state.policies.source
  return <Dialog title="本机确认" icon="key" onClose={leave}
    hint={issued?'新恢复码仅在此处显示一次。':enrolled?'已登记第 '+state.key.generation+' 把密钥。':'登记后才能批准受保护的改动。'}
    footer={issued?<button className="btn pri" onClick={()=>issue('')}>我已保存恢复码</button>:<>
      <button className="btn" disabled={busy} onClick={leave}>关闭</button>
      {(review||mode)&&<button className="btn" disabled={busy} onClick={()=>{show(undefined);select(undefined);setError('')}}>返回</button>}
      {review&&<>
        <button className="btn" disabled={busy} onClick={()=>run(async()=>{
          await window.e0.reject(review.id);show(undefined);await refresh()
        })}>拒绝提议</button>
        <button className="btn pri" disabled={busy||!enrolled} onClick={()=>run(async()=>{
          await window.e0.confirm({action:'approve',id:review.id,digest:review.digest})
          show(undefined);await refresh()
        })}>确认并签名</button>
      </>}
    </>}>
    {issued?<section>
      <p>请自行保存到安全的地方。不要发给团队。设备密钥丢失时，只有这组码可以恢复确认权限。</p>
      <pre style={{whiteSpace:'pre-wrap',overflowWrap:'anywhere',userSelect:'text',marginBlock:16}}>{issued}</pre>
    </section>:review?<section>
      <h3>{kinds[review.kind]} · {review.author}</h3>
      <p>{review.reason}</p>
      <p>{review.id} {review.change.path??review.change.goal_id}</p>
      <div style={{overflowWrap:'anywhere',fontSize:12}}>SHA-256 {review.digest}</div>
      {Object.entries(review.change).map(([name,value])=><div key={name} style={{marginBlock:12}}>
        <b>{({before:'当前内容',after:'拟改为',diff:'差异原文',decision:'关联决定',input:'执行内容'} as Record<string,string>)[name]??name}</b>
        <pre style={{whiteSpace:'pre-wrap',overflowWrap:'anywhere',userSelect:'text'}}>{original(value)}</pre>
      </div>)}
    </section>:mode==='recover'?<>
      <p>仅在旧密钥已失效时使用。恢复成功后，旧恢复码及所有待确认提议都会作废，请保存新恢复码。</p>
      <label className="field">恢复码<input className="input" type="password" ref={recovery} autoComplete="off" spellCheck={false} maxLength={128}/></label>
      <button className="btn pri" disabled={busy} onClick={()=>submit('recover')}>验证恢复码并登记新密钥</button>
    </>:mode==='rotate'?<>
      <p>使用当前密钥签名后登记新密钥，原恢复码保留。</p>
      <button className="btn pri" disabled={busy} onClick={()=>submit('rotate')}>用旧密钥签名换钥</button>
    </>:<>
      <section>
        <p>使用 Touch ID 确认。指纹不可用时，请在 macOS 系统窗口输入登录密码。</p>
        {!enrolled?<button className="btn pri" disabled={busy} onClick={()=>submit('enroll')}>登记本机密钥</button>:<div className="grant-line">
          <button className="btn" disabled={busy} onClick={()=>select('rotate')}>正常换钥</button>
          <button className="btn" disabled={busy} onClick={()=>select('recover')}>用恢复码恢复</button>
        </div>}
      </section>
      <section style={{marginBlock:16}}>
        <h3>待确认的改动</h3>
        {!state.pending.length&&<p>暂无待确认提议。</p>}
        {state.pending.map(row=><div key={row.id} className="grant-line">
          <span><b>{kinds[row.kind]??row.kind}</b><br/>{row.reason}</span>
          <button className="btn sm" disabled={busy} onClick={()=>run(async()=>show(await window.e0.approval(row.id)))}>查看差异</button>
        </div>)}
      </section>
      <section>
        <h3>e0 自身</h3>
        <p>{source.value.directory||'未指定源代码目录。当前只收集问题和立项。'}</p>
        <button className="btn" disabled={busy} onClick={()=>run(async()=>{
          const directory=await window.e0.chooseDirectory()
          if(directory) {
            await window.e0.propose({kind:'source',rev:source.rev,reason:'允许 e0 在指定源码的工作副本中改进自身',value:{directory}})
            await refresh()
          }
        })}>指定源代码目录</button>
        {source.value.directory&&<button className="btn" disabled={busy} onClick={()=>run(async()=>{
          await window.e0.propose({kind:'source',rev:source.rev,reason:'停止写入源码工作副本',value:{directory:''}})
          await refresh()
        })}>撤销目录授权</button>}
      </section>
    </>}
    {busy&&<p role="status">正在核对，请留意系统验证窗口。</p>}
    <Feedback error={error}/>
  </Dialog>
}
