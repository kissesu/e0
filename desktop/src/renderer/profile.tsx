import { Fragment, useEffect, useRef, useState } from 'react'
import type { Catalogue, Provider } from '../api'
import { accountLabel, ActionButton, Confirm, Feedback, useSubmit, useWorkspace, type Profile } from './common'
import { Icon } from './icons'
import { color, Grow, Row, Section, Sheet, SheetBrand, Tile, vars } from './kit'
import { PendingChanges } from './approvals'
import { Changes } from './activity'

const swatches=['#6b9bff,#2b54d8','#3fd0bd,#0f8f88','#b39dff,#6a4ce2','#ffbd6b,#e0761f','#ff9cbf,#e24d8b','#5a6884,#1d2840']
export const hosts:Record<Provider,string>={codex:'Codex',claude:'Claude'}
export const providers:Provider[]=['codex','claude']

const shortName=(name:string)=>Array.from(name).slice(0,12).join('')
export function loadProfile():Profile {
  try{
    const {name,color,image}=JSON.parse(localStorage.getItem('e0.profile')||'{}')
    if(typeof name==='string' && name.trim())return {name:shortName(name.trim()),
      color:Number.isInteger(color)?color:0,image:typeof image==='string'&&/^data:image\/jpeg;base64,[A-Za-z0-9+/=]+$/.test(image)?image:undefined}
  }catch{/* 第一次使用或没有有效的本机称呼 */}
  return {name:'',color:0}
}
export function Face({profile:p,size=''}:{profile:Profile;size?:'lg'|'sm'|''}) {
  const initial=Array.from(p.name)[0]?.toUpperCase()
  return <span className={'av '+size} style={p.image?{backgroundImage:'url('+p.image+')'}:
    vars({'--g':'linear-gradient(145deg,'+(swatches[p.color]??swatches[0])+')'})}>
    {!p.image&&(initial||<Icon name="user" size={size==='lg'?20:14}/>)}</span>
}
export function ProfileSheet({first,save,close}:{first:boolean;save:(p:Profile)=>void;close:()=>void}) {
  const {profile}=useWorkspace()
  const [name,set]=useState(profile.name)
  const [image,upload]=useState(profile.image)
  const [selected,choose]=useState(profile.image?-1:profile.color)
  const source=useRef<HTMLInputElement>(null)
  const {busy,error,run}=useSubmit()
  const draft={name:name.trim(),color:selected,image:selected===-1?image:undefined}
  const finish=()=>{if(draft.name&&!busy)void run(async()=>{
    localStorage.setItem('e0.profile',JSON.stringify(draft));save(draft)
  })}
  return <Sheet title={first?'先设置一个称呼':'称呼与头像'} lock={first} close={close}>
    <SheetBrand step={first?1:undefined}/>
    <h1>{first?'先设置一个称呼':'称呼与头像'}</h1>
    <p className="lead">核心群在对话、决定和记录里都会这样称呼。</p>
    <label className="fld"><span>称呼</span><input id="sname" className="inp" data-focus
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
      <div className="pcore"><Tile icon="spark" solid size="sm"/>核心群</div>
    </div><Feedback error={error}/>
    <div className="sact">{!first&&<button className="secondary" onClick={close}>取消</button>}
      <button id="sgo" className="primary" disabled={busy||!draft.name} onClick={finish}>{first?'继续':'保存'}</button></div>
  </Sheet>
}

function Account({id,info,mode}:{id:Provider;info?:Catalogue;mode:'start'|'compact'|'details'}) {
  const {view,open,login,signingIn}=useWorkspace()
  const c=id==='codex'?color.ink:'#d5794d'
  const logged=info?.logged_in??info?.account.startsWith('已登录')
  const ready=!!(info?.available&&logged&&info.models.length)
  const observed=view.collaboration?.runs.some(r=>r.provider===id&&['answered','delivered'].includes(r.state))
  const summary=accountLabel(info?.account)+(info?.account_tag?' · '+info.account_tag:'')
  const status=<span className={'chip '+(ready?'ok':'wait')}>{!info?'核对中':ready?'可用':!info.available?'无法读取':logged?'无可用模型':'待登录'}</span>
  const client=id==='codex'?'Codex CLI':'Claude Code'
  const recovery=info&&!logged&&(info.available?<div className="acts">
    <button className="btn sm" disabled={!!signingIn} onClick={()=>login(id)}>
      {signingIn===id?'请在浏览器完成登录':'登录 '+hosts[id]}</button></div>:
    <p className="hint">请确认已从官方渠道安装 {client}，在本机打开并登录后重新核对。</p>)
  const signals=[logged,!!info?.models.length,info?.quota_known,observed]
  const labels=['登录','模型列表','可用额度','推理成功']
  const checks=<div className="p4">{labels.map((s,i)=><div className={signals[i]?'':'off'} key={s}
    title={signals[i]?'已核对':i===3?'还没有观察到成功的推理回执':i===2?'未上报':'未核对通过'}>
    <i/><span>{signals[i]?s:[logged===false?'未登录':'登录待核对','列表待核对','额度未上报','推理未观察'][i]}</span></div>)}</div>
  if(mode==='start')return <div className="pv2"><div className="ph2"><Tile icon="cpu" c={c}/>
    <div className="t"><b>{hosts[id]}</b><small>{id==='codex'?'Codex CLI':'Claude Code'} · {summary}</small></div>
    {status}</div>{checks}{recovery}</div>
  return <><Row label={mode==='compact'?hosts[id]+' · '+accountLabel(info?.account):hosts[id]}
    sub={mode==='compact'?(id==='codex'?'Codex CLI':'Claude Code')+(info?.models.length?' · '+info.models.filter(m=>m.id).length+' 个模型':''):summary} icon="cpu" c={c} badge={status} wrap={mode==='details'}
    onClick={()=>open('model',id)}/>{mode==='details'&&<>{checks}{recovery}</>}</>
}
export function Accounts({mode='compact'}:{mode?:'compact'|'details'|'start'}) {
  const {accounts,connect}=useWorkspace()
  useEffect(()=>{connect()},[connect])
  const rows=providers.map(id=><Account key={id} id={id} mode={mode} info={accounts[id]}/>)
  return mode==='start'?<div className="prov">{rows}</div>:<>{rows}</>
}
export function AccountSheet({prev,next}:{prev:()=>void;next:()=>void}) {
  const {view,accounts,connect}=useWorkspace()
  return <Sheet title="接入模型" size="mid" lock close={prev}>
    <SheetBrand step={2}/><h1>接入模型</h1><p className="lead">e0 使用本机已安装、已登录的官方客户端。登录状态、模型列表、可用额度和一次推理成功分别核对。</p>
    <Accounts mode="start"/>
    {providers.some(id=>accounts[id]&&!accounts[id]?.available)&&<div className="acts">
      <button className="ghost" onClick={()=>connect(true)}>重新核对</button></div>}
    <div className="kv" style={{margin:"-4px 0 18px"}}><span>计费</span><b>订阅 · 付费超额{view.default_grant.overage?'已授权':'未授权'}</b></div>
    <div className="sact"><button className="secondary" onClick={prev}>上一步</button><span className="sp"/>
      <button className="primary" onClick={next}>继续</button></div>
  </Sheet>
}

const stateNames={active:'正常',stopped:'已停止',stopping:'正在停止',disconnected:'连接中断',upgrading:'正在换版',starting:'启动中'}
export function Personal() {
  const {profile,view,desktop,system,open,connect,report,refresh,toast}=useWorkspace()
  const key=view.approval?.key
  const enrolled=!!key?.public_key
  const lost=enrolled&&desktop?.keyAvailable===false
  const running=desktop?.status==='active'
  useEffect(()=>{system()},[system,key?.generation])
  return <>
    <div className="ch"><Face profile={profile} size="lg"/><div><h2>{profile.name}</h2>
      <p>只和核心群直接对话 · 决定目标、授权、暂停与终止</p></div></div>
    <PendingChanges/>
    <Changes type="human"/>
    <Section title="称呼与头像"><div className="row"><Face profile={profile} size="sm"/><Grow label={profile.name}
      sub={profile.image?'本机图片':'首字头像'}/><button className="ghost vis" onClick={()=>open('profile')}>修改</button></div></Section>
    <Section title="模型账号" right={<button className="r" onClick={()=>connect(true)}>重新核对</button>}>
      <Accounts mode="details"/><div className="kv" style={{margin:"-4px 0 18px"}}><span>计费</span><b>订阅 · 付费超额{view.default_grant.overage?'已授权':'未授权'}</b>
        <span>切换</span><span>不自动换供应商、账号或 API Key</span></div></Section>
    <Section title="签名密钥" id="s-key">
      <Row label="本机安全隔区" sub={desktop?.verification==='密码'?'登录密码':'Touch ID · 无指纹时用登录密码'} icon="finger" c={color.violet}
        badge={<span className={'chip '+(lost?'err':enrolled?'ok':'wait')}>{lost?'密钥不可用':enrolled?'已登记':'未登记'}</span>}/>
      {enrolled && <div className="kv"><span>公钥</span><b className="mono">SE-P256 · {key.public_key.slice(0,8)}…{key.public_key.slice(-6)}</b>
        <span>代次</span><span>第 {key.generation} 代</span><span>恢复码</span><span>只存加盐慢哈希</span></div>}
      {lost&&<p className="hint">可用恢复码登记新密钥。两者都丢失时，受保护的改动会保持待确认，其他工作照常。本人仍可用本机编辑器修改核心群配置。</p>}
      <div className="acts">{enrolled?<Fragment>
        {!lost&&<Confirm className="ghost" question="更换签名密钥？" accept="用旧密钥签名换钥"
          detail="用当前密钥授权一把新密钥，恢复码保留。待确认的提议会换新的随机数，要用新密钥重新确认。"
          action={async()=>{
            const result=await window.e0.confirm({action:'rotate'})
            if(result.rejected)throw new Error('旧密钥验证未通过。')
            toast('密钥已更换，恢复码保留。待确认的改动须用新密钥签名。')
            system()
            await refresh().catch(report)
          }}>更换密钥</Confirm>}
        <button className={lost?'btn solid':'ghost'} onClick={()=>open('recover')}>用恢复码登记</button>
      </Fragment>:<button className="btn solid" onClick={()=>open('enroll')}>登记签名密钥</button>}</div>
    </Section>
    <Section title="本机">
      <Row label="本机后台" icon="power" c={color.teal} sub="e0d" badge={<span className={'chip '+(running?'ok':'wait')}>
        {desktop?stateNames[desktop.status]:'核对中'}</span>}/>
      <div className="kv"><span>数据目录</span><span className="mono">{desktop?.directory||'未知'}</span>
        <span>连接</span><span>e0.sock · 仅当前用户</span><span>构建</span>
        <span className="mono" title={desktop?.build}>{desktop?.build.slice(0,16)||'未知'}</span></div>
      <div className="acts">{running?<Confirm className="ghost" question="停止后台？" accept="停止后台"
        detail="团队停止领取新工作，在途动作处理完后保存可恢复位置。关闭窗口不需要停止后台。"
        action={async()=>{await window.e0.background('stop');system()}}>停止后台</Confirm>:
        (desktop?.status==='stopped'||desktop?.status==='disconnected')&&
        <ActionButton className="ghost" action={async()=>{await window.e0.background('start');system()}}>启动后台</ActionButton>}
        <button className="ghost" onClick={()=>window.e0.openMonitor({page:'versions'}).catch(report)}>版本与换版</button>
        <button className="ghost" onClick={()=>open('spec')}>设计规范</button></div>
    </Section>
  </>
}
