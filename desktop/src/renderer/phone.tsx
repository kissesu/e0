import { useEffect, useRef, useState } from 'react'
import type { LoginStatus, PhoneStatus } from '../api'
import { explain, Feedback, useSubmit, useWorkspace, when } from './common'
import { Card, color, Head, Row, Tile, Toggle, useModal } from './kit'
import { Icon } from './icons'

export function LoginItem({notice=false}:{notice?:boolean}){
  const {desktop}=useWorkspace()
  const status=desktop?.loginItem
  const [dismissed,dismiss]=useState<LoginStatus>()
  const {error,busy,run}=useSubmit()
  const pending=status==='requires-approval',failed=status==='failed'
  const active=status==='enabled'||pending
  const settings=<button className={pending?'btn pri':'lk'} disabled={busy} onClick={()=>run(()=>window.e0.loginItem('settings'))}>打开登录项</button>
  const retry=<button className={failed?'btn pri':'lk'} disabled={busy} onClick={()=>run(()=>window.e0.loginItem(pending?'status':'enable'))}>
    {pending?'重新检查':'重新登记'}</button>
  if(notice){
    if((!pending&&!failed)||dismissed===status)return null
    return <aside className="login-help" role="status" aria-label="登录启动提示">
      <Tile icon={pending?'lock':'power'} size="sm"/>
      <div><b>{pending?'允许登录时启动宿主':'登录启动登记未完成'}</b>
        <p>{pending?'在系统设置的「登录项与扩展」中允许 e0 自动运行。下次登录 Mac 时，宿主会自动启动。':
          'macOS 未接受启动项。请检查是否有多份 e0，再重新登记。当前工作不受影响。'}</p>
        <div className="acts">{pending?settings:retry}{pending?retry:settings}</div>
        <Feedback error={error}/>
      </div>
      <button className="login-close" aria-label="稍后处理" onClick={()=>dismiss(status)}><Icon name="x" size={15}/></button>
    </aside>
  }
  const sub=!status||status==='development'?'安装版可设置':pending?'请在登录项中允许 e0 自动启动宿主':
    failed?'系统未接受登记，请核对已安装的 e0':active?'登录后宿主自动运行，不打开窗口':'登录后不自动启动宿主'
  return <><Row label="登录时启动宿主" sub={sub} wrap icon="power" badge={status&&status!=='development'&&!failed&&
    <Toggle label="登录时启动宿主" on={active} locked={busy}
      change={()=>run(()=>window.e0.loginItem(active?'disable':'enable'))}/>}/>
    {(pending||failed)&&<div className="login-actions">{settings}{retry}</div>}
    <Feedback error={error}/></>
}

export function MacNotifications({notice=false}:{notice?:boolean}){
  const {desktop}=useWorkspace()
  const status=desktop?.notifications
  const [dismissed,dismiss]=useState(false)
  const {error,busy,run}=useSubmit()
  if(!status)return null
  const allowed=status==='granted',denied=status==='denied',failed=status==='failed'
  const sub=allowed?'已允许。查看当前对话时不重复提醒。':
    denied?'请在「系统设置 → 通知 → e0」开启「允许通知」，接收答复、提问和到期提醒。':
    failed?'未能读取 macOS 通知权限。对话仍可在 e0 中查看。':
    '在 macOS 通知框点「允许」，接收答复、提问和到期提醒。不允许也能在 e0 中查看。'
  const action=<button className={notice?'btn pri':'ghost vis'} disabled={busy}
    onClick={()=>run(()=>window.e0.notifications(failed?'status':allowed||denied?'settings':'request'))}>
    {failed?'重新检查':allowed||denied?'打开通知设置':'开启通知'}</button>
  if(notice){
    if(allowed||dismissed||!desktop?.noticesBlocked)return null
    return <aside className="login-help" role="status" aria-label="通知权限提示">
      <Tile icon="bell" size="sm"/>
      <div><b>Mac 通知尚未开启</b><p>{sub}</p>{action}<Feedback error={error}/></div>
      <button className="login-close" aria-label="稍后处理" onClick={()=>dismiss(true)}><Icon name="x" size={15}/></button>
    </aside>
  }
  return <><Row label="Mac 通知" icon="bell" wrap sub={sub} badge={action}/><Feedback error={error}/></>
}

const setupLabels={installing:'正在设置服务器',terminal:'等待 SSH 登录',conflict:'需要确认分流配置',
  dns:'等域名解析',certificate:'正在申请 HTTPS 证书',connecting:'正在连接中转服务器'}
function progress(state:PhoneStatus,ready:boolean){
  if(state.setup)return setupLabels[state.setup.state]
  if(state.pending)return '等待 iPhone 扫码'
  if(!state.host)return '未设置'
  const count=state.devices.filter(d=>d.host===state.host).length
  if(!state.enabled&&count)return '手机访问已关闭'
  if(state.enabled&&!state.listening)return '入口未连通'
  if(state.error&&!state.listening)return '连接失败'
  if(count)return '已连接 '+count+' 台 iPhone'
  return ready?'可以扫码连接':'等待登记或恢复签名密钥'
}

export function PhoneEntry(){
  const {view,desktop,go}=useWorkspace()
  const [state,set]=useState<PhoneStatus>()
  const [error,fail]=useState('')
  const online=!desktop||desktop.status==='active'
  useEffect(()=>{
    if(!online)return
    let live=true,timer:number
    const read=async()=>{
      try{
        const current=await window.e0.phone('status')
        if(!live)return
        set(current);fail('')
        if(current.setup||current.pending)timer=window.setTimeout(read,1000)
      }catch(e){if(live)fail(explain(e))}
    }
    void read()
    return ()=>{live=false;clearTimeout(timer)}
  },[online])
  const ready=!!view.approval?.key.public_key&&desktop?.keyAvailable!==false
  const label=!online?'宿主未连接':error?'未能读取进度':state?progress(state,ready):'正在读取进度'
  return <Row label="手机访问" icon="scan" c={color.green} sub={label} badge={<Icon name="right" size={15}/>} onClick={()=>go('settings','','phone')}/>
}

export function PhoneSettings(){
  const {view,desktop,open,back:close,pick}=useWorkspace()
  const modal=useRef<HTMLDialogElement>(null)
  useModal(modal)
  const [state,set]=useState<PhoneStatus>()
  const {busy,run,error,setError}=useSubmit()
  const key=view.approval?.key.public_key
  const [login,setLogin]=useState('')
  const [host,setHost]=useState('')
  const [connecting,setConnecting]=useState(false)
  const pair=state?.pending
  const setup=state?.setup
  const ready=key&&desktop?.keyAvailable!==false
  const resume=state&&!state.enabled&&state.devices.some(d=>d.host===state.host)
  const background=!connecting&&!state?.enabled&&!!state?.host&&
    (setup?.state==='dns'||setup?.state==='certificate'||setup?.state==='connecting')
  useEffect(()=>{void run(async()=>set(await window.e0.phone('status')))},[])
  useEffect(()=>{
    if(!state||busy)return
    let active=true
    const timer=setInterval(()=>{
      window.e0.phone('status').then(v=>{if(active)set(v)},e=>{if(active)setError(explain(e))})
    },pair||setup?500:3500)
    return ()=>{active=false;clearInterval(timer)}
  },[busy,!!state,!!pair,!!setup])
  const cancel=async()=>{
    setConnecting(false)
    set(await window.e0.phone('cancel'))
  }
  const stop=()=>run(async()=>{await cancel();close()})
  const leave=(exit=close)=>{
    if(busy)return
    if(pair||setup&&!state?.enabled&&!background)void run(async()=>{await cancel();exit()})
    else exit()
  }
  const sign=()=>run(async()=>{
    await window.e0.confirm({action:'phone',enable_only:!!resume})
    set(await window.e0.phone('status'))
  })
  const connect=()=>run(async()=>{
    set(await window.e0.phone('begin'))
    setConnecting(!state?.enabled)
  })
  // 只接续本人刚点击的操作。后台配置完成或重新打开面板时不主动请求指纹。
  useEffect(()=>{
    if(!connecting||busy||setup?.state==='connecting')return
    setConnecting(false)
    if(state?.listening&&ready&&!state.enabled)void sign()
  },[connecting,busy,state])
  return <dialog ref={modal} id="sheet" className="show phone-panel" aria-label="手机访问"
    onCancel={e=>{e.preventDefault();leave()}} onClick={e=>{if(e.target===modal.current)leave()}}>
    <Card identity="phone" previous="设置" back={()=>leave()} close={()=>leave(()=>pick('canvas'))}>
    <Head icon="scan" title="手机访问" sub="这台 Mac 上的 e0"/>
    <div className={'phone-access'+(busy?' lock':'')}>
      {state&&!pair&&<div className="phone-state" role="status"><b>{progress(state,!!ready)}</b></div>}
      {pair?<div className="phone-pair">
        <img src={pair.qr} alt="手机配对二维码" width="216" height="216"/><b>用 iPhone 相机扫码</b>
        <p>在 Safari 中点「创建通行密钥」。二维码仅可用一次，请勿共享屏幕或转发。</p>
      </div>:state&&<>
        {setup?<div className="relay-step">
          {setup.state==='terminal'&&<p>请在终端完成登录。核对主机指纹后再输入 yes，按提示输入密码。取消会停止设置。</p>}
          {setup.state==='conflict'&&<>
            <pre>{setup.preview}</pre>
            <p>确认后会修改以上服务器配置并重载网站服务。需要服务器管理员密码时，在终端按提示输入。取消不修改网站。</p>
            <div className="acts"><button className="btn ok" disabled={busy} onClick={()=>run(async()=>set(await window.e0.phone('approve',setup.digest)))}>同意并继续</button></div>
          </>}
          {setup.state==='dns'&&<>
            <p>在域名的 DNS 控制台添加以下记录。只需设置一次，生效后 e0 会自动申请证书。</p>
            {setup.records?.map(line=><pre key={line}>{line}</pre>)}
            {setup.message&&<Feedback error={setup.message}/>}
          </>}
        </div>:!state.host?<div className="relay-form">
          <p>手机经自己的服务器连到这台 Mac。</p>
          <label>服务器的 SSH 登录<input className="inp" value={login} autoComplete="off" spellCheck={false} placeholder="用户@地址，或本机 SSH 配置里的名字" onChange={e=>setLogin(e.target.value)}/></label>
          <label>给 e0 用的子域名<input className="inp" value={host} autoComplete="off" spellCheck={false} placeholder="phone.example.com" onChange={e=>setHost(e.target.value)}/></label>
          <p>先不用解析。连上服务器后，e0 会列出要加的两条 DNS 记录。</p>
          <p className="hint">连接将安装中转程序并设为开机启动。如弹出终端，请核对主机指纹后按提示登录，取消会停止设置。</p>
          <div className="acts"><button className="btn pri" disabled={busy||!host.trim()||!login.trim()}
            onClick={()=>run(async()=>{set(await window.e0.connectPhone(login.trim(),host.trim()));setLogin('')})}>连接服务器</button></div>
        </div>:<>
          {state.enabled&&<div className="phone-address">{state.origin||'https://'+state.host}</div>}
          {(!state.enabled||state.listening)&&(!ready?<p>配对需要先在本机{key?'恢复':'登记'}签名密钥。</p>:resume?
            <p>Mac 会弹出 Touch ID。按指纹后，已登记的设备可重新登录。取消则保持关闭。</p>:
            <p>用 Touch ID 确认后显示二维码，取消则不生成。5 分钟内，第一台扫码的手机可查看对话、发消息和确认改动。</p>)}
          <div className="acts">
            {state.enabled&&!state.listening?<button className="btn pri" disabled={busy} onClick={connect}>重新连接</button>:
              !ready?<button className="btn pri" disabled={busy} onClick={()=>open(key?'recover':'enroll')}>{key?'恢复密钥':'登记签名密钥'}</button>:
              <button className="btn pri" disabled={busy} onClick={state.listening?sign:connect}><Icon name="finger" size={16}/>{resume?'重新开启':'添加手机'}</button>}
          </div>
        </>}
      </>}
      {!!state?.devices.length&&<><h3>已登记的设备</h3>{state.devices.map(d=><Row key={d.id} icon="key" label={d.name}
        sub={when(d.created_at)} badge={<button className="ghost vis danger" disabled={busy}
          onClick={()=>run(async()=>set(await window.e0.phone('revoke',d.id)))}>撤销</button>}/>)}</>}
      <Feedback error={error||state?.error}/>
    </div>
    <div className="sact">
      {pair?<button className="secondary" disabled={busy} onClick={()=>run(cancel)}>取消配对</button>:
        <>{state?.enabled&&<button className="secondary danger" disabled={busy}
          onClick={()=>run(async()=>set(await window.e0.phone('disable')))}>关闭手机访问</button>}
          {setup&&!state?.enabled&&<button className="secondary" disabled={busy} onClick={stop}>取消连接</button>}
          <span className="sp"/>{(!setup||state?.enabled||background)&&<button className="secondary" disabled={busy} onClick={close}>
            {background?'后台继续':'完成'}</button>}</>}
    </div>
    </Card>
  </dialog>
}
