import {useState} from 'react'
import type {CheckSection,RulePreview,WorkCanvas,WorkFlow,WorkItem} from '../api'
import {elapsed} from '../duration'
import {memberSuffix,useWorkspace} from './common'
import {Icon} from './icons'

const sections:[CheckSection,string,string][]=[
  ['do','做什么','这件事要做的内容'],['check','验什么','宿主按改动选择检查'],
  ['deliver','交什么','要交付的答复和成果'],['clean','收什么','创建时登记，做完收回'],
]
const count=(items:WorkItem[])=>items.filter(i=>i.completed_at!=null).length+'/'+items.length
const labels={done:'已完成',now:'进行中',stuck:'卡住',todo:'未做'}
export const flowResults:Partial<Record<WorkFlow['state'],string>>={
  done:'已完成',failed:'确认失败',stopped:'已停止',unknown:'结果未知',
}
const personal=(i:WorkItem)=>i.kind==='custom'&&i.owner==='human'
export function batchFor(f:WorkFlow,batch:WorkCanvas['batch']){
  return f.queued_at&&batch&&batch.at>=f.queued_at&&batch.lists.includes(f.task_id)?batch:undefined
}
const verifying=(f:WorkFlow)=>f.people.find(p=>p.kind==='verify'&&p.state==='running')
function state(f:WorkFlow,i:WorkItem,batch:WorkCanvas['batch']){
  if(i.completed_at!=null)return 'done'
  if((i.kind==='environment'&&f.blocked)||(i.kind==='host'&&i.proof))return 'stuck'
  if(flowResults[f.state])return 'todo'
  if(i.kind==='work'&&i.owner||i.kind==='review'||
    (i.kind==='merge'||i.kind==='full')&&batch||i.kind==='rollout'&&(f.rollout||f.origin==='improvement'&&f.merge)||
    i.kind==='independent'&&verifying(f))return 'now'
  return 'todo'
}
function evidence(f:WorkFlow,i:WorkItem,now:number,batch:WorkCanvas['batch']){
  if(flowResults[f.state]&&!i.completed_at)return '未完成'
  if(i.kind==='environment'){
    if(f.blocked_at)return elapsed(now-f.blocked_at)
    if(f.candidate_at&&i.completed_at&&i.completed_at>f.candidate_at)return elapsed(i.completed_at-f.candidate_at)
  }
  if(i.kind==='independent'&&!i.completed_at){
    const member=verifying(f)
    if(member)return memberSuffix(member.group_id,member.id)+' · '+elapsed(now-member.since)
  }
  if(i.kind==='rollout'&&!i.completed_at){
    if(f.rollout==='awaiting')return '等 Touch ID'
    if(f.rollout==='installing')return '正在换版'
    if(f.rollout==='ready')return '等待换版'
    if(f.origin==='improvement')return f.pushed_at?'已推送，准备换版':
      f.merge==='sending'?'正在推送':f.merge==='queued'?'排队合并':'等待入队'
    return '需要 Touch ID'
  }
  if(i.kind==='reply'){
    if(i.completed_at)return new Date(i.completed_at).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',hourCycle:'h23'})+' 发出'
    return f.merge?'全量测试通过后发':'验证通过后发'
  }
  if(i.section==='clean')return i.completed_at?'已回收':'做完后回收'
  if(i.kind==='reproduce'&&i.completed_at)return '旧版失败、新版通过'
  if(i.kind==='checks'&&i.completed_at)return '凭证已齐'
  if(i.kind==='work'){
    const owner=i.owner==='host'?'宿主':memberSuffix(f.group_ids.find(g=>i.owner.startsWith(g+'-'))??'',i.owner)
    const label=f.group_ids.includes(owner)?i.completed_at?'已交回':'已分派':owner
    return [label,i.commit_id?.slice(0,7)].filter(Boolean).join(' · ')
  }
  if(i.kind==='review'&&i.review_at)return elapsed((i.completed_at??now)-i.review_at)
  if(i.proof)return i.kind==='commit'?i.proof.slice(0,7):i.proof
  if(i.kind==='full'||i.kind==='merge')return batch?'第 '+batch.number+' 批 · '+elapsed(now-batch.at):f.queued_at?'排队 '+elapsed(now-f.queued_at):'宿主执行'
  return ''
}
export function ChecklistMini({flow:f}:{flow:WorkFlow}){
  const {profile,view}=useWorkspace()
  const batch=batchFor(f,view.canvas?.batch)
  return <div className="cl"><p className="clh">清单<b>{count(f.items)}</b></p>
    <div className="clgs">{sections.map(([key,title])=>{
      const items=f.items.filter(i=>i.section===key)
      return <div className="clg" key={key}><span className="l">{title}<span>{count(items)}</span></span>
        <span className="squares">{items.map(i=>{
          const tone=state(f,i,batch)
          return <i key={i.id} className={tone+(personal(i)?' mine':'')}
            title={i.title+' · '+labels[tone]+(personal(i)?' · '+profile.name+' 加的':'')}/>
        })}</span>
      </div>
    })}</div>
  </div>
}
export function Checklist({flow:f,now}:{flow:WorkFlow;now:number}){
  const {profile,control,report,view}=useWorkspace()
  const batch=batchFor(f,view.canvas?.batch)
  const [adding,add]=useState(false),[text,set]=useState('')
  const [confirmation,confirm]=useState<{id:string;preview:RulePreview}>()
  const [busy,wait]=useState(false)
  const ready=f.mode!=='question'&&f.mode!=='planning'
  const editable=ready&&!flowResults[f.state]&&(!f.merge||f.merge==='queued')
  const base={id:f.task_id,rev:f.rev}
  function cancel(){add(false);confirm(undefined);set('')}
  async function run(action:()=>Promise<void>){
    wait(true)
    try{await action()}catch(e){report(e)}finally{wait(false)}
  }
  const ask=(id:string)=>run(async()=>{
    const {rule}=await window.e0.checklist(f.task_id)
    if(!rule)throw Error('这份清单已经不能修改')
    cancel()
    confirm({id,preview:rule})
  })
  function row(i:WorkItem){
    const tone=state(f,i,batch),mine=personal(i),preview=confirmation?.id===i.id&&confirmation.preview
    const proof=evidence(f,i,now,batch)
    return <div key={i.id} className={'crow '+tone}>
      <span className={'st '+tone} aria-label={labels[tone]}>{tone==='done'?<Icon name="check" size={13}/>:tone==='stuck'?<Icon name="alert" size={13}/>:null}</span>
      <span className="ct"><span className="tx">{i.title}</span>
        {mine?<span className="why mine">{profile.name} 加的</span>:i.section==='check'&&i.reason&&<span className="why">{i.reason}</span>}
        {!!i.new_rule&&<span className="why newrule">新规则</span>}
        {mine&&editable&&!preview&&proof&&<span className="cm">{proof}</span>}</span>
      {mine&&editable&&!preview?<div className="cacts">
        <button className="btn sm" disabled={busy} onClick={()=>run(()=>control({...base,action:'check_remove',item_id:i.id}))}><Icon name="x" size={12}/>去掉</button>
        <button className="btn sm vio" disabled={busy} onClick={()=>ask(i.id)}><Icon name="repeat" size={12}/>以后同类改动都查</button>
      </div>:<span className="cm" title={i.proof??undefined}>{proof}</span>}
      {i.kind==='environment'&&f.reason&&<p className="cd">{f.reason}</p>}
      {preview&&editable&&<div className="conf">
        <b>以后同类改动都查「{i.title}」</b>
        <p>同类指{preview.scope}。确认后，以后这类改动的清单会自动带上这一项。</p>
        <p className="s">这类改动现在会查{preview.checks.join('、')}。</p>
        <div className="acts"><button className="btn ok" disabled={busy} onClick={()=>run(async()=>{
          await control({...base,action:'check_rule',item_id:i.id,preview});cancel()
        })}><Icon name="check" size={12}/>确认改规则</button><button className="btn" disabled={busy} onClick={cancel}>先不改</button></div>
      </div>}
    </div>
  }
  return <section className="flow-panel dr">
    <div className="chead"><h2>清单</h2>{ready&&<b>{count(f.items)}</b>}
      <p>宿主维护，四组都打勾才算结束。{editable?profile.name+' 可以给这件事加检查。':ready&&!flowResults[f.state]?'已开始推送，清单已锁定。':''}</p></div>
    {!ready?<p className="empty">{f.mode==='question'?'问答直接回复。需要动手时，协调者会先拆清单。':'协调者正在拆清单，齐了再派给临时群。'}</p>:
      sections.map(([key,title,hint])=>{
        const items=f.items.filter(i=>i.section===key)
        return <div className="cgp" key={key}>
          <h3>{title}<span>{count(items)}</span><small>{key==='deliver'&&f.origin==='improvement'?'核对实际运行版本':hint}</small>
            {key==='check'&&editable&&!adding&&<button className="btn pri sm" disabled={busy} onClick={()=>{confirm(undefined);add(true)}}><Icon name="plus" size={13}/>加一项检查</button>}</h3>
          {items.map(row)}
          {key==='check'&&editable&&adding&&<form className="addf" onSubmit={e=>{
            e.preventDefault()
            if(text.trim()&&!busy)void run(async()=>{await control({...base,action:'check_add',title:text.trim()});cancel()})
          }}>
            <input autoFocus value={text} maxLength={200} required autoComplete="off" onChange={e=>set(e.target.value)} placeholder="要查什么，例如窄窗口下也截一张"/>
            <button disabled={busy||!text.trim()} className="btn pri" type="submit"><Icon name="plus" size={13}/>加上</button>
            <button disabled={busy} className="btn" type="button" onClick={cancel}>取消</button>
          </form>}
        </div>
      })}
  </section>
}
