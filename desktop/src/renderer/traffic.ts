import { plainLine } from './body'
import type { GroupLink } from '../api'
import type { NetEdge } from '../monitor-api'

export function pair(a:string,b:string){return 'link:'+JSON.stringify([a,b].sort())}
export function messageHint(item:GroupLink|NetEdge|undefined,period?:string){
  if(!item)return period
  return [item.count+' 条消息',period,item.latest&&plainLine(item.latest)].filter(Boolean).join(' · ')
}
