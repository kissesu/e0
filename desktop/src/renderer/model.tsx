import { useEffect, useState } from 'react'
import type { Catalogue, ModelChoice, Provider } from '../api'
import { accountLabel, explain, Feedback, useSubmit, useWorkspace } from './common'
import { Icon } from './icons'
import { Sheet, SheetBrand } from './kit'
import { ClientMark } from './marks'
import { effortLabel } from './canvas'

const providers: Record<Provider, string> = { codex: 'Codex', claude: 'Claude' }

function nativeEffort(model: Catalogue['models'][number], preferred?: string) {
  return model.efforts.find(e => e.id === preferred)?.id
    ?? model.efforts.find(e => e.id === model.default_effort)?.id
    ?? (model.efforts.length === 1 ? model.efforts[0].id : '')
}

function defaults(source: Catalogue, rev: number): ModelChoice | undefined {
  const model = source.models.find(m => m.id === '') ?? source.models.find(m => m.default)
    ?? (source.models.length === 1 ? source.models[0] : undefined)
  if (!model) return
  const effort = nativeEffort(model, source.provider === 'codex' && !model.id ? 'low' : undefined)
  return { provider: source.provider, model: model.id, effort, rev }
}

export function ModelSettings({ start, close }: { start?:string; close: () => void }) {
  const {view}=useWorkspace()
  const [initial]=useState(view.model)
  const { refresh, report } = useWorkspace()
  const [provider, setProvider] = useState<Provider>(start==='codex'||start==='claude'?start:initial.provider)
  const [choices, setChoices] = useState<Partial<Record<Provider, ModelChoice>>>({ [initial.provider]: initial })
  const [catalogue, setCatalogue] = useState<Catalogue>()
  const [fetchId, setFetchId] = useState(0)
  const [issue, setIssue] = useState('')
  const { busy, run, error, setError } = useSubmit()
  useEffect(() => {
    let live = true
    setCatalogue(undefined)
    setIssue('')
    window.e0.models(provider)
      .then(c => {
        if (!live) return
        if (c.provider !== provider) throw new Error('读到的模型列表不属于所选客户端，请刷新重试')
        setCatalogue(c)
        setIssue(c.error || (c.available === false ? providers[provider] + ' 当前不可用'
          : !c.models.length ? providers[provider] + ' 没有返回可用模型' : ''))
      })
      .catch(err => { if (live) setIssue(explain(err)) })
    return () => { live = false }
  }, [provider, fetchId])

  const source = catalogue?.provider === provider ? catalogue : undefined
  const preset = source && defaults(source, initial.rev)
  const choice = choices[provider] ?? preset
  const model = source?.models.find(m => m.id === choice?.model)
  const effort = model?.efforts.find(level => level.id === choice?.effort)
  const mismatch = source && choice && (!model || !effort)
    ? !model ? '已选模型当前不可用' : !model.efforts.length ? '当前模型没有返回可用的思考选项'
      : choice.effort ? '当前模型不再支持已选思考选项' : '' : ''
  const setChoice = (next: ModelChoice) => {
    setError('')
    setChoices(current => ({ ...current, [provider]: next }))
  }
  const setModel = (value: string) => {
    const next = source?.models.find(m => m.id === value)
    if (!next) return
    setChoice({ provider, model: value, effort: nativeEffort(next, choice?.effort), rev: initial.rev })
  }
  const save = () => run(async () => {
    if (!choice || !model || !effort || issue) return
    await window.e0.setModel(choice)
    close()
    refresh().catch(report)
  })
  const available = Object.keys(providers) as Provider[]
  const last=view.collaboration?.runs.find(run=>run.provider===provider&&run.model)
  const invalid=(id:string)=><button className="opt bad on" data-model={!model?id:undefined}
    data-effort={model?id:undefined} disabled style={{opacity:1}}>
    <span className="ck"><Icon name="warn" size={11}/></span>
    <span className="t"><b className="mono">{id||'自动选型'}</b>
      <small>{mismatch}。原设置保留，选一个新的再保存。</small></span></button>
  const level=(id?:string)=>id?effortLabel(id)+(effortLabel(id)!==id?'（'+id+'）':''):'默认'
  return <Sheet title="客户端、模型与思考深度" size="mid" close={close} lock={busy}>
    <SheetBrand extra="核心群"/>
    <h1>客户端、模型与思考深度</h1>
    <p className="lead">核心群的成员共用这一组设置，从下一项工作开始生效，已经开始的工作不受影响。每一档都能使用客户端自带的工具、MCP 和子代理。</p>
    {initial.rev!==view.model.rev&&<div className="cons soft" role="status"><Icon name="warn"/><span>
      另一处已经修改模型配置，当前为 {providers[view.model.provider]} · {view.model.model||'自动选型'} · {view.model.effort||'原生默认'}。这里的选择已保留。</span></div>}
    <div className="ogrp"><h4>客户端{source?.account&&<small>{accountLabel(source.account)}</small>}</h4>
      <div className="seg l">{available.map(id=><button key={id} className={'client '+(provider===id?'on':'')} aria-pressed={provider===id}
        disabled={busy} onClick={()=>{setError('');setProvider(id)}}><ClientMark id={id} size={14}/>{providers[id]}</button>)}</div></div>
    <div className="ogrp" role="radiogroup" aria-label="模型"><h4>模型 <small role="status">{source
      ?'已读取 '+source.models.filter(m=>m.id).length+' 个模型':issue||'正在读取'}</small>
      <button className="lk" aria-label="重新读取模型列表" title="重新读取模型列表" disabled={busy} onClick={()=>{setError('');setFetchId(n=>n+1)}}>
        <Icon name="refresh" size={13}/></button></h4>
      {source&&choice&&!model&&mismatch&&invalid(choice.model)}
      {source?.models.map(m=><button key={m.id} className={'opt'+(model===m?' on':'')} role="radio" aria-checked={model===m}
        data-model={m.id} onClick={()=>setModel(m.id)} disabled={busy||!!issue}>
        <span className="ck rd"/>
        <span className="t"><b className="mono">{m.id||'自动选型'}</b>
          <small>{m.id?m.name:'由客户端按任务挑选模型'}{m.default?' · 默认模型':''}</small></span>
        <span className="caps">{m.inputs?.map(c=><span key={c} className="chip">{c==='text'?'文字':c==='image'?'图像':c}</span>)}</span>
      </button>)}</div>
    {[false,true].map(mode=>{
      const levels=model?.efforts.filter(e=>(e.id==='persistent')===mode)
      if(!model||!choice||mode&&!levels?.length)return null
      return <div className="ogrp" key={String(mode)} role="radiogroup" aria-label={mode?'工作方式':'思考深度'}>
        <h4>{mode?'工作方式':'思考深度'} <small>{mode?'与思考深度分开':'只列出这个模型支持的选项'}</small></h4>
        {!mode&&!effort&&mismatch&&invalid(choice.effort)}
        {levels?.map(e=><button key={e.id} className={'opt'+(effort===e?' on':'')} role="radio" aria-checked={effort===e}
          data-effort={e.id} disabled={busy||!!issue} onClick={()=>setChoice({...choice,effort:e.id})}>
          <span className="ck rd"/>
          <span className="t"><b>{e.label||'原生选项'} <span className="idf">{e.id}</span></b><small>{e.description}</small></span>
        </button>)}
      </div>
    })}
    <div className="rq">
      <span>已保存的设置</span><b>{initial.provider===provider?[providers[provider],initial.model||'自动选型',level(initial.effort)].join(' · '):'还没有为 '+providers[provider]+' 保存设置'}</b>
      <span>最近一次实际运行</span><b>{last?[providers[provider],last.model,last.effort?level(last.effort):'思考深度未上报'].join(' · '):'还没有运行记录'}</b>
    </div>
    <Feedback error={issue||error}/>
    <div className="sact">
      {preset&&preset.effort&&!issue&&<button className="lk" style={{marginRight:'auto'}} disabled={busy}
        onClick={()=>setChoice(preset)}>恢复默认</button>}
      <button className="secondary" disabled={busy} onClick={close}>取消</button>
      <button className="primary" disabled={busy||!model||!effort||!!issue} onClick={save}>保存</button></div>
  </Sheet>
}
