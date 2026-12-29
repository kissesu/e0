import { type KeyboardEvent, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { Catalogue, ModelChoice, Provider } from '../api'
import { accountSummary, Feedback, useSubmit, useWorkspace } from './common'
import { Icon, Logo } from './icons'
import { Sheet } from './kit'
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
  const {view,refresh,report,accounts,connect,limits,rechecking}=useWorkspace()
  const [query,filter]=useState('')
  const [highlight,point]=useState<string>()
  const list=useRef<HTMLDivElement>(null)
  const previous=useRef(new Map<string,string>())
  const [initial]=useState(view.model)
  const [provider, setProvider] = useState<Provider>(start==='codex'||start==='claude'?start:initial.provider)
  const [choices, setChoices] = useState<Partial<Record<Provider, ModelChoice>>>({ [initial.provider]: initial })
  const { busy, run, error, setError } = useSubmit()
  useEffect(()=>connect(false,provider),[connect,provider])
  const source=accounts[provider]
  const issue=source?.error||(source?.available===false?providers[provider]+' 当前不可用':
    source&&!source.models.length?providers[provider]+' 没有返回可用模型':'')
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
  const last=view.collaboration?.runs.find(run=>run.provider===provider&&source?.account_tag&&run.account_tag===source.account_tag&&run.model)
  const invalid=(id:string)=><div className="model-lost on" data-model={!model?id:undefined}
    data-effort={model?id:undefined} role="status">
    <Icon name="warn" size={14}/><b>{id||'自动选型'}</b><span>{mismatch}</span></div>
  const term=query.trim().toLowerCase()
  const rows=source?.models.filter(m=>[m.id||'自动选型',m.name].some(s=>s.toLowerCase().includes(term)))??[]
  const active=rows.find(m=>m.id===highlight)??rows.find(m=>m===model)??rows[0]
  const keys=(event:KeyboardEvent)=>{
    if(event.nativeEvent.isComposing||busy)return
    if(event.key==='Escape'&&query){
      event.preventDefault()
      filter('')
      point(undefined)
      return
    }
    if(!active||issue)return
    if(event.key==='ArrowDown'||event.key==='ArrowUp'){
      event.preventDefault()
      const i=(rows.indexOf(active)+(event.key==='ArrowDown'?1:-1)+rows.length)%rows.length
      point(rows[i].id)
      if(!(event.target instanceof HTMLInputElement))
        list.current?.querySelectorAll<HTMLButtonElement>('[data-model]')[i]?.focus()
    }else if(event.key==='Enter'&&event.target instanceof HTMLInputElement){
      event.preventDefault()
      setModel(active.id)
      filter('')
      point(active.id)
    }
  }
  useLayoutEffect(()=>{
    list.current?.querySelector('[data-point]')?.scrollIntoView({block:'nearest'})
  },[active?.id,term,provider])
  const levels=model?.efforts.filter(e=>e.id!=='persistent')??[]
  const persistent=model?.efforts.find(e=>e.id==='persistent')
  const working=effort?.id==='persistent'
  const scope=provider+'/'+choice?.model
  const held=working?levels.find(e=>e.id===previous.current.get(scope))??levels.find(e=>e.id===model?.default_effort)??levels[0]:effort
  const index=levels.findIndex(e=>e===held)
  const change=(id:string)=>{
    if(!choice)return
    if(id==='persistent'&&held)previous.current.set(scope,held.id)
    setChoice({...choice,effort:id})
  }
  const label=(e:typeof levels[number])=>e.label||effortLabel(e.id)
  const locked=busy||!!issue
  const level=(id?:string)=>id?effortLabel(id):'默认'
  return <Sheet title="客户端、模型与思考深度" size="mid" close={close} lock={busy}>
    <div className="model-picker">
      <header><Logo size={24}/><h1>模型与思考深度</h1><small>核心群 · 下次工作生效</small></header>
      {initial.rev!==view.model.rev&&<div className="cons soft" role="status"><Icon name="warn"/><span>
        另一处已切换到 {providers[view.model.provider]} · {view.model.model||'自动选型'} · {view.model.effort||'原生默认'}</span></div>}
      <div className="model-account">
        <div className="seg l" aria-label="客户端">{available.map(id=><button key={id} className={'client '+(provider===id?'on':'')} aria-pressed={provider===id}
          disabled={busy} onClick={()=>{if(id!==provider){setError('');setProvider(id);filter('');point(undefined)}}}>
          <ClientMark id={id} size={15}/>{providers[id]}</button>)}</div>
        <small role="status">{accountSummary(source,false,limits)}</small>
      </div>
      <div className="model-find">
        <Icon name="search" size={17}/>
        <input data-focus type="text" placeholder="搜索模型" aria-label="搜索模型" value={query} onKeyDown={keys}
          aria-controls="model-rows" aria-activedescendant={active?'model-'+rows.indexOf(active):undefined}
          onChange={e=>{filter(e.target.value);point(undefined)}} disabled={busy}/>
        {query&&<button aria-label="清除搜索" onClick={()=>{filter('');point(undefined)}}><Icon name="x" size={14}/></button>}
        <button aria-label="重新读取模型列表" data-tip="重新读取模型列表" aria-busy={!!rechecking[provider]} disabled={busy||source?.checking||!!rechecking[provider]}
          onClick={()=>{setError('');connect(true,provider)}}><Icon name="refresh" size={16}/></button>
      </div>
      {source&&choice&&!model&&mismatch&&invalid(choice.model)}
      <div id="model-rows" role="radiogroup" aria-label="模型" ref={list} onKeyDown={keys}>
        {rows.map((m,i)=><button key={m.id} id={'model-'+i} role="radio" aria-checked={model===m} className={model===m?'on':''}
          data-point={active===m||undefined} tabIndex={active===m?0:-1} data-model={m.id}
          onClick={()=>{setModel(m.id);point(m.id);filter('')}} disabled={locked} onFocus={()=>point(m.id)}
          data-tip={m.inputs?.map(c=>c==='text'?'文字':c==='image'?'图像':c).join(' · ')}>
          <ClientMark id={provider} size={15}/><b>{m.id||'自动选型'}</b>
          <small>{[m.id?m.name!==m.id&&m.name:'由客户端选择',m.default&&'默认'].filter(Boolean).join(' · ')}</small>
          {model===m&&<Icon name="check" size={17} weight={2.5}/>}
        </button>)}
        {source&&term&&!rows.length&&!issue&&<p>没有匹配的模型</p>}
      </div>
      {model&&choice&&<div className="effort-picker">
        {!effort&&mismatch&&invalid(choice.effort)}
        {levels.length>0&&<div className="effort-head">思考深度
          {levels.length===1?<button data-effort={levels[0].id} className={index===0?'on':''} disabled={locked||working}
            onClick={()=>change(levels[0].id)}><b>{label(levels[0])}</b></button>
            :<b>{held?label(held):'请选择'}</b>}</div>}
        {levels.length>1&&<div className="effort-rail" data-unset={index<0||undefined}>
          <div className="effort-track">
            <i style={{width:100*Math.max(0,index)/(levels.length-1)+'%'}}/>
            {levels.map(e=><span key={e.id}/>)}
            <input type="range" min={0} max={levels.length-1} step={1} value={Math.max(0,index)}
              aria-label="思考深度" aria-valuetext={held?label(held):'请选择'} disabled={locked}
              onChange={e=>change(levels[e.target.valueAsNumber].id)}
              onKeyDown={e=>{
                if((index<0||working)&&['Home','End'].includes(e.key)){
                  e.preventDefault()
                  change(levels[e.key==='Home'?0:levels.length-1].id)
                }
              }}
              onClick={e=>{if(index<0||working)change(levels[e.currentTarget.valueAsNumber].id)}}/>
          </div>
          <div className="effort-stops">
            {levels.map(e=><button key={e.id} data-effort={e.id} data-tip={e.description} aria-pressed={effort===e}
              className={effort===e?'on':''} disabled={locked} onClick={()=>change(e.id)}><b>{label(e)}</b></button>)}
          </div>
        </div>}
        {persistent&&<button className="effort-mode" role="switch" aria-checked={working}
          data-effort={persistent.id} disabled={locked||working&&!held} onClick={()=>change(working&&held?held.id:persistent.id)}>
          <b>{label(persistent)}</b><i aria-hidden="true" className={'tog'+(working?' on':'')}/></button>}
        {effort?.description&&<small className="effort-note">{effort.description}</small>}
      </div>}
      <div className="rq"><span>已保存</span><b>{[providers[initial.provider],initial.model||'自动选型',level(initial.effort)].join(' · ')}</b>
        {last&&<><span>最近运行</span><b>{[providers[provider],last.model,last.effort&&level(last.effort)].filter(Boolean).join(' · ')}</b></>}
      </div>
      <Feedback error={issue||error}/>
    </div>
    <div className="sact">
      {preset&&preset.effort&&!issue&&<button className="lk" style={{marginRight:'auto'}} disabled={busy}
        onClick={()=>{setChoice(preset);point(preset.model);filter('')}}>恢复默认</button>}
      <button className="secondary" disabled={busy} onClick={close}>取消</button>
      <button className="primary" disabled={locked||!model||!effort} onClick={save}>保存</button></div>
  </Sheet>
}
