/* e0 高保真设计稿 · 观测区窗口（零侵入监控）
   只读：查询、订阅、监控标注、回到核心群。浏览、搜索和标注不会唤醒 Agent。
   讨论从这里打开独立的工作区弹层，正文只来自弹层里的输入。 */
'use strict'
let MR='今天',MFAR=false,MFARHL=null,MSTATE='ok'
const MRANGES=[['近 1 小时',-60],['近 6 小时',-360],['今天',-940],['全部',-1e9]]
const mStart=()=>MRANGES.find(r=>r[0]===MR)[1]
const BOARD={b1:'p1',b2:'p2',b3:'p3'},BOARD_OF={p1:'b1',p2:'b2',p3:'b3'}
const ROLEIC={协调者:'route',研究者:'search',工程师:'code',验证者:'verify',检查者:'scan'}
const mCol=id=>id==='me'?'#15243e':id==='core'?'#2b64fa':BOARD[id]?'#e39a2d':GROUPS[id]?.c||'#93a8cb'
const postGoal=p=>GROUPS[p.from]?.goal
const allPosts=g=>[...POSTS,...OLDPOSTS].filter(p=>postGoal(p)===g)
const linkKey=(a,b)=>LMSG[a+'-'+b]?a+'-'+b:LMSG[b+'-'+a]?b+'-'+a:a+'-'+b
const linkMsgs=k=>(LMSG[k]||[]).filter(x=>x.m>=mStart())
const meMsgs=()=>Object.values(MSGS).flat().filter(m=>!m.typing&&m.t>=mStart())
const boardActs=(g,goal)=>allPosts(goal).filter(p=>p.t>=mStart()&&(p.from===g||(p.claims||[]).some(c=>c[0]===g)))
function mCount(e){const k=lid(e);if(k==='me-core')return meMsgs().length;if(BOARD[e.b])return boardActs(e.a,BOARD[e.b]).length;return linkMsgs(k).length}
const NOTE_SEED=()=>{const e=EVENTS.find(x=>x.tx==='交付核对报告 v2');if(e&&!NOTES_[e.id])NOTES_[e.id]=[{t:'这份报告后来被推翻。复盘时注意：v1 能力在相邻两条同时缺失时会跳过检查。',m:-58}]}

/* ---------- 启动 ---------- */
function bootMon(){
 EMPTY=Q.has('empty');UP.view='task'
 shell({win:'mon',wn:'观测区',cmd:'搜索或前往',stage:true,card:true,
  tr:`<button class="pill rng" id="mrng" data-mrng aria-label="时间范围">${ic('clock',15)}<span>范围 <b>${MR}</b></span>${ic('down',13)}</button>${meterHTML()}<button class="pill" data-win="work" data-target="core" aria-label="回到核心群">${ic('chat')}<span>回到核心群</span><span class="ext">${ic('ext',13)}</span></button>`,
  extra:`<div id="mfoot"><span class="sync" id="msync"><i></i><span></span></span><span class="lg"><svg width="26" height="8" aria-hidden="true"><path d="M1 4C9 4 17 4 25 4" stroke="#93a8cb" stroke-width="1.6" fill="none"/></svg>群间消息 · 数字是条数</span><span class="lg"><svg width="26" height="8" aria-hidden="true"><path d="M1 4H25" stroke="#93a8cb" stroke-width="1.5" stroke-dasharray="4 4" fill="none"/></svg>已释放或暂无往来</span><span class="lg"><i class="sq2"></i>消息板</span></div><div id="wpop" role="dialog" aria-label="工作区弹层"></div>`})
 Object.assign(WIN,{annot:true,usageViews:true,usageTask:resTable,cardFor:mCard,nameOf:mName,relSet:mRel,cmds:mCmds,search:mSearch,crumb:mCrumb,
  edgeCount:mCount,edgeHover:e=>{const k=lid(e),n=mCount(e);return BOARD[e.b]?[GNAME(e.a)+' · 消息板',n+' 次发帖与接手']:[mName(e.a)+' ⇄ '+mName(e.b),n+' 条消息 · '+MR]},
  usageGo:v=>select(v),onZoom:r=>{if(!MFAR&&r<.62)enterFar();else if(MFAR&&r>.95)exitFar()},
  escape:()=>{if($('#wpop').classList.contains('show')){closeDisc();return true}if(popOpen?.id==='panel'&&BP.post){BP.post=null;renderBoard();return true}if(MFAR&&!popOpen){exitFar();return true}return false},
  back:()=>{if(popOpen?.id==='panel'&&BP.post){BP.post=null;renderBoard();return true}if(MFAR){exitFar();return true}return back()},
  onResize:()=>{if(MFAR)drawFar()}})
 NOTE_SEED();buildMon();palInit();keysInit();sparkInit();mCrumb();mSync()
 select(null)
 if(!SHOT){const h=decodeURIComponent(location.hash.slice(1));if(h)setTimeout(()=>mGo(h),300);monLive()}
}
function mGo(id){if(GOALS[id]){zoomTo(id);return}if(BOARD[id]||id.startsWith('post:')){openBoard(BOARD[id]||postGoal(POSTMAP[id.slice(5)]),id.startsWith('post:')?id.slice(5):null);return}select(id)}

/* ---------- 画布 ---------- */
function buildMon(){
 worldInit(1060,752,{x:10,y:0,w:1040,h:740})
 addFrame('p2',{x:20,y:40,w:244,h:262,c:GOALS.p2.c});addFrame('p1',{x:20,y:330,w:496,h:404,c:GOALS.p1.c});addFrame('p3',{x:532,y:330,w:508,h:404,c:GOALS.p3.c,cls:'preset'})
 const me=addNode('me','button me',0,6,0,'#15243e');me.innerHTML=`${avHTML(PROFILE)}<b>${U()}</b>`
 const core=addNode('core','core',300,74,460,'#2b64fa',e=>{const b=e.target.closest('[data-m]');select(b?'m:'+b.dataset.m:'core')})
 core.innerHTML=`<div class="nh"><span class="tile solid" style="--c:#2b64fa">${ic('spark',17)}</span><div class="tt"><div class="tl"><b>核心群</b><span class="st live">${MEMBERS.filter(m=>m.st==='工作中'||m.st==='交接').length} 人在工作</span></div><small>唯一与人类直接沟通 · 7 名成员 · ${Object.values(SESS).flat().length} 个会话</small></div></div>
  <div class="roster">${MEMBERS.map(m=>`<button class="mt ${MEMSTATE[m.st]||''}" data-m="${m.id}">${ic(m.ic,13)}${m.short}${m.id.startsWith('ch')?' '+m.id.slice(3):''}</button>`).join('')}</div>
  <div class="cline">${ic('route',13)}<span>协调者 co-1 分管 3 个目标</span><span>·</span><span>Codex · gpt-6.3-astra · 高</span></div>`
 core.querySelectorAll('[data-m]').forEach(b=>{const m=MEM[b.dataset.m];hoverOn(b,()=>m.role+' '+m.id,()=>m.st+(m.doing?'：'+m.doing:''))})
 const sv=addNode('sv','grp',800,88,240,GROUPS.sv.c)
 sv.innerHTML=`<div class="nh"><span class="tile" style="--c:${GROUPS.sv.c}">${ic('inbox',17)}</span><div class="tt"><div class="tl"><b>问题收集群</b><span class="st wait">服务群</span></div><small>不属于任何目标 · 只收窄信号</small></div></div><div class="nf"><span>今日 46 条信号</span><span>·</span><span>立项 1</span><span>·</span><span>拒收 2</span></div>`
 const pos={g3:[40,76],g1:[40,386],g2:[292,386],g4:[552,386],g5:[816,386]}
 for(const id in pos){addNode(id,'grp',pos[id][0],pos[id][1],204,GROUPS[id].c);renderMG(id)}
 const g6=addNode('g6','grp past',40,556,204,GROUPS.g6.c)
 g6.innerHTML=`<div class="nh"><span class="tile" style="--c:#8a9bb5">${ic('broom',17)}</span><div class="tt"><div class="tl"><b>样本整理群</b><span class="st wait">已释放</span></div><small>已回收 412 MB</small></div></div><div class="nf"><span>交付 → 留存 → 释放 → 核对</span></div>`
 addNode('b1','board',292,556,204,'#e39a2d',()=>select('b1'));addNode('b2','board',40,232,204,'#e39a2d',()=>select('b2'));addNode('b3','board wide',552,556,468,'#e39a2d',()=>select('b3'))
 ;['b1','b2','b3'].forEach(b=>{renderBoardNode(b);W.dom[b].ondblclick=e=>{e.stopPropagation();openBoard(BOARD[b])}})
 const rl=addNode('rl3','grp past slim',552,668,468,'#8a9bb5',()=>enterFar('p3'))
 rl.innerHTML=`<div class="nh">${tile('layers','#8a9bb5',0,'sm')}<div class="tt"><div class="tl"><b>已释放的群 · 60 个</b><span class="st wait">远景</span></div><small>历次修复群与复测群 · 会话只留首尾记录和哈希</small></div></div>`
 addEdges([{a:'me',b:'core',k:'v',w:2.4,cnt:1,tp:.55},{a:'core',b:'g3',k:'h',pa:.42,pb:.4,w:1,cnt:1},{a:'sv',b:'core',k:'h',pa:.45,pb:.3,w:1.1,cnt:1},
  {a:'core',b:'g1',k:'v',pa:.06,w:2,cnt:1,tp:.34},{a:'core',b:'g2',k:'v',pa:.26,w:1.3,cnt:1,tp:.4},{a:'core',b:'g4',k:'v',pa:.74,w:1.3,cnt:1,tp:.4},{a:'core',b:'g5',k:'v',pa:.94,w:.9,cnt:1,tp:.34},
  {a:'g1',b:'g2',k:'h',pa:.4,pb:.4,w:2.6,cnt:1},{a:'g4',b:'g5',k:'h',pa:.4,pb:.4,w:1.7,cnt:1},{a:'g1',b:'g6',k:'v',pa:.3,pb:.3,dash:1,cnt:1},
  {a:'g1',b:'b1',k:'v',pa:.92,pb:.12,w:.7,cnt:1},{a:'g2',b:'b1',k:'v',pa:.5,pb:.62,w:.7,cnt:1},{a:'g4',b:'b3',k:'v',pa:.5,pb:.22,w:.5,cnt:1},{a:'g5',b:'b3',k:'v',pa:.5,pb:.78,w:.5,cnt:1},{a:'g3',b:'b2',k:'v',dash:1}],mCol)
 frameLabelsM()
 me.style.left=(core.offsetLeft+core.offsetWidth/2-me.offsetWidth/2)+'px'
 layoutEdges();const ro=new ResizeObserver(()=>layoutEdges());Object.keys(W.dom).filter(k=>W.dom[k].classList.contains('nd')).forEach(k=>ro.observe(W.dom[k]))
 $('#world').style.transition='none';fit();void $('#world').offsetWidth;$('#world').style.transition=''
 ambient()
 const far=$('#far');far.addEventListener('mousemove',farMove);far.addEventListener('mouseleave',()=>{FARHOV=null;unhover();drawFar()});far.addEventListener('click',farClick)
}
function frameLabelsM(){for(const id of ['p1','p2','p3']){const g=GOALS[id],l=W.dom[id+'L'];l.innerHTML=`<span class="tile sm" style="--c:${g.c}">${ic(g.preset?'refresh':'frame',14)}</span>${g.name}<small>${g.preset?'预设目标 · ':''}${g.state} · v${g.ver}</small>`;placeLabel(id)}}
function renderMG(id){const n=GROUPS[id],st=n.state,run=st==='协作中'
 const sc=run?`<span class="st">${Math.round(n.prog*100)}%</span>`:`<span class="st ${st==='待决定'?'ask':'wait'}">${st}</span>`
 W.dom[id].innerHTML=`<div class="nh"><span class="tile" style="--c:${n.c}">${ic(n.ic,17)}</span><div class="tt"><div class="tl"><b>${n.name}</b>${sc}</div><small>${n.task}</small></div></div>
 <div class="pb${run?' run':''}"><i style="width:${n.prog*100}%"></i></div>
 <div class="nf"><span>${n.mem.length} 名成员</span><span>·</span><span>交接 ${HAND[id]?.n||0}</span><span class="sp"></span>${n.state==='待决定'?`<span class="tag ask" style="--tc:#c97a12">${ic('flag',12)}联网</span>`:id==='g4'?`<span class="tag vio" style="--tc:#5a3fcf">${ic('layers',12)}0.4.3</span>`:''}</div>
 <div class="more"><div><div class="mrow one">${n.mem.map(x=>`<span class="tag">${ic(ROLEIC[x[1]]||'user',12)}${x[0]}</span>`).join('')}</div></div></div>`
 W.dom[id].querySelectorAll('.mrow .tag').forEach((t,i)=>{const x=n.mem[i];hoverOn(t,()=>x[1]+' '+x[0],()=>x[2])})}
function boardStats(g){const ps=allPosts(g),tk=ps.filter(p=>p.k==='task');return {ps,cols:COLS.map(([k])=>tk.filter(p=>p.col===k).length)}}
function renderBoardNode(b){const g=BOARD[b],s=boardStats(g),d=W.dom[b]
 d.innerHTML=`<div class="nh"><span class="tile" style="--c:#e39a2d">${ic('board',17)}</span><div class="tt"><div class="tl"><b>消息板</b><span class="st">${s.ps.length?s.ps.length+' 帖':'空'}</span></div><small>本目标的群可读写</small></div></div>`+
 (s.ps.length?`<div class="bk4">${COLS.map(([k,t,c],i)=>`<span style="--c:${c}"><b>${s.cols[i]}</b>${t}</span>`).join('')}</div>`:'')}
function mCrumb(){const c=$('#crumb'),z=W.zoomed
 if(MFAR)c.innerHTML=`<button class="bk" data-mnear>${ic('left',14)}推进中的目标</button><span class="cur">全部历史</span><span class="cnt">14 个目标 · 1,007 个群</span>`
 else if(z)c.innerHTML=`<button class="bk" data-zout>${ic('left',14)}推进中的目标</button><span class="cur">${GOALS[z].name}</span>`
 else c.innerHTML=`<span class="cur">推进中的目标</span><span class="cnt">3</span><button data-mfar style="margin-left:8px">${ic('layers',14)}&nbsp;全部历史 · 1,007 个群</button>`}
function mSync(){const s=$('#msync');s.className='sync'+(MSTATE==='off'?' off':MSTATE==='gap'?' gap':'');s.querySelector('span').textContent=MSTATE==='off'?'连接断开 · 画面停在 15:38':MSTATE==='gap'?'正在补读 12 条事件':'只读 · 已同步到 '+clock(new Date(nowT()))}
Object.assign(ACT,{
 zout:()=>zoomOut(),mfar:()=>enterFar(),mnear:()=>exitFar(),
 mrng:b=>popAt('#menu',b,MRANGES.map(([t])=>`<button data-mr="${t}">${ic(t===MR?'check':'dot',15)}<span>${t}</span><small>${t==='全部'?'从第一个目标开始':''}</small></button>`).join(''),'right'),
 mr:(b,v)=>{closePop();MR=v;$('#mrng b').textContent=v;layoutEdges();renderCard(null,true);toast('范围：'+v+' · 连线上的数字随之更新')},
 disc:(b,v)=>openDisc(v.split(',')),wx:()=>closeDisc(),wrm:(b,v)=>{WP.refs.splice(+v,1);renderWpop()},
 wsend:()=>{const t=$('#wtx').value.trim();if(!t){$('#wtx').focus();restart($('#wpop'),'shake');return}closeDisc();toast('已发给核心群 · 回执在工作区的「'+THREADS[discThread()]+'」里')},
 wgo:()=>{const th=discThread();closeDisc();openWin('work',th==='all'?'core':th)},
 board:(b,v)=>openBoard(v),bpost:(b,v)=>{BP.post=v;renderBoard()},bback:()=>{BP.post=null;renderBoard()},
 bf:(b,v)=>{BP.kind=v;BP.lim={};renderBoard()},blim:(b,v)=>{BP.lim[v]=(BP.lim[v]||0)+30;renderBoard()},
 bgo:(b,v)=>{closePop();mGo(v)},mstate:(b,v)=>setMState(v)
})

/* ---------- 远景：全部历史 1,007 个群（真实应用用 WebGL 2 绘制） ---------- */
const FARC=(()=>{const arch=[26,96,58,47,71,39,44,63,158,196,142]
 const L=[['p1','记录连续性核对',3,'推进中',GOALS.p1.c],['p2','桌面更新',1,'等待额度',GOALS.p2.c],['p3','e0 自身',62,'推进中',GOALS.p3.c],['sv','问题收集群',1,'服务群',GROUPS.sv.c],...GOALS_MORE.map(([n,st],i)=>['q'+i,n,arch[i],st,'#8a9bb5'])]
 return L.map(([id,name,n,st,c])=>{const live={p1:[GROUPS.g1.c,GROUPS.g2.c,0],p2:['#e39a2d'],p3:[GROUPS.g4.c,GROUPS.g5.c],sv:[GROUPS.sv.c]}[id]||[]
  const sq=Array.from({length:n},(_,i)=>i<live.length?live[i]||0:st==='已暂停'?'p':0);return {id,name,n,st,c,sq,act:live.filter(Boolean).length}})})()
let FARL=[],FARHOV=null
function farLayout(){const st=$('#stage'),Wd=st.clientWidth,H=st.clientHeight,cell=9,gap=22
 const cs=FARC.map(c=>{const cols=Math.max(10,Math.ceil(Math.sqrt(c.n*1.9))),rows=Math.ceil(c.n/cols);return {c,cols,rows,w:Math.max(132,cols*cell+26),h:rows*cell+52}})
 const order=[...cs].sort((a,b)=>(b.c.act>0)-(a.c.act>0)||b.c.n-a.c.n),rows=[];let row=[],rw=0;const maxW=Math.min(980,Wd-80)
 for(const x of order){if(row.length&&rw+x.w+gap>maxW){rows.push(row);row=[];rw=0}row.push(x);rw+=x.w+(row.length>1?gap:0)}rows.push(row)
 const tot=rows.reduce((s,r)=>s+Math.max(...r.map(x=>x.h)),0)+gap*(rows.length-1)+96,k=Math.min(1,(H-30)/tot,(Wd-40)/maxW)
 let y=(H-tot*k)/2+80*k;FARL=[]
 rows.forEach(r=>{const w=r.reduce((s,x)=>s+x.w,0)+gap*(r.length-1);let x=(Wd-w*k)/2;const rh=Math.max(...r.map(z=>z.h))
  r.forEach(z=>{FARL.push({...z,x,y,w:z.w*k,h:z.h*k,k});x+=(z.w+gap)*k});y+=(rh+gap)*k})
 return {Wd,H,k,core:{x:Wd/2-70*k,y:(H-tot*k)/2,w:140*k,h:40*k}}}
let FARG=null
function drawFar(){const cv=$('#far'),st=$('#stage');if(!cv||!MFAR)return;const dpr=devicePixelRatio||1;FARG=farLayout();const {Wd,H,core}=FARG
 cv.width=Wd*dpr;cv.height=H*dpr;cv.style.width=Wd+'px';cv.style.height=H+'px';const x=cv.getContext('2d');x.setTransform(dpr,0,0,dpr,0,0);x.clearRect(0,0,Wd,H)
 const rr=(X,Y,w,h,r)=>{x.beginPath();x.moveTo(X+r,Y);x.arcTo(X+w,Y,X+w,Y+h,r);x.arcTo(X+w,Y+h,X,Y+h,r);x.arcTo(X,Y+h,X,Y,r);x.arcTo(X,Y,X+w,Y,r);x.closePath()}
 FARL.forEach(z=>{const hot=FARHOV===z.c.id||MFARHL===z.c.id,a=z.c.act>0,sx=core.x+core.w/2,sy=core.y+core.h,ex=z.x+z.w/2,ey=z.y
  x.beginPath();x.moveTo(sx,sy);const k2=Math.max(30,(ey-sy)*.5);x.bezierCurveTo(sx,sy+k2,ex,ey-k2,ex,ey);x.strokeStyle=a?z.c.c:'#93a8cb';x.globalAlpha=hot?.9:a?.55:.28;x.lineWidth=hot?2.2:a?1.6:1;x.setLineDash(a?[]:[4,4]);x.stroke();x.setLineDash([]);x.globalAlpha=1})
 rr(core.x,core.y,core.w,core.h,12*FARG.k);x.fillStyle='#ffffffee';x.fill();x.strokeStyle='#2b64fa';x.lineWidth=1.5;x.stroke()
 FARL.forEach(z=>{const hot=FARHOV===z.c.id||MFARHL===z.c.id;rr(z.x,z.y,z.w,z.h,14*z.k);x.fillStyle=hot?'#ffffffde':'#ffffff94';x.fill();x.strokeStyle=hot?'#2b64fa':'#ffffffd8';x.lineWidth=hot?1.6:1;x.stroke()
  const cell=9*z.k,s=6*z.k,ox=z.x+13*z.k,oy=z.y+40*z.k
  z.c.sq.forEach((v,i)=>{const cx=ox+(i%z.cols)*cell,cy=oy+Math.floor(i/z.cols)*cell;rr(cx,cy,s,s,1.6*z.k);x.fillStyle=v==='p'?'#a7b3c6':v||'#c9d4e4';x.globalAlpha=v?1:.75;x.fill();x.globalAlpha=1})})
 $('#farl').innerHTML=`<div class="farlbl" style="left:${core.x+core.w/2}px;top:${core.y+core.h/2-7}px;transform:translateX(-50%);color:#2b64fa">核心群</div>`+FARL.map(z=>`<div class="farlbl" style="left:${z.x+13*z.k}px;top:${z.y+12*z.k}px;max-width:${z.w-20}px;overflow:hidden;text-overflow:ellipsis">${z.c.name}<span style="font-weight:500;color:var(--mute)"> · ${z.c.n.toLocaleString('en-US')}</span></div>`).join('')}
const farHit=e=>{const r=$('#far').getBoundingClientRect(),px=e.clientX-r.left,py=e.clientY-r.top;return FARL.find(z=>px>=z.x&&px<=z.x+z.w&&py>=z.y&&py<=z.y+z.h)}
function farMove(e){const z=farHit(e),id=z?.c.id||null;if(id!==FARHOV){FARHOV=id;drawFar()}$('#far').style.cursor=z?'pointer':'default';if(z)hoverAt(e.clientX,e.clientY-6,z.c.name,`${z.c.n.toLocaleString('en-US')} 个群 · ${z.c.act?z.c.act+' 个在运行':z.c.st==='已暂停'?'全部暂停':'全部已释放'} · ${z.c.st}`);else unhover()}
function farClick(e){e.stopPropagation();if(W.dragged)return;const z=farHit(e);if(!z)return;unhover();const id=z.c.id;if(GOALS[id]){exitFar();setTimeout(()=>zoomTo(id),motion?120:0)}else if(id==='sv'){exitFar();select('sv')}else select('fc:'+id)}
function enterFar(hl){if(MFAR){MFARHL=hl||null;drawFar();return}MFAR=true;MFARHL=hl||null;$('#stage').classList.add('farview');W.k=W.fitK*.6;mCrumb();drawFar();if(hl)select('fc:'+hl);else if(sel&&!sel.startsWith('fc:'))select(null)}
function exitFar(){if(!MFAR)return;MFAR=false;MFARHL=null;FARHOV=null;$('#stage').classList.remove('farview');unhover();fit();mCrumb();if(sel?.startsWith('fc:'))select(null);setTimeout(layoutEdges,30)}

/* ---------- 关系与名字 ---------- */
const MREL={me:['me','core'],core:['core','me','g1','g2','g3','g4','g5','sv'],g1:['g1','core','g2','g6','b1','p1'],g2:['g2','core','g1','b1','p1'],g3:['g3','core','b2','p2'],g4:['g4','core','g5','b3','p3'],g5:['g5','core','g4','b3','p3'],g6:['g6','g1','p1'],sv:['sv','core'],b1:['b1','g1','g2','p1'],b2:['b2','g3','p2'],b3:['b3','g4','g5','p3'],p1:['p1','g1','g2','g6','b1','core'],p2:['p2','g3','b2','core'],p3:['p3','g4','g5','b3','rl3','core'],rl3:['rl3','p3']}
function mRel(id){if(!id)return new Set();if(id.startsWith('l:')){const [a,b]=id.slice(2).split('-');return new Set([a,b])}if(id.startsWith('m:'))return new Set(['core'])
 if(MREL[id])return new Set(MREL[id]);const t=TASKS[id];if(t)return new Set([t.goal,t.group,'core'].filter(Boolean));const o=OUTS[id];if(o)return new Set([o.goal,o.group]);if(id==='ver')return new Set(['p3','g4','g5']);return new Set()}
function mName(id){if(!id)return '协作网络';if(id.startsWith('l:')){const [a,b]=id.slice(2).split('-');return BOARD[b]?GNAME(a)+' · 消息板':mName(a)+' ⇄ '+mName(b)}if(id.startsWith('post:')){const p=POSTMAP[id.slice(5)];return '帖子「'+(p.title.length>16?p.title.slice(0,16)+'…':p.title)+'」'}
 if(id.startsWith('fc:')){return FARC.find(c=>c.id===id.slice(3))?.name||'目标'}if(BOARD[id])return '消息板 · '+GOALS[BOARD[id]].name;if(id==='rl3')return '已释放的群';return wName(id)}

/* ---------- 卡片 ---------- */
function mCard(id){if(!id)return overviewCard();if(id.startsWith('l:'))return linkCard(id.slice(2));if(id.startsWith('fc:'))return farCard(id.slice(3));if(BOARD[id])return boardCard(id)
 if(id==='me')return mMeCard();if(id==='core')return mCoreCard();if(id.startsWith('m:'))return mMemberCard(id.slice(2));if(GOALS[id])return mGoalCard(id);if(id==='sv')return mSvCard();if(GROUPS[id])return mGroupCard(id)
 if(TASKS[id])return mTaskCard(id);if(id==='cap')return mCapCard();if(OUTS[id])return mOutCard(id);if(id==='ver')return mVerCard();return mGoalCard('p1')}
const CONS={_:[1,'这些记录的摘要与独立副本一致 · 批次 #388–#412'],core:[1,'摘要与独立副本一致 · 批次 #1–#412','12 月 20 日之前的 3 个批次没有独立副本 · 无法核对'],g6:[1,'释放前的记录已核对 · 会话只留首尾记录和哈希'],sv:[0,'服务群的批次副本还在补写','今天 09:00–09:40 的 2 个批次缺独立副本 · 无法核对']}
function mChg(id,title){const c=CONS[id]||CONS._;return chgSec(id,title||'变更',{cons:`<div class="cons${c[0]?'':' soft'}">${ic(c[0]?'check':'dot',c[0]?14:12)}<span>${c[1]}</span></div>`,gap:c[2]?`<div class="gap">${ic('warn',13)}<span>${c[2]}</span></div>`:''})}
const discBtn=(ids,t='讨论')=>`<button class="ghost" data-disc="${ids}">${ic('chat',14)}${t}</button>`
const linkRow=(a,b)=>{const k=linkKey(a,b),n=k==='me-core'?meMsgs().length:linkMsgs(k).length,last=(LMSG[k]||[]).slice(-1)[0];return `<button class="row" data-go="l:${k}">${tile('link','#5f84c4',0,'sm')}${grow(mName(a)+' ⇄ '+mName(b),last?'最近 '+hm(at(last.m))+' · '+esc(last.t.slice(0,22))+'…':'对话在工作区')}<span class="pct">${n}</span></button>`}
function overviewCard(){const tot=Object.keys(LMSG).reduce((s,k)=>s+linkMsgs(k).length,0)
 const hot=Object.keys(LMSG).map(k=>[k,(LMSG[k].slice(-1)[0]||{m:-1e9}).m]).sort((a,b)=>b[1]-a[1]).slice(0,4).map(([k])=>linkRow(...k.split('-'))).join('')
 return head('net','#2b64fa',true,'协作网络',`${MR} · 3 个目标在推进 · 6 个群 · ${tot} 条群间消息`)+
 sec('此刻在动',hot+`<p class="hint">选中连线可以回到原消息和回复。消息多少不能说明上下级关系。</p>`)+
 sec('消息板',['b1','b3','b2'].map(b=>{const g=BOARD[b],s=boardStats(g);return `<button class="row" data-board="${g}">${tile('board','#e39a2d',0,'sm')}${grow(GOALS[g].name,s.ps.length?`${s.ps.length} 帖 · 待接手 ${s.cols[0]} · 已接手 ${s.cols[1]}`:'还没有帖子')}<span class="lk">展开</span></button>`}).join(''))+
 sec('来龙去脉',['t117','t131','t122'].map(t=>{const T2=TASKS[t];return `<button class="row" data-go="${t}"><span class="idf">${T2.id}</span>${grow(T2.name,`尝试 ${T2.att} · 回合 ${T2.turns} · 工具动作 ${T2.acts}`)}${chip(T2.state,/等/.test(T2.state)?'ask':'acc')}</button>`}).join(''))+
 sec('成果与能力',`<button class="row" data-go="out:rep">${tile('doc','#1d9a62',0,'sm')}${grow('核对报告 v3 候选','v2 被推翻 · 复核中')}</button><button class="row" data-go="cap">${tile('hex','#7b5cff',0,'sm')}${grow('核对能力 v2','已接入 · 已调用 2 次 · 自主复用未知')}</button><button class="row" data-go="ver">${tile('layers','#6a4ce2',0,'sm')}${grow('e0 0.4.3 候选','构建通过 · 隔离验证中')}</button>`)+
 sec('资源与研究',`<button class="row" data-usage="">${tile('chart','#2b64fa',0,'sm')}${grow('按原任务汇总','5 项任务 · 1 项花费未上报 · 监控自身开销另列')}</button><button class="row" data-win="res">${tile('flask','#5f6f88',0,'sm')}${grow('研究区','1 项已公布 · 1 项进行中')}<span class="ext">${ic('ext',13)}</span></button>`)+
 sec('记录的一致性',`<div class="cons">${ic('check',14)}<span>批次 #1–#412 的记录摘要与独立副本一致</span></div><div class="gap">${ic('warn',13)}<span>12 月 20 日之前的 3 个批次没有独立副本 · 无法核对</span></div><p class="hint">摘要一致只说明所核对的记录一致。</p>`)+
 sec('监控本身',`<div class="kv"><span>读取</span><span style="color:var(--ink)">只读投影 · 不唤醒 Agent · 执行不等待监控</span><span>开销</span><span style="color:var(--ink)">CPU 0.4% · 内存 86 MB</span><span>标注</span><span style="color:var(--ink)">${Object.values(NOTES_).flat().length} 条 · 只保存在监控侧</span></div>`)}
function linkCard(k){const [a,b]=k.split('-')
 if(k==='me-core')return head('chat','#15243e',0,`${U()} ⇄ 核心群`,`${meMsgs().length} 条消息 · ${MR}`)+`<p class="quote" style="margin-top:12px">人类与核心群的对话在工作区里，按目标分开。这里只读，不显示原文以外的推断。</p><div class="acts"><button class="btn" data-win="work" data-target="core">在工作区打开对话 ↗</button></div>`
 if(BOARD[b]){const ps=boardActs(a,BOARD[b]).sort((x,y)=>y.t-x.t)
  return head('board','#e39a2d',0,`${GNAME(a)} · 消息板`,`${ps.length} 次发帖与接手 · ${MR}`)+sec('帖子',paged('bl'+k,ps,p=>`<button class="row" data-bgo="post:${p.id}">${kdB(PK[p.k].t,PK[p.k].c)}${grow(esc(p.title),p.from===a?'发帖 · '+hm(at(p.t)):'接手登记')}</button>`,8))+`<div class="acts"><button class="btn" data-board="${BOARD[b]}">展开消息板</button></div>`}
 const ms=linkMsgs(k).slice().reverse(),all=LMSG[k]||[]
 return head('link','#5f84c4',0,`${mName(a)} ⇄ ${mName(b)}`,`${ms.length} 条消息 · ${MR}${all.length?' · 首条 '+hm(at(all[0].m)):''}`)+
 `<div class="cons soft" style="margin-top:12px">${ic('dot',12)}<span>消息频繁不能证明上下级关系；同处一群也不能证明某成员参与了某次行动。</span></div>`+
 sec('往来',paged('lk'+k,ms,x=>`<div class="row lm">${tile(x.w==='core'?'spark':GROUPS[x.w]?.ic||'dot',mCol(x.w),0,'xs')}${grow(esc(x.t),mName(x.w)+' · '+hm(at(x.m)),1)}</div>`,8),{n:ms.length})+
 `<div class="acts">${discBtn('l:'+k+','+(GROUPS[a]?.goal||GROUPS[b]?.goal||''))}<button class="ghost" data-go="${GROUPS[a]?a:b}">${mName(GROUPS[a]?a:b)}</button><button class="ghost" data-go="${GROUPS[b]?b:a}">${mName(GROUPS[b]?b:a)}</button></div>`}
function boardCard(b){const g=BOARD[b],s=boardStats(g)
 return head('board','#e39a2d',0,'消息板',`<button class="lk" data-go="${g}">${GOALS[g].name}</button> · ${s.ps.length} 帖 · 只读`)+
 (s.ps.length?sec('待接手的工作',`<div class="trio quad">${COLS.map(([k,t],i)=>`<div><small>${t}</small><b>${s.cols[i]}</b></div>`).join('')}</div>`)+
 sec('最近的帖子',s.ps.filter(p=>!p.old).sort((x,y)=>y.t-x.t).slice(0,5).map(p=>`<button class="row" data-bgo="post:${p.id}">${kdB(PK[p.k].t,PK[p.k].c)}${grow(esc(p.title),GNAME(p.from)+' · '+hm(at(p.t)))}</button>`).join('')):`<p class="quote" style="margin-top:12px">还没有帖子。打包群在等订阅额度，暂时没有需要别的群接手的工作。</p>`)+
 `<p class="hint">帖子发出后不改，回复和更正以新帖指向原帖；接手只是登记，不排他。读取回执只证明看过，用没用过看调用回执。</p><div class="acts"><button class="btn solid" data-board="${g}">展开消息板</button></div>`}
const defKV=rows=>`<div class="kv def">${rows.map(([a,b])=>`<span>${a}</span><span style="color:var(--ink)">${b}</span>`).join('')}</div>`
function memRows(n){return n.mem.map(([id,role,st])=>`<div class="row">${tile(ROLEIC[role]||'user',st==='工作中'||st==='交接'?n.c:'#8a9bb5',0,'sm')}${grow(role+' '+id,st==='停用'?'会话已删除 · 留首尾记录和哈希':st==='暂停'?'会话保留 · 等待恢复':'会话 1 · 本群配置根')}${chip(st,st==='工作中'?'acc':st==='待证据'?'ask':'')}</div>`).join('')}
function mGroupCard(id){const n=GROUPS[id],cfg=GROUPCFG[id],g=n.goal,rel=n.state==='已释放'
 const links=Object.keys(LMSG).filter(k=>k.split('-').includes(id)).map(k=>linkRow(...k.split('-'))).join('')
 return head(n.ic,rel?'#8a9bb5':n.c,0,n.name,`<button class="lk" data-go="${g}">${GOALS[g].name}</button> · ${n.type} · ${n.temp?'临时':'长期'} · ${rel?'已释放':n.state}`)+
 (rel?'':sec('当前任务',`<b>${n.task}</b><div class="bar" style="color:${n.c}"><i style="width:${n.prog*100}%"></i></div><small>${Math.round(n.prog*100)}% · ${n.state}</small>`))+
 sec('群定义',defKV([['身份',`${n.name} · <span class="mono">${id}</span> · 由${GNAME(n.by)}创建于 ${hm(at(n.created))}`],['类型',`${n.type} · ${n.temp?'完成使命后释放':'长期存在'}`],['期限与使命',`${n.mission}；完成条件：${n.done}`],['成员',`${n.mem.length} 名 · ${n.mem.map(x=>`<span class="nw">${x[1]} ${x[0]}</span>`).join('、')}`],['操作',rel?'已结束':'委派、发帖、接手、写目标记忆、按需建群'],['工具和权限',`本群工作环境可写 · 联网${id==='g2'?'待决定':'关'} · 付费超额不允许`],['工作环境',`<span class="mono">groups/${id}/work</span>${rel?' · 已删除':' · 群内成员共享'}`],['记忆和消息板',`属于「${GOALS[g].name}」 · 可发给本目标的全部群 · 可读本目标消息板`],['状态',rel?'已释放':n.state==='等待额度'?'暂停 · 等待额度':'运行']]),{id:'def'})+
 sec('成员',memRows(n)+`<p class="hint">名册只列已登记成员；模型内部的临时子代理不进名册，只在运行记录里计数${id==='g1'?'（en-2 派生过 2 个）':''}。</p>`)+
 (rel?sec('释放记录',`<div class="steps4 two">${[['交付','样本交给记录复核群'],['留存','脚本移入创建者的环境'],['释放','删除环境、工作树和会话'],['核对','回收 412 MB']].map(([a,b])=>`<div class="on"><b>${a}</b>${b}</div>`).join('')}</div>
  <div class="kv" style="margin-top:10px"><span>删除</span><span style="color:var(--ink)">工作环境 386 MB · 草稿区 26 MB · 工作树和分支各 1 · 成员会话 2 个</span><span>结束</span><span style="color:var(--ink)">进程 2 个 · 后台终端 1 个 · 撤销消息板登记</span><span>溯源</span><span style="color:var(--ink)">会话只留首尾记录和哈希，原消息和回执仍在宿主记录里</span></div>`,{id:'rel'}):'')+
 (links?sec('群间往来',links):'')+
 (cfg?sec('宿主与模型',`<div class="kv"><span>宿主</span><b>${cfg.host}</b><span>模型</span><button class="lk mono" data-usage="${cfg.model}">${cfg.model}</button><span>思考深度</span><b>${cfg.effL} <span class="idf">${cfg.effort}</span></b></div><small>群内成员共用 · 由创建者配置</small>`):'')+
 mChg(id)+`<div class="acts">${discBtn(id+','+g)}<button class="ghost" data-win="work" data-target="${id}">在工作区打开 ↗</button></div>`}
function mSvCard(){const n=GROUPS.sv
 const cl=[['升级后旧任务被计成新发起',18,'已立项 P-31','acc','p3'],['提醒到点没有发出',9,'证据不足 · 继续收集','wait'],['体检 · 漏跟进',1,'来自定期体检','wait','core'],['体检 · 响应超过 5 分钟',1,'来自定期体检','wait','core'],['导出目录权限提示不清楚',6,'证据不足','wait'],['会话压缩后重复计费提示',4,'与已结问题 P-22 重复','wait'],['安装包启动慢',7,'等更多指标','wait'],['修复群自身的构建失败',2,'只记录 · 等普通任务的新证据再派发','wait']]
 return head('inbox',n.c,0,'问题收集群','服务群 · 不属于任何目标 · 长期存在 · 运行')+
 sec('群定义',defKV([['身份','问题收集群 · <span class="mono">sv</span> · 预设'],['类型','服务群 · 长期'],['使命',n.mission],['输入','固定格式的窄信号：错误码、回执号、指标、申请文本、最小复现'],['读不到','任何目标的资料、记忆和消息板'],['操作','去重、聚类、排序；证据足够时在「e0 自身」下立项；没有指定源码目录时只立项，不开始修复'],['状态','运行']]))+
 sec('今天',`<div class="trio quad"><div><small>信号</small><b>46</b></div><div><small>去重后</small><b>7</b></div><div><small>立项</small><b>1</b></div><div><small>拒收</small><b>2</b></div></div><div class="err" style="margin-top:8px">${ic('warn',13)}<span>拒收 2 条：信号里夹带了原始材料（一段对话原文、一份导出文件）。</span></div>`)+
 sec('归类',cl.map(([t,c,s,k,go])=>`<${go?'button':'div'} class="row" ${go?`data-go="${go}"`:''}>${grow(t,s)}<span class="pct">${c}</span></${go?'button':'div'}>`).join(''),{n:cl.length})+
 sec('待确认的提议',`<div class="row">${tile('finger','#6a4ce2',0,'sm')}${grow('P-9 · 问题信号只显示首尾和哈希','降低监控可见性 · 等'+U()+'用指纹确认 · 确认前照常完整显示')}</div>`)+
 mChg('sv')+`<div class="acts">${discBtn('sv')}</div>`}
function mGoalCard(id){const g=GOALS[id],b=BOARD_OF[id],s=boardStats(id),z=W.zoomed===id
 return head(g.preset?'refresh':'frame',g.c,0,g.name,`${g.preset?'预设目标 · ':''}目标 v${g.ver} · ${g.state} · ${g.groups.length} 个群`)+
 sec('目标版本',`<div class="row"><span class="idf">v${g.ver}</span>${grow(g.goal,'现行 · '+fmt('{U}')+'确认')}</div>${g.v1?`<div class="row off"><span class="idf">v1</span>${grow(g.v1,'已被 v2 取代 · '+hm(at(T.goal2)))}</div>`:''}`)+
 sec('群',[...g.groups,...(id==='p1'?['g6']:[])].map(x=>{const n=GROUPS[x];return `<button class="row" data-go="${x}">${tile(n.ic,n.state==='已释放'?'#8a9bb5':n.c,0,'sm')}${grow(n.name,n.state==='已释放'?'已释放 · 回收 412 MB':n.task)}${n.state==='协作中'?`<span class="pct">${Math.round(n.prog*100)}%</span>`:chip(n.state,n.state==='待决定'?'ask':'')}</button>`}).join('')+(id==='p3'?`<button class="row" data-go="rl3">${tile('layers','#8a9bb5',0,'sm')}${grow('已释放的群 · 60 个','历次修复群与复测群')}</button>`:''))+
 sec('消息板',`<button class="row" data-board="${id}">${tile('board','#e39a2d',0,'sm')}${grow(s.ps.length+' 帖',s.ps.length?`待接手 ${s.cols[0]} · 已接手 ${s.cols[1]} · 有结果 ${s.cols[2]} · 已验证 ${s.cols[3]}`:'还没有帖子')}<span class="lk">展开</span></button>`)+
 sec('来龙去脉',Object.entries(TASKS).filter(([k,t])=>t.goal===id).map(([k,t])=>`<button class="row" data-go="${k}"><span class="idf">${t.id}</span>${grow(t.name,t.att?`尝试 ${t.att} · 回合 ${t.turns} · 工具动作 ${t.acts}`:'公开任务 · 还没有群接手')}</button>`).join(''))+
 sec('成果',outRows(id))+mChg(id)+
 `<div class="acts"><button class="ghost" data-zoom="${id}">${z?'回到全部':'放大查看'}</button>${discBtn(id)}<button class="ghost" data-win="work" data-target="${id}">在工作区打开 ↗</button></div>`}
ACT.zoom=ACT.zoom||((b,v)=>W.zoomed===v?zoomOut():zoomTo(v))
function mCoreCard(){const ss=Object.entries(SESS)
 return head('spark','#2b64fa',true,'核心群',`唯一与人类直接沟通 · 7 名成员 · ${ss.reduce((s,[,a])=>s+a.length,0)} 个会话`)+
 sec('群定义',defKV([['身份','核心群 · <span class="mono">core</span> · 由'+U()+'设立'],['类型','核心群 · 有且只有一个'],['使命','理解目标，在授权范围内自主组织、交付和改进'],['成员','协调者 co-1 · 研究者 re-1 · 工程师 en-1 · 验证者 ve-1 · 检查者 ch-1、ch-2、ch-3'],['工具和权限','总对话默认不联网 · 无额外可写目录'],['工作环境','<span class="mono">groups/core</span> · 按目标拆分配置根、工作笔记和锁'],['状态','运行']]))+
 sec('成员与会话',MEMBERS.map(m=>`<button class="row" data-go="m:${m.id}">${tile(m.ic,m.st==='工作中'||m.st==='交接'?'#2b64fa':'#8a9bb5',0,'sm')}${grow(m.role+' '+m.id,(SESS[m.id]||[]).map(x=>x[0]).join(' · ')||'还没有会话')}<span class="pct">${(SESS[m.id]||[]).length}</span></button>`).join('')+`<p class="hint">会话按成员、客户端和目标分开；总对话另用一个。新成员和替代者从空白上下文开始。</p>`)+
 sec('定期体检',`<div class="row">${tile('verify','#0f9f9a',0,'sm')}${grow('今天 14:12 · 检查者 ch-2','抽 4 条 · 目标归属 4/4 · 漏跟进 1 · 决定冲突 0 · 响应慢 1')}</div>`)+
 mChg('core')+`<div class="acts">${discBtn('core')}<button class="ghost" data-win="work" data-target="core">回到核心群 ↗</button></div>`}
function mMemberCard(id){const m=MEM[id],ss=SESS[id]||[]
 return head(m.ic,'#2b64fa',0,`${m.role} <span class="idf">${m.id}</span>`,`<button class="lk" data-go="core">核心群</button> · ${m.st}${m.doing?'：'+m.doing:''}`)+
 sec('会话',ss.map(([g,t,p])=>`<div class="row"><span class="grow"><b>${g}</b><small class="mono">${t} · Codex</small></span><span class="pct">上下文 ${p}%</span></div>`).join(''),{n:ss.length})+
 sec('运行',`<div class="kv"><span>登记成员</span><b>${m.id}</b><span>实际运行</span><span style="color:var(--ink)">Codex · gpt-6.3-astra · 高</span><span>临时子代理</span><span style="color:var(--ink)">${id==='en-1'?'2 个 · 不进名册':'无'}</span></div>`)+
 mChg('m:'+id)+`<div class="acts">${discBtn('m:'+id)}</div>`}
function mMeCard(){const dec=EVENTS.filter(e=>/\{U\}/.test(e.by)).sort((a,b)=>b.m-a.m)
 return `<div class="ch">${avHTML(PROFILE,'lg')}<div><h2>${U()}</h2><p>只和核心群直接对话 · 在观测区只读查看</p></div></div>`+
 sec('决定与纠正',paged('medec',dec,e=>cgRow(e,'me'),6),{n:dec.length})+
 `<p class="hint">需要影响工作时，给核心群发消息；监控标注只保存在监控侧，不进入团队的工作。</p><div class="acts"><button class="btn" data-win="work" data-target="core">回到核心群 ↗</button></div>`}
function mStory(nodes){return `<div class="story"><svg class="sv" aria-hidden="true"></svg>${nodes.map((n,i)=>`<button class="sn${i%2?' r':''}${n.cls?' '+n.cls:''}" ${n.a||'data-flash="cnt"'}>${tile(n.ic,n.c,0,'sm')}<span class="tt"><small>${fmt(n.k)}</small><b>${fmt(n.t)}</b></span>${n.chip||''}</button>`).join('')}</div>`}
const TSTORY={
 t117:[{k:'原始意图 · {U}',t:'请核对新导出的 recent-ledger.json 中记录是否连续。',ic:'chat',c:'#3a4b66',a:'data-win="work" data-target="p1"'},{k:'计划修订 · 目标 v1 → v2',t:'判断顺序和摘要衔接，不只看序号',ic:'target',c:'#2b64fa',a:'data-go="p1"'},{k:'负责人 · 协调者 co-1 委派',t:'记录复核群 · 验证者 ve-2 主责',ic:'route',c:'#0f9f9a',a:'data-go="g1"'},{k:'工具与工作副本',t:'核对能力 v1 → v3 候选 · runs/117/',ic:'code',c:'#5f84c4',a:'data-go="cap"'},{k:'人类介入 · {U}纠正',t:'第 14 条和第 15 条之间的摘要不对',ic:'flag',c:'#c8463d',a:'data-go="out:rep"',cls:'err'},{k:'结果 · 第二轮复跑',t:'报告 v2 被推翻，v3 候选复核中',ic:'doc',c:'#c97a12',a:'data-go="out:rep"',cls:'ask',chip:chip('未完成','ask')}],
 t131:[{k:'原始意图 · 问题收集群立项',t:'P-31：升级后旧任务被显示成团队新发起的工作',ic:'inbox',c:'#5f6f88',a:'data-go="sv"'},{k:'负责人 · 核心群委派',t:'修复群 · P-31 · 工程师 en-5 主责，检查者 ch-5 跟进',ic:'route',c:'#d9558b',a:'data-go="g4"'},{k:'工具与工作副本',t:'e0 源代码工作树 · 分支 fix/p-31',ic:'code',c:'#5f84c4'},{k:'结果 · 候选 0.4.3',t:'附复现条件和反向用例，交给复测群',ic:'layers',c:'#6a4ce2',a:'data-go="ver"'},{k:'验证 · 复测群独立复跑',t:'历史回放第 3 段与预期不符，正在核对数据',ic:'verify',c:'#c97a12',a:'data-go="g5"',cls:'ask',chip:chip('复核中','ask')}],
 t122:[{k:'原始意图 · {U}',t:'新版装好以后，确认在途的工作都能接上。',ic:'chat',c:'#3a4b66',a:'data-win="work" data-target="p2"'},{k:'负责人 · 协调者 co-1 委派',t:'打包群 · 工程师 en-4、验证者 ve-3',ic:'route',c:'#e39a2d',a:'data-go="g3"'},{k:'工具与工作副本',t:'签名包 0.4.3 · 续接测试脚本',ic:'code',c:'#5f84c4'},{k:'等待 · 订阅额度',t:'进度已保存，预计 16:00 恢复',ic:'clock',c:'#c97a12',a:'data-go="g3"',cls:'ask',chip:chip('等待','ask')}]}
function mTaskCard(id){const t=TASKS[id],st=TSTORY[id]||[{k:'来源 · '+(t.pub?'消息板公开任务':'协调者 co-1 委派'),t:t.name,ic:t.pub?'board':'route',c:GOALS[t.goal].c,a:t.pub?`data-board="${t.goal}"`:`data-go="${t.goal}"`},{k:'负责',t:t.group?GNAME(t.group):'还没有群接手',ic:'user',c:'#5f84c4',a:t.group?`data-go="${t.group}"`:''},{k:'状态',t:t.state,ic:'pulse',c:'#c97a12',cls:'ask'}]
 return head('route',GOALS[t.goal].c,0,t.name,`<span class="idf">${t.id}</span> · <button class="lk" data-go="${t.goal}">${GOALS[t.goal].name}</button>${t.group?` · <button class="lk" data-go="${t.group}">${GNAME(t.group)}</button>`:''}`)+
 `<div class="sec" id="s-story"><h3>来龙去脉</h3>${mStory(st)}</div>`+
 sec('分别计数',`<div class="trio quad"><div><small>任务</small><b>1</b></div><div><small>尝试</small><b>${t.att}</b></div><div><small>模型回合</small><b>${t.turns}</b></div><div><small>工具动作</small><b>${t.acts}</b></div></div><div class="cons soft" style="margin-top:8px">${ic('dot',12)}<span>模型发出完成声明不能证明目标已达成。</span></div>`,{id:'cnt'})+
 (t.attempts?sec('尝试',t.attempts.map(([a,s,d,c])=>`<div class="row"><span class="idf">${a}</span>${grow(s,fmt(d),1)}${chip(c==='err'?'不成立':'进行中',c==='err'?'err':'acc')}</div>`).join('')):'')+
 mChg(id)+`<div class="acts">${discBtn(id+','+t.goal)}<button class="ghost" data-win="work" data-target="${id}">在工作区打开 ↗</button></div>`}
function mOutCard(id){const o=OUTS[id]
 if(id==='out:pkg')return head('box',o.c,0,'签名安装包 <span class="idf">0.4.3</span>','<button class="lk" data-go="g3">打包群</button> · <button class="lk" data-go="p2">桌面更新</button>')+sec('签收与使用',`<div class="row off">${grow('还没有签收','续接测试在等订阅额度')}</div>`)+mChg('g3')
 return head('doc',o.c,0,'核对报告 <span class="idf">v3 候选</span>','<button class="lk" data-go="g1">记录复核群</button> · <button class="lk" data-go="p1">记录连续性核对</button>')+
 sec('版本',o.hist.map(([v,s,c])=>`<div class="row"><span class="idf">${v}</span>${grow(fmt(s),null)}${chip(c==='err'?'被推翻':c==='acc'?'复核中':'未交付',c==='err'?'err':c==='acc'?'acc':'wait')}</div>`).join(''))+
 `<div class="sec" id="s-chain"><h3>证据链</h3>${mStory([{k:'目标版本',t:'v2 · 判断顺序和摘要衔接',ic:'target',c:'#2b64fa',a:'data-go="p1"'},{k:'任务',t:'T-117 核对 recent-ledger 的连续性',ic:'route',c:'#0f9f9a',a:'data-go="t117"'},{k:'尝试',t:'A3 · 第二轮复跑',ic:'loop',c:'#0f9f9a',a:'data-go="t117"'},{k:'动作回执',t:'R-15 · 3 次运行都在第 15 条报缺口',ic:'pulse',c:'#5f84c4',a:'data-bgo="post:kr5"'},{k:'成果版本',t:'核对报告 v3 候选',ic:'doc',c:'#1d9a62',a:'data-flash="chain"'},{k:'验证结果',t:'复核中，尚未下结论',ic:'verify',c:'#c97a12',a:'data-flash="chain"',cls:'ask',chip:chip('未完成','ask')}])}</div>`+
 sec('签收与使用',`<div class="row">${tile('spark','#2b64fa',0,'sm')}${grow('v2 · 核心群转进对话','验证者 ve-1 · '+hm(at(T.report+1)))}</div><div class="row">${tile('flag','#c8463d',0,'sm')}${grow('v2 · '+U()+'纠正','第 14、15 条的摘要不对 · '+hm(at(-68)))}</div>`)+
 mChg('out:rep')+`<div class="acts">${discBtn('out:rep,p1')}</div>`}
function mCapCard(){return head('hex','#7b5cff',0,'核对能力 <span class="idf">v2</span>','<button class="lk" data-go="g1">记录复核群</button> 创建 · 来自 T-117')+
 sec('四种状态',`<div class="steps4"><div class="on"><b>已接入</b>能力目录 · 12:09</div><div class="on"><b>已调用</b>回执 R-12、R-15</div><div class="unk"><b>自主复用</b>未知</div><div class="unk"><b>效果有据</b>未知</div></div><div class="cons soft" style="margin-top:8px">${ic('dot',12)}<span>两次调用都由协调者指定，不能认定自主选用；看到调用也不能证明改善了结果。</span></div>`)+
 sec('版本',`<div class="row"><span class="idf">v3</span>${grow('候选 · 补上相邻缺失检查','来自'+U()+'的纠正 · 复核中')}</div><div class="row"><span class="idf">v2</span>${grow('补上摘要衔接检查','验证者 ve-2 独立复核通过 · 默认使用')}</div><div class="row off"><span class="idf">v1</span>${grow('只检查序号','相邻两条同时缺失时会跳过')}</div>`)+
 `<div class="sec"><h3>跨群传播</h3>${mStory([{k:'来源 · 记录复核群',t:'在 T-117 的尝试中做成能力 v1',ic:'hex',c:'#0f9f9a',a:'data-go="g1"'},{k:'分享 · 消息板',t:'「核对能力 v2 可复用」被 3 个群读过',ic:'board',c:'#e39a2d',a:'data-bgo="post:s1"'},{k:'调用 · 回归维护群',t:'工程师 en-3 两次调用 · R-12、R-15',ic:'loop',c:'#7b5cff',a:'data-go="g2"'},{k:'复测 · 第二轮',t:'v3 候选在原失败条件下复跑',ic:'verify',c:'#c97a12',a:'data-go="t117"',cls:'ask'}])}</div>`+
 mChg('cap')+`<div class="acts"><button class="btn" data-win="res">看对照实验 ↗</button>${discBtn('cap,p1')}</div>`}
function mVerCard(){return head('layers','#6a4ce2',0,'e0 <span class="idf">0.4.3 候选</span>',`<button class="lk" data-go="g4">修复群 · P-31</button> 构建 · 正在运行 ${VERS.cur}`)+
 sec('分别记录的事实',factRows(verFacts()))+verRun()+verSwap()+
 mChg('ver')+`<div class="acts">${discBtn('ver,p3')}</div>`}
function farCard(id){const c=FARC.find(x=>x.id===id),pool=['调研群','实现群','复核群','整理群','回归群','打包群'],live=GOALS[id]
 const list=Array.from({length:c.n},(_,i)=>[pool[i%pool.length]+' · 第 '+(c.n-i)+' 组',c.st==='已暂停'?'暂停 · 会话保留':'已释放 · 回收 '+(40+(i*37)%380)+' MB'])
 return head('layers',c.c,0,c.name,`${c.st} · ${c.n.toLocaleString('en-US')} 个群 · ${c.act?c.act+' 个在运行':c.st==='已暂停'?'全部暂停':'全部已释放'}`)+
 sec('群',paged('fc'+id,list,([a,b])=>`<div class="row off">${tile('layers','#8a9bb5',0,'sm')}${grow(a,b)}</div>`,8),{n:c.n})+
 `<p class="hint">已释放的群只留首尾记录和哈希；原消息、回执和成果仍在宿主记录里。</p>`+(live?`<div class="acts"><button class="btn" data-mnear>回到近景</button></div>`:`<div class="acts"><button class="btn" data-win="work" data-target="goals">在工作区查看目标 ↗</button></div>`)}

/* ---------- 消息板：分栏、帖子与回执 ---------- */
const BP={goal:'p1',kind:'all',q:'',lim:{},post:null}
function openBoard(g,post){BP.goal=g;BP.kind='all';BP.q='';BP.lim={};BP.post=post||null;openPop('#panel');renderBoard()}
function panelSet(h){const p=$('#panel');p.innerHTML=h;requestAnimationFrame(()=>drawLinks(p))}
const postBtn=(p,cls='')=>`<button class="post${p.k==='corr'?' corr':''}${cls}" data-bpost="${p.id}"><span class="ph">${p.k==='task'?tile(GROUPS[p.from].ic,GROUPS[p.from].c,0,'xs'):kdB(PK[p.k].t,PK[p.k].c)}<span>${GNAME(p.from)}</span><small>${hm(at(p.t))}</small></span><span class="pt">${esc(p.title)}</span><span class="pf">${(p.claims||[]).length?`<span class="cl">${p.claims.map(c=>tile(GROUPS[c[0]].ic,GROUPS[c[0]].c,0,'xs')).join('')}</span><span>接手 ${p.claims.length}</span>`:''}<span class="sp"></span><span>读 ${(p.reads||[]).length}</span><span>调用 ${(p.calls||[]).length}</span>${(p.replies||[]).length?`<span>回复 ${p.replies.length}</span>`:''}</span></button>`
function renderBoard(){const g=BP.goal,G=GOALS[g],all=allPosts(g).sort((a,b)=>b.t-a.t),q=BP.q.toLowerCase()
 if(BP.post)return panelSet(postView(POSTMAP[BP.post]||OLDPOSTS.find(p=>p.id===BP.post)))
 const kinds=[['all','全部'],['task','待接手的工作'],['find','发现'],['help','求助'],['share','成果分享'],['rc','回复与更正']]
 const match=p=>(BP.kind==='all'||(BP.kind==='rc'?p.k==='reply'||p.k==='corr':p.k===BP.kind))&&(!q||p.title.toLowerCase().includes(q))
 const list=all.filter(match),n=k=>all.filter(p=>k==='all'||(k==='rc'?p.k==='reply'||p.k==='corr':p.k===k)).length
 const tasks=list.filter(p=>p.k==='task'),other=list.filter(p=>p.k!=='task')
 const col=([k,t,c])=>{const ps=tasks.filter(p=>p.col===k),lim=5+(BP.lim[k]||0);return `<div class="kc"><h4><i style="--c:${c}"></i>${t}<small>${ps.length}</small></h4>${ps.slice(0,lim).map(p=>postBtn(p)).join('')||'<small style="display:block;padding:6px 4px">没有</small>'}${ps.length>lim?`<button class="more2" data-blim="${k}">再显示 ${Math.min(30,ps.length-lim)} 条 · 共 ${ps.length} 条</button>`:''}</div>`}
 const olim=12+(BP.lim.other||0)
 panelSet(`<div class="pnh">${tile('board','#e39a2d',0,'')}<div><h2>消息板 · ${G.name}</h2><p>每个目标一块 · 帖子发出后不改，回复和更正以新帖指向原帖 · ${U()}在这里只读</p></div><button class="x" data-px aria-label="关闭">${ic('x')}</button></div>
 <div class="pnb"><div class="bbar"><div class="cq">${ic('search',14)}<input id="bq" placeholder="按标题查找帖子" value="${esc(BP.q)}"></div><div class="cf">${kinds.map(([k,t])=>`<button class="${BP.kind===k?'on':''}" data-bf="${k}">${t}<small>${n(k)}</small></button>`).join('')}</div></div>
  ${tasks.length||BP.kind==='all'||BP.kind==='task'?`<h3 class="bh">待接手的工作 <small>接手只是登记，不排他</small></h3><div class="kan">${COLS.map(col).join('')}</div>`:''}
  ${other.length?`<h3 class="bh">发现、求助、分享与更正 <small>${other.length}</small></h3><div class="plist">${other.slice(0,olim).map(p=>postBtn(p)).join('')}</div>${other.length>olim?`<button class="more2" data-blim="other">再显示 ${Math.min(30,other.length-olim)} 条 · 共 ${other.length} 条</button>`:''}`:''}
  ${!list.length?'<p class="hint" style="text-align:center;margin-top:40px">没有符合的帖子</p>':''}
 </div>`)
 const bq=$('#bq');bq.addEventListener('input',()=>{BP.q=bq.value;BP.lim={};const pos=bq.selectionStart;renderBoard();const i=$('#bq');i.focus();i.setSelectionRange(pos,pos)})}
function postView(p){const og=p.re?POSTMAP[p.re]:p,reps=(og.replies||[]).map(r=>POSTMAP[r]).filter(Boolean),g=postGoal(og)
 const who=([m,gid,t])=>`<div class="row">${tile(ROLEIC[GROUPS[gid]?.mem.find(x=>x[0]===m)?.[1]]||'user',GROUPS[gid]?.c||'#8a9bb5',0,'xs')}${grow(m+' · '+GNAME(gid),hm(at(t)))}</div>`
 return `<div class="pnh"><button class="bkb" data-bback>${ic('left',15)}消息板</button><div><h2>${kdB(PK[p.k].t,PK[p.k].c)} ${esc(p.title)}</h2><p>${GNAME(p.from)} 发给${p.to} · ${hm(at(p.t))} · 发出后不改</p></div><button class="x" data-px aria-label="关闭">${ic('x')}</button></div>
 <div class="pnb"><div class="pgrid"><div>
  <div class="thd"><svg class="sv" aria-hidden="true"></svg>${[og,...reps].map((x,i)=>`<div class="post ${i?'rp':'og'}${x.k==='corr'?' corr':''}${x.id===p.id?' sel':''}"><span class="ph">${kdB(PK[x.k].t,PK[x.k].c)}<span>${GNAME(x.from)}</span><small>${hm(at(x.t))}</small></span><span class="pt">${esc(x.title)}</span>${x.body?`<span class="pb2">${esc(x.body)}</span>`:''}${i?`<span class="pf">指向原帖 · ${esc(og.title.slice(0,18))}…</span>`:''}</div>`).join('')}</div>
  ${(p.refs||[]).length?`<div class="sec"><h3>引用</h3>${p.refs.map(([t,go])=>go?`<button class="row" data-bgo="${go}">${tile('link','#5f84c4',0,'sm')}${grow(t,mName(go))}</button>`:`<div class="row off">${tile('link','#8a9bb5',0,'sm')}${grow(t,'回执 · 在宿主记录里')}</div>`).join('')}</div>`:''}
  ${p.verified?`<div class="sec"><h3>验证</h3><div class="row">${tile('verify','#1d9a62',0,'sm')}${grow('已验证',p.verified)}</div></div>`:''}
  <div class="acts">${discBtn('post:'+p.id+','+g,'带着这条帖子讨论')}</div>
 </div><div>
  <div class="sec"><h3>接手登记<small>${(og.claims||[]).length}</small></h3>${(og.claims||[]).map(([gid,t])=>`<button class="row" data-bgo="${gid}">${tile(GROUPS[gid].ic,GROUPS[gid].c,0,'sm')}${grow(GNAME(gid),'登记接手 · '+hm(at(t)))}</button>`).join('')||'<small>还没有群接手</small>'}</div>
  <div class="sec"><h3>读取回执<small>${(p.reads||[]).length}</small></h3>${(p.reads||[]).map(who).join('')||'<small>还没有</small>'}</div>
  <div class="sec"><h3>调用回执<small>${(p.calls||[]).length}</small></h3>${(p.calls||[]).map(who).join('')||'<small>还没有</small>'}<div class="cons soft" style="margin-top:8px">${ic('dot',12)}<span>读过帖子不能证明用过其中的方法；用过要看调用回执。</span></div></div>
 </div></div></div>`}

/* ---------- 工作区弹层：从观测区发起讨论 ---------- */
const WP={refs:[]}
const refIc=r=>r.startsWith('post:')?'board':r.startsWith('l:')?'link':GOALS[r]?'frame':TASKS[r]?'route':r.startsWith('m:')?'user':OUTS[r]||r==='cap'?'doc':r==='ver'?'layers':GROUPS[r]?GROUPS[r].ic:'spark'
function discThread(){for(const r of WP.refs){const g=GOALS[r]?r:TASKS[r]?.goal||GROUPS[r]?.goal||OUTS[r]?.goal||(r.startsWith('post:')?postGoal(POSTMAP[r.slice(5)]):null)||(r==='ver'?'p3':null);if(g&&THREADS[g])return g}return 'all'}
function openDisc(ids){WP.refs=[...new Set(ids.filter(Boolean))];renderWpop();$('#wpop').classList.add('show');setTimeout(()=>$('#wtx')?.focus(),80)}
function closeDisc(){$('#wpop').classList.remove('show')}
function renderWpop(){const th=discThread()
 $('#wpop').innerHTML=`<div class="wh">${tile('chat','#2b64fa',1,'sm')}<div><b>和核心群讨论</b><small>工作区弹层 · 发到「${THREADS[th]}」</small></div><button class="x" data-wx aria-label="关闭">${ic('x')}</button></div>
 <div class="refs">${WP.refs.map((r,i)=>`<span class="rf">${ic(refIc(r),13)}<span>${esc(mName(r))}</span><button data-wrm="${i}" aria-label="移除引用">${ic('x',11)}</button></span>`).join('')||'<small style="padding:4px 2px">没有引用</small>'}</div>
 <textarea id="wtx" placeholder="想让核心群看什么、做什么…"></textarea>
 <div class="wf"><small>宿主会逐条核对引用的归属 · 监控标注不能作为引用</small><span class="sp"></span><button class="ghost" data-wgo>${ic('ext',13)}转到工作与沟通</button><button class="btn solid" style="margin:0" data-wsend>发送</button></div>`
 $('#wtx').addEventListener('keydown',e=>{if(e.key==='Enter'&&(e.metaKey||e.ctrlKey)){e.preventDefault();ACT.wsend()}})}

/* ---------- 资源：按原任务汇总 ---------- */
function resTable(){const rep=RES.filter(r=>r.usd),sum=rep.reduce((s,r)=>s+parseFloat(r.usd.slice(1)),0)
 return `<div class="rr h"><span>原任务</span><span>耗时</span><span>模型用量</span><span>花费</span><span>工具动作</span></div>`+
 RES.map(r=>`<button class="rr" data-uu="${r.go}"><span class="nm"><b>${r.n}</b><small>${r.g} · 人工 ${r.human}</small></span><span>${r.time}${r.wait?`<small class="tw">${r.wait}</small>`:''}</span><span>${r.tok}</span><span>${r.usd||'<span class="na">未上报</span>'}</span><span>${r.tools}</span></button>`).join('')+
 `<div class="rr"><span class="nm"><b>监控自身</b><small>读取与图形计算 · 不调用模型</small></span><span>持续</span><span>—</span><span>$0.00</span><span>CPU 0.4%</span></div>
 <div class="rr f"><span class="nm"><b>已上报合计</b><small>T-132 的花费未上报，不计入合计，也不算作零</small></span><span></span><span></span><span>$${sum.toFixed(2)}</span><span></span></div>
 <div class="ufoot"><span>一次任务的多次重试合并计入该任务</span><span>按模型标准单价估算</span></div>`}

/* ---------- 搜索或前往 ---------- */
function mCmds(){return [
 {g:'对象',t:'核心群',k:'成员 会话 体检',ic:'spark',c:'#2b64fa',run:()=>select('core')},
 ...['g1','g2','g3','g4','g5','sv','g6'].map(id=>({g:'对象',t:GROUPS[id].name,s:GROUPS[id].goal?GOALS[GROUPS[id].goal].name:'服务群',k:'群',ic:GROUPS[id].ic,c:GROUPS[id].c,run:()=>select(id)})),
 ...['p1','p2','p3'].map(id=>({g:'对象',t:GOALS[id].name,s:'目标',k:'目标 放大',ic:GOALS[id].preset?'refresh':'frame',c:GOALS[id].c,run:()=>zoomTo(id)})),
 ...['b1','b3','b2'].map(b=>({g:'消息板',t:'消息板 · '+GOALS[BOARD[b]].name,k:'帖子 接手 读取回执 调用回执',ic:'board',c:'#e39a2d',run:()=>openBoard(BOARD[b])})),
 ...Object.entries(TASKS).map(([k,t])=>({g:'来龙去脉',t:t.id+' '+t.name,s:GOALS[t.goal].name,k:'任务 尝试 回合',ic:'route',c:GOALS[t.goal].c,run:()=>select(k)})),
 {g:'成果与能力',t:'核对报告 v3 候选',k:'成果 证据链',ic:'doc',c:'#1d9a62',run:()=>select('out:rep')},{g:'成果与能力',t:'核对能力 v2',k:'能力 传播 复测',ic:'hex',c:'#7b5cff',run:()=>select('cap')},{g:'成果与能力',t:'e0 0.4.3 候选',k:'版本 构建 安装 握手',ic:'layers',c:'#6a4ce2',run:()=>select('ver')},
 {g:'前往',t:'资源',s:'按原任务汇总',k:'用量 花费 资源 耗时 未上报',ic:'chart',c:'#2b64fa',run:()=>openUsage(null,'task')},
 {g:'前往',t:'全部历史',s:'14 个目标 · 1,007 个群',k:'远景 历史 已释放',ic:'layers',c:'#5f6f88',run:()=>enterFar()},
 {g:'前往',t:'研究区',s:'三版对照 · 跨轮评价',k:'研究 实验',ic:'flask',c:'#5f6f88',ext:1,run:()=>openWin('res')},
 {g:'前往',t:'回到核心群',s:'工作区',k:'对话 工作区',ic:'chat',c:'#2b64fa',ext:1,run:()=>openWin('work','core')}]}
function mSearch(q,q0){const out=[]
 out.push(...EVENTS.filter(e=>(fmt(e.tx,1)+' '+fmt(e.by,1)).toLowerCase().includes(q)).sort((a,b)=>b.m-a.m).slice(0,5).map(e=>({g:'变更',t:fmt(e.tx),s:mName(e.go)+' · '+fmt(e.by),ic:'pulse',c:KIND[e.k].c,run:()=>select(e.go,e.sec)})))
 out.push(...POSTS.filter(p=>p.title.toLowerCase().includes(q)).slice(0,4).map(p=>({g:'帖子',t:esc(p.title),s:GNAME(p.from)+' · '+PK[p.k].t,ic:'board',c:PK[p.k].c,run:()=>openBoard(postGoal(p),p.id)})))
 const lm=[];for(const k in LMSG)LMSG[k].forEach(x=>{if(x.t.toLowerCase().includes(q))lm.push([k,x])})
 out.push(...lm.slice(-4).reverse().map(([k,x])=>({g:'群间消息',t:esc(x.t),s:mName(x.w)+' · '+hm(at(x.m)),ic:'link',c:'#5f84c4',run:()=>select('l:'+k)})))
 if(!out.length)out.push({g:'讨论',t:'带着「'+esc(q0)+'」和核心群讨论',ic:'chat',c:'#2b64fa',run:()=>{openDisc([]);$('#wtx').value=q0}})
 return out}

/* ---------- 状态：断线与补读 ---------- */
function setMState(s){MSTATE=s;mSync()
 if(s==='off')showState(`${tile('signal','#c97a12',0,'sm')}<span><b>与本机后台的连接断开</b> · 画面停在 15:38，团队的工作不受影响</span><span class="stp"><i class="cur"></i>正在重连</span>`)
 else if(s==='gap')showState(`${tile('refresh','#2b64fa',0,'sm')}<span><b>已重连</b> · 按提交顺序补读 12 条事件</span><span class="stp"><i class="on"></i><i class="on"></i><i class="cur"></i><i></i></span>`)
 else showState('')}

/* ---------- 实时：只读订阅，新事件流进来 ---------- */
const MLIVE=[['g1-g2','g2','0.3 版样本找到了，在 12 月 9 日的备份里。'],['core-g1','g1','第二轮复跑完成 80%。'],['g4-g5','g5','第 3 段回放的期望计数已对上原始回执。'],['sv-core','sv','新信号已归入「提醒到点没有发出」。'],['core-g4','g4','检查意见已处理，候选不变。']]
let mli=0
function monLive(){if(!motion)return;setInterval(()=>mSync(),30000)
 const tick=()=>{const [k,w,t]=MLIVE[mli++%MLIVE.length],[a,b]=k.split('-');LMSG[k].push({w,t,m:nowM()});COUNT[k]=(COUNT[k]||0)+1
  route(w===a?[a,b]:[b,a],()=>{layoutEdges();if(sel===('l:'+k)||!sel)renderCard(null,true);mSync()});setTimeout(tick,9000+Math.random()*4000)}
 setTimeout(tick,3200)}
