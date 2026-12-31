import { elapsed } from '../duration'
import { useEffect, useState } from 'react'
import type { MemberActivity, Role } from '../api'
import type { IconName } from '../renderer/icons'

export const roleIcon:Record<Role,IconName>={co:'route',re:'search',en:'code',ve:'shieldok',ch:'scan'}

export function Elapsed({activity:a}:{activity:MemberActivity}){
  const [now,tick]=useState(Date.now)
  useEffect(()=>{
    const timer=setInterval(()=>tick(Date.now()),1000)
    return ()=>clearInterval(timer)
  },[])
  return <span className={'vtm '+(a.state==='waiting'?'wait':'do')}><i/>{a.state==='waiting'?'已 ':''}{elapsed(now-a.since)}</span>
}
