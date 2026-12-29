import { useEffect, useState } from 'react'
import type { LoginStatus, PhoneStatus } from '../api'
import { explain, Feedback, useSubmit, useWorkspace, when } from './common'
import { Row, Sheet, SheetBrand, Tile } from './kit'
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
    <button className="ghost vis" role="switch" aria-label="登录时启动宿主" aria-checked={active} disabled={busy}
      onClick={()=>run(()=>window.e0.loginItem(active?'disable':'enable'))}>{active?'关闭':'开启'}</button>}/>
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

export function PhoneSettings({close}:{close:()=>void}){
  const {view,desktop,open}=useWorkspace()
  const [state,set]=useState<PhoneStatus>()
  const {busy,run,error,setError}=useSubmit()
  const key=view.approval?.key.public_key
  const pair=state?.pending
  const setup=state?.setup
  const ready=key&&desktop?.keyAvailable!==false
  const known=state?.devices.some(d=>d.host===state.host)
  useEffect(()=>{void run(async()=>set(await window.e0.phone('status')))},[])
  useEffect(()=>{
    if(!state||busy)return
    let active=true
    const timer=setInterval(()=>{
      window.e0.phone('status').then(v=>{if(active)set(v)},e=>{if(active)setError(explain(e))})
    },pair||setup?700:3500)
    return ()=>{active=false;clearInterval(timer)}
  },[busy,!!state,!!pair,!!setup])
  const cancel=async()=>set(await window.e0.phone('cancel'))
  const leave=()=>pair||setup&&!state?.enabled?run(async()=>{await cancel();close()}):close()
  const sign=()=>run(async()=>{
    if(!pair?.code)return
    await window.e0.confirm({action:'phone',id:pair.id,code:pair.code,name:pair.name??''})
    set(await window.e0.phone('status'))
  })
  return <Sheet title="手机访问" size="mid" lock={busy} close={leave}>
    <SheetBrand extra="设置"/><h1><Tile icon="globe" size="sm" solid/>手机访问</h1>
    <div className="phone-access">
      <div className="phone-state"><b>{state?.enabled?(state.listening?'已开启':'入口未连通'):pair?'正在配对':setup?'正在连接':'未开启'}</b>
        <span>{state?.awake?'已接电，正在防止闲置睡眠':'当前未阻止闲置睡眠'}</span></div>
      {pair?<div className="phone-pair">
        {pair.enable_only?<><b>重新开启手机访问</b><p>通过系统验证后，已登记的设备可重新登录。取消则保持关闭。</p></>:
          pair.code?<><b>{pair.name}</b><strong>{pair.code}</strong>
          <p>核对 iPhone 上的设备名和六位码。一致再通过系统验证登记这台手机，取消则不登记。</p></>:
          pair.qr?<>{!!state?.devices.length&&!known&&<p role="alert">e0 的地址已变化，原通行密钥不能用于新地址，请重新配对。</p>}
            <img src={pair.qr} alt="手机配对二维码" width="216" height="216"/><b>用 iPhone 相机扫码</b>
            <p>在 Safari 中创建通行密钥，之后核对两处的六位码。</p></>:<b>等待手机创建通行密钥</b>}
        <small>剩余 {Math.max(0,Math.ceil((pair.expires-Date.now())/1000))} 秒 · 仅本次有效</small>
      </div>:state&&<>
        {setup?<div className="phone-pair" role="status">
          {setup==='connecting'?<b>正在连接 e0 自带的 Tailscale</b>:
           setup==='approval'?<p>等待网络管理员批准 e0 这台设备。批准后这里会自动更新。</p>:<>
            <b>{setup==='login'?'让 e0 加入你的网络':'允许从外网访问手机页'}</b>
            <p>{setup==='login'?'在浏览器中登录 Tailscale。e0 会成为一台独立设备，只保管自己的设备密钥。':
              '在 Tailscale 确认页允许 HTTPS 和 Funnel。公网只能打开登录页，进入 e0 需要通行密钥。'}</p>
            <button className={setup==='login'?'btn pri':'btn ok'} disabled={busy} onClick={()=>run(()=>window.e0.openPhoneStep(setup))}>
              {setup==='login'?'登录 Tailscale':'允许 Funnel'}</button>
          </>}
        </div>:<>
          {state.origin?<div className="phone-address">{state.origin}</div>:
            <p>用 iPhone 的 Safari 访问 e0。Mac 和 iPhone 都不用另装应用。</p>}
          {!ready&&<p>配对需要先在本机{key?'恢复':'登记'}签名密钥。</p>}
          <div className="acts">
            {!ready?<button className="btn pri" disabled={busy} onClick={()=>open(key?'recover':'enroll')}>{key?'恢复密钥':'登记签名密钥'}</button>:
              <button className="btn pri" disabled={busy} onClick={()=>run(async()=>set(await window.e0.phone('begin')))}>
                {state.enabled?(state.listening?'添加手机':'重新连接'):known?'重新开启':'开启并配对'}</button>}
          </div>
        </>}
        {!!state?.devices.length&&<><h3>已登记的设备</h3>{state.devices.map(d=><Row key={d.id} icon="key" label={d.name}
          sub={when(d.created_at)+(d.host!==state.host?' · 需要重新配对':'')} badge={<button className="ghost vis danger" disabled={busy}
            onClick={()=>run(async()=>set(await window.e0.phone('revoke',d.id)))}>撤销</button>}/>)}</>}
        {!setup&&<p className="hint">关闭入口后所有设备退出，保留登记。撤销设备会同时取消它的提醒。接电时 e0 会防止闲置睡眠，合盖仍会睡眠。</p>}
      </>}
      <Feedback error={error||state?.error}/>
    </div>
    <div className="sact">
      {pair?<><button className="secondary" disabled={busy} onClick={()=>run(cancel)}>取消配对</button>
        <span className="sp"/>{pair.code&&<button className="primary ok" disabled={busy} onClick={sign}>
          {pair.enable_only?'用 Touch ID 开启':'核对一致，用 Touch ID 确认'}</button>}</>:
        <>{state?.enabled&&<button className="secondary danger" disabled={busy}
          onClick={()=>run(async()=>set(await window.e0.phone('disable')))}>关闭手机访问</button>}
          <span className="sp"/><button className="secondary" disabled={busy} onClick={leave}>
            {setup&&!state?.enabled?'取消连接':'完成'}</button></>}
    </div>
  </Sheet>
}
