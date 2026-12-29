export const kinds: Record<string,string> = {
  grant:'放宽授权', core_config:'核心群修改自己的配置', kernel:'修改 e0 内核', source:'指定 e0 源代码目录',
}
export const original=(value:unknown)=>typeof value==='string'?value:JSON.stringify(value,null,2)??'未登记'

export function Diff({before,after,diff}:{before:unknown;after:unknown;diff?:string}) {
  const left=original(before).split('\n'), right=original(after).split('\n')
  let prefix=0, suffix=0
  while(prefix<left.length && left[prefix]===right[prefix])prefix++
  while(suffix<Math.min(left.length,right.length)-prefix && left.at(-suffix-1)===right.at(-suffix-1))suffix++
  const lines=[
    ...left.slice(0,prefix).map(s=>' '+s),
    ...left.slice(prefix,left.length-suffix).map(s=>'-'+s),
    ...right.slice(prefix,right.length-suffix).map(s=>'+'+s),
    ...left.slice(left.length-suffix).map(s=>' '+s)]
  return <div className="diff" tabIndex={0} aria-label="差异原文">
    {(diff?diff.split('\n'):lines).map((line,i)=>{
      const sign=line[0], type=sign==='+'?'a':sign==='-'?'d':sign==='@'?'h':'c'
      return <div key={i} className={type}><i>{i+1}</i><em>{type==='a'||type==='d'?sign:''}</em>
        <span>{type==='h'||(diff&&type==='c'&&sign!==' ')?line:line.slice(1)}</span></div>
    })}</div>
}

export function confirmed(row:{confirmed_by?:string;resolved_at?:number}){
  const at=row.resolved_at&&new Date(row.resolved_at).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',hour12:false})
  return '已确认 · '+(row.confirmed_by?row.confirmed_by+' 面容':'Mac Touch ID')+(at?' · '+at:'')
}
