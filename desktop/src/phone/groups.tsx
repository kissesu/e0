import { Fragment, useLayoutEffect, useRef } from 'react'
import type { LiveGroup } from '../api'
import { LiveCard } from '../live/live'
import { Tile } from '../renderer/kit'
import { goalColor } from '../renderer/marks'
import { query, type Snapshot } from './session'

export default function Groups({view,filter}:{view:Snapshot;filter:string}){
  const {cards}=view
  const list=useRef<HTMLDivElement>(null)
  useLayoutEffect(()=>{
    const group=query.get('group')
    const target=group&&[...list.current!.querySelectorAll<HTMLElement>('[data-g]')].find(el=>el.dataset.g===group)
    if(target)target.scrollIntoView({block:'center'})
    else list.current!.scrollTop=0
  },[filter])
  const render=(c:LiveGroup)=><LiveCard group={c} key={c.id} phone index={cards.indexOf(c)}/>
  const services=cards.filter(c=>c.kind==='service')
  return <div className="lv" ref={list}>
    {!filter&&cards.filter(c=>c.kind==='core').map(render)}
    {view.goals.filter(g=>!filter||g.id===filter).map(g=>{
      const work=cards.filter(c=>c.kind==='work'&&c.goal_id===g.id)
      if(!filter&&!work.length)return null
      return <Fragment key={g.id}><div className="gh"><Tile icon="frame" c={goalColor(g.id)} size="sm"/>{g.name}
        <small>{g.status} · {work.length} 个群</small></div>
        {work.map(render)}{!work.length&&<div className="empty">这个目标还没有在场的工作群</div>}</Fragment>
    })}
    {!filter&&!!services.length&&<><div className="gh"><Tile icon="inbox" c="#5f6f88" size="sm"/>服务群<small>不属于任何目标</small></div>{services.map(render)}</>}
  </div>
}
