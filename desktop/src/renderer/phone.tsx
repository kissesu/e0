import { useEffect, useState } from 'react'
import type { LoginStatus, PhoneStatus } from '../api'
import { explain, Feedback, useSubmit, useWorkspace, when } from './common'
import { Row, Sheet, SheetBrand, Tile } from './kit'

export function LoginItem(){
  const [status,set]=useState<LoginStatus>()
  const {error,busy,run}=useSubmit()
  useEffect(()=>{void run(async()=>set(await window.e0.loginItem()))},[])
  const active=status==='enabled'||status==='requires-approval'
  const sub=status==='development'?'安装版可设置':status==='requires-approval'?'请在「系统设置 → 通用 → 登录项」允许 e0 在后台运行':
    status==='not-found'?'应用包缺少启动代理，请核对安装':active?'登录后在后台运行，不打开窗口':'登录后不自动启动'
  return <><Row label="登录时启动后台" sub={sub} icon="power" badge={status&&status!=='development'&&
    <button className="ghost vis" role="switch" aria-label="登录时启动后台" aria-checked={active} disabled={busy}
      onClick={()=>run(async()=>set(await window.e0.loginItem(!active)))}>{active?'关闭':'开启'}</button>}/>
    <Feedback error={error}/></>
}

export function PhoneSettings({close}:{close:()=>void}){
  const {view,desktop,open}=useWorkspace()
  const [state,set]=useState<PhoneStatus>()
  const [site,checked]=useState<{origin:string;host:string}>()
  const {busy,run,error,setError}=useSubmit()
  const key=view.approval?.key.public_key
  const pair=state?.pending
  const ready=key&&desktop?.keyAvailable!==false
  const changed=site&&state?.host&&state.host!==site.host
  async function check(){
    set(await window.e0.phone('status'))
    checked(await window.e0.checkPhone())
  }
  useEffect(()=>{void run(check)},[])
  useEffect(()=>{
    if(!state||busy)return
    let active=true
    const timer=setInterval(()=>{
      window.e0.phone('status').then(v=>{if(active)set(v)},e=>{if(active)setError(explain(e))})
    },pair?700:3500)
    return ()=>{active=false;clearInterval(timer)}
  },[busy,!!state,!!pair])
  const cancel=async()=>set(await window.e0.phone('cancel'))
  const leave=()=>pair?run(async()=>{await cancel();close()}):close()
  const sign=()=>run(async()=>{
    if(!pair?.code)return
    await window.e0.confirm({action:'phone',id:pair.id,code:pair.code,name:pair.name??''})
    set(await window.e0.phone('status'))
  })
  return <Sheet title="手机访问" size="mid" lock={busy} close={leave}>
    <SheetBrand extra="设置"/><h1><Tile icon="globe" size="sm" solid/>手机访问</h1>
    <div className="phone-access">
      <div className="phone-state"><b>{state?.enabled?(state.listening?'已开启':'入口未连通'):pair?'正在配对':'未开启'}</b>
        <span>{state?.awake?'已接电，正在防止闲置睡眠':'当前未阻止闲置睡眠'}</span></div>
      {pair?<div className="phone-pair">
        {pair.enable_only?<><b>重新开启手机访问</b><p>登记过的设备可用通行密钥重新登录。</p></>:
          pair.code?<><b>{pair.name}</b><strong>{pair.code}</strong>
          <p>请核对 iPhone 上的设备名和六位码。两处完全一致再确认，不一致请取消配对。</p></>:
          pair.qr?<><img src={pair.qr} alt="手机配对二维码" width="216" height="216"/><b>用 iPhone 相机扫码</b>
            <p>在 Safari 中创建通行密钥，之后核对两处的六位码。</p></>:<b>等待手机创建通行密钥</b>}
        <small>剩余 {Math.max(0,Math.ceil((pair.expires-Date.now())/1000))} 秒 · 仅本次有效</small>
      </div>:<>
        <p>iPhone 用 Safari 访问，不用安装 Tailscale。此 Mac 需要登录 Tailscale，并在管理后台开启 MagicDNS、HTTPS 证书和 Funnel。</p>
        {site&&<div className="phone-address">{site.origin}</div>}
        {changed&&<p role="alert">Mac 的 ts.net 地址已变化。原有通行密钥不能用于新地址，请重新配对。</p>}
        {!ready&&<p>配对需要先在本机{key?'恢复':'登记'}签名密钥。</p>}
        <div className="acts">
          <button className="ghost" disabled={busy} onClick={()=>run(check)}>重新检查</button>
          {!ready?<button className="btn solid" disabled={busy} onClick={()=>open(key?'recover':'enroll')}>{key?'恢复密钥':'登记签名密钥'}</button>:
            site&&<button className="btn solid" disabled={busy} onClick={()=>run(async()=>set(await window.e0.phone('begin')))}>
              {state?.enabled&&state.listening?'添加手机':!changed&&state?.devices.some(d=>d.host===site.host)?'重新开启':'开启并配对'}</button>}
        </div>
        {!!state?.devices.length&&<><h3>已登记的设备</h3>{state.devices.map(d=><Row key={d.id} icon="key" label={d.name}
          sub={when(d.created_at)+(site&&d.host!==site.host?' · 需要重新配对':'')} badge={<button className="ghost vis" disabled={busy}
            onClick={()=>run(async()=>set(await window.e0.phone('revoke',d.id)))}>撤销</button>}/>)}</>}
        <p className="hint">关闭入口后所有设备退出，保留登记。撤销设备会同时取消它的提醒。接电时 e0 会防止闲置睡眠，合盖仍会睡眠。</p>
      </>}
      <Feedback error={error||state?.error}/>
    </div>
    <div className="sact">
      {pair?<><button className="secondary" disabled={busy} onClick={()=>run(cancel)}>取消配对</button>
        <span className="sp"/>{pair.code&&<button className="primary" disabled={busy} onClick={sign}>
          {pair.enable_only?'用 Touch ID 开启':'核对一致，用 Touch ID 确认'}</button>}</>:
        <>{(state?.enabled||state?.published)&&<button className="secondary" disabled={busy}
          onClick={()=>run(async()=>set(await window.e0.phone('disable')))}>关闭手机访问</button>}
          <span className="sp"/><button className="primary" disabled={busy} onClick={leave}>完成</button></>}
    </div>
  </Sheet>
}
