import { Fragment, useEffect, useRef, useState } from 'react'
import type { Catalogue, Provider } from '../api'
import { accountLabel,accountSummary, ActionButton, Confirm, Feedback, useSubmit, useWorkspace, type Profile } from './common'
import { Icon } from './icons'
import { color, Head, Row, Section, Sheet, SheetBrand, Tile, vars } from './kit'
import { Details } from './cards'
import {AppearanceCard,useAppearanceLabel} from './appearance'
import { LoginItem, MacNotifications, PhoneEntry } from './phone'
import { ClientTile, clientApp, clientName } from './marks'
import { Changes } from './activity'

const swatches=['#6b9bff,#2b54d8','#3fd0bd,#0f8f88','#b39dff,#6a4ce2','#ffbd6b,#e0761f','#ff9cbf,#e24d8b','#5a6884,#1d2840']
export const providers:Provider[]=['codex','claude']

const shortName=(name:string)=>Array.from(name).slice(0,12).join('')
export function loadProfile():Profile {
  try{
    const {name,color,image}=JSON.parse(localStorage.getItem('e0.profile')||'{}')
    return {name:typeof name==='string'?shortName(name.trim()):'',
      color:Number.isInteger(color)?color:0,image:typeof image==='string'&&/^data:image\/jpeg;base64,[A-Za-z0-9+/=]+$/.test(image)?image:undefined}
  }catch{/* 第一次使用或没有有效的本机称呼 */}
  return {name:'',color:0}
}
// 旧版保存在本机的称呼只在宿主尚未设置时导入。头像留在本机。
export function storeAvatar({color,image}:Profile) {
  localStorage.setItem('e0.profile',JSON.stringify({color,image}))
}
export async function storeName(name:string,initial=false) {
  const saved=await window.e0.control({action:'profile',id:'human',request_id:crypto.randomUUID(),name,initial}) as {name:string}
  return saved.name
}
export function Face({profile:p,size=''}:{profile:Profile;size?:'lg'|'sm'|''}) {
  // 「一」「丨」这类笔画极少的首字单独显示像符号，改取前两个字。
  const chars=Array.from(p.name)
  const initial=(/^[一丨乙丶]$/.test(chars[0]??'')?chars.slice(0,2).join(''):chars[0])?.toUpperCase()
  return <span className={'av '+size} style={p.image?{backgroundImage:'url('+p.image+')'}:
    vars({'--g':'linear-gradient(145deg,'+(swatches[p.color]??swatches[0])+')'})}>
    {!p.image&&(initial||<Icon name="user" size={size==='lg'?20:14}/>)}</span>
}
export function ProfileSheet({first,save,close}:{first:boolean;save:(p:Profile)=>void;close:()=>void}) {
  const {profile,refresh}=useWorkspace()
  const [name,set]=useState(profile.name)
  const [image,upload]=useState(profile.image)
  const [selected,choose]=useState(profile.image?-1:profile.color)
  const source=useRef<HTMLInputElement>(null)
  const {busy,error,run}=useSubmit()
  const draft={name:name.trim(),color:selected,image:selected===-1?image:undefined}
  const finish=()=>{if(draft.name&&!busy)void run(async()=>{
    await storeName(draft.name)
    storeAvatar(draft)
    await refresh()
    save(draft)
  })}
  return <Sheet title={first?'先设置一个称呼':'称呼与头像'} lock={first} close={close}>
    <SheetBrand step={first?1:undefined}/>
    <h1>{first?'先设置一个称呼':'称呼与头像'}</h1>
    <p className="lead">核心群在对话、决定和记录里都会这样称呼。</p>
    <label className="fld"><span>称呼 <small>{Array.from(name).length} / 12 字</small></span><input id="sname" className="inp" data-focus
      placeholder="例如：阿青" autoComplete="off" value={name} onChange={e=>set(shortName(e.target.value))}
      onKeyDown={e=>{if(!e.nativeEvent.isComposing&&e.key==='Enter')finish()}}/></label>
    <div className="fld"><span>头像</span><div id="savs">
      {swatches.map((_,i)=><button key={i} className={'avo'+(i===selected?' on':'')} aria-label={'头像颜色 '+(i+1)}
        aria-pressed={i===selected} onClick={()=>choose(i)}><Face profile={{name:draft.name,color:i}} size="lg"/></button>)}
      {image&&<button className={'avo'+(selected<0?' on':'')} aria-label="上传的图片" onClick={()=>choose(-1)}>
        <Face profile={{...draft,image}} size="lg"/></button>}
      <button className="avo add" aria-label={image?'换一张图片':'上传图片'} onClick={()=>source.current?.click()}><Icon name="image" size={18}/></button>
    </div>
    <input ref={source} type="file" accept="image/*" hidden onChange={e=>{
      const file=e.target.files?.[0];e.target.value=''
      if(file)void run(async()=>{
        const bitmap=await createImageBitmap(file)
        try{
          const c=document.createElement('canvas')
          c.width=c.height=160
          const m=Math.min(bitmap.width,bitmap.height)
          c.getContext('2d')!.drawImage(bitmap,(bitmap.width-m)/2,(bitmap.height-m)/2,m,m,0,0,160,160)
          upload(c.toDataURL('image/jpeg',.86));choose(-1)
        }finally{bitmap.close()}
      })
    }}/></div>
    <div className="sprev"><div className="pme"><Face profile={draft}/><b>{draft.name||'称呼'}</b></div>
      <svg width="12" height="30" viewBox="0 0 12 30" aria-hidden="true">
        <path d="M6 0V30" stroke="#a9bad6" strokeWidth="1.5"/>
        <path className="pp" d="M6 0V30" stroke="#2b64fa" strokeWidth="2" strokeLinecap="round" strokeDasharray="8 40"/></svg>
      <div className="pcore"><Tile icon="hub" solid size="sm"/>核心群</div>
    </div><Feedback error={error}/>
    <div className="sact">{!first&&<button className="secondary" onClick={close}>取消</button>}
      <button id="sgo" className="primary" disabled={busy||!draft.name} onClick={finish}>{first?'继续':'保存'}</button></div>
  </Sheet>
}

function Account({id,info,mode}:{id:Provider;info?:Catalogue;mode:'start'|'compact'|'details'}) {
  const {open,login,signingIn,limits}=useWorkspace()
  const logged=info?.logged_in??info?.account.startsWith('已登录')
  const ready=!!(info?.available&&logged&&info.models.length)
  const summary=accountSummary(info,true,limits)
  const status=!info||ready?null:
    <span className="chip wait">{!info.available?info.missing?'未安装':'核对失败':logged?'暂无模型':'待登录'}</span>
  const client=clientApp(id)
  const recovery=info&&!logged&&(info.available?<div className="acts">
    <button className="btn sm pri" disabled={!!signingIn} onClick={()=>login(id)}>
      {signingIn===id?'请在浏览器完成登录':'登录 '+clientName(id)}</button></div>:
    <p className="hint">{info.missing?'没有在本机找到 '+client+'。从官方渠道安装并登录后，点「重新核对」。':
      '暂时无法读取 '+client+' 的账号信息，请重新核对。'}</p>)
  if(mode==='start')return <div className="pv2"><div className="ph2"><ClientTile id={id}/>
    <div className="t"><b>{clientName(id)}</b><small>{client} · {summary}</small></div>
    {status}</div>{recovery}</div>
  return <><Row label={mode==='compact'?clientName(id)+' · '+accountLabel(info?.account):clientName(id)}
    sub={mode==='compact'?summary.replace(accountLabel(info?.account),client):summary}
    lead={<ClientTile id={id} size="sm"/>} badge={status} wrap={mode==='details'}
    onClick={()=>open('model',id)}/>{mode==='details'&&recovery}</>
}
export function Accounts({mode='compact'}:{mode?:'compact'|'details'|'start'}) {
  const {accounts,connect}=useWorkspace()
  useEffect(()=>{connect()},[connect])
  const rows=providers.map(id=><Account key={id} id={id} mode={mode} info={accounts[id]}/>)
  return mode==='start'?<div className="prov">{rows}</div>:<>{rows}</>
}
export function Recheck({className='r'}:{className?:string}){
  const {connect,rechecking,accounts}=useWorkspace()
  const busy=providers.some(id=>rechecking[id])
  const [requested,mark]=useState(false)
  useEffect(()=>{
    if(!requested||busy)return
    const timer=setTimeout(()=>mark(false),1800)
    return ()=>clearTimeout(timer)
  },[requested,busy])
  const failed=providers.some(id=>accounts[id]?.quota_failed||accounts[id]?.error)
  return <button className={className} aria-live="polite" aria-busy={busy} disabled={busy} onClick={()=>{mark(true);connect(true)}}>
    {busy?'正在刷新…':requested?failed?'核对失败，重试':'已核对':'重新核对'}
  </button>
}
export function AccountSheet({prev,next}:{prev:()=>void;next:()=>void}) {
  return <Sheet title="接入模型" size="mid" lock close={prev}>
    <SheetBrand step={2}/><h1>接入模型</h1>
    <Accounts mode="start"/>
    <div className="acts"><Recheck className="ghost"/></div>
    <div className="sact"><button className="secondary" onClick={prev}>上一步</button><span className="sp"/>
      <button className="primary" onClick={next}>继续</button></div>
  </Sheet>
}

const stateNames={active:'正常',stopped:'已停止',stopping:'正在停止',disconnected:'连接中断',upgrading:'正在换版',starting:'启动中'}
export function Personal(){
  const {profile,open,inbox,go}=useWorkspace()
  return <>
    <div className="ch profile-line"><Face profile={profile} size="lg"/>
      <h2 title={profile.name}>{profile.name}</h2>
      <button className="ghost vis" data-tip="修改称呼与头像" onClick={()=>open('profile')}>修改</button>
    </div>
    <Row label={'待决定 '+inbox.total} icon="inbox" badge={<Icon name="right" size={14}/>}
      onClick={()=>go('now',undefined,'pending')}/>
    <Changes type="human"/>
  </>
}

export const settingTitles:Record<string,string>={
  appearance:'外观',phone:'手机访问','s-accounts':'模型账号','s-key':'签名密钥','s-host':'宿主与版本',login:'登录时启动',
}
export function Settings(){
  const {route,accounts,view,desktop,system,open,report,refresh,toast,go}=useWorkspace()
  const appearance=useAppearanceLabel()
  const key=view.approval?.key
  const enrolled=!!key?.public_key
  const lost=enrolled&&desktop?.keyAvailable===false
  const running=desktop?.status==='active'
  const state=desktop?stateNames[desktop.status]:'核对中'
  const login=desktop?.loginItem
  const status=lost?'密钥不可用':enrolled?'已登记':'未登记'
  useEffect(()=>{system()},[system,key?.generation])
  const entry=(id:string,icon:Parameters<typeof Row>[0]['icon'],c:string,sub:string)=>
    <Row label={settingTitles[id]} icon={icon} c={c} sub={sub}
      badge={<Icon name="right" size={15}/>} onClick={()=>go('settings','',id)}/>
  if(!route.item)return <div id="s-settings">
    <Head icon="sliders" c="#5f6f88" title="设置" sub="这台 Mac 上的 e0"/>
    <div className="sec">
      {entry('appearance','image','#ad4479',appearance)}
      <PhoneEntry/>
      {entry('s-accounts','cpu',color.blue,providers.map(p=>clientName(p)+' '+accountLabel(accounts[p]?.account)).join(' · '))}
      {entry('s-key','key',color.violet,status)}
      {entry('s-host','power',color.teal,[state,(desktop?.build||view.version?.current)?.slice(0,10)].filter(Boolean).join(' · '))}
      {entry('login','refresh',color.orange,login?({enabled:'已开启',disabled:'已关闭',development:'安装版可设置',failed:'登记未完成','requires-approval':'等待允许'})[login]:'核对中')}
    </div>
  </div>
  if(route.item==='appearance')return <AppearanceCard/>
  if(route.item==='login')return <Section title="登录时启动"><LoginItem/></Section>
  if(route.item==='s-accounts')return (
    <Section id="s-accounts" title="模型账号" right={<Recheck/>}>
      <Accounts mode="details"/>
    </Section>
  )
  if(route.item==='s-key')return (
    <Section title="签名密钥" id="s-key">
      <Row label="本机确认密钥" sub={desktop?.verification==='密码'?'用 Mac 登录密码确认':'用 Touch ID 确认 · 没有指纹时用登录密码'}
        icon={desktop?.verification==='密码'?'lock':'finger'} c={color.violet}
        badge={<span className={'chip '+(lost?'err':enrolled?'ok':'wait')}>{status}</span>}/>
      {enrolled && <div className="kv"><span>密钥</span><span>第 {key.generation} 把 · <span className="mono" title={key.public_key}>{key.public_key.slice(0,8)}…{key.public_key.slice(-6)}</span></span>
        <span>恢复码</span><span>本机只留校验值，无法从中还原</span></div>}
      {lost&&<p className="hint">这台 Mac 上的确认密钥已不可用，可以用恢复码登记一把新的。恢复码也找不到时，需要确认的改动会一直等待，其他工作照常进行；核心群配置仍可用本机编辑器修改。</p>}
      <div className="acts">{enrolled?<Fragment>
        {!lost&&<Confirm className="ghost" question="更换签名密钥？" accept="用旧密钥签名换钥"
          detail="在系统验证框中确认后换成新密钥，恢复码不变，尚未确认的改动需要重新确认。取消则保留当前密钥。"
          action={async()=>{
            const result=await window.e0.confirm({action:'rotate'})
            if(result.rejected)throw new Error('本机验证没有通过，密钥没有更换。')
            toast('密钥已更换，恢复码不变。还没确认的改动请用新密钥重新确认。')
            system()
            await refresh().catch(report)
          }}>更换密钥</Confirm>}
        <button className={lost?'btn pri':'ghost'} onClick={()=>open('recover')}>用恢复码登记</button>
      </Fragment>:<button className="btn pri" onClick={()=>open('enroll')}>登记签名密钥</button>}</div>
    </Section>
  )
  return <>
    <Section title="宿主与版本" id="s-host">
      <Row label="宿主" icon="power" c={color.teal} badge={<span className={'chip '+(running?'ok':'wait')}>
        {state}</span>}/>
      <div className="kv"><span>数据目录</span><span className="mono">{desktop?.directory||'未知'}</span>
        <span>本机接口</span><span>仅当前 Mac 用户</span></div>
      <Details values={{构建:desktop?.build??view.version?.current??'未知'}}/>
      <div className="acts">{running?<Confirm className="ghost danger" question="停止宿主？" accept="停止宿主"
        detail="团队停止领取新工作，在途动作处理完后保存可恢复位置。关闭窗口不需要停止宿主。"
        action={async()=>{await window.e0.background('stop');system()}}>停止宿主</Confirm>:
        (desktop?.status==='stopped'||desktop?.status==='disconnected')&&
        <ActionButton className="btn pri" action={async()=>{await window.e0.background('start');system()}}>启动宿主</ActionButton>}
        <button className="ghost" onClick={()=>go('build')}>版本与换版</button></div>
      <MacNotifications/>
    </Section>
  </>
}
