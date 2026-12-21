// 只接入原稿的选择、文字、视角和事件。原图负责绘制、命中、布局及动画。
(()=>{
const host=window.frameElement.rotaHost
let model={},heldAngle=null,pressed=false,dx=0,dy=0,scrub=false
const originalAdvance=advance, originalLabels=labelNodes,originalAngle=angle
const route=n=>n===hub?'root':n.event?'signal'+n.event.k:
 (n.kind==='session'?['agentA','agentC','agentBlue']:['a','c','archive'])[n.j]
const describeNode=n=>n.event?n.event.title:n===hub?'项目 · Rota Desktop':
 (n.kind==='session'?people[n.j]+' · ':'')+taskName(n.j)+' · '+titles[n.j]
// 比例分档带迟滞。保持原图锚点、标签尺寸与投影，关系只读宿主快照。
let level=2
const steps=[.5,.8,1.3,2,3.5]
const wires=new Map()
function related(j){
 const graph=model.prerequisites||[]
 const seen=new Set([j]),queue=[j]
 for(const id of queue)for(const e of graph){
  if(e.after!==id||e.done||seen.has(e.before))continue
  seen.add(e.before);queue.push(e.before)
 }
 return graph.filter(e=>e.before===j||e.after===j||(!e.done&&seen.has(e.after)))
}
function dependencies(){
 const j=ui.selected?.j
 if(!(j>=0&&j<3)&&!wires.size)return
 const active=new Set()
 if(j>=0&&j<3)for(const e of related(j)){
  const a=tasks[e.before]?.p,b=tasks[e.after]?.p
  if(!a||!b)continue
  const key=e.before+'-'+e.after
  active.add(key)
  let line=wires.get(key)
  if(!line){
   line=document.createElementNS('http://www.w3.org/2000/svg','path')
   line.setAttribute('class','prereq');line.setAttribute('fill','none')
   $('#pointers').prepend(line);wires.set(key,line)
  }
  const x=b.x-a.x,y=b.y-a.y
  line.setAttribute('d','M'+a.x+' '+a.y+' C'+[a.x+x*.3-y*.18,a.y+y*.3+x*.18,b.x-x*.3-y*.18,b.y-y*.3+x*.18,b.x,b.y].join(' '))
  const pulse=line.dataset.done==='false'&&e.done&&model.cursor==null&&!model.still&&!matchMedia('(prefers-reduced-motion: reduce)').matches
  line.dataset.done=String(e.done)
  if(pulse)line.animate([{opacity:1,strokeWidth:4},{opacity:.5,strokeWidth:1.5}],{duration:640,easing:'ease-out'})
  line.setAttribute('stroke',e.done?'#6ddcc190':e.failed?'#ff7979':'#ffbd5e')
 }
 for(const [k,path] of wires)if(!active.has(k)){path.remove();wires.delete(k)}
}
// 直接标记已经发生的事件。事件身份来自原始节点，不把装饰光点当成操作。
const captions=new Map(), reserved=new Map()
const captionMeasure=document.createElement('canvas').getContext('2d')
const overlay=$('#pointers')
const boundsObserver=new ResizeObserver(entries=>{
 for(const {target,contentRect} of entries){
  if(contentRect.width>0)reserved.set(target,target.getBoundingClientRect())
  else reserved.delete(target)
 }
 invalidate()
})
for(const el of [$('#rail'),$('#follow'),$('#drawer')])boundsObserver.observe(el)
function captionFor(n){
 if(captions.has(n))return captions.get(n)
 const btn=document.createElement('button'),path=document.createElementNS('http://www.w3.org/2000/svg','path')
 btn.className='extraStep'
 btn.dataset.node=n.id
 btn.style.setProperty('--a',colors[n.j])
 path.setAttribute('stroke',colors[n.j])
 path.setAttribute('stroke-width','.8')
 path.setAttribute('opacity','.55')
 path.setAttribute('fill','none')
 btn.hidden=true
 path.style.display='none'
 $('#labels').append(btn)
 overlay.append(path)
 const entry={btn,path,slot:-1,level:0}
 captions.set(n,entry)
 return entry
}
function fillCaption(entry,n,recent){
 if(entry.level===level&&entry.recent===recent)return
 const {btn}=entry,e=n.event
 entry.level=level;entry.recent=recent
 const step=signals[n.j].indexOf(e)+1
 const heading=level===3?'第 '+step+' 步':(recent?'最新 · ':'')+sceneClock(e.at)+' · '+taskName(n.j)
 const lines=level===3?[e.title]:level===4?[heading,e.title]:[heading,e.title,describe(e)]
 btn.replaceChildren()
 let width=0
 for(const [i,line] of lines.entries()){
  const type=level===3||i===1?'title':i===0?'stamp':'record'
  const label=document.createElement('span')
  label.className='step-'+type;label.textContent=line;btn.append(label)
  captionMeasure.font=type==='title'?'550 12.5px system-ui':type==='stamp'?'11px system-ui':'11px monospace'
  width=Math.max(width,captionMeasure.measureText(line).width)
 }
 entry.w=Math.min(260,Math.ceil(width)+26);entry.h=[0,0,0,26,43,60][level]
 btn.style.width=entry.w+'px';btn.style.height=entry.h+'px'
 btn.setAttribute('aria-label',owner(e)+' · 第 '+step+' 步 · '+e.title+' · '+sceneClock(e.at))
}
function expandedLabels(){
 const used=new Set()
 if(level>=3&&!ui.clean&&!model.target&&drawer.hidden){
  const occupied=[[0,0,W,87],[0,H-58,W,H]],candidates=[]
  for(const [el,r] of reserved){
   if(el.hidden)continue
   const x=el===rail?(document.body.classList.contains('flipped')?20:W-r.width-20):r.left
   occupied.push([x,r.top,x+r.width,r.bottom])
  }
  for(const tag of tags){
   if(tag.hidden||tag.classList.contains('quiet'))continue
   const [x,y]=tag.style.transform.slice(12).split(',').map(parseFloat)
   const h=tag.classList.contains('actionTag')?30:tag.querySelector('b')?49:31
   occupied.push([x,y,x+parseFloat(tag.style.width),y+h])
  }
  const latest=tasks.map((_,j)=>snapshot(j,ui.t))
  for(const n of placed){
   const {x,y}=n.p
   if(x<0||y<0||x>W||y>H)continue
   const r=n.kind==='event'?8:15
   occupied.push([x-r,y-r,x+r,y+r])
   if(n.kind!=='event'||!relates(n,ui.selected)||n.birth>ui.t)continue
   if(level===3&&n.event===latest[n.j]&&!tags[labelRoots.length+n.j].hidden)continue
   const rank=n===ui.selected||n===ui.hover?-3:n.event===latest[n.j]?-2:0
   candidates.push({n,rank,prior:captions.get(n)?.slot>=0})
  }
  candidates.sort((a,b)=>a.rank-b.rank||Number(b.prior)-Number(a.prior)||b.n.birth-a.n.birth)
  const count=[0,0,0],laneLimit=[0,0,0,3,7,16][level]
  const limit=Math.min([0,0,0,6,12,22][level],Math.max(3,Math.floor(W*H/36000)))
  for(const {n} of candidates){
   if(used.size>=limit)break
   if(count[n.j]>=laneLimit)continue
   const entry=captionFor(n)
   fillCaption(entry,n,n.event===latest[n.j])
   const {w,h,btn,path}=entry,{x,y}=n.p
   const side=x>tasks[n.j].p.x?1:-1
   const spots=[]
   for(const offset of [0,-h*.77,h*.77,-h*1.3,h*1.3]){
    for(const dir of [1,-1])spots.push([dir>0?x+16:x-16-w,y-h/2+offset])
   }
   spots.push([x-w/2,y-h-16],[x-w/2,y+16])
   const clear=([l,t])=>l>=8&&t>=12&&l+w<W-8&&t+h<H-40&&!occupied.some(([a,b,c,d])=>l<c+5&&l+w>a-5&&t<d+4&&t+h>b-4)
   let slot=entry.slot
   if(slot<0||!clear(spots[slot])){
    slot=-1
    for(let i=0;i<spots.length;i++){
     const k=i<10&&side<0?i^1:i
     if(clear(spots[k])){slot=k;break}
    }
   }
   if(slot<0)continue
   entry.slot=slot;used.add(n);count[n.j]++
   const [l,t]=spots[slot]
   occupied.push([l,t,l+w,t+h])
   btn.hidden=false
   btn.style.transform='translate3d('+l.toFixed(1)+'px,'+t.toFixed(1)+'px,0)'
   btn.style.textAlign=l>x?'left':l+w<x?'right':'center'
   const u=clamp(x,l+3,l+w-3),v=clamp(y,t+4,t+h-4)
   path.style.display=''
   path.setAttribute('d','M'+x.toFixed(1)+' '+y.toFixed(1)+' L'+u.toFixed(1)+' '+v.toFixed(1))
  }
 }
 for(const [n,entry] of captions)if(!used.has(n)&&!entry.btn.hidden){
  entry.slot=-1;entry.btn.hidden=true;entry.path.style.display='none'
 }
}

labelNodes=()=>{
 originalLabels()
 while(level<5&&ui.scale>steps[level]+.015)level++
 while(level>0&&ui.scale<steps[level-1]-.015)level--
 const root=$('#labels')
 if(root.dataset.detail!==String(level)){
  root.dataset.detail=level
  if(ui.selected)detail()
 }
 const j0=ui.selected?.j
 for(let i=0;i<tags.length;i++){
  const tag=tags[i]
  if(tag.hidden)continue
  const quiet=level>=4&&i>=labelRoots.length||(level===0&&i>2||level===1&&i>=labelRoots.length)&&(j0==null||labelRoots[i]?.j!==j0)
  tag.classList.toggle('quiet',quiet)
  pointers[i].style.visibility=quiet?'hidden':''
  if(i>=3)continue
  const code=tag.querySelector('code')
  const text=model.usage?model.amounts[i]:level>=3&&model.status?.[i]?model.status[i]:taskName(i)
  if(code&&code.textContent!==text)code.textContent=text
 }
 dependencies()
 expandedLabels()
}
const rail=$('#rail'),drawer=$('#drawer'),tip=$('#tip')
let returnTo=null
function restoreTime(){
 if(!returnTo)return
 Object.assign(ui,returnTo)
 returnTo=null
}
function exitFocus(){
 closeRecords();restoreTime();release();clear()
 host.inspect?.(false)
 invalidate(true)
}
function inspect(n,edge=null,review=false){
 const before=freezeAngle||angle()
 if(!n||(!review&&n===ui.selected&&edge===ui.edge)){
  if(model.target)host.select('',0)
  exitFocus();return
 }
 if(!drawer.hidden)closeRecords()
 if(review&&n.event){
  returnTo??={t:ui.t,playing:ui.playing,catch:ui.catch}
  ui.t=n.birth;ui.playing=false;ui.catch=false
 }else if(!n.event)restoreTime()
 heldAngle=before
 document.body.classList.remove('operating')
 document.body.classList.toggle('flipped',n.p?.x>W*.5)
 ui.selected=n;ui.edge=edge;ui.j=n.j
 hideTip();rail.scrollTop=0
 host.inspect?.(true)
 refresh(true);invalidate(true)
}
chooseNode=(n,edge=null)=>inspect(n,edge)
// 明确要求回看时才切换时间。轻点光点只追踪，不移动网络。
document.addEventListener('click',e=>{
 const b=e.target.closest('button')
 if(!b)return
 const op=b.dataset.op,n=ui.selected
 let action
 if(op==='original'&&n)action=()=>{
  const target=n.j<3?tasks[n.j]:n
  restoreTime()
  host.select(route(target),target.p.x/W)
 }
 else if(op==='clear'||op==='resume')action=exitFocus
 else if(op==='lastStep'&&n)action=()=>{const item=n.event||snapshot(n.j,ui.t);$('#focus').dataset.key='';inspect(item.node,null,true)}
 else if(op==='prev'||op==='next')action=()=>{
  const row=signals[n.j],item=row[row.indexOf(n.event)+(op==='prev'?-1:1)]
  if(item&&item.at<=ui.live)inspect(item.node,null,true)
 }
 else if(b.dataset.event!=null)action=()=>inspect(all[+b.dataset.event].node,null,true)
 else if(b.closest('#follow')&&b.dataset.node!=null)action=()=>inspect(nodes[+b.dataset.node],null,true)
 if(action){e.stopImmediatePropagation();action()}
},true)
const originalDetail=detail
detail=()=>{
 originalDetail()
 const n=ui.selected,actions=$('#focus .sideActions')
 if(!n||!actions)return
 if(n.j>=3&&!actions.querySelector('[data-op=original]')){
  const button=document.createElement('button')
  button.dataset.op='original'
  button.textContent=n===hub?'项目概览':'查看协作'
  actions.append(button)
 }
 let block=$('#focus .connections')
 const j=n.j
 if(j>=0&&j<3){
  const edges=related(j)
  const step=n.event||snapshot(j,ui.t)
  const key=JSON.stringify([j,edges,level,model.amounts?.[j],model.usage,step.k])
  if(!block){block=document.createElement('section');block.className='connections';actions.before(block)}
  if(block.dataset.key!==key){
   block.dataset.key=key;block.replaceChildren()
   const add=t=>{const el=document.createElement('div');el.textContent=t;block.append(el)}
   if(edges.length)add('交付依赖 · 演示')
   for(const e of edges){
    const btn=document.createElement('button')
    const target=e.before===j?e.after:e.before
    btn.textContent=taskName(e.before)+' → '+taskName(e.after)+' · '+(e.done?'已满足':e.failed?'失败':e.after===j?'等前置交付':e.before===j?'影响下游':'上游阻塞')
    btn.onclick=()=>inspect(tasks[target]);block.append(btn)
   }
   if(model.usage||level>=3)add('用量 · '+(model.amounts?.[j]??'未上报'))
   if(level>=4)add(sceneClock(step.at)+' · '+owner(step)+' · '+step.title)
   if(level>=5){const e=n.event||snapshot(j,ui.t);add(e.raw||e.detail?.join(' · ')||'本步未提供原始记录')}
  }
 }else block?.remove()
 const resume=actions.querySelector('[data-op=resume]')
 if(resume&&!returnTo){resume.textContent='回看这一步';resume.dataset.op='lastStep'}
}
function fitTip(x,y,label=null){
 if(tip.hidden)return
 const w=tip.offsetWidth,h=tip.offsetHeight
 const rects=[rail,$('#follow'),drawer].filter(el=>el.offsetWidth).map(el=>el.getBoundingClientRect())
 const j=ui.hover?.j
 const nearby=[label,tags[j],tags[3+j],tags[labelRoots.length+j]].filter(el=>el?.offsetWidth)
 const labels=nearby.map(el=>el.getBoundingClientRect())
 const r=label?.getBoundingClientRect()
 const opts=[[(r?.right??x)+17,y-h/2],[(r?.left??x)-w-17,y-h/2],[x-w/2,(r?.bottom??y)+18],[x-w/2,(r?.top??y)-h-18]]
 const area=(a,b,r)=>Math.max(0,Math.min(a+w,r.right)-Math.max(a,r.left))*Math.max(0,Math.min(b+h,r.bottom)-Math.max(b,r.top))
 let best=Infinity
 for(const [l,t] of opts){
  const a=clamp(l,7,W-w-7),b=clamp(t,7,H-h-7)
  const covers=a-6<x&&x<a+w+6&&b-6<y&&y<b+h+6
  const score=rects.reduce((s,r)=>s+area(a,b,r)*20,covers?1e7:0)+labels.reduce((s,r)=>s+area(a,b,r),0)
  if(score<best){best=score;tip.style.left=a+'px';tip.style.top=b+'px'}
  if(!score)break
 }
}
const originalMove=moveOver
moveOver=e=>{
 originalMove(e)
 if(!tip.hidden){
  if(ui.hover?.event&&tip.querySelector('.hint').textContent!=='点击查看关联记录')tip.querySelector('.hint').textContent='点击查看关联记录'
  fitTip(e.offsetX,e.offsetY)
 }
}
angle=()=>heldAngle||originalAngle()
advance=dt=>{if(!pressed&&!scrub)originalAdvance.call(null,dt)}
function release(){
 if(!heldAngle)return
 const [x,y]=heldAngle;heldAngle=null
 const [a,b]=originalAngle()
 ui.yaw+=x-a;ui.pitch+=y-b
}
const turn=orbit
orbit=(x,y)=>{release();turn(x,y)}
canvas.addEventListener('pointerdown',()=>{pressed=true},true)
canvas.addEventListener('lostpointercapture',()=>pressed=false)
const layer=$('#labels')
function enter(e){
 const label=e.target.closest('[data-node]')
 if(!label)return
 const n=nodes[Number(label.dataset.node)]
 if(n){
  freezeAngle=freezeAngle||angle();ui.hover=n
  tip.innerHTML=card(n,null,true)
  if(n.event)tip.querySelector('.hint').textContent='点击查看关联记录'
  tip.hidden=false
  const r=label.getBoundingClientRect()
  fitTip((r.left+r.right)/2,(r.top+r.bottom)/2,label)
  if(e.type==='focusin')host.hint(describeNode(n))
  invalidate()
 }
}
function leave(e){
 if(e.target.closest('[data-node]')&&!e.target.closest('[data-node]').contains(e.relatedTarget)){hideTip();host.hint('');invalidate()}
}
layer.addEventListener('pointerover',enter)
layer.addEventListener('focusin',enter)
layer.addEventListener('pointerout',leave)
layer.addEventListener('focusout',leave)
let pan=null
canvas.addEventListener('pointerdown',e=>{
 if(!e.shiftKey)return
 pan=[e.clientX-dx,e.clientY-dy];canvas.setPointerCapture(e.pointerId)
 e.stopImmediatePropagation()
},true)
canvas.addEventListener('pointermove',e=>{
 if(!pan)return
 e.stopImmediatePropagation()
 dx=e.clientX-pan[0];dy=e.clientY-pan[1];hideTip();invalidate()
},true)
canvas.addEventListener('lostpointercapture',()=>pan=null)
const rawProjection=projection
projection=(node,...rest)=>{rawProjection(node,...rest);node.p.x+=dx;node.p.y+=dy}
const rawOuter=paintOuter
paintOuter=(rx,ry,z,quiet)=>{
 if(!dx&&!dy)return rawOuter(rx,ry,z,quiet)
 const oldItem=gpu?.item
 if(gpu)gpu.item=(x,y,X,Y,c,a,r,m)=>oldItem(x+dx,y+dy,X+dx,Y+dy,c,a,r,m)
 else{g.save();g.translate(dx,dy)}
 try{rawOuter(rx,ry,z,quiet)}finally{if(gpu)gpu.item=oldItem;else g.restore()}
 for(const p of outskirts){p.x+=dx;p.y+=dy}
}
$('#view').addEventListener('wheel',e=>{
 e.preventDefault();e.stopImmediatePropagation()
 const r=canvas.getBoundingClientRect(),x=e.clientX-r.left-W*.5,y=e.clientY-r.top-H*.456
 const old=ui.scale
 zoom(Math.exp(-e.deltaY*.0017))
 dx=x-(x-dx)*ui.scale/old;dy=y-(y-dy)*ui.scale/old
},{capture:true,passive:false})
document.addEventListener('keydown',e=>{
 if(e.key==='Escape'||e.key===' '&&!e.target.closest('button')||e.key.toLowerCase()==='k'&&(e.metaKey||e.ctrlKey)){
  e.preventDefault();e.stopImmediatePropagation()
  if(e.key==='Escape'&&!drawer.hidden){closeRecords();return}
  if(e.key==='Escape'&&ui.selected&&!model.target){exitFocus();return}
  host.key(e.key)
 }
},true)
function apply(state){
 model=state
 restoreTime()
 if(!drawer.hidden)closeRecords()
 host.inspect?.(false)
 document.body.classList.toggle('operating',!!state.target)
 if(state.reset){release();dx=dy=0;resetView()}
 const target=state.target
 const n=target?.startsWith('signal')?all[Number(target.slice(6))]?.node:
 ({a:tasks[0],c:tasks[1],archive:tasks[2],agentA:agents[0],agentC:agents[1],agentBlue:agents[2],root:hub,b:tasks[1],test:tasks[0],preview:tasks[1],approve:tasks[0],queue:tasks[1],proof:tasks[1]})[target]
 if((n||null)!==ui.selected){
  if(n&&!heldAngle)heldAngle=freezeAngle||angle()
  if(!n)release()
  ui.selected=n||null;ui.j=n?.j??-1;ui.edge=null;hideTip()
 }
 if(state.cursor!=null){
  if(!scrub)scrub={t:ui.t,playing:ui.playing}
  ui.t=clamp(state.cursor,-68,ui.live);ui.playing=false
 }else{
  if(scrub){ui.t=scrub.t;scrub=false}
  ui.playing=!state.still&&ui.t<96
 }
 for(let i=0;i<3;i++){
  medals[i].classList.toggle('meter',!!state.usage&&state.fees[i]>0)
  medals[i].style.setProperty('--amount',(12-Math.sqrt(144+Math.max(0,state.fees[i]||0)*22))+'px')
 }
 refresh(true);invalidate()
}
host.ready({
 apply,
 at:()=>ui.t,
 orbitX:id=>outskirts.find(p=>p.id===id)?.x/W,
 x:key=>({a:tasks[0],c:tasks[1],b:tasks[1],archive:tasks[2]})[key]?.p?.x/W,
 records:()=>all.filter(e=>e.at<=ui.t).map(e=>({id:'signal'+e.k,title:e.title,related:e.related||[],at:e.at,time:sceneClock(e.at),j:e.j,who:owner(e),detail:[e.raw,...e.detail].filter(Boolean).join(' · ')}))
})
})()
