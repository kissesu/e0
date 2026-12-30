import {createContext,useContext,useLayoutEffect,useState,type ReactNode} from 'react'
import {defaultLook,type Appearance,type EditLook} from '../appearance-api'
import {useWorkspace} from './common'
import {Icon} from './icons'
import {Section,vars} from './kit'

const initial:Appearance={...defaultLook,picture:'lake'}
const Preferences=createContext(initial)
// 保留原有配色值，深色预览和实际卡片用同一个颜色。
const darkColors:Record<string,string>={
  '#ffffff':'#212630','#f2f6ff':'#1e375b','#edf9fa':'#163e43',
  '#f4f1ff':'#382d53','#fff1f2':'#492937','#fff7e8':'#48371e',
}
const frame=()=>new Promise<void>(resolve=>requestAnimationFrame(()=>resolve()))
const release=(src:string)=>{if(src.startsWith('blob:'))URL.revokeObjectURL(src)}

// 背景先在内存里解码，再替换当前位图。拖动滑杆不会解码或再次传输图片。
export function AppearanceRoot({children}:{children:ReactNode}){
  const [look,show]=useState<Appearance>(initial)
  useLayoutEffect(()=>{
    const api=window.research??window.monitor??window.e0
    const root=document.documentElement
    let picture='',visible='',waiting:Promise<void>|undefined,active=true
    const apply=({data,...value}:Appearance)=>{
      const {bgColor,bgBlur,panelColor,panelAlpha,panelBlur}=value
      if(root.dataset.theme!==value.theme)root.dataset.theme=value.theme
      root.style.setProperty('--bg-color',bgColor)
      root.style.setProperty('--bg-blur',bgBlur+'px')
      root.style.setProperty('--panel-color',panelColor)
      root.style.setProperty('--dark-panel',darkColors[panelColor]??'')
      root.style.setProperty('--panel-alpha',String(panelAlpha/100))
      root.style.setProperty('--panel-blur',panelBlur+'px')
      show(value)
      const next=value.picture==='custom'
        ?data?URL.createObjectURL(new Blob([data.bytes],{type:data.type})):picture
        :value.picture==='lake'?'ice-lake.jpg':'none'
      if(next===picture)return
      // 正在解码的图片可能已被下一次选择替代。当前画面则保留到新图绘制完成。
      if(picture!==visible)release(picture)
      picture=next
      const update=(src:string)=>{
        if(!active||picture!==next)return
        if(src!==next)release(next)
        const previous=visible
        visible=src
        root.dataset.picture=src==='none'?'none':src==='ice-lake.jpg'?'lake':'custom'
        root.style.setProperty('--bg-image',src==='none'?'none':'url("'+src+'")')
        if(previous.startsWith('blob:'))void frame().then(frame).then(()=>release(previous))
      }
      if(next==='none'||!window.e0){update(next);waiting=undefined;return}
      const image=new Image()
      image.src=next
      waiting=image.decode().then(()=>update(next),()=>update('ice-lake.jpg'))
    }
    const stop=api.onAppearance?.(apply)
    void (async()=>{
      const value=await api.appearance?.().catch(()=>initial)
      if(!active)return
      if(!picture)apply(value??initial)
      await waiting
      // 真实节点或骨架以及背景至少提交一次绘制再请求主进程显示。
      await frame()
      await frame()
      if(active)await window.e0?.ready?.()
    })()
    return ()=>{
      active=false;stop?.()
      release(visible)
      if(picture!==visible)release(picture)
    }
  },[])
  return <Preferences.Provider value={look}>
    {window.e0&&<div id="backdrop" aria-hidden="true"/>}
    {children}
  </Preferences.Provider>
}

export function useAppearanceLabel(){
  const {theme,picture}=useContext(Preferences)
  return (theme==='dark'?'深色':'浅色')+' · '+({lake:'冰湖',none:'纯色',custom:'自选图片'})[picture]
}

export function AppearanceCard(){
  const prefs=useContext(Preferences)
  const {report}=useWorkspace()
  const [choosing,setChoosing]=useState(false)
  const change=(patch:EditLook)=>window.e0.editLook(patch).catch(report)
  const slider=(label:string,name:'bgBlur'|'panelBlur'|'panelAlpha')=>{
    const opacity=name==='panelAlpha',min=opacity?55:0,max=opacity?100:40
    return <label className="look-slider"><span>{label}</span>
      <input type="range" aria-label={label} min={min} max={max}
        style={vars({'--filled':(prefs[name]-min)*100/(max-min)+'%'})}
        value={prefs[name]} onChange={e=>void change({[name]:e.currentTarget.valueAsNumber})}/>
      <output>{prefs[name]}{opacity?'%':' px'}</output></label>
  }
  const choose=async()=>{
    setChoosing(true)
    try{await window.e0.choosePicture()}catch(error){report(error)}
    finally{setChoosing(false)}
  }
  return <Section title="外观" id="appearance" right={<button className="r" onClick={()=>change({reset:true})}>恢复默认</button>}>
    <div className="look">
      <div className="look-theme">主题<div className="seg" role="group" aria-label="主题">
        {(['light','dark'] as const).map(theme=><button key={theme} type="button" aria-pressed={prefs.theme===theme}
          onClick={()=>change({theme})}>{theme==='light'?'浅色':'深色'}</button>)}
      </div></div>
      <div className="look-picture">
        <div className="look-preview" aria-hidden="true"/>
        <div><b>{prefs.picture==='none'?'纯色背景':prefs.picture==='lake'?'冰湖':'自选图片'}</b>
          <div className="acts"><button className="btn pri" disabled={choosing} onClick={choose}>{choosing?'正在导入':'选择图片…'}</button>
            {prefs.picture!=='none'&&<button className="btn" onClick={()=>change({picture:'none'})}>不使用图片</button>}
            {prefs.picture!=='lake'&&<button className="btn" onClick={()=>change({picture:'lake'})}>恢复冰湖</button>}</div>
        </div>
        <label>背景色<input type="color" value={prefs.bgColor} onChange={e=>change({bgColor:e.target.value})}/></label>
      </div>
      <small>支持 JPG、PNG、WebP、HEIC，最大 20 MB</small>
      {slider('背景模糊','bgBlur')}
      <div className="look-panel"><span>弹层与卡片</span>
        {Object.entries(darkColors).map(([color,dark],i)=><button key={color} aria-label={'弹层配色 '+(i+1)}
          aria-pressed={prefs.panelColor===color} onClick={()=>change({panelColor:color})}>
          <i style={{backgroundColor:prefs.theme==='dark'?dark:color}}/>{prefs.panelColor===color&&<Icon name="check" size={14}/>}</button>)}
        <input aria-label="自定义弹层背景色" type="color" title="自定义弹层背景色" value={prefs.panelColor}
          onChange={e=>change({panelColor:e.target.value})}/>
      </div>
      {slider('弹层不透明度','panelAlpha')}
      {slider('弹层模糊','panelBlur')}
    </div>
  </Section>
}
