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
  const s=Math.max(0,Math.floor((now-a.since)/1000))
  return <span className={'vtm '+(a.state==='waiting'?'wait':'do')}><i/>{a.state==='waiting'?'已 '+Math.max(1,Math.round(s/60))+' 分':Math.floor(s/60)+':'+String(s%60).padStart(2,'0')}</span>
}
