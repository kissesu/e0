import { useState, type ReactNode } from 'react'
import { useWorkspace, type CardFilter, type CardSection } from './common'
import { Icon, type IconName } from './icons'
import { Filter, Pager } from './kit'
import './cards.css'

export const sectionTitles:Record<CardSection,string>={
  roster:'成员',assign:'负责的目标',model:'客户端与模型',config:'规范',handoffs:'交接记录',changes:'变更记录',mission:'使命',
  release:'释放记录',discussion:'群内交流',tasks:'任务',goal:'目标',understanding:'团队的理解',story:'来龙去脉',
  outputs:'成果',problems:'自我改进',commitments:'承诺',preferences:'偏好',
}

export function Entry({id,icon,label,value,section,onClick,hint}:{
  id?:string;icon:IconName;label:string;value:string|number;section?:CardSection;onClick?:()=>void;hint?:string
}){
  const {go,route}=useWorkspace()
  return <button id={id} className="card-entry" title={hint??String(value)}
    onClick={onClick??(()=>go(route.page,route.goal_id,route.item,section))}>
    <Icon name={icon}/><b>{label}</b><span>{value}</span><Icon name="right" size={13}/>
  </button>
}

export function Details({values}:{values:Record<string,string|number|undefined>}){
  const rows=Object.entries(values).filter(([,v])=>v!=null&&v!=='')
  return rows.length?<details className="body-details"><summary>详情</summary>
    {rows.map(([name,value])=><div key={name}>{name}　{value}</div>)}</details>:null
}

// 仅在当前导航栈内保留条件。离开对象重新进入时，新列表不会继承以前的查找词。
export function useCardFilter(key:string){
  const {route}=useWorkspace()
  const [filter,set]=useState<CardFilter>(()=>route.lists?.get(key)??{query:'',kind:'',page:0})
  const change=(patch:Partial<CardFilter>)=>{
    const next={...filter,page:0,...patch}
    route.lists?.set(key,next)
    set(next)
  }
  return [filter,change] as const
}

export function Controls({name,filter,change,choices,label}:{
  name:string;filter:CardFilter;change:(patch:Partial<CardFilter>)=>void;choices:Map<string,string>;label?:string
}){
  return <div className="card-controls">
    <Filter placeholder={'查找'+name} value={filter.query} set={query=>change({query})}/>
    <select aria-label={label??'筛选'+name} value={filter.kind} onChange={e=>change({kind:e.target.value})}>
      <option value="">全部</option>
      {Array.from(choices,([kind,title])=><option key={kind} value={kind}>{title}</option>)}
    </select>
  </div>
}

export function CardList<T>({name,rows,render,category,text,size=10,empty='暂无记录',group}:{
  name:string;rows:T[];render:(row:T)=>ReactNode;category:(row:T)=>string;text?:(row:T)=>string
  size?:number;empty?:string;group?:(rows:T[],row:(item:T)=>ReactNode)=>ReactNode
}){
  const [filter,change]=useCardFilter(name)
  const query=filter.query.trim().toLowerCase()
  const choices=new Map<string,string>()
  const matches=rows.filter(r=>{
    const kind=category(r)
    if(kind)choices.set(kind,kind)
    return (!filter.kind||kind===filter.kind)&&(!query||(text?text(r):JSON.stringify(r)).toLowerCase().includes(query))
  })
  const pages=Math.ceil(matches.length/size),page=Math.min(filter.page,Math.max(0,pages-1))
  const visible=matches.slice(page*size,(page+1)*size)
  return <>
    {(!!rows.length||!!filter.query||!!filter.kind)&&<Controls name={name} filter={filter} change={change} choices={choices}/>}
    {group?group(visible,render):visible.map(render)}
    {!visible.length&&<div className="hint">{query||filter.kind?'没有找到符合条件的记录':empty}</div>}
    <Pager page={page} pages={pages} set={page=>change({page})}/>
  </>
}
