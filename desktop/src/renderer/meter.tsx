import { Fragment, useEffect, useMemo, useState, type ReactNode } from 'react'
import type { Meter, Provider } from '../api'
import { explain, roles, stamp, time } from './common'
import { color, List, Pop, Tile, vars } from './kit'
import { Icon } from './icons'
import { ClientMark, clientName } from './marks'
import { amountLabel, basis, breakdown, money, sumSpend } from './spend'
import './spend.css'

type Hour=Meter['hours'][number]
type Metric='usd'|'tokens'|'requests'
type Part=Metric|'input'|'output'|'cached'
type Choose=(group:string,member:string)=>void
type GroupNames={id:string;name:string}[]
type Roster={id:string;name?:string;role:string}[]
type Range=1|7|30
// 每个客户端一组色：OpenAI 用蓝绿，Claude 用陶土橙，两组在色弱下仍能分开。
const hues:Record<Provider,string[]>={codex:['#0072B2','#56B4E9','#009E73','#0B4F6C'],claude:['#D97757','#A8492B','#E9B096','#7A2E17']}
const requests=(n:number|null)=>n==null?'未上报':n.toLocaleString('en-US')
function count(value:number|null){
  if(value==null)return '未上报'
  const n=Math.round(value)
  if(n<1000)return String(n)
  const scale=n>=1_000_000?1_000_000:1000
  const v=n/scale
  return v.toFixed(v>=100?0:v>=10||scale===1000?1:2)+(scale===1000?'K':'M')
}
const share=(n:number|null,d:number|null,precision=0)=>d&&n!=null?(n/d*100).toFixed(precision)+'%':'—'
const label=(n:number|null,m:Metric)=>m==='usd'?money(n):m==='requests'?requests(n):count(n)
const weekday=(d:Date)=>'周'+'日一二三四五六'[d.getDay()]
function reset(at:number,end:number){
  const mins=Math.max(0,Math.round((end-at)/60000))
  return mins<1440?Math.floor(mins/60)+' 小时 '+mins%60+' 分后重置':weekday(new Date(end))+' '+time(end)+' 重置'
}
function sum(rows:Hour[],key:Part) {
  let out=0
  for(const row of rows){
    const value=row[key]
    if(value==null)return null
    out+=value
  }
  return out
}
function period(at:number,span:number) {
  const d=new Date(at)
  d.setDate(d.getDate()-span+1);d.setHours(0,0,0,0)
  return d.getTime()
}
function compare(data:Meter,range:Range,rows:Hour[]){
  const at=data.as_of
  const prior=data.hours.filter(r=>r.at>=period(at,range*2)&&r.at<period(at,range))
  const before=range===1?data.yesterday:prior.length?sumSpend(prior):null
  const when=range===1?'昨天此时 ':'上期 '
  if(!before)return when+'未观察'
  const current=sum(rows,'usd')
  if(!before.usd||current==null)return when+amountLabel(before)
  const change=Math.round(100*(current/before.usd-1))
  return when+money(before.usd)+' · '+(change>0?'↑':change<0?'↓':'')+Math.abs(change)+'%'
}
function savings(rows:Hour[]){
  let saved=0
  for(const r of rows){
    if(r.cached===0)continue
    if(!r.rates||r.cached==null||r.usd==null)return null
    saved+=r.cached*(r.rates[0]-r.rates[1])/1_000_000
  }
  return saved>0?saved:null
}
function summarize(rows:Hour[]){
  const input=sum(rows,'input'),cached=sum(rows,'cached')
  return {input,cached,requests:sum(rows,'requests')!,tokens:sum(rows,'tokens'),...sumSpend(rows),
    output:sum(rows,'output'),hit:share(cached,input,1)}
}
const modelKey=(r:Hour)=>r.provider+'|'+r.model
const modelName=(r:Hour)=>r.model||clientName(r.provider)+' · 模型未上报'
function palette(rows:Hour[],history:Hour[]){
  // 取可切换范围内的同一份模型顺序，切换日期或改变用量不会给现有序列换色。
  const models=[...new Set(history.map(modelKey))].sort().reverse()
  const seen:Record<string,number>={}
  return models.flatMap(id=>{
    const provider=id.split('|')[0] as Provider
    const n=seen[provider]=(seen[provider]??-1)+1
    const entries=rows.filter(r=>modelKey(r)===id)
    const list=hues[provider]??hues.codex
    return entries.length?[{id,provider,c:list[n%list.length],name:modelName(entries[0]),entries,summary:summarize(entries)}]:[]
  })
}
type Series=ReturnType<typeof palette>

export function useMeter(source:'work'|'mon',cursor?:number) {
  const [data,set]=useState<Meter>()
  const [error,failed]=useState('')
  useEffect(()=>{
    let live=true,running=false,queued=false
    const read=async()=>{
      if(!live||document.hidden&&data)return
      if(running){queued=true;return}
      running=true
      try{
        const value=source==='work'?await window.e0.meter():await window.monitor.query({kind:'meter'})
        if(live){set(value);failed('')}
      }catch(e){if(live)failed(explain(e))}
      finally{running=false;if(live&&queued){queued=false;debounce()}}
    }
    let timer:number|undefined
    const debounce=()=>{if(!timer)timer=window.setTimeout(()=>{timer=undefined;void read()},400)}
    const stop=source==='work'?window.e0.subscribe(event=>{
      if(['usage','limits','identity','reconnect'].includes(event.kind))debounce()
    }):undefined
    void read()
    const interval=setInterval(read,60_000)
    document.addEventListener('visibilitychange',debounce)
    return ()=>{live=false;stop?.();clearInterval(interval);clearTimeout(timer);document.removeEventListener('visibilitychange',debounce)}
  },[source,cursor])
  return {data,error}
}

export function MeterButton({data,open}:{data?:Meter;open:()=>void}){
  const points=data?.minutes.slice(-30)??[]
  const low=Math.min(...points),span=Math.max(...points)-low||1
  const y=(n:number)=>17-(n-low)/span*14
  const spark=points.some(Boolean)?points.map((n,i)=>{
    const x=i*2
    return i?`C${x-1} ${y(points[i-1])} ${x-1} ${y(n)} ${x} ${y(n)}`:`M0 ${y(n)}`
  }).join(' '):'M1 15H57'
  const today=data?.hours.filter(r=>r.at>=period(data.as_of,1))??[]
  return <button id="meter" className={'pill'+(!data?.hours.length&&!points.some(Boolean)?' empty':'')} onClick={open} aria-label="用量与花费">
    <span className="rt" id="mrt">实时 {data?count(points.at(-1)??null):'—'}/分</span>
    <svg id="mspark" width="58" height="20" aria-hidden="true">
      <defs><linearGradient id="meter-fill" x1="0" y1="0" x2="0" y2="1">
        <stop stopColor={color.blue} stopOpacity=".22"/><stop offset="1" stopColor={color.blue} stopOpacity="0"/>
      </linearGradient></defs>
      {points.some(Boolean)&&<path d={spark+'V20H0Z'} fill="url(#meter-fill)"/>}
      <path d={spark} fill="none" strokeLinecap="round" stroke={points.some(Boolean)?color.blue:'#b1bfd5'} strokeWidth="1.5"/></svg>
    <small>今日</small><b id="mday">{data?money(sum(today,'usd')):'—'}</b></button>
}

function Chart({models,metric,range,at,hot}:{models:Series;metric:Metric;range:Range;at:number;hot?:string}) {
  const [over,set]=useState<number>()
  const entries=useMemo(()=>Array.from({length:range===1?24:range},(_,i)=>{
    const start=period(at,range===1?1:range-i)
    const d=new Date(start)
    if(range===1)d.setHours(i)
    const slot=(r:Hour)=>range===1?new Date(r.at).getHours()===i:period(r.at,1)===start
    const items=models.map(m=>{
      const rows=m.entries.filter(slot)
      return {...m,v:sum(rows,metric),spend:metric==='usd'?sumSpend(rows):undefined}
    })
    const hour=String(i).padStart(2,'0')+':00'
    const date=d.getMonth()+1+'/'+d.getDate()
    const axis=range===1?(i%6?'':hour):i===range-1?'今天':range===7?weekday(d):i%5?'':date
    const name=range===1?'今天 '+hour+'–'+String((i+1)%24).padStart(2,'0')+':00':date+' · '+weekday(d)
    const total=items.reduce((n,r)=>n+(r.v??0),0)
    const summary=items.some(r=>r.v==null)?null:total
    return {items,name,axis,total,summary:metric==='usd'?amountLabel(sumSpend(items.map(r=>r.spend!))):label(summary,metric)}
  }),[models,metric,range,at])
  const max=Math.max(...entries.map(v=>v.total),metric==='usd'?.01:1)*1.06
  const base=10**Math.floor(Math.log10(max)),top=base*([1,2,2.5,5].find(n=>base*n>=max)??10)
  const tick=(n:number)=>metric==='usd'?'$'+Number(n.toFixed(n<.01?3:2)):count(n)
  const w=630/entries.length,bw=Math.min(24,w*.62)
  const left=over!=null&&over>=entries.length/2
  const edge=46+w*((over??0)+(left?0:1))
  return <div className="chart-wrap"><svg id="uchart" aria-label="按模型堆叠的用量" viewBox="0 0 680 172"
    onPointerLeave={()=>set(undefined)}>
    {[0,.5,1].map(f=><Fragment key={f}><line x1="46" x2="676" y1={150-142*f} y2={150-142*f} stroke={f?'#e8edf5':'#cfd9e8'}/>
      <text className="ax" x="38" y={153-142*f} textAnchor="end">{tick(top*f)}</text></Fragment>)}
    {entries.map(({items,axis},i)=>{
      const cx=46+w*(i+.5),x=cx-bw/2
      const bars=items.filter(m=>m.v!=null&&m.v>0)
      let y=150
      return <g key={i}>
        {bars.map((m,j)=>{
          const height=m.v!/top*142
          y-=height
          const style={fill:m.c,opacity:hot&&hot!==m.id?.2:1}
          if(j!==bars.length-1)return <rect key={m.id} className="segment" x={x} y={y+Math.min(2,height*.4)}
            width={bw} height={Math.max(height*.6,height-2)} {...style}/>
          const r=Math.min(4,height,bw/2)
          return <path key={m.id} className="segment" d={`M${x} ${y+height}V${y+r}Q${x} ${y} ${x+r} ${y}H${x+bw-r}Q${x+bw} ${y} ${x+bw} ${y+r}V${y+height}Z`} {...style}/>
        })}
        {axis&&<text className="ax" x={cx} y="166" textAnchor="middle">{axis}</text>}
        <rect x={46+w*i} width={w} y="8" height={142} rx="6" fill={over===i?'#2b64fa10':'transparent'} onPointerEnter={()=>set(i)}/>
      </g>
    })}</svg>
    {over!=null&&entries[over]&&<div className="chart-tip" style={{left:`calc(${edge/680*100}% + ${left?-8:8}px)`,translate:left?'-100%':'0'}}>
      <b>{entries[over].name}</b>{entries[over].items.toReversed().map(m=><div key={m.id}>
        <i className="sq" style={vars({'--c':m.c})}/>{m.name}<span>{m.spend?amountLabel(m.spend,true):label(m.v,metric)}</span></div>)}
      <div className="sum">合计<span>{entries[over].summary}</span></div></div>}</div>
}
function Quota({data,id}:{data:Meter;id:Provider}) {
  const limits=data.limits.filter(l=>l.provider===id).sort((a,b)=>b.at-a.at)
  const account=limits[0]?.account
  return <div className="quota">
    <span className="who" title={account}><span className="tile sm brand"><ClientMark id={id} size={14}/></span>
      {clientName(id)} 订阅</span>
    {[300,10080].map((v,i)=>{
      const row=limits.find(l=>l.duration===v&&l.account===account)
      return <div className="qm" key={v}>
        <small>{i?id==='codex'?'本周':'7 天':'5 小时窗口'}<b>{row?Math.round(row.used*10)/10+'%':'—'}</b></small>
        <div className="qbar"><i style={{width:row?row.used+'%':'0'}}/></div>
        <span title={row?stamp(row.reset)+' 重置':undefined}>{row?reset(data.as_of,row.reset):'客户端未上报'}</span></div>
    })}
  </div>
}
function ModelRows({m,total,choose,groups,roster,hot,hover,opened,toggle}:{
  groups:GroupNames;roster:Roster;m:Series[number];total:number|null;choose:Choose
  hot?:string;hover:(id?:string)=>void;opened:boolean;toggle:()=>void
}){
  const user=(r:Hour)=>!r.group_id||r.group_id==='core'?'core:'+r.member_id:r.group_id
  const rows=[...new Set(m.entries.map(user))].map(id=>{
    const records=m.entries.filter(r=>user(r)===id)
    const group=records[0].group_id||'core'
    const member=group==='core'?records[0].member_id:''
    const who=roster.find(s=>s.id===member)
    const role=who&&(who.name||roles[who.role as keyof typeof roles])
    const name=member?'核心群 · '+(role&&role!==member?role+' ':'')+member:groups.find(g=>g.id===group)?.name||group
    return {id,member,group,name,totals:summarize(records)}
  }).sort((a,b)=>(b.totals.tokens??-1)-(a.totals.tokens??-1))
  const prices=m.entries.find(r=>r.rates)?.rates
  const price=prices?'每百万 Token 的单价为输入 '+money(prices[0])+' · 缓存读取 '+money(prices[1])+' · 输出 '+money(prices[2]):'未登记模型标准单价'
  const s=m.summary
  const ratio=share(s.usd,total)
  return <>
    <button className={'ut r'+(hot===m.id?' hot':'')} style={vars({'--c':m.c})} aria-expanded={opened}
      onClick={toggle} onPointerEnter={()=>hover(m.id)} onPointerLeave={()=>hover(undefined)}>
      <span className="mname"><i className="sq"/><ClientMark id={m.provider} size={12}/><span className="mono" title={m.name}>{m.name}</span><span className={'chev'+(opened?' on':'')}><Icon name="down" size={12}/></span></span>
      <span>{requests(s.requests)}</span><span>{count(s.input)}</span><span>{s.hit}</span>
      <span>{count(s.output)}</span><span className={s.usd==null?'na':undefined}>{amountLabel(s,true)}</span><span className="share">
        <i><b style={{width:ratio==='—'?0:ratio}}/></i>{ratio}</span></button>
    <div className={'uexp'+(opened?' open':'')} inert={!opened}><div>{opened&&<div className="in2">
      <div className="price" title={basis}>{price} · {count(s.tokens)} Token</div>
      <div className="price">{breakdown(s)}</div>
      <div className="uh">使用者</div>
      <List rows={rows} filter={r=>r.group==='core'?'核心群':r.name} render={r=>{
        const fraction=share(r.totals.tokens,s.tokens)
        return <button className="uu" key={r.id} title={r.name} onClick={()=>choose(r.group,r.member)} style={vars({'--c':m.c})}>
          <span className="nm">{r.name}</span><i className="ub"><b style={{width:fraction==='—'?0:fraction}}/></i>
          <span>{count(r.totals.tokens)} Token</span><span className="pc">{fraction}</span></button>
      }}/>
    </div>}</div></div>
  </>
}

export function Usage({data,error,close,choose,groups=[],roster=[],tabs,children,dates,focus}:{
  groups?:GroupNames;roster?:Roster;focus?:string
  data?:Meter;error:string;close:()=>void;choose:Choose;tabs?:ReactNode;children?:ReactNode;dates?:ReactNode
}) {
  const [range,span]=useState<Range>(1)
  const [metric,set]=useState<Metric>('usd')
  const [hot,hover]=useState<string>()
  const [selection,expand]=useState<string>()
  const rows=useMemo(()=>data?.hours.filter(r=>r.at>=period(data.as_of,range))??[],[data,range])
  const models=useMemo(()=>palette(rows,data?.hours.filter(r=>r.at>=period(data.as_of,30))??[]),[rows,data])
  // 成员页传入的是当时的选型，Claude 的 default 等别名可对应一个或多个实际模型。
  const matches=focus?models.filter(m=>m.id===focus||m.entries.some(r=>
    r.selected_model!==undefined&&r.provider+'|'+r.selected_model===focus)):[]
  const expanded=selection??matches[0]?.id
  const toggle=(id:string)=>expand(expanded===id?'':id)
  const total=summarize(rows)
  const saved=savings(rows)
  const history=data&&(data.lifetime!=null||data.hours.length||data.lifetime_spend?.missing_models?.length||data.lifetime_spend?.missing_usage)
    ?<span title={data.lifetime_spend?breakdown(data.lifetime_spend):undefined}>
      历史累计 {amountLabel(data.lifetime_spend??{usd:data.lifetime})}</span>:null
  const missing=!!focus&&!!rows.length&&!matches.length
  useEffect(()=>{
    if(focus)document.querySelector('#utable .ut.r[aria-expanded="true"]')?.scrollIntoView({block:'nearest'})
  },[focus,models.length])
  return <Pop id="usage" title="用量与花费" close={close}>
    <div className="uhd"><b>{tabs?'资源':'用量与花费'}</b>{tabs}{dates??(!!data?.hours.length&&<span className="est"
      title={basis}>估算</span>)}
      {!!data?.hours.length&&!children&&<div id="urange" className="seg">{([1,7,30] as const).map(i=>
        <button key={i} className={range===i?'on':''} onClick={()=>{span(i);hover(undefined)}}>{i===1?'今日':i+' 天'}</button>)}</div>}</div>
    {children??(!data?<p role="status">{error||'正在核对用量'}</p>:!rows.length?<div className="uidle">
      <Tile icon="gauge"/><b>{range===1?'今天还没有用量':'这段时间没有用量'}</b>
      <small>{history??'第一次对话后，这里按模型显示请求、Token、缓存命中和估算花费。'}</small></div>:<>
      <div className="kpis meter-kpis">
        <div className="kpi meter-cost" title={basis}><b>花费 {money(total.usd)}</b>
          <span>按官方单价折算</span><span>{breakdown(total)}</span></div>
        <div className="kpi"><small>真实消耗</small><b>{count(total.tokens)}</b><span>输入 {count(total.input)} · 输出 {count(total.output)}</span></div>
        <div className="kpi" title="同一次尝试只计一次"><small>请求</small><b>{requests(total.requests)}</b>
          <span>{total.requests&&total.tokens!=null?'平均每次 '+count(Math.round(total.tokens/total.requests))+' Token':'未上报'}</span></div>
        <div className="kpi"><small>缓存命中</small><b>{total.hit}</b><span>{saved==null?'缓存读取 '+count(total.cached):'缓存读取省下约 '+money(saved)}</span></div>
      </div>
      <Quota data={data} id="codex"/><Quota data={data} id="claude"/>
      <div className="uch"><div className="uch-h"><div className="seg sm" id="umetric">
        {(['usd','tokens','requests'] as const).map((k,i)=><button key={k} className={metric===k?'on':''}
          onClick={()=>set(k)}>{['花费','Token','请求'][i]}</button>)}</div>
        <div id="ulegend">{models.map(m=><button key={m.id} className="lgd" style={{...vars({'--c':m.c}),opacity:hot&&hot!==m.id?.4:1}}
          aria-expanded={expanded===m.id} onClick={()=>toggle(m.id)}
          onPointerEnter={()=>hover(m.id)} onPointerLeave={()=>hover(undefined)}><i className="sq"/><span className="mono">{m.name}</span></button>)}</div></div>
        <Chart key={range+metric} models={models} range={range} at={data.as_of} metric={metric} hot={hot}/></div>
      {matches.length>1&&<p className="hint">此选型对应 {matches.map(m=>m.name).join('、')}</p>}
      {missing&&<p className="hint">所选时段内，{focus!.split('|')[1]||'这个模型'}还没有用量。</p>}
      <div id="utable" className="utable">
        <div className="ut h">{['模型','请求','输入','缓存命中','输出','花费','占比'].map(k=><span key={k}>{k}</span>)}</div>
        <List key={matches[0]?.id} rows={models} focus={matches.length?models.indexOf(matches[0]):undefined} text={m=>m.name} size={10} filter={m=>m.entries[0].provider}
          render={m=><ModelRows key={m.id} m={m} total={total.usd} choose={choose} groups={groups} roster={roster}
            hot={hot} hover={hover} opened={m.id===expanded} toggle={()=>toggle(m.id)}/>}/>
        <div className="ut f"><span>合计</span><span>{requests(total.requests)}</span><span>{count(total.input)}</span>
          <span>{total.hit}</span><span>{count(total.output)}</span>
          <span className={total.usd==null?'incomplete':undefined}>{amountLabel(total)}</span></div>
      </div>
      <div className="ufoot">{history}<span>{compare(data,range,rows)}</span></div>
    </>)}
  </Pop>
}
