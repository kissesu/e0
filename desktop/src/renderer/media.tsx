import { useEffect, useRef, useState } from 'react'
import type { Media } from '../api'
import { Dialog, explain, Feedback, sizeText, useSubmit } from './common'
import { Chip, Icon } from './icons'

export const accept = 'image/png,image/jpeg,image/gif,image/webp,audio/*,video/*'
export const maximumSize = 32 * 1024 * 1024

export function validate(files: File[], current: Media[]) {
  if (files.length + current.length > 6) throw new Error('每条消息最多 6 件媒体')
  if ([...files, ...current].reduce((sum, f) => sum + f.size, 0) > maximumSize)
    throw new Error('每条消息的媒体总计不能超过 32 MiB')
  if (files.some(f => !/^(image\/(png|jpeg|gif|webp)$|audio\/|video\/)/.test(f.type)))
    throw new Error('请选择图片、音频或视频')
}

export async function stage(files: File[], current: Media[]) {
  validate(files, current)
  const added: Media[] = []
  try {
    for (const f of files) {
      const bytes = await f.arrayBuffer()
      added.push(await window.e0.stage({ name: f.name, type: f.type, bytes }))
    }
    return added
  } catch (error) {
    await Promise.allSettled(added.map(f => window.e0.discard(f.id)))
    throw error
  }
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

function Tile({ file, remove, busy }: { file: Media; remove?: (id: string) => void; busy?: boolean }) {
  const [open, setOpen] = useState(false)
  const [visible, setVisible] = useState(false)
  const ref = useRef<HTMLDivElement>(null)
  const image = file.type.startsWith('image/')
  const { url, error } = useObjectURL(file, open || (image && visible))
  const download = useSubmit()
  useEffect(() => {
    if (!image) return
    const observer = new IntersectionObserver(entries => setVisible(entries.some(e => e.isIntersecting)),
      { rootMargin: '160px' })
    observer.observe(ref.current!)
    return () => observer.disconnect()
  }, [image])
  return <div className="media-tile" ref={ref}>
    <button aria-label={'查看 ' + file.name} className="media-main" onClick={() => setOpen(true)}>
      {url && image ? <img alt={file.name} src={url}/> :
        <span className="media-symbol"><Icon name={image ? 'clip' : 'play'} size={17}/></span>}
      <span><b className="ellipsis">{file.name}</b><small>{sizeText(file.size)}</small></span>
    </button>
    {remove ? <button className="icb" disabled={busy} aria-label={'移除 ' + file.name}
      onClick={() => remove(file.id)}><Icon name="x" size={13}/></button> :
      file.status && <Chip state={file.status} small/>}
    {open && <Dialog title={file.name} className="preview" onClose={() => setOpen(false)}
      footer={<>
        <span className="l">{file.type} · {sizeText(file.size)}</span>
        {!remove && <button className="btn" disabled={download.busy} onClick={() =>
          download.run(() => window.e0.download(file.id))}><Icon name="dl" size={14}/>下载原件</button>}
        <button className="btn pri" onClick={() => setOpen(false)}>关闭</button>
      </>}>
      {url && (image ? <img alt={file.name} src={url}/> : file.type.startsWith('audio/') ?
        <audio src={url} controls/> : <video src={url} controls/>)}
      <Feedback error={error || download.error}/>
    </Dialog>}
  </div>
}

export function Files({ files, remove, busy }: {
  files: Media[]; remove?: (id: string) => void; busy?: boolean
}) {
  return <div className="media-list">
    {files.map(file => <Tile file={file} remove={remove} busy={busy} key={file.id}/>)}
  </div>
}
