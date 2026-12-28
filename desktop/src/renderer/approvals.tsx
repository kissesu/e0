import { useEffect, useRef, useState, type ReactNode } from 'react'
import type { Approval, KeyResult } from '../api'
import { explain, Feedback, memberName, useSubmit, useWorkspace, when } from './common'
import { Icon } from './icons'
import { color, List, Row, Section, Sheet, SheetBrand, Tile } from './kit'

export const kinds: Record<string,string> = {
  grant:'放宽授权', core_config:'核心群修改自己的配置', kernel:'修改 e0 内核', source:'指定 e0 源代码目录',
}
const original=(value:unknown)=>typeof value==='string'?value:JSON.stringify(value,null,2)??'未登记'
type GrantValue={network?:boolean;overage?:boolean;roots?:string[]}
// 授权改动先用一句话讲清变了什么，原文差异放进折叠区。
function grantSummary(before:unknown,after:unknown,scope:string):{changed:string[];kept:string[]}|undefined{
  if(!after||typeof after!=='object'||Array.isArray(after))return
  const a=after as GrantValue,b=(before&&typeof before==='object'?before:{}) as GrantValue
  if(!('network' in a||'overage' in a||'roots' in a))return
  const changed:string[]=[],kept:string[]=[]
  const flag=(key:'network'|'overage',on:string,off:string,name:string)=>
    a[key]===b[key]?kept.push(name):changed.push(a[key]?on:off)
  flag('network','允许'+scope+'访问网络','不再允许'+scope+'访问网络','访问网络')
  flag('overage','允许'+scope+'在订阅额度用完后付费继续','不再允许'+scope+'付费超额','付费超额')
  const old=new Set(b.roots??[]),next=new Set(a.roots??[])
  const added=[...next].filter(r=>!old.has(r)),removed=[...old].filter(r=>!next.has(r))
  if(added.length)changed.push('允许'+scope+'写入 '+added.join('、'))
  if(removed.length)changed.push('不再允许写入 '+removed.join('、'))
  if(!added.length&&!removed.length)kept.push('可写目录')
  return {changed,kept}
}
export function PendingChanges() {
  const {view,open}=useWorkspace()
  const pending=view.approval?.pending??[]
  return <Section title="待确认的改动" count={pending.length} id="s-props">
    <List rows={pending} filter={v=>kinds[v.kind]} size={5} empty="没有待确认的改动" render={p=>
      <Row key={p.id} label={kinds[p.kind]??p.kind} icon="finger" c={color.violet}
        sub={p.id+' · '+p.reason+' · '+when(p.created_at)} badge={<span className="lk">去确认</span>}
        onClick={()=>open('review',p.id)}/>}/>
    <p className="hint">核心群修改自己的配置、放宽授权或修改 e0 内核时，会先列出改动，等确认后生效。收紧类改动直接生效。</p>
  </Section>
}

// 只折叠共同的前后缀，正文逐行按原顺序保留，避免长配置做平方级比对。
export function Diff({before,after,diff}:{before:unknown;after:unknown;diff?:string}) {
  const left=original(before).split('\n'), right=original(after).split('\n')
  let prefix=0, suffix=0
  while(prefix<left.length && left[prefix]===right[prefix])prefix++
  while(suffix<Math.min(left.length,right.length)-prefix && left.at(-suffix-1)===right.at(-suffix-1))suffix++
  const lines=[
    ...left.slice(0,prefix).map(s=>' '+s),
    ...left.slice(prefix,left.length-suffix).map(s=>'-'+s),
    ...right.slice(prefix,right.length-suffix).map(s=>'+'+s),
    ...left.slice(left.length-suffix).map(s=>' '+s)]
  return <div className="diff" tabIndex={0} aria-label="差异原文">
    {(diff?diff.split('\n'):lines).map((line,i)=>{
      const sign=line[0], type=sign==='+'?'a':sign==='-'?'d':sign==='@'?'h':'c'
      return <div key={i} className={type}><i>{i+1}</i><em>{type==='a'||type==='d'?sign:''}</em>
        <span>{type==='h'||(diff&&type==='c'&&sign!==' ')?line:line.slice(1)}</span></div>
    })}</div>
}

export function Review({id,close}:{id:string;close:()=>void}) {
  const {view,refresh,profile,open,desktop,toast}=useWorkspace()
  const {busy,run,error,setError}=useSubmit()
  const [review,show]=useState<Approval>()
  const key=view.approval?.key
  useEffect(()=>{
    let present=true
    window.e0.approval(id).then(v=>{if(present)show(v)},e=>{if(present)setError(explain(e))})
    return ()=>{present=false}
  },[id])
  const stale=!!review&&(!view.approval?.pending.some(p=>p.id===id&&p.digest===review.digest)||review.public_key!==key?.public_key)
  const human=review?.author==='human'
  const submit=(yes:boolean)=>run(async()=>{
    if(!review||stale)return
    if(yes)await window.e0.confirm({action:'approve',id,digest:review.digest})
    else await window.e0.reject(id)
    await refresh()
    toast(yes?review.kind==='kernel'?'已允许换版，当前仍运行原版本。复跑通过后关闭最后一个窗口即可换版':'改动已确认并生效':human?'提议已取消':'已不采纳这项提议')
    close()
  })
  const change=review?.change
  const scope=change?.goal_id?'「'+(view.goals.find(g=>g.id===change.goal_id)?.name??'该目标')+'」':'核心群'
  const summary=review?.kind==='grant'&&change?grantSummary(change.before,change.after,scope):undefined
  return <Sheet title="确认改动" size="wide" close={close} lock={busy}>
    <SheetBrand extra={review&&kinds[review.kind]}/><h1><Tile icon={desktop?.verification==='密码'?'lock':'finger'} c={color.violet} size="sm" solid/>确认改动</h1>
    {review && change && <>
      <div className="prmeta"><span className="chip">来自 {human?profile.name:memberName(view.members,review.author)}</span></div>
      <div className="why">{review.reason}</div>
      {summary&&<div className="gsum">{summary.changed.map(line=><b key={line}>{line}</b>)}
        {!!summary.kept.length&&<small>{summary.kept.join('、')}保持不变</small>}</div>}
      <div className="kind"><Icon name="doc" size={14}/><span className="mono">{change.path||
        view.goals.find(g=>g.id===change.goal_id)?.name || (review.kind==='grant'?'核心群默认授权':kinds[review.kind])}</span></div>
      {summary?<details className="sec-d"><summary>查看原文差异</summary><Diff before={change.before} after={change.after} diff={change.diff}/></details>
        :<Diff before={change.before} after={change.after} diff={change.diff}/>}
      {(()=>{
        const extra=Object.entries(change).filter(([name])=>!['before','after','path','diff','goal_id'].includes(name))
        return !!extra.length&&<details className="sec-d"><summary>相关内容 · {extra.length} 项</summary>
          {extra.map(([name,value])=><div key={name} className="xtra"><small>{({input:'执行内容',decision:'关联决定',rev:'修订',member_id:'成员'} as Record<string,string>)[name]??'其他'}</small>
            <pre className="plain">{original(value)}</pre></div>)}</details>
      })()}
      <details className="sec-d"><summary>签名详情</summary><div className="kv">
        <span>提议号</span><span className="mono">{id}</span>
        <span>改动摘要</span><span className="mono hash">sha256:{review.digest}</span>
        <span>数据集</span><span className="mono">{view.dataset}</span>
        <span>密钥</span><span>第 {review.generation} 把 · 只用于这一次批准</span></div></details>
    </>}
    {stale&&<p role="alert">提议或密钥已改变，请重新查看差异。</p>}
    {busy&&<p role="status">请在系统弹出的窗口里完成验证。</p>}
    <Feedback error={error}/>
    <div className="sact">
      {review&&<button className="secondary" disabled={busy||stale} onClick={()=>submit(false)}>{human?'取消提议':'不采纳'}</button>}
      <span className="sp"/><button className="secondary" disabled={busy} onClick={close}>稍后</button>
      {!key?.public_key||desktop?.keyAvailable===false?
        <button className="primary" onClick={()=>open(key?.public_key?'recover':'enroll',id)}>{key?.public_key?'用恢复码登记':'先登记签名密钥'}</button>:
        <button className="primary" disabled={busy||!review||stale} onClick={()=>submit(true)}>
          <Icon name={desktop?.verification==='密码'?'lock':'finger'} size={19}/>用{desktop?.verification==='密码'?'登录密码':' Touch ID '}确认</button>}
    </div>
  </Sheet>
}

function Facts({lines}:{lines:ReactNode[]}) {
  return <div className="rl">{lines.map((line,i)=><div key={i}><span className="yes"><Icon name="check" size={15}/></span>
    <span>{line}</span></div>)}</div>
}
function Issued({result,done,recover}:{result:KeyResult;done:()=>void;recover:boolean}) {
  const [saved,check]=useState(false)
  const [message,tell]=useState('')
  const {busy,run,error}=useSubmit()
  const title=recover?'新密钥已登记':'恢复码只显示这一次'
  const code=result.recovery_code!
  const keep=(action:'copy'|'save')=>run(async()=>{
    if(await window.e0.keepCode(action,code))tell(action==='copy'?'已复制，1 分钟后清除':'已保存文本文件')
  })
  return <Sheet title={title} size="mid" lock close={()=>{}}>
    <SheetBrand/><h1>{title}</h1>
    {recover?<><p className="lead">以下改动已在同一事务里完成。旧密钥的签名和用过的签名都不再接受。新的恢复码只显示这一次。</p>
      <Facts lines={[<><b>登记新公钥</b> · 密钥第 {result.generation} 代</>,<><b>旧恢复码</b> · 已作废</>,
        <><b>挂起的提议</b> · {result.invalidated} 项已作废，需要时由提议方重新提交</>,
        <><b>未用的换版许可</b> · {result.revoked} 项已撤销</>]}/></>:
      <p className="lead">换电脑、抹掉这台 Mac 或维修后，用这个恢复码登记新密钥。恢复码只显示这一次，请保存在团队无法访问的地方。系统备份无法恢复密钥。</p>}
    <div className="codes" aria-label="仅显示一次的恢复码">{code.split('-').map((s,i)=>
      <span key={i}><i aria-hidden="true">{i+1}</i><b>{s}</b></span>)}</div>
    <div className="acts"><button className="btn" disabled={busy} onClick={()=>keep('copy')}><Icon name="copy" size={14}/>复制</button>
      <button className="btn" disabled={busy} onClick={()=>keep('save')}><Icon name="download" size={14}/>存储为文本文件</button>
      <small role="status">{message}</small></div>
    <Feedback error={error}/>
    <button className={'cbx'+(saved?' on':'')} role="checkbox" aria-checked={saved} onClick={()=>check(v=>!v)}>
      <i><Icon name="check" size={14}/></i>已把恢复码存在安全的地方</button>
    <div className="sact"><span className="sp"/><button className="primary" disabled={busy||!saved} onClick={done}>完成</button></div>
  </Sheet>
}

type KeyMode='enroll'|'recover'
export function Keys({mode,first,prev,close,done}:{
  mode:KeyMode;first:boolean;prev:()=>void;close:()=>void;done:()=>void
}) {
  const {refresh,system,view,profile,desktop}=useWorkspace()
  const {busy,run,error,setError}=useSubmit()
  const [issued,issue]=useState<KeyResult>()
  const [full,ready]=useState(false)
  const [limit,block]=useState(0)
  const [now,tick]=useState(Date.now)
  const fields=useRef<(HTMLInputElement|null)[]>([])
  const retry=Math.max(limit,view.approval?.key.retry_at??0)
  const remaining=Math.max(0,Math.ceil((retry-now)/1000))
  const recovery=mode==='recover'
  useEffect(()=>{
    if(!recovery||retry<=Date.now())return
    const timer=setInterval(()=>{tick(Date.now());if(Date.now()>=retry)clearInterval(timer)},250)
    return ()=>clearInterval(timer)
  },[retry,recovery])
  const check=()=>ready(fields.current.every(f=>f?.value.length===8))
  const submit=()=>run(async()=>{
    if(recovery&&(!full||remaining))return
    const code=recovery?fields.current.map(f=>f?.value).join('-'):undefined
    fields.current.forEach(f=>{if(f)f.value=''})
    ready(false)
    const result=await window.e0.confirm({action:mode,recovery_code:code})
    if(result.rejected){
      block(result.retry_at??0);tick(Date.now());setError('验证没有通过。请核对六组恢复码，再完成本机验证。')
      fields.current[0]?.focus()
    } else if(result.recovery_code)issue(result)
    else throw new Error('新密钥没有登记成功，请再试一次。')
    system()
    await refresh()
  })
  if(issued)return <Issued recover={recovery} result={issued} done={done}/>
  const title=recovery?'用恢复码登记新密钥':'登记签名密钥'
  return <Sheet title={title} size="mid" lock={busy||first} close={close}>
    <SheetBrand step={first?3:undefined}/>
    <h1><Tile icon={desktop?.verification==='密码'?'lock':'finger'} size="sm" solid c={color.violet}/>{title}</h1>
    {recovery?<>
      <p className="lead">输入保存的恢复码，再完成本机验证，就会登记一把新密钥。登记后旧恢复码和旧密钥都会作废，还没确认的改动需要重新确认。连续输错 3 次后需要等一会儿再试。</p>
      <div className="fld"><span>恢复码 · 六组</span><div className="rcin" id="rcin">
        {[0,1,2,3,4,5].map(i=><input key={i} ref={el=>{fields.current[i]=el}} type="password"
          aria-label={'恢复码第 '+(i+1)+' 组'} data-focus={i===0?'':undefined} className={'inp mono'+(error?' bad':'')}
          autoComplete="off" spellCheck={false} maxLength={8} disabled={busy} onInput={e=>{
            const f=e.currentTarget
            f.value=f.value.replace(/[^a-f\d]/gi,'').toUpperCase()
            if(f.value.length===8)fields.current[i+1]?.focus()
            check()
          }} onPaste={e=>{
            e.preventDefault()
            const raw=e.clipboardData.getData('text').toUpperCase().replace(/[\s-]/g,'')
            if(!/^[A-F0-9]{1,48}$/.test(raw)){setError('恢复码应由六组八位字符组成。');return}
            let at=raw.length===48?0:i
            for(let n=0;n<raw.length&&at<6;n+=8)fields.current[at++]!.value=raw.slice(n,n+8)
            fields.current[Math.min(at,5)]?.focus()
            check()
          }} onKeyDown={e=>{
            if(e.key==='Backspace'&&!e.currentTarget.value&&i){e.preventDefault();fields.current[i-1]?.focus()}
            if(e.key==='Enter'&&!e.nativeEvent.isComposing)void submit()
          }}/>)}
      </div></div>
      {(remaining>0||error)&&<div id="rerr" role="alert"><div className="err"><Icon name="clock"/>
        <div>{remaining>0?'连续输错，请在 '+remaining+' 秒后重试。':error}
          {remaining>0&&<small>每多错一次，等待时间翻倍，最长 1 小时。团队照常工作。</small>}</div></div></div>}
    </>:<>
      <p className="lead">核心群修改自己的配置、放宽授权或修改 e0 内核时，需要{profile.name}在这台 Mac 上确认。确认密钥由这台 Mac 生成并保管，无法导出。</p>
      <Facts lines={['每次确认都先显示差异原文','签名绑定改动摘要、提议号、一次性随机数、数据集、密钥代次和用途','没有指纹传感器时改用登录密码']}/>
    </>}
    {!recovery&&<Feedback error={error}/>}
    {busy&&<p role="status">请在 macOS 系统窗口完成验证</p>}
    <div className="sact"><button className="secondary" disabled={busy} onClick={first?prev:close}>{first?'上一步':'取消'}</button>
      <span className="sp"/>{first&&<button className="secondary" disabled={busy} onClick={close}>稍后登记</button>}
      <button id={recovery?'rcgo':undefined} className="primary" onClick={submit} disabled={busy||(recovery&&(!full||remaining>0))}>
        <Icon name={desktop?.verification==='密码'?'lock':'finger'} size={18}/>{desktop?.verification==='密码'?'用登录密码登记':'用 Touch ID 登记'}</button></div>
  </Sheet>
}
