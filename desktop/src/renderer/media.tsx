import { useEffect, useRef, useState } from 'react'
import type { Media } from '../api'
import { explain, Feedback, sizeText, stamp, time, useSubmit } from './common'
import { Icon } from './icons'
import { Sheet, SheetBrand, Tile } from './kit'

export const accept = 'image/png,image/jpeg,image/gif,image/webp,audio/*,video/*,application/json'
export const maximumSize = 32 * 1024 * 1024

export async function stage(file:File,current:Media[]) {
  if(current.length>=6)throw new Error('每条消息最多 6 件媒体')
  if(current.reduce((sum,f)=>sum+f.size,file.size)>maximumSize)
    throw new Error('每条消息的媒体总计不能超过 32 MiB')
  if(!/^(image\/(png|jpeg|gif|webp)$|audio\/|video\/|application\/json$)/.test(file.type))
    throw new Error('请选择图片、音频、视频或 JSON 文件')
  const bytes=await file.arrayBuffer()
  return window.e0.stage({name:file.name,type:file.type,bytes})
}

function useObjectURL(file: Media, needed: boolean) {
  const [url, setUrl] = useState('')
  const [error, setError] = useState('')
  useEffect(() => {
    if (!needed) { setUrl(''); setError(''); return }
    let usable = true
    let object = ''
    setError('')
    window.e0.media(file.id).then(data => {
      if (!usable) return
      object = URL.createObjectURL(new Blob([data.bytes], { type: data.type }))
      setUrl(object)
    }).catch(err => { if (usable) setError(explain(err)) })
    return () => {
      usable = false
      if (object) URL.revokeObjectURL(object)
    }
  }, [file.id, needed])
  return { url: needed ? url : '', error }
}

function MediaTile({file,remove,busy,at}:{file:Media;remove?:(id:string)=>void;busy?:boolean;at?:number}) {
  const [open,show]=useState(false)
  const [visible,setVisible]=useState(false)
  const [unplayable,fail]=useState(false)
  const [playing,play]=useState(false)
  const [duration,length]=useState<number>()
  const ref=useRef<HTMLDivElement>(null)
  const picture=file.type.startsWith('image/')
  const video=file.type.startsWith('video/')
  const audio=file.type.startsWith('audio/')
  const icon=picture?'image':video?'film':audio?'mic':'file'
  const delivered=file.status==='已交给模型'
  const analysis=file.status==='已有分析结果'&&!!file.analysis_receipt
  const [result,showResult]=useState<string>()
  useEffect(()=>{
    showResult(undefined)
    if(!open||!file.analysis_receipt)return
    let live=true
    window.e0.analysis(file.id,file.analysis_receipt).then(value=>{if(live)showResult(value)})
      .catch(reason=>{if(live)showResult('无法核对分析结果 · '+explain(reason))})
    return ()=>{live=false}
  },[open,file.id,file.analysis_receipt])
  const metadata=file.status==='元数据已交给模型'
  const {url,error}=useObjectURL(file,open||picture&&visible)
  const download=useSubmit()
  const bytes=sizeText(file.size)
  const hash=file.hash
  const tile=picture&&url&&!unplayable?<img alt={file.name} src={url} onError={()=>fail(true)}/>:<Icon name={icon}/>
  useEffect(()=>{
    if(!picture)return
    const observer=new IntersectionObserver(entries=>setVisible(entries.some(e=>e.isIntersecting)),{rootMargin:'160px'})
    observer.observe(ref.current!)
    return ()=>observer.disconnect()
  },[picture])
  const label='查看 '+file.name
  return <div ref={ref} className={remove?'att':'media-tile'}>
    {remove?<><button className="th2" aria-label={label} onClick={()=>show(true)}>{tile}</button>
      <button className="t" onClick={()=>show(true)} title={file.name}><b>{file.name}</b><small>{bytes} · 已暂存</small></button>
      <button className="x danger" disabled={busy} aria-label={'移除 '+file.name} onClick={()=>remove(file.id)}><Icon name="x" size={12}/></button></>:
      <button className={'mdi'+(picture||video?'':' file')} title={file.name} aria-label={label} onClick={()=>show(true)}>
        <span className="pv">{picture?tile:video?<span className="vid"><Icon name="play" size={25}/><em>{bytes}</em></span>:
          <><Tile icon={icon}/><span className="t"><b>{file.name}</b><small>{bytes}</small></span></>}</span>
        <span className="mst"><span><i className="on"/>已保存</span><em>·</em>
          <span><i className={delivered||metadata||analysis?'on':''}/>{delivered||analysis?'已交给模型':metadata?'仅元数据':'待交付'}</span>
          <span><i className={analysis?'on':''}/>{analysis?'已有分析结果':'暂无分析结果'}</span></span>
      </button>}
    {open&&<Sheet title={file.name} close={()=>{show(false);play(false)}} size="mid" light lock={download.busy}>
      <SheetBrand extra={at?'消息 '+time(at):'暂存'}/><h1>{file.name}</h1>
      <div className="file-preview">
        {!url&&!error?<small>正在读取原件</small>:unplayable||error?<small>无法预览原件</small>:
          picture?<img src={url} alt={file.name} onError={()=>fail(true)}/>:video?
            <><video controls={playing} src={url} preload="metadata"
              onLoadedMetadata={e=>{const n=e.currentTarget.duration;if(Number.isFinite(n))length(Math.round(n))}} onError={()=>fail(true)}/>
              {!playing&&<button className="vid" aria-label="播放原件" onClick={e=>{
                const el=e.currentTarget.previousElementSibling as HTMLVideoElement
                play(true);el.play().catch(()=>{fail(true);play(false)})
              }}><Icon name="play" size={25}/><em>{duration!=null?Math.floor(duration/60)+':'+String(duration%60).padStart(2,'0'):bytes}</em></button>}</>:audio?
            <audio controls src={url} onError={()=>fail(true)}/>:<><Tile icon={icon} size="lg"/><small>{file.type}</small></>}
      </div>
      <div className="facts">
        <div className="fact"><span className="yes"><Icon name="check" size={14}/></span>
          <span>{remove?'已暂存':'已保存原件'}</span><small title={hash}>{hash?'摘要 sha256:'+hash.slice(0,4)+'…'+hash.slice(-4)+' · ':''}{bytes}</small></div>
        <div className="fact"><span className={delivered||metadata||analysis?'yes':'unkn'}><Icon name={delivered||metadata||analysis?'check':'dot'} size={14}/></span>
          <span>{delivered||analysis?'原图已交给模型':metadata?'模型只收到文字和元数据':remove?'尚未发送':'还没有确认送达'}</span>
          {!delivered&&<small>原件留在本机</small>}</div>
        <div className="fact"><span className={analysis?'yes':'unkn'}><Icon name={analysis?'check':'dot'} size={14}/></span>
          <span>{video?'画面和声音的':audio?'声音的':picture?'图片的':'内容的'}分析结果</span><small>{analysis?file.analysis_by+' · '+stamp(file.analysis_at!):'还没有'}</small></div>
      </div>
      {analysis&&<p className="quote" style={{whiteSpace:'pre-wrap',overflowWrap:'anywhere'}}>{result??'正在核对分析结果'}</p>}
      <Feedback error={error||download.error}/>
      <div className="sact">{remove?<button className="secondary" onClick={()=>show(false)}>关闭</button>:<>
        <button className="secondary" disabled={download.busy} onClick={()=>download.run(()=>window.e0.reveal(file.id))}>在访达中显示</button>
        <span className="sp"/><button className="primary" disabled={download.busy} onClick={()=>download.run(()=>window.e0.download(file.id))}>
          <Icon name="download" size={15}/>下载原件</button></>}</div>
    </Sheet>}
  </div>
}
export function Files({files,remove,busy,at}:{files:Media[];remove?:(id:string)=>void;busy?:boolean;at?:number}) {
  const tiles=files.map(file=><MediaTile file={file} remove={remove} busy={busy} key={file.id} at={at}/>)
  return remove?<>{tiles}</>:<div className="md">{tiles}</div>
}
