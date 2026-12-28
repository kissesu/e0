/* e0 高保真设计稿 · 工作区窗口
   人类在这里与核心群协作：对话、目标与授权、群成员与配置、跟进与记忆、目标与成果。
   协作网络（零侵入监控）和研究在各自的窗口里打开。 */
'use strict'
let EMPTY=false,thread='p1',opened=false,peekT,decided='',netOK=false,hostState='ok',lastProp=null
const TALK={atts:[],reply:null,refs:[]}
const MAXN=6,MAXB=32*1024*1024
const GSTATE={}
const memOn=m=>m.st==='工作中'||m.st==='交接'
const onCount=()=>MEMBERS.filter(memOn).length
const gname=id=>GOALS[id]?.name||id
const colorOf=id=>id==='me'?'#15243e':id==='core'?'#2b64fa':GROUPS[id]?.c||'#93a8cb'

/* ---------- 启动 ---------- */
function bootWork(o={}){
 EMPTY=Q.has('empty')||!!o.empty;IDLE=EMPTY
 if(EMPTY){MEMBERS.forEach(m=>{m.st='可接手';m.doing=''});Object.assign(GOALS.p3,{state:'未指定目录',groups:[],dirs:[],src:null});Object.assign(REL,{p3:['p3','p3w','core'],p3w:['p3w','p3','core'],core:['core','me','sv','p3w'],sv:['sv','core']})}
 PROPS['P-8'].state='draft'
 shell({win:'work',wn:'工作区',cmd:'搜索或前往',stage:true,card:true,
  tr:`<button class="pill" data-win="mon" aria-label="在观测区打开协作网络">${ic('net')}<span>协作网络</span><span class="ext">${ic('ext',13)}</span></button>${meterHTML()}`,
  extra:`<div id="peek" role="status"></div>
  <section id="talk" aria-label="与核心群的对话">
   <div class="th"><div id="threads"></div><button class="fold" id="fold" aria-label="收起对话">${ic('down')}</button></div>
   <div id="msgs"></div><div id="tray"></div>
   <div id="drop">松开即可附加<small>每条消息最多 6 件，合计 32 MiB 以内</small></div>
   <div class="bar2"><button class="tile solid" id="talkTile" style="--c:#2b64fa" aria-label="展开对话">${ic('spark',17)}</button>
    <button class="clip" id="clip" aria-label="附加文件、图片或录屏">${ic('clip',17)}</button>
    <input id="say" autocomplete="off" aria-label="发给核心群">
    <button id="askchip"><i></i><span></span></button>
    <button class="up" id="up" aria-label="展开对话">${ic('up')}</button></div>
   <input type="file" id="tfile" multiple hidden>
  </section>`})
 Object.assign(WIN,{cardFor:wCard,nameOf:wName,relSet:wRel,onSelect:wOnSelect,cmds:wCmds,search:wSearch,crumb:wCrumb,
  edgeHover:e=>[wName(e.a)+' ⇄ '+wName(e.b),(e.a==='me'?Object.values(MSGS).flat().filter(m=>!m.typing).length:(LMSG[e.a+'-'+e.b]||LMSG[e.b+'-'+e.a]||[]).length)+' 条消息'],
  edgeClick:e=>e.a==='me'?openTalk():select(e.b),usageGo:v=>select(v),
  escape:typing=>{if(typing&&document.activeElement===$('#say')&&(TALK.reply||TALK.atts.length||TALK.refs.length)&&!$('#say').value){clearTray();return true}
   if(!popOpen&&!typing&&opened){closeTalk();return true}return false},
  sheetLocked:()=>!!$('#sheet .sbox.lock')})
 buildWorld();talkInit();palInit();keysInit();sparkInit();wCrumb();askchip()
 select(null)
 if(!SHOT){if(!PROFILE)firstRun(1);else startLive()
  const h=decodeURIComponent(location.hash.slice(1));if(h&&PROFILE)setTimeout(()=>select(h),300)}
}

/* ---------- 画布：称呼 → 核心群 → 目标（群） ---------- */
function buildWorld(){
 worldInit(1100,700,EMPTY?{x:280,y:0,w:810,h:520}:{x:20,y:4,w:1060,h:684})
 if(!EMPTY){
  addFrame('p1',{x:24,y:296,w:520,h:384,c:GOALS.p1.c});addFrame('p2',{x:560,y:296,w:254,h:384,c:GOALS.p2.c});addFrame('p3',{x:828,y:296,w:254,h:384,c:GOALS.p3.c,cls:'preset'})}
 const me=addNode('me','button me',0,14,0,'#15243e');me.setAttribute('aria-label','称呼与个人')
 const core=addNode('core','core',300,92,500,'#2b64fa',e=>{const b=e.target.closest('[data-m]');select(b?'m:'+b.dataset.m:'core')})
 core.innerHTML=`<div class="nh"><span class="tile solid" style="--c:#2b64fa">${ic('spark',17)}</span><div class="tt"><div class="tl"><b>核心群</b><span class="st live" id="coreLive"></span></div><small id="coreSub"></small></div></div>
  <div class="roster">${MEMBERS.map(m=>`<button class="mt ${MEMSTATE[m.st]||''}" data-m="${m.id}">${ic(m.ic,13)}${m.short}${m.id.startsWith('ch')?' '+m.id.slice(3):''}</button>`).join('')}</div>
  <div class="cline">${ic('route',13)}<span>协调者 co-1 分管 ${EMPTY?0:3} 个目标</span><span>·</span><span>Codex · gpt-6.3-astra · 高</span></div>`
 core.querySelectorAll('[data-m]').forEach(b=>{const m=MEM[b.dataset.m];hoverOn(b,()=>m.role+' '+m.id,()=>m.st+(m.doing?'：'+m.doing:''))})
 if(!EMPTY){
  const sv=addNode('sv','grp',852,100,224,GROUPS.sv.c)
  sv.innerHTML=`<div class="nh"><span class="tile" style="--c:${GROUPS.sv.c}">${ic('inbox',17)}</span><div class="tt"><div class="tl"><b>问题收集群</b><span class="st wait">服务群</span></div><small>不属于任何目标 · 只收窄信号</small></div></div><div class="nf"><span>今日 46 条信号 · 去重后 7 个问题</span></div>`
  const pos={g1:[44,350],g2:[292,350],g3:[571,350],g4:[839,350],g5:[839,520]}
  for(const id in pos){addNode(id,'grp',pos[id][0],pos[id][1],232,GROUPS[id].c,e=>{const b=e.target.closest('[data-go],[data-talk]');if(!b)select(id);else if(b.dataset.talk!=null)openTalk(b.dataset.talk);else select(b.dataset.go,null,'root')});renderGroup(id)}
  addNode('g6','grp past',44,520,232,GROUPS.g6.c).innerHTML=`<div class="nh"><span class="tile" style="--c:#8a9bb5">${ic('broom',17)}</span><div class="tt"><div class="tl"><b>样本整理群</b><span class="st wait">已释放</span></div><small>已回收 412 MB</small></div></div><div class="nf"><span>交付 → 留存 → 释放 → 核对</span></div>`
  addEdges([{a:'me',b:'core',k:'v',w:3},{a:'core',b:'g1',k:'v',pa:.14,w:2.2},{a:'core',b:'g2',k:'v',pa:.34,w:1.4},{a:'core',b:'g3',k:'v',pa:.62,w:1.2},{a:'core',b:'g4',k:'v',pa:.86,pb:.3,w:1.4},{a:'g4',b:'g5',k:'v',w:1.2},{a:'g1',b:'g6',k:'v',pa:.3,pb:.3,dash:1},{a:'sv',b:'core',k:'h',w:.8}],colorOf)
 }else{
  addFrame('p3',{x:420,y:300,w:260,h:180,c:GOALS.p3.c,cls:'preset'})
  addNode('sv','grp',852,100,224,GROUPS.sv.c).innerHTML=`<div class="nh"><span class="tile" style="--c:${GROUPS.sv.c}">${ic('inbox',17)}</span><div class="tt"><div class="tl"><b>问题收集群</b><span class="st wait">服务群</span></div><small>不属于任何目标 · 只收窄信号</small></div></div><div class="nf"><span>今日 0 条信号</span></div>`
  addNode('p3w','grp',434,354,232,GOALS.p3.c,()=>select('auth:p3'));renderP3w()
  addEdges([{a:'me',b:'core',k:'v',w:3},{a:'core',b:'p3w',k:'v',w:1.2,dash:1},{a:'sv',b:'core',k:'h',w:.8}],colorOf)
 }
 frameLabels();renderMe();coreLive()
 layoutEdges();const ro=new ResizeObserver(()=>layoutEdges());Object.keys(W.dom).filter(k=>W.dom[k].classList.contains('nd')).forEach(k=>ro.observe(W.dom[k]))
 $('#world').style.transition='none';fit();void $('#world').offsetWidth;$('#world').style.transition=''
 ambient(e=>e.a==='me'&&Math.random()<.5)
}
function renderP3w(){const d=W.dom.p3w;if(!d)return;const s=GOALS.p3.src
 d.innerHTML=`<div class="nh"><span class="tile" style="--c:${GOALS.p3.c}">${ic('folder',17)}</span><div class="tt"><div class="tl"><b>源码目录</b><span class="st${s?'':' wait'}">${s?'已指定':'未指定'}</span></div><small>${s?`<span class="mono">${s}</span>`:'未指定时只收集信号、立项'}</small></div></div><div class="nf">${s?'<span>等问题收集群立项</span>':`<span class="tag" style="--tc:${GOALS.p3.c}">${ic('plus',12)}指定目录</span>`}</div>`}
function frameLabels(){for(const id in W.frames){const g=GOALS[id],st=gState(id),l=W.dom[id+'L']
 l.innerHTML=`<span class="tile sm" style="--c:${g.c}">${ic(g.preset?'refresh':'frame',14)}</span>${g.name}<small>${g.preset?'预设 · ':''}${st} · ${g.groups.length} 个群</small>`
 W.dom[id].classList.toggle('paused',st==='已暂停');placeLabel(id)}}
const gState=id=>GSTATE[id]||GOALS[id].state
function renderGroup(id){const n=GROUPS[id],paused=gState(n.goal)==='已暂停',st=paused?'暂停':n.state,run=st==='协作中'
 const sc=run?`<span class="st">${Math.round(n.prog*100)}%</span>`:`<span class="st ${st==='待决定'?'ask':'wait'}">${st}</span>`
 const tg={g1:`<button class="tag" data-go="out:rep" style="--tc:#1d9a62">${ic('doc',12)}核对报告 v3 候选</button>`,
  g2:decided?`<span class="tag">${ic('check',12)}${netOK?'已允许联网':'改用本机样本'}</span>`:`<button class="tag ask" data-talk="dec" style="--tc:#c97a12">${ic('flag',12)}待决定 · 联网</button>`,
  g3:`<span class="tag">${ic('clock',12)}预计 16:00 恢复</span>`,g4:`<button class="tag vio" data-go="ver" style="--tc:#5a3fcf">${ic('layers',12)}候选 0.4.3</button>`,g5:`<span class="tag">${ic('verify',12)}独立复跑</span>`}[id]||''
 W.dom[id].innerHTML=`<div class="nh"><span class="tile" style="--c:${n.c}">${ic(n.ic,17)}</span><div class="tt"><div class="tl"><b>${n.name}</b>${sc}</div><small>${n.task}</small></div></div>
 <div class="pb${run?' run':''}"><i style="width:${n.prog*100}%"></i></div>
 <div class="nf"><span>${n.mem.length} 名成员</span><span class="sp"></span>${tg}</div>
 <div class="more"><div><div class="mrow">${n.mem.map(x=>`<span class="tag">${x[1].slice(0,2)} ${x[0]}</span>`).join('')}</div></div></div>`
 W.dom[id].classList.toggle('paused',paused);if(sel)highlight()}
function renderMe(){const d=W.dom.me;d.innerHTML=`${avHTML(PROFILE)}<b>${U()||'…'}</b>`
 d.style.left=(W.dom.core.offsetLeft+W.dom.core.offsetWidth/2-d.offsetWidth/2)+'px'
 $('#coreSub').innerHTML=(PROFILE?fmt('唯一与{U}直接对话'):'唯一直接对话的群')+' · 7 名成员'}
function coreLive(){const n=onCount();$('#coreLive').textContent=n?n+' 人在工作':'待命'}
function wCrumb(){const c=$('#crumb'),z=W.zoomed
 c.innerHTML=z?`<button class="bk" data-zout>${ic('left',14)}全部目标</button><span class="cur">${gname(z)}</span>`:`<button data-goals><span class="cur">全部目标</span><span class="cnt">${EMPTY?1:3 + GOALS_MORE.length}</span></button>`}
ACT.zout=()=>zoomOut()
ACT.goals=()=>select('goals',null,'root')

/* ---------- 对象关系与名字 ---------- */
const REL={me:['me','core'],core:['core','me','g1','g2','g3','g4','sv'],g1:['g1','core','g6','p1'],g6:['g6','g1','p1'],g2:['g2','core','p1'],g3:['g3','core','p2'],g4:['g4','core','g5','sv','p3'],g5:['g5','g4','p3'],sv:['sv','core','g4'],p1:['p1','g1','g2','g6','core'],p2:['p2','g3','core'],p3:['p3','g4','g5','core','sv']}
function objGoal(id){if(!id)return null;if(GOALS[id])return id;if(id.startsWith('auth:'))return id.slice(5);if(GROUPS[id])return GROUPS[id].goal;if(TASKS[id])return TASKS[id].goal;if(OUTS[id])return OUTS[id].goal;if(id==='ver')return 'p3';return null}
function wRel(id){if(!id)return new Set();if(id.startsWith('m:')||id==='follow'||id==='model')return new Set(['core','me']);const g=objGoal(id)
 if(!REL[id]&&g){const s=new Set(REL[g]);return s}return new Set(REL[id]||[])}
function wName(id){if(!id)return '此刻';if(id==='me')return U();if(id==='core')return '核心群';if(id.startsWith('m:')){const m=MEM[id.slice(2)];return m.role+' '+m.id}
 if(id.startsWith('auth:'))return '目标与授权';if(GOALS[id])return GOALS[id].name;if(GROUPS[id])return GROUPS[id].name;if(TASKS[id])return TASKS[id].id+' '+TASKS[id].name;if(OUTS[id])return OUTS[id].name+' '+OUTS[id].ver
 return {ver:'版本 0.4.3',follow:'跟进与记忆',goals:'全部目标',pin:'消息板帖子',model:'宿主、模型与思考深度'}[id]||'返回'}
function wOnSelect(id){const g=objGoal(id);if(g&&g!==thread&&THREADS[g])setThread(g)}

/* ---------- 卡片 ---------- */
function wCard(id){if(!id)return nowCard();if(id==='me')return meCard();if(id==='core')return coreCard();if(id.startsWith('m:'))return memberCard(id.slice(2))
 if(id.startsWith('auth:'))return authCard(id.slice(5));if(GOALS[id])return goalCard(id);if(id==='sv')return svCard();if(GROUPS[id])return groupCard(id)
 if(TASKS[id])return taskCard(id);if(id==='cap')return capCard();if(OUTS[id])return outCard(id);if(id==='ver')return verCard()
 if(id==='follow')return followCard();if(id==='goals')return goalsCard();return elsewhereCard(id)}
const groupRow=g=>{const n=GROUPS[g],st=gState(n.goal)==='已暂停'?'暂停':n.state;return `<button class="row" data-go="${g}">${tile(n.ic,n.c,0,'sm')}${grow(n.name,n.task)}${st==='协作中'?`<span class="pct">${Math.round(n.prog*100)}%</span>`:chip(st,st==='待决定'?'ask':'wait')}</button>`}
const propPending=()=>EMPTY?[]:Object.values(PROPS).filter(p=>p.state==='待确认')
function pendingRows(){let h=''
 if(!decided&&!EMPTY)h+=`<button class="row" data-talk="dec"><i class="dia"></i>${grow('允许「记录连续性核对」联网吗？','回归维护群要下载 0.3 版记录样本做对照')}<span class="lk">去对话</span></button>`
 propPending().forEach(p=>h+=`<button class="row" data-prop="${p.id}"><i class="dia acc"></i>${grow('提议 '+p.id+' · '+propTitle(p),p.kind+' · 需要指纹确认')}<span class="lk">去确认</span></button>`)
 return h}
const propTitle=p=>({'P-7':'修改检查者 ch-1 的规范','P-8':'「记录连续性核对」开启联网','P-9':'问题信号只显示首尾和哈希'})[p.id]||p.kind
function nowCard(){
 if(EMPTY)return head('pulse','#2b64fa',true,'此刻','只有预设目标 · 核心群 7 名成员待命')+
  sec('从这里开始',`<p class="quote">${fmt('在左下方的对话里告诉核心群想做的事。一次讨论可以只留下对话；产生长期工作时，核心群会建立目标，写明理解、约束和授权。')}</p><button class="btn solid" data-talk="">打开对话</button>`)+
  sec('预设',`<button class="row" data-go="auth:p3">${tile('refresh',GOALS.p3.c,0,'sm')}${grow('e0 自身','预设目标 · 指定 e0 的源代码目录后才开始修复；未指定时只收集信号、立项',1)}<span class="lk">指定目录</span></button><button class="row" data-go="sv">${tile('inbox',GROUPS.sv.c,0,'sm')}${grow('问题收集群','预设服务群 · 今天 0 条信号')}</button>`)+
  sec('核心群',`<div class="mgrid">${MEMBERS.map(m=>`<button class="mc" data-go="m:${m.id}">${ic(m.ic,16)}<span class="t"><b>${m.role} <small>${m.id}</small></b><small>可接手</small></span></button>`).join('')}</div>`)+
  sec('模型账号',ACCOUNTS.map(a=>`<button class="row" data-go="me" data-sec="acct">${tile('cpu',a.c,0,'sm')}${grow(a.name+' · '+a.login,a.client+' · '+a.models)}${chip('可用','ok')}</button>`).join(''))
 const p=pendingRows(),np=(!decided?1:0)+propPending().length
 return head('pulse','#2b64fa',true,'此刻',`3 个目标在推进 · 6 个群 · 核心群 ${onCount()} 人在工作`)+
  (p?sec(fmt('待{U}处理'),p,{n:np,id:'pend'}):'')+
  sec('在做',['g1','g2','g4','g5','g3'].map(groupRow).join(''))+
  sec('刚交付',`<button class="row" data-go="ver">${tile('layers','#6a4ce2',0,'sm')}${grow('候选 0.4.3','修复群 · P-31 · 复测群在独立复跑')}${chip('验证中','acc')}</button>
   <button class="row" data-go="out:rep">${tile('doc','#c8463d',0,'sm')}${grow('核对报告 v2','被推翻 · 第二轮复跑中')}${chip('已推翻','err')}</button>
   <button class="row" data-go="cap">${tile('hex','#7b5cff',0,'sm')}${grow('核对能力 v2','可复用 · 已被调用 2 次')}</button>`)+
  sec('跟进',FOLLOW.rem.slice(0,2).map(f=>`<button class="row" data-go="follow">${tile('clock','#2b64fa',0,'sm')}${grow(f.t,f.s,1)}</button>`).join('')+`<button class="more2" data-go="follow">全部跟进与记忆</button>`)}
function meCard(){
 return `<div class="ch">${avHTML(PROFILE,'lg')}<div><h2>${U()}</h2><p>只和核心群直接对话 · 决定目标、授权、暂停与终止</p></div></div>`+
 propsSec()+chgSec('me','变更')+
 sec('称呼与头像',`<div class="row">${avHTML(PROFILE,'sm')}${grow(U(),'核心群在对话、决定和记录里这样称呼')}<button class="ghost vis" data-setup>修改</button></div>`,{id:'name'})+
 acctSec()+keySec()+hostSec()}
function propsSec(){const pend=propPending(),done=Object.values(PROPS).filter(p=>p.state==='已生效'||p.state==='未采纳')
 const h=pend.map(p=>`<button class="row" data-prop="${p.id}">${tile('finger','#6a4ce2',0,'sm')}${grow('提议 '+p.id+' · '+propTitle(p),p.kind+' · '+fmt(p.by)+' · '+hm(at(p.t)))}<span class="lk">去确认</span></button>`).join('')+
  done.map(p=>`<div class="row off">${tile('finger','#8a9bb5',0,'sm')}${grow('提议 '+p.id+' · '+propTitle(p),p.state+' · '+hm(at(p.done)))}</div>`).join('')+
  `<div class="row off">${tile('finger','#8a9bb5',0,'sm')}${grow('提议 P-6 · 收窄监控标注的保留期','已生效 · 今天 13:52')}</div>`
 return sec('待确认的改动',h+`<p class="hint">核心群修改自己的配置、放宽授权、减少监控、删除评测用例或放宽判据、修改宿主内核，都要先看差异，再在本机用指纹确认。收窄类改动直接生效。</p>`,{id:'props',n:pend.length})}
function acctSec(){return sec('模型账号',ACCOUNTS.map(a=>{const bad=!a.ok[0]
  return `<div class="row">${tile('cpu',a.c,0,'sm')}${grow(a.name+' · '+a.login,a.client+' · '+a.ident,1)}${bad?`<button class="btn" style="margin:0;height:28px" data-relogin="${a.id}">重新登录</button>`:chip('正常','ok')}</div>
  <div class="p4" style="margin:0 0 6px 34px">${[['登录',a.ok[0]],['模型列表',a.ok[1]],['可用额度',a.ok[2]],['推理成功',a.ok[3]]].map(([t,o])=>`<div class="${o?'':'off'}"><i></i><span>${t}</span></div>`).join('')}</div>`}).join('')+
  `<div class="kv" style="margin-top:6px"><span>计费</span><b>订阅 · 付费超额未授权</b><span>切换</span><span style="color:var(--ink2)">不自动换供应商、账号或 API Key</span></div>`,{id:'acct'})}
function keySec(){if(KEYS.state==='lost')return sec('签名密钥',`<div class="row">${tile('key','#c8463d',0,'sm')}${grow('签名密钥不可用','这台 Mac 上没有已登记的密钥')}${chip('不可用','err')}</div>
  <p class="hint">换机、抹掉设备或更换主板后，原来的密钥无法再用。团队照常工作；五类改动暂时不能生效，核心群配置仍可在本机编辑器直接修改，成员始终不能写这个目录。</p>
  <div class="acts"><button class="btn solid" data-recover>用恢复码登记新密钥</button></div>`,{id:'key'})
 return sec('签名密钥',`<div class="row">${tile('key','#6a4ce2',0,'sm')}${grow('安全隔区 · 每次使用都要指纹',`第 ${KEYS.gen} 代 · ${KEYS.registered} 登记`)}${chip('可用','ok')}</div>
  <div class="kv"><span>公钥</span><b class="mono" style="font-weight:500">${KEYS.pub}</b><span>最近使用</span><span style="color:var(--ink)">${KEYS.last}</span><span>恢复码</span><span style="color:var(--ink)">${KEYS.codeAt} 发放 · 只存慢哈希</span></div>
  <div class="acts"><button class="ghost" data-rotate>更换密钥</button></div>`,{id:'key'})}
function hostSec(){const st=hostState
 const row=st==='stopped'?`<div class="row">${tile('power','#5f6f88',0,'sm')}${grow('本机后台 e0d · 已停止','团队不再领取新工作 · 进度已保存')}${chip('已停止','wait')}</div>`
  :st==='upgrading'?`<div class="row">${tile('refresh','#2b64fa',0,'sm')}${grow('本机后台 e0d · 正在换到 0.4.3','写入权已移交，正在再次核对许可、目标、修订和密钥代次')}${chip('换版中','acc')}</div>`
  :`<div class="row">${tile('cpu','#1d9a62',0,'sm')}${grow('本机后台 e0d · 运行中','e0 '+HOST.ver+' · 已运行 '+HOST.up)}${chip('正常','ok')}</div>`
 return sec('本机',row+`<div class="kv"><span>数据目录</span><span class="mono" style="color:var(--ink)">${HOST.dir}</span><span>连接</span><span style="color:var(--ink)">${HOST.sock}</span><span>构建</span><span class="mono" style="color:var(--ink)">${HOST.build}</span></div>
  <div class="acts">${st==='stopped'?'<button class="btn solid" data-hoststart>启动后台</button>':'<button class="ghost" data-hoststop>停止后台</button>'}<button class="ghost" data-go="ver">新版 0.4.3 · 复跑中</button></div>`,{id:'host'})}
function coreCard(){const cfg=GROUPCFG.core
 return head('spark','#2b64fa',true,'核心群',`7 名成员 · ${onCount()?onCount()+' 人在工作':'待命'} · 由${U()}设立`)+
 sec('成员',`<div class="mgrid">${MEMBERS.map(m=>`<button class="mc ${MEMSTATE[m.st]||''}" data-go="m:${m.id}">${ic(m.ic,16)}<span class="t"><b>${m.role} <small>${m.id}</small></b><small>${m.st}${m.doing?' · '+m.doing:''}</small></span></button>`).join('')}</div>`,{id:'members'})+
 sec('分管与进度',(EMPTY?'<p class="hint">还没有目标。</p>':OVERVIEW().map(([g,co,doing,ask,cm])=>`<button class="row" data-go="${g}">${tile(GOALS[g].preset?'refresh':'frame',GOALS[g].c,0,'sm')}${grow(GOALS[g].name,`分管 ${co} · 在办 ${doing} · 待决 ${ask}${cm?' · 最早承诺 '+cm:''}`,1)}${chip(gState(g),gState(g)==='推进中'?'acc':'wait')}</button>`).join(''))+`<p class="hint">负载增大时，为目标增设协调者和配对检查者，分管可以调整；始终只有一个核心群。</p>`,{id:'assign'})+
 sec('宿主、模型与思考深度',`<div class="kv"><span>宿主</span><b>${cfg.host}</b><span>模型</span><button class="lk mono" data-usage="${cfg.model}">${cfg.model}</button><span>思考深度</span><b>${cfg.effL} <span class="idf">${cfg.effort}</span></b></div><div class="acts"><button class="btn" data-model>调整</button><small>群内成员共用 · 下一项工作读取，已开始的工作保持原快照</small></div>`,{id:'model'})+
 sec('总对话的默认授权',`${yes(false,'联网')}${yes(false,'额外可写目录 · 无')}${yes(false,'付费超额')}`)+
 sec('群配置',`<div class="row">${tile('doc','#2b64fa',0,'sm')}${grow('GROUP.md · 修订 '+CFG.core.rev,'角色、能力、职责、规范 · '+CFG.core.when+' · '+fmt(CFG.core.by))}<button class="ghost vis" data-cfg="core">编辑</button></div>`,{id:'config'})+
 sec('跟进',FOLLOW.rem.map(f=>`<button class="row" data-go="follow">${tile('clock','#2b64fa',0,'sm')}${grow(f.t,f.s,1)}</button>`).join('')+FOLLOW.watch.slice(0,1).map(f=>`<button class="row" data-go="follow">${tile('eye','#2b64fa',0,'sm')}${grow(f.t,f.s,1)}</button>`).join('')+`<button class="more2" data-go="follow">全部跟进与记忆</button>`,{id:'follow'})+
 sec('定期体检',`<div class="row">${tile('verify','#0f9f9a',0,'sm')}${grow('今天 14:12 · 检查者 ch-2','从「记录连续性核对」最近一天的答复里抽 4 条，对照原问题、当时的决定和记录复核')}</div>
  <div class="facts" style="margin:4px 0 0 4px">${[['目标归属',true,'4 / 4 归属正确'],['遗漏的跟进',false,'1 处 · 答应 16:00 回看，没有登记承诺'],['与已确认决定的冲突',true,'没有'],['响应时间',false,'1 条 6 分 12 秒，超过 5 分钟']].map(([a,ok,b])=>`<div class="fact"><span class="${ok?'yes':'no'}">${ic(ok?'check':'x',ok?15:13)}</span><span>${a}</span><small>${b}</small></div>`).join('')}</div>
  <p class="hint">体检不在对话里答复；异常作为问题信号送进问题收集群，取不到有效结果时记为未核清。</p><button class="more2" data-go="sv">问题收集群 · 收到 2 条体检信号</button>`,{id:'check'})+
 chgSec('core')}
const OVERVIEW=()=>[['p1','co-1',3,decided?0:1,'今天 16:10'],['p2','co-1',1,0,'今天 16:00'],['p3','co-1',2,0,null]]
function memberCard(id){const m=MEM[id],cfg=GROUPCFG.core,ss=SESS[id]||[],c=memOn(m)?'#2b64fa':m.st==='待证据'?'#c97a12':'#8a9bb5'
 return head(m.ic,c,memOn(m),`${m.role} <span class="idf">${m.id}</span>`,`<button class="lk" data-go="core">核心群</button> · ${m.st}${m.doing?'：'+m.doing:''}`)+
 sec('角色',`<p class="quote">${fmt(ROLE[id])}</p><div class="tags"><span class="chip">能力 ${2+id.length%3}</span><span class="chip">职责 ${1+id.length%2}</span><span class="chip">规范 ${3}</span><button class="chip acc" data-cfg="${CFG[id]?id:'ch-1'}">编辑 AGENT.md</button></div>`)+
 (m.follows?sec('跟进对象',`<button class="row" data-go="m:${m.follows}">${tile(MEM[m.follows].ic,'#2b64fa',0,'sm')}${grow(MEM[m.follows].role+' '+m.follows,'计划和完成声明会自动送到这里')}</button>`):'')+
 sec('运行',`<div class="kv"><span>登记成员</span><b>${m.id}</b><span>实际运行</span><span style="color:var(--ink)">${cfg.host} · ${cfg.model} · ${cfg.effL}（沿用核心群）</span><span>临时子代理</span><span style="color:var(--ink)">${id==='en-1'?'2 个 · 模型内部派生，不进团队名册':'无'}</span></div>
  <div class="uh" style="margin-top:10px">会话 · 每个目标一个，总对话另用一个</div>${ss.map(([g,t,p])=>`<div class="row"><span class="grow"><b>${g}</b><small class="mono">${t}</small></span><span class="pct" style="color:${p>=85?'#9c5d08':'var(--ink2)'}">上下文 ${p}%</span></div>`).join('')||'<small>还没有会话</small>'}
  <p class="hint">上下文达到 90% 时，在下次续接前压缩；原话和决定仍可按消息号取回。</p>`)+
 chgSec('m:'+id)}
function storyNodes(id){
 if(id==='p1')return [
 {k:fmt('原话 · {U}'),t:'帮我看看导出的记录有没有断档，顺序和摘要能不能接上。',ic:'chat',c:'#3a4b66',a:'data-talk="orig"'},
 {k:fmt('目标 v2 · {U}确认'),t:'能从本机导出的记录\u200b判断顺序和摘要衔接',ic:'target',c:'#2b64fa',a:'data-flash="goal"'},
 {k:'负责 · 协调者 co-1 委派',t:'记录复核群用核对能力原条件复跑',ic:'route',c:'#0f9f9a',a:'data-go="g1"'},
 {k:fmt('纠正 · {U}'),t:'第 14 条和第 15 条之间的摘要不对',ic:'flag',c:'#c8463d',a:'data-talk="fix"',cls:'err'},
 {k:'结果 · 报告 v2 被推翻',t:'任务重开，第二轮复跑完成 72%',ic:'doc',c:'#1d9a62',a:'data-go="t117"'},
 decided?{k:fmt('介入 · {U}决定'),t:'联网下载 0.3\u00a0版样本：'+decided,ic:'check',c:'#1d9a62',a:'data-talk="dec"'}:{k:'介入 · 协调者 co-1 提出',t:'是否允许联网下载 0.3\u00a0版样本',ic:'flag',c:'#c97a12',a:'data-talk="dec"',cls:'ask',chip:chip('待决定','ask')}]
 if(id==='p2')return [
 {k:fmt('原话 · {U}'),t:'新版装好以后，确认在途的工作都能接上。',ic:'chat',c:'#3a4b66',a:'data-talk="orig2"'},
 {k:fmt('目标 v1 · {U}确认'),t:'新版装好以后，在途的工作都能接上',ic:'target',c:'#2b64fa',a:'data-flash="goal"'},
 {k:'负责 · 协调者 co-1 委派',t:'打包群准备签名包，验证跨版续接',ic:'route',c:'#e39a2d',a:'data-go="g3"'},
 {k:'等待 · 订阅额度',t:'预计 16:00 恢复，之后从已确认的进度继续',ic:'clock',c:'#e39a2d',a:'data-go="g3"'}]
 return [
 {k:'发现 · 问题收集群立项',t:'P-31：升级后旧任务被显示成团队新发起的工作',ic:'inbox',c:'#5f6f88',a:'data-go="sv"'},
 {k:'负责 · 修复群 · P-31',t:'在按运行版本导出的源码副本里修复计数',ic:'code',c:'#d9558b',a:'data-go="g4"'},
 {k:'候选 · 0.4.3',t:'附复现条件、反向用例和构建摘要',ic:'layers',c:'#6a4ce2',a:'data-go="ver"'},
 {k:'复测 · 复测群独立复跑',t:'原失败条件、正常样本与历史回放',ic:'verify',c:'#3d8b5a',a:'data-go="g5"'},
 {k:'换版 · 复跑通过后',t:'关闭全部窗口后自动换版；同类问题复发时回退',ic:'refresh',c:'#6a4ce2',a:'data-go="ver"',cls:'unk',chip:chip('未到','unk')}]}
const storySec=id=>`<div class="sec" id="s-story"><h3>来龙去脉</h3><div class="story"><svg class="sv" aria-hidden="true"></svg>${storyNodes(id).map((n,i)=>`<button class="sn${i%2?' r':''}${n.cls?' '+n.cls:''}" ${n.a}>${tile(n.ic,n.c,0,'sm')}<span class="tt"><small>${n.k}</small><b>${n.t}</b></span>${n.chip||''}</button>`).join('')}</div></div>`
function authSummary(id){const g=GOALS[id];const net=id==='p1'?netOK:g.net
 return (g.preset?yes(!!g.src,g.src?`<b style="font-weight:600">源码目录</b> <small class="mono">${g.src}</small> <small>· 只作来源</small>`:'源码目录 · 未指定'):'')+g.dirs.map(d=>yes(true,`<b style="font-weight:600">${d[0]}</b> <small class="mono">${d[1]}</small>`)).join('')+yes(net,'联网'+(net?' · 只对本目标':''),id==='p1'&&!decided?'<button class="chip ask" data-talk="dec">待决定</button>':'')+yes(GOALS[id].over,'付费超额')}
function taskList(id){const ts=Object.entries(TASKS).filter(([k,t])=>t.goal===id),more=id==='p1'?TASK_MORE.map((n,i)=>['x'+i,{id:'T-'+(116-i),name:n,state:'完成'}]):[]
 const all=[...ts,...more],f=FILT['tk'+id]??'all',cnt=k=>all.filter(([,t])=>k==='all'||(k==='done'?t.state==='完成':k==='pub'?t.pub:t.state!=='完成')).length
 const list=all.filter(([,t])=>f==='all'||(f==='done'?t.state==='完成':f==='pub'?t.pub:t.state!=='完成'))
 return filt('tk'+id,[['all','全部',cnt('all')],['run','未完成',cnt('run')],['pub','公开任务',cnt('pub')],['done','已完成',cnt('done')]],'all')+
  paged('tk'+id,list,([k,t])=>{const st=t.state,c=st==='完成'?'ok':/等|待/.test(st)?'ask':st==='执行'||st==='复核'?'acc':'wait'
   return `<${k.startsWith('x')?'div':'button'} class="row" ${k.startsWith('x')?'':`data-go="${k}"`}><span class="idf">${t.id}</span>${grow(t.name,t.att?`尝试 ${t.att} · 回合 ${t.turns} · 工具动作 ${t.acts}`:t.pub?'公开任务 · 还没有群接手':'已完成')}${chip(st,c)}</${k.startsWith('x')?'div':'button'}>`},5)}
function goalCard(id){const g=GOALS[id],st=gState(id),z=W.zoomed===id
 const ac=st==='已终止'?'':`<div class="acts"><button class="ghost" data-zoom="${id}">${z?'回到全部':'放大查看'}</button><button class="ghost" data-ref="${id}">在对话里提</button>${st==='已暂停'?`<button class="btn solid" data-ctl="resume" data-g="${id}">恢复目标</button>`:`<button class="ghost" data-ctl="pause" data-g="${id}">暂停目标</button>`}<button class="ghost" data-ctl="stop" data-g="${id}">终止</button></div>`
 return head(g.preset?'refresh':'frame',g.c,0,g.name,`${g.preset?'预设目标 · ':''}${st} · ${g.groups.length} 个群 · 建立于 ${hm(at(g.created))}`)+
 (st==='已暂停'?`<div class="cons soft" style="margin-top:12px">${ic('pause',14)}<span>已暂停：不再派发新工作，在途工作在安全步骤收束，进度已保存。</span></div>`:'')+
 (st==='已终止'?`<div class="cons soft" style="margin-top:12px">${ic('stop',14)}<span>已终止：后续调度已结束，资源恢复和重启都不会重开。成果和记录保留。</span></div>`:'')+
 sec(`目标 <span class="v">v${g.ver}</span>`,`<p class="goal wrap">${g.goal}</p>${g.v1?`<small>v1：${g.v1} · ${fmt('{U}')}在 ${hm(at(T.goal2))} 改为 v2</small>`:''}`,{id:'goal'})+
 sec('团队的理解',`<div class="und">${g.facts.map(x=>`<div><span class="k" style="--c:#1d9a62">事实</span><span>${x}</span></div>`).join('')}${g.assume.map(x=>`<div><span class="k" style="--c:#2b64fa">假设</span><span>${x}</span></div>`).join('')}${g.ask.map(x=>`<div><span class="k" style="--c:#c97a12">待确认</span><span>${x}</span></div>`).join('')}</div>`,{id:'und'})+
 sec('授权',authSummary(id),{id:'auth',r:`<button class="r" data-go="auth:${id}">调整</button>`})+
 storySec(id)+
 sec('任务',taskList(id),{id:'task'})+
 sec('成果',outRows(id),{id:'out'})+
 sec('群',g.groups.map(groupRow).join('')+(id==='p1'?`<div class="row off">${tile('broom','#8a9bb5',0,'sm')}${grow('样本整理群','已释放 · 412 MB 已回收')}</div>`:'')+`<button class="more2" data-win="mon" data-target="${id}">在协作网络里查看 ↗</button>`,{id:'groups'})+
 chgSec(id)+ac}
function outRows(id){if(id==='p1')return `<button class="row" data-go="out:rep">${tile('doc','#1d9a62',0,'sm')}${grow('核对报告 v3 候选','v2 已被推翻 · 第二轮复跑中')}${chip('复核中','acc')}</button><button class="row" data-go="cap">${tile('hex','#7b5cff',0,'sm')}${grow('核对能力 v2','可复用 · 已被调用 2 次 · v3 候选')}</button>`
 if(id==='p2')return `<button class="row" data-go="out:pkg">${tile('box','#e39a2d',0,'sm')}${grow('签名安装包 0.4.3','等待额度后继续续接测试')}${chip('等待','wait')}</button>`
 return `<button class="row" data-go="ver">${tile('layers','#6a4ce2',0,'sm')}${grow('候选 0.4.3','复测群独立复跑中')}${chip('验证中','acc')}</button>`}
function authCard(id){const g=GOALS[id],net=id==='p1'?netOK:g.net
 return head('lock','#2b64fa',0,'目标与授权',`<button class="lk" data-go="${id}">${g.name}</button> · 授权修订 a${id==='p1'?(netOK?7:6):3}`)+
 (g.preset?sec('源码目录',g.src?`<div class="dir">${ic('folder',15)}<span class="p"><b style="font-weight:600">e0 源代码</b> <span class="mono" style="color:var(--mute)">${g.src}</span></span><button class="ghost vis" data-srcpick="${id}">改换</button><button class="ghost vis" data-srcrm="${id}">撤销</button></div><p class="hint" style="margin-top:6px">只作来源，成员不能写。修复群在按运行版本导出的独立副本里修改，未提交的个人改动不进入副本。</p>`:`<p class="hint" style="margin:0 0 4px">还没有指定。未指定时，问题收集群只收集信号、立项，不开始修复。</p><div class="acts"><button class="btn" data-srcpick="${id}">${ic('plus',14)}指定源码目录</button></div>`,{id:'src'}):'')+
 sec('可写目录',(g.dirs.length?'':`<p class="hint" style="margin:0 0 4px">${g.preset?'立项后，修复群在自己的工作环境里拿到导出的源码副本。':'还没有可写目录。'}</p>`)+g.dirs.map((d,i)=>`<div class="dir">${ic('folder',15)}<span class="p"><b style="font-weight:600">${d[0]}</b> <span class="mono" style="color:var(--mute)">${d[1]}</span></span>${d[2]?'<small>默认</small>':`<button class="ghost vis" data-shrink="${id}:${i}">缩小</button><button class="ghost vis" data-rmdir="${id}:${i}">移除</button>`}</div>`).join('')+
  (AUTHERR?`<div class="err">${ic('warn',13)}<span>${AUTHERR}</span></div>`:'')+(g.preset?'':`<div class="acts"><button class="btn" data-adddir="${id}">${ic('plus',14)}添加目录</button></div>`),{id:'dirs'})+
 sec('联网',`<div class="row"><span class="grow"><b>${net?'已开启 · 只对本目标':'关闭'}</b><small>${net?'关闭立即生效，超出范围的回合会被中断':'开启属于放宽授权，需要在本机用指纹确认'}</small></span>${tog(net,`data-net="${id}" aria-label="联网"`)}</div>`)+
 sec('付费超额',`<div class="row"><span class="grow"><b>${g.over?'允许 · 只对本目标':'不允许'}</b><small>${g.over?'关闭立即生效；额度不足时改为等待恢复':'额度不足时等待恢复，不自动切换计费身份'}</small></span>${tog(g.over,`data-over="${id}" aria-label="付费超额"`)}</div>`)+
 sec('不能写入的位置',`<p class="quote" style="font-size:12.5px">${g.preset?'原仓库、已安装的程序、':''}e0 的业务库、配置、其他成员的私有文件、记录和正在运行的构建。经父目录或符号链接绕进这些位置的目录也会被拒绝。</p>`)+
 `<p class="hint">收窄立即生效，并中断超出新范围的回合；放宽要先看差异，再用指纹确认。</p>`}
let AUTHERR=''
function svCard(){const n=GROUPS.sv
 return head('inbox',n.c,0,'问题收集群','服务群 · 不属于任何目标 · 长期存在')+
 sec('只做一件事',`<p class="quote">${n.mission}。</p><div class="kv" style="margin-top:8px"><span>输入</span><span style="color:var(--ink)">错误码、回执号、指标、最小复现</span><span>读不到</span><span style="color:var(--ink)">任何目标的资料、记忆和消息板</span></div>`)+
 sec('今天',`<div class="trio"><div><small>信号</small><b>${EMPTY?0:46}</b></div><div><small>去重后</small><b>${EMPTY?0:7}</b></div><div><small>立项</small><b>${EMPTY?0:1}</b></div></div>`)+
 `<div class="acts"><button class="btn" data-win="mon" data-target="sv">在协作网络里查看 ↗</button></div>`+chgSec('sv')}
function groupCard(id){const n=GROUPS[id],cfg=GROUPCFG[id]||GROUPCFG.g1,st=gState(n.goal)==='已暂停'?'暂停':n.state
 const note=n.state==='已释放'?'完成使命，资源已释放':st==='协作中'?Math.round(n.prog*100)+'% · 进行中':st==='待决定'?'在等是否允许联网的决定':st==='暂停'?'目标已暂停，在安全步骤收束':'额度预计 16:00 恢复，之后自动继续'
 return head(n.ic,n.c,0,n.name,`<button class="lk" data-go="${n.goal}">${gname(n.goal)}</button> · ${n.type} · ${n.temp?'临时':'长期'} · ${n.mem.length} 名成员`)+
 sec('使命',`<p class="quote">${n.mission}。</p><small>完成条件：${n.done}</small>`)+
 sec('当前任务',`<b>${n.task}</b><div class="bar" style="color:${n.c}"><i style="width:${n.prog*100}%"></i></div><small>${note}</small>`,{id:'task'})+
 sec('成员',`<div class="tags" style="margin:0">${n.mem.map(x=>`<span class="chip">${x[1]} ${x[0]} · ${x[2]}</span>`).join('')}</div>`)+
 sec('宿主与模型',`<div class="kv"><span>宿主</span><b>${cfg.host}</b><span>模型</span><button class="lk mono" data-usage="${cfg.model}">${cfg.model}</button><span>思考深度</span><b>${cfg.effL}</b></div><small>由创建它的${n.by==='core'?'核心群':GNAME(n.by)}配置，不超过创建者自己的范围</small>`)+
 `<div class="acts"><button class="btn" data-win="mon" data-target="${id}">在协作网络里查看 ↗</button><button class="ghost" data-ref="${id}">在对话里提</button></div>`+chgSec(id)}
function taskCard(id){const t=TASKS[id]
 return head('route',GOALS[t.goal].c,0,`${t.name}`,`<span class="idf">${t.id}</span> · <button class="lk" data-go="${t.goal}">${gname(t.goal)}</button>${t.group?` · <button class="lk" data-go="${t.group}">${GNAME(t.group)}</button>`:''}`)+
 sec('状态',`<div class="row">${chip(t.state,/等|待/.test(t.state)?'ask':'acc')}<span class="grow"><small>${t.owner||t.by||(t.pub?'公开任务 · 接手只是登记，不排他':'')}</small></span></div><div class="trio quad" style="margin-top:6px"><div><small>任务</small><b>1</b></div><div><small>尝试</small><b>${t.att}</b></div><div><small>模型回合</small><b>${t.turns}</b></div><div><small>工具动作</small><b>${t.acts}</b></div></div>`)+
 (t.attempts?sec('尝试',t.attempts.map(([a,s,d,c])=>`<div class="row"><span class="idf">${a}</span>${grow(s,fmt(d))}${chip(c==='err'?'不成立':'进行中',c==='err'?'err':'acc')}</div>`).join('')+`<p class="hint">模型说“完成”只代表这一轮有了结果；任务是否完成，看成果和原目标是否吻合。</p>`):'')+
 `<div class="acts"><button class="btn" data-win="mon" data-target="${id}">在协作网络里看来龙去脉 ↗</button><button class="ghost" data-ref="${id}">在对话里提</button><button class="ghost" data-stopwork="${id}">停止这项工作</button></div>`+chgSec(id)}
function outCard(id){const o=OUTS[id]
 if(id==='out:pkg')return head('box',o.c,0,`签名安装包 <span class="idf">0.4.3</span>`,`<button class="lk" data-go="g3">打包群</button> · <button class="lk" data-go="p2">桌面更新</button>`)+sec('状态',`<p class="quote">已签名，续接测试在等订阅额度，进度已保存。</p>`)+`<div class="acts"><button class="btn" data-win="mon" data-target="g3">在协作网络里查看 ↗</button></div>`
 return head('doc',o.c,0,`核对报告 <span class="idf">v3 候选</span>`,`<button class="lk" data-go="g1">记录复核群</button> · <button class="lk" data-go="p1">记录连续性核对</button>`)+
 sec('版本',o.hist.map(([v,s,c])=>`<div class="row"><span class="idf">${v}</span>${grow(fmt(s),null)}${chip(c==='err'?'被推翻':c==='acc'?'复核中':'未交付',c==='err'?'err':c==='acc'?'acc':'wait')}</div>`).join(''))+
 sec('复核依据',`<div class="kv"><span>方法</span><span style="color:var(--ink)">验证者 ve-2 在原失败条件和正常样本上独立复跑</span><span>预期</span><span style="color:var(--ink)">第 14–15 条报出缺口，其余 25 条连续</span><span>实测</span><span style="color:var(--ink)">第二轮已跑 72%，暂无新断点</span><span>缺口</span><span style="color:var(--ink)">0.3 版样本尚未核对</span></div>`)+
 `<div class="sec" id="s-chain"><h3>证据链</h3><div class="story"><svg class="sv" aria-hidden="true"></svg>${[['target','#2b64fa','目标版本','v2 · 判断顺序和摘要衔接','p1'],['route','#0f9f9a','任务','T-117 核对 recent-ledger 的连续性','t117'],['loop','#0f9f9a','尝试','A3 · 第二轮复跑','t117'],['pulse','#5f84c4','动作回执','R-15 · 3 次运行都在第 15 条报缺口','t117'],['doc','#1d9a62','成果版本','核对报告 v3 候选',null],['verify','#c97a12','验证结果','复核中，尚未下结论',null]].map((n,i)=>`<button class="sn${i%2?' r':''}${i===5?' ask':''}" ${n[4]?`data-go="${n[4]}"`:'data-flash="chain"'}>${tile(n[0],n[1],0,'sm')}<span class="tt"><small>${n[2]}</small><b>${n[3]}</b></span></button>`).join('')}</div></div>`+
 `<div class="acts"><button class="btn" data-toast="打开核对报告原件">打开原件</button><button class="ghost" data-ref="${id}">在对话里提</button><button class="ghost" data-win="mon" data-target="${id}">追证据 ↗</button></div>`+chgSec(id)}
function capCard(){return head('hex','#7b5cff',0,'核对能力 <span class="idf">v2</span>','<button class="lk" data-go="g1">记录复核群</button> 创建 · 回归维护群调用 2 次')+
 sec('版本',`<div class="row"><i class="dia acc"></i>${grow('v3 候选 · 补上相邻缺失检查','来自 {U} 的纠正 · 复核中'.replace('{U}',U()))}</div><div class="row"><i class="dia ok"></i>${grow('v2 · 补上摘要衔接检查',hm(at(T.cap2))+' · 独立复核通过 · 现在默认使用')}</div><div class="row off"><i class="dia ok"></i>${grow('v1 · 只检查序号',hm(at(T.cap2-58)))}</div>`)+
 sec('使用情况',`<div class="steps4"><div class="on"><b>已接入</b>能力目录</div><div class="on"><b>已调用</b>2 次回执</div><div class="unk"><b>自主复用</b>未知</div><div class="unk"><b>效果有据</b>未知</div></div><p class="hint">调用由协调者指定，不能据此认定自主选用；看到调用也不能证明改善了结果。</p>`)+
 `<div class="acts"><button class="btn" data-win="mon" data-target="cap">在协作网络里看演化 ↗</button><button class="ghost" data-win="res">看对照实验 ↗</button></div>`+chgSec('cap')}
function verCard(){return head('layers','#6a4ce2',0,'e0 <span class="idf">0.4.3 候选</span>',`<button class="lk" data-go="g4">修复群 · P-31</button> 构建 · 正在运行 ${VERS.cur}`)+
 sec('分别记录的事实',factRows(verFacts()))+verRun()+verSwap()+
 `<div class="acts"><button class="btn" data-win="mon" data-target="ver">在协作网络里查看 ↗</button></div>`+chgSec('ver')}
function followCard(){const row=(f,kind)=>`<div class="row${f.on===false?' off':''}">${tile(kind==='rem'?'clock':'eye','#2b64fa',0,'sm')}${grow(f.t,f.on===false?'已暂停 · '+f.s:f.s,1)}<button class="ghost" data-flipf="${f.id}">${f.on===false?'恢复':'暂停'}</button><button class="ghost" data-revoke="${f.id}">撤销</button></div>`
 return head('clock','#2b64fa',0,'跟进与记忆',`${FOLLOW.rem.length} 个提醒 · ${FOLLOW.watch.length} 项持续关注 · ${FOLLOW.pref.length} 条偏好`)+
 sec('暂停全部跟进',`<div class="row"><span class="grow"><b>${FOLLOWOFF?'已暂停':'运行中'}</b><small>${FOLLOWOFF?'提醒和持续关注停在后台；恢复时合并漏过的周期提醒':'暂停后普通对话照常可用'}</small></span>${tog(!FOLLOWOFF,'data-followall aria-label="跟进运行"')}</div>`)+
 sec('提醒',FOLLOW.rem.map(f=>row(f,'rem')).join(''),{n:FOLLOW.rem.length})+
 sec('持续关注',FOLLOW.watch.map(f=>row(f,'watch')).join('')+`<p class="hint">内容没变化时不发起模型请求；有变化时带着关注的问题复核，有关联才回信。</p>`,{n:FOLLOW.watch.length})+
 sec('偏好',FOLLOW.pref.map(f=>`<div class="row">${tile('pen','#5f6f88',0,'sm')}${grow(f.t,'只带入相关的工作')}<button class="ghost" data-revoke="${f.id}">移除</button></div>`).join(''),{n:FOLLOW.pref.length})+
 `<p class="hint">提醒到期、新发现、失败和需要${U()}决定的问题，都会回到原来的对话。</p>`}
let FOLLOWOFF=false
function goalsCard(){const act=Object.entries(GOALS).map(([k,g])=>[k,g.name,gState(k),g.created]),more=GOALS_MORE.map((x,i)=>['q'+i,x[0],x[1],x[2]]),all=[...act,...more]
 const f=FILT.goals??'all',q=(QGOAL||'').toLowerCase()
 const list=all.filter(x=>(f==='all'||(f==='run'?/推进|等待/.test(x[2]):x[2]===f))&&(!q||x[1].toLowerCase().includes(q)))
 const n=k=>all.filter(x=>k==='all'||(k==='run'?/推进|等待/.test(x[2]):x[2]===k)).length
 return head('frame','#2b64fa',0,'全部目标',`${all.length} 个目标 · ${n('run')} 个在推进`)+
 `<div class="sec"><div class="cq">${ic('search',14)}<input id="gq" placeholder="按名称查找目标" value="${esc(QGOAL||'')}"></div>${filt('goals',[['all','全部',n('all')],['run','推进中',n('run')],['已暂停','已暂停',n('已暂停')],['已完成','已完成',n('已完成')],['已终止','已终止',n('已终止')]],'all')}
 ${paged('goals',list,x=>{const live=GOALS[x[0]];return `<${live?'button':'div'} class="row" ${live?`data-go="${x[0]}"`:''}>${tile(live?.preset?'refresh':'frame',live?live.c:'#8a9bb5',0,'sm')}${grow(x[1],'建立于 '+hm(at(x[3])))}${chip(x[2],x[2]==='已完成'?'ok':/推进/.test(x[2])?'acc':'wait')}</${live?'button':'div'}>`},8)}</div>`}
let QGOAL=''
document.addEventListener('input',e=>{if(e.target.id==='gq'){QGOAL=e.target.value;LIM.goals=0;const pos=e.target.selectionStart;renderCard(null,true);const i=$('#gq');i.focus();i.setSelectionRange(pos,pos)}})
function elsewhereCard(id){return head('net','#5f6f88',0,wName(id),'在协作网络里只读查看')+`<p class="quote" style="margin-top:12px">消息板、群间连线和完整的证据都在观测区窗口里。需要影响工作时，回到这里给核心群发消息。</p><div class="acts"><button class="btn" data-win="mon" data-target="${id}">在协作网络里打开 ↗</button></div>`}

/* ---------- 卡片里的动作 ---------- */
Object.assign(ACT,{
 talk:(b,v)=>openTalk(v),
 zoom:(b,v)=>W.zoomed===v?zoomOut():zoomTo(v),
 setup:()=>openSetup(true),
 prop:(b,v)=>confirmProp(v),
 propno:(b,v)=>{PROPS[v].state='未采纳';PROPS[v].done=nowM();renderMsgs();renderCard(null,true);askchip();toast('未采纳，团队按现有配置继续')},
 model:()=>openModel(),
 cfg:(b,v)=>openCfg(v),
 ref:(b,v)=>{addRef(v);openTalk();$('#say').focus()},
 ctl:(b,v,d)=>ctlGoal(b,v,d.g),
 net:(b,v)=>{const on=v==='p1'?netOK:GOALS[v].net;if(on){if(v==='p1')netOK=false;else GOALS[v].net=false;EVENTS.push({m:nowM(),k:'auth',tx:'收窄授权：关闭联网',by:'{U}',refs:[v,'me'],go:'auth:'+v});renderCard(null,true);toast('已关闭联网，立即生效')}else{PROPS['P-8'].state='待确认';confirmProp('P-8')}},
 over:(b,v)=>{const g=GOALS[v];if(g.over){g.over=false;EVENTS.push({m:nowM(),k:'auth',tx:'收窄授权：关闭付费超额',by:'{U}',refs:[v,'me'],go:'auth:'+v});renderCard(null,true);toast('已关闭付费超额，立即生效');return}
  openSheet(touchHTML({id:'P-10',kind:'放宽授权',by:'{U}',file:'目标「'+gname(v)+'」的授权',why:'额度不足时允许进入付费超额，不再等待恢复。',rev:'授权 a6 → a7',diff:[['h','@@ 付费超额 @@'],['d','付费超额：不允许'],['a','付费超额：允许（只对本目标）']],digest:'sha256:5e0b 13d9 c4a7…90f2',onok:()=>{g.over=true;EVENTS.push({m:nowM(),k:'auth',tx:'放宽授权：允许付费超额',by:'{U}',refs:[v,'me'],go:'auth:'+v})}}),{cls:'wide'})},
 adddir:(b,v)=>popAt('#menu',b,`<div style="padding:4px 10px 6px"><small>选择要加入的目录</small></div>${[['~/Documents/ledger-archive','普通目录'],['~/Library/Application Support/e0-next','e0 的数据目录'],['~/Desktop/link-to-e0','指向 e0 数据目录的符号链接']].map(([p,s])=>`<button data-pickdir="${v}|${p}">${ic('folder',15)}<span class="mono">${p}</span><small>${s}</small></button>`).join('')}<button data-toast="在系统的选择窗口里挑选目录">${ic('plus',15)}其他目录…</button>`),
 pickdir:(b,v)=>{closePop();const [g,p]=v.split('|');if(/Application Support\/e0-next|link-to-e0/.test(p)){AUTHERR=p.includes('link')?'这个目录是指向 e0 数据目录的符号链接，不能加入可写范围。':'这个目录是 e0 的数据目录，不能加入可写范围。';renderCard(null,true);return}
  AUTHERR='';openSheet(touchHTML({id:'P-11',kind:'放宽授权',by:'{U}',file:'目标「'+gname(g)+'」的授权',why:'为本目标增加一个可写目录。',rev:'授权 a6 → a7',diff:[['h','@@ 可写目录 @@'],...GOALS[g].dirs.map(d=>['c',d[1]]),['a',p]],digest:'sha256:9a44 0c1e 77d5…e2b3',onok:()=>{GOALS[g].dirs.push(['附加目录',p,0]);renderCard(null,true)}}),{cls:'wide'})},
 shrink:(b,v)=>{const [g,i]=v.split(':'),d=GOALS[g].dirs[+i];popAt('#menu',b,`<div style="padding:4px 10px 6px"><small>缩小到已获准范围里的子目录 · 立即生效</small></div>${['2026-12','ledger'].map(x=>`<button data-shrinkto="${v}|${d[1]}/${x}">${ic('folder',15)}<span class="mono">${d[1]}/${x}</span></button>`).join('')}`)},
 shrinkto:(b,v)=>{closePop();const [k,p]=v.split('|'),[g,i]=k.split(':'),d=GOALS[g].dirs[+i],old=d[1];d[1]=p;EVENTS.push({m:nowM(),k:'auth',tx:'收窄授权：'+old+' 缩小到 '+p,by:'{U}',refs:[g,'me'],go:'auth:'+g});renderCard(null,true);toast('已缩小到 '+p+'，立即生效；超出新范围的回合已中断')},
 srcpick:(b,v)=>popAt('#menu',b,`<div style="padding:4px 10px 6px"><small>选择 e0 的源代码目录</small></div>${[['~/Code/e0','e0 源代码'],['~/Projects/e0','e0 源代码 · 另一份克隆']].filter(([p])=>p!==GOALS[v].src).map(([p,x])=>`<button data-srcset="${v}|${p}">${ic('folder',15)}<span class="mono">${p}</span><small>${x}</small></button>`).join('')}<button data-toast="在系统的选择窗口里挑选目录">${ic('plus',15)}其他目录…</button>`),
 srcset:(b,v)=>{closePop();const [g,p]=v.split('|'),old=GOALS[g].src;openSheet(touchHTML({id:'P-12',kind:'放宽授权',by:'{U}',file:'目标「'+gname(g)+'」的源码目录',why:old?'改换 e0 的源代码目录。尚未采用的修复要在新目录导出的副本里重做。':'指定 e0 的源代码目录。之后立项的修复，在按运行版本导出的副本里进行。',rev:'授权 a3 → a4',diff:[['h','@@ 源码目录 @@'],old?['d',old]:['c','（未指定）'],['a',p]],digest:'sha256:2f71 9b0e c4a8…5d16',onok:()=>{GOALS[g].src=p;if(GOALS[g].state==='未指定目录')GOALS[g].state='等待立项';EVENTS.push({m:nowM(),k:'auth',tx:(old?'放宽授权：改换源码目录为 ':'放宽授权：指定源码目录 ')+p,by:'{U}',refs:[g,'me'],go:'auth:'+g});renderP3w();frameLabels()}}),{cls:'wide'})},
 srcrm:(b,v)=>popAt('#confirm',b,`<b>撤销源码目录？</b><p>属于收窄，立即生效。尚未采用的修复工作会停止；问题收集群照常收集信号、立项。</p><div class="acts"><button class="ghost" data-px>取消</button><button class="btn solid" data-dosrcrm="${v}">撤销</button></div>`,'right'),
 dosrcrm:(b,v)=>{closePop();const old=GOALS[v].src;GOALS[v].src=null;EVENTS.push({m:nowM(),k:'auth',tx:'收窄授权：撤销源码目录 '+old,by:'{U}',refs:[v,'me'],go:'auth:'+v});renderP3w();renderCard(null,true);toast('已撤销，尚未采用的修复工作已停止')},
 rmdir:(b,v)=>{const [g,i]=v.split(':');const d=GOALS[g].dirs.splice(+i,1)[0];EVENTS.push({m:nowM(),k:'auth',tx:'收窄授权：移除 '+d[1],by:'{U}',refs:[g,'me'],go:'auth:'+g});renderCard(null,true);toast('已移除，立即生效；超出新范围的回合已中断')},
 flipf:(b,v)=>{const f=[...FOLLOW.rem,...FOLLOW.watch].find(x=>x.id===v);f.on=f.on===false;renderCard(null,true);toast(f.on?'已恢复这项跟进':'已暂停这项跟进')},
 revoke:(b,v)=>{for(const k of ['rem','watch','pref'])FOLLOW[k]=FOLLOW[k].filter(x=>x.id!==v);renderCard(null,true);toast('已撤销；旧的复核结果不会再回信')},
 followall:()=>{FOLLOWOFF=!FOLLOWOFF;renderCard(null,true);toast(FOLLOWOFF?'已暂停全部跟进，普通对话照常可用':'已恢复跟进，漏过的周期提醒合并为一次')},
 stopwork:(b,v)=>popAt('#confirm',b,`<b>停止 ${TASKS[v].id}？</b><p>中断这项尝试和它委派出去的下游回合。已经发生的效果和回执保留，其他任务照常。</p><div class="acts"><button class="ghost" data-px>取消</button><button class="btn solid" data-dostop="${v}">停止</button></div>`,'right'),
 dostop:(b,v)=>{closePop();TASKS[v].state='已停止';renderCard(null,true);toast(TASKS[v].id+' 已停止，下游回合已中断')},
 recover:()=>openRecover(),rotate:(b)=>popAt('#confirm',b,`<b>更换签名密钥？</b><p>用当前密钥授权一个新密钥，不用恢复码，恢复码保留。待确认的提议会换新的随机数，要用新密钥重新确认。</p><div class="acts"><button class="ghost" data-px>取消</button><button class="btn solid" data-dorotate>用 Touch ID 更换</button></div>`,'right'),
 dorotate:()=>{closePop();openTid({text:'e0 正在用当前密钥授权新的签名密钥。',onok:()=>{KEYS.gen++;KEYS.registered='今天 '+clock(new Date(nowT()));KEYS.pub='SE-P256 · 81d2 4f0a …3c9b';renderCard(null,true);const n=propPending().length;toast(`已换成第 ${KEYS.gen} 代密钥，恢复码保留`+(n?`；${n} 项待确认的提议要用新密钥重新确认`:''))}})},
 relogin:(b,v)=>openLogin(v),hoststop:(b)=>popAt('#confirm',b,`<b>停止后台？</b><p>团队停止领取新工作，在途动作处理完后保存可恢复位置。关闭窗口不需要停止后台。</p><div class="acts"><button class="ghost" data-px>取消</button><button class="btn solid" data-dohoststop>停止后台</button></div>`,'right'),
 dohoststop:()=>{closePop();setHost('stopped')},hoststart:()=>setHost('ok'),
 jump:(b,v)=>jumpTo(v),reply:(b,v)=>setReply(v,false),fix:(b,v)=>setReply(v,true),
 media:(b,v)=>openMedia(v),rmatt:(b,v)=>{TALK.atts.splice(+v,1);renderTray()},rmref:(b,v)=>{TALK.refs.splice(+v,1);renderTray()},rmreply:()=>{TALK.reply=null;renderTray()},
 op:(b,v)=>decide(v),thr:(b,v)=>setThread(v),
 savecodes:()=>toast('已存储为「e0 恢复码.txt」'),copycodes:()=>toast('已复制恢复码'),
 cbx:(b)=>{b.classList.toggle('on');const g=$('#sheet [data-needcbx]');if(g)g.disabled=!b.classList.contains('on')}
})
function setHost(s){hostState=s;if(s==='stopped')showState(`${tile('power','#5f6f88',0,'sm')}<span><b>后台已停止</b> · 团队不再领取新工作，进度已保存</span><button class="op pri" data-hoststart>启动后台</button>`)
 else if(s==='upgrading')showState(`${tile('refresh','#2b64fa',0,'sm')}<span><b>正在换到 0.4.3</b> · 停止领取新回合；收件、查询和人类控制照常</span><span class="stp"><i class="on"></i>停止领取<i class="on"></i>移交写入权<i class="cur"></i>再次核对<i></i>握手回执</span>`)
 else if(s==='login')showState(`${tile('cpu','#c97a12',0,'sm')}<span><b>Codex 登录已过期</b> · 3 项工作在等，其他工作照常</span><button class="op pri" data-relogin="codex">重新登录</button>`)
 else{showState('');if(!SHOT)toast('后台已启动，握手完成')}
 if(sel==='me')renderCard(null,true)}
function ctlGoal(b,v,g){const n=gname(g)
 if(v==='resume'){GSTATE[g]='推进中';refreshGoal(g);toast('「'+n+'」已恢复，从已确认的进度继续');return}
 const T2={pause:['暂停「'+n+'」？','停止派发新工作，在途工作在安全步骤收束，进度保留。之后由'+U()+'恢复。','暂停'],stop:['终止「'+n+'」？','中断全部在途和下游工作，之后不会重开。已有成果、未决状态和记录保留。','终止']}[v]
 popAt('#confirm',b,`<b>${T2[0]}</b><p>${T2[1]}</p><input placeholder="原因（可不填）" id="ctlwhy"><div class="acts"><button class="ghost" data-px>取消</button><button class="btn solid" data-doctl="${v}|${g}">${T2[2]}</button></div>`,'right')}
ACT.doctl=(b,v)=>{const [k,g]=v.split('|'),why=$('#ctlwhy')?.value.trim();closePop();GSTATE[g]=k==='pause'?'已暂停':'已终止'
 EVENTS.push({m:nowM(),k:'dec',tx:(k==='pause'?'暂停目标':'终止目标')+(why?'：'+why:''),by:'{U}决定',refs:[g,'me'],go:g});refreshGoal(g);toast(k==='pause'?'「'+gname(g)+'」已暂停':'「'+gname(g)+'」已终止，不再重开')}
function refreshGoal(g){frameLabels();GOALS[g].groups.forEach(renderGroup);renderCard(null,true)}

/* ---------- 指纹确认：先看差异，再在本机签名 ---------- */
function touchHTML(p){lastProp=p
 let ln=0
 return `<div class="sbrand">${LOGO(20)}e0<span class="stepn">${p.kind}</span></div>
 <h1>${tile('finger','#6a4ce2',1,'sm')}确认改动</h1>
 <div class="prmeta">${chip('提议 '+p.id,'vio')}${chip('来自 '+fmt(p.by))}${chip(p.rev)}</div>
 <div class="why">${fmt(p.why)}</div>
 <div class="kind">${ic('doc',13)}<span class="mono">${p.file}</span></div>
 <div class="diff">${p.diff.map(([k,t])=>{if(k!=='h')ln++;return `<div class="${k}"><i>${k==='h'?'':ln}</i><em>${k==='a'?'+':k==='d'?'−':''}</em>${esc(t)}</div>`}).join('')}</div>
 <div class="signed">签名绑定：改动摘要 ${p.digest} · 提议号 ${p.id} · 一次性随机数 · 数据集「个人库」 · 密钥第 ${KEYS.gen} 代 · 用途「${p.kind}」</div>
 <div class="sact">${p.by==='{U}'?'<button class="secondary" data-sx>取消</button><span class="sp"></span>':`<button class="secondary" data-tidno="${p.id}">不采纳</button><span class="sp"></span><button class="secondary" data-sx>稍后</button>`}<button class="primary" data-tidgo="${p.id}">${ic('finger',17)}用 Touch ID 确认</button></div>`}
function confirmProp(id){const p=PROPS[id];if(!p)return;closePop();openSheet(touchHTML(p),{cls:'wide'})}
ACT.tidgo=(b,v)=>openTid({text:`e0 正在确认改动 ${v}。`,noSensor:Q.has('nosensor'),onok:()=>applyProp(v)})
ACT.tidno=(b,v)=>{closeSheet();if(PROPS[v]){PROPS[v].state='未采纳';PROPS[v].done=nowM();if(v==='P-8')decide('不允许',true)}renderMsgs();renderCard(null,true);askchip();toast('未采纳，团队按现有配置继续')}
function applyProp(id){closeSheet();const p=PROPS[id]||lastProp
 if(PROPS[id]){p.state='已生效';p.done=nowM()}
 EVENTS.push({m:nowM(),k:'sign',tx:'指纹确认 '+p.id+'：'+(PROPS[id]?propTitle(p):p.why),by:'{U}',refs:['me','core'],go:'me',sec:'props'})
 if(id==='P-8')decide('允许联网',true)
 p.onok&&p.onok()
 renderMsgs();renderCard(null,true);askchip();toast(p.id+' 已签名生效'+(id==='P-7'?'，下一项工作读取 r7':''))}

/* ---------- 宿主、模型与思考深度 ---------- */
let MS=null
function openModel(o={}){const c=GROUPCFG.core;MS=Object.assign({host:c.host,model:c.model,effort:c.effort,mode:null,req:c.effort,act:c.effort},o);renderModel()}
function renderModel(){const cat=CATALOG[MS.host],M=cat.find(m=>m.id===MS.model)||null,eff=M?M.eff:[],bad=M&&MS.effort&&!eff.includes(MS.effort)
 openSheet(`<div class="sbrand">${LOGO(20)}e0<span class="stepn">核心群</span></div>
 <h1>宿主、模型与思考深度</h1><p class="lead">核心群的成员共用这一组设置。下一项工作读取，已经开始的工作保持原来的快照；各档位都保留宿主可用的工具、MCP 和子代理。</p>
 <div class="ogrp"><h4>宿主</h4><div class="seg l">${['Codex','Claude'].map(h=>`<button class="${MS.host===h?'on':''}" data-mhost="${h}">${h}</button>`).join('')}</div></div>
 <div class="ogrp"><h4>模型 <small>${MS.host==='Codex'?'model/list':'supportedModels()'} 返回 ${cat.length} 个</small></h4>${cat.map(m=>`<button class="opt${m.id===MS.model?' on':''}" data-mmodel="${m.id}"><span class="ck">${m.id===MS.model?ic('check',12):''}</span><span class="t"><b><span class="mono">${m.id}</span></b><small>${m.d}</small></span><span class="caps">${m.caps.map(c=>chip(c)).join('')}</span></button>`).join('')}</div>
 <div class="ogrp"><h4>思考深度 <small>只列出这个模型支持的选项</small></h4>${bad?`<button class="opt bad on" disabled style="opacity:1"><span class="ck">${ic('warn',11)}</span><span class="t"><b><span class="mono">${MS.effort}</span> ${EFFORT[MS.effort][0]}</b><small>当前模型不支持这个选项。原设置保留，选一个新的再保存。</small></span></button>`:''}
  ${eff.map(e=>`<button class="opt${MS.effort===e?' on':''}" data-meff="${e}"><span class="ck">${MS.effort===e?ic('check',12):''}</span><span class="t"><b>${EFFORT[e][0]} <span class="idf">${e}</span></b><small>${EFFORT[e][1]}</small></span></button>`).join('')}</div>
 ${M&&M.mode?`<div class="ogrp"><h4>工作方式 <small>与思考深度分开</small></h4>${M.mode.map(e=>`<button class="opt${MS.mode===e?' on':''}" data-mmode="${e}"><span class="ck">${MS.mode===e?ic('check',12):''}</span><span class="t"><b>${EFFORT[e][0]} <span class="idf">${e}</span></b><small>${EFFORT[e][1]}</small></span></button>`).join('')}</div>`:''}
 <div class="rq"><span>已保存的请求值 <b class="mono">${MS.req}</b></span><span>最近一回合确认的实际值 <b class="mono">${MS.act}</b></span></div>
 <div class="sact"><button class="secondary" data-sx>取消</button><button class="primary" data-msave ${bad?'disabled':''}>保存</button></div>`,{cls:'mid'})}
Object.assign(ACT,{mhost:(b,v)=>{MS.host=v;MS.model=CATALOG[v][0].id;renderModel()},mmodel:(b,v)=>{MS.model=v;renderModel()},meff:(b,v)=>{MS.effort=v;renderModel()},mmode:(b,v)=>{MS.mode=MS.mode===v?null:v;renderModel()},
 msave:()=>{const c=GROUPCFG.core;Object.assign(c,{host:MS.host,model:MS.model,effort:MS.effort,effL:EFFORT[MS.effort][0]});closeSheet();$('#world .core .cline').lastElementChild.textContent=`${c.host} · ${c.model} · ${c.effL}`;EVENTS.push({m:nowM(),k:'cfg',tx:`核心群改用 ${c.host} · ${c.model} · ${c.effL}`,by:'{U}',refs:['core','me'],go:'core',sec:'model'});renderCard(null,true);toast('已保存，下一项工作读取')}})

/* ---------- 规范与配置：GROUP.md 与 AGENT.md ---------- */
let CFGCUR='core',CFGCONF=false,CFGDIRTY=false
function openCfg(id,conflict){CFGCUR=CFG[id]?id:'core';CFGCONF=!!conflict;CFGDIRTY=!!conflict;renderCfg()}
function renderCfg(){const c=CFG[CFGCUR],files=[['core','GROUP.md','核心群','spark'],...MEMBERS.map(m=>[m.id,'AGENT.md',m.role+' '+m.id,m.ic])]
 const s4=[['role','角色','user'],['cap','能力','hex'],['duty','职责','target'],['norm','规范','doc']]
 openPanel(`<div class="pnh">${tile('doc','#2b64fa',0,'')}<div><h2>规范与配置</h2><p>核心群由${U()}设立，配置由${U()}在这里或本地编辑器里修改；保存后在下一项工作生效，进行中的工作沿用快照。</p></div><button class="btn" style="margin:0 0 0 auto" data-toast="已在本地编辑器打开 ${c.file}">${ic('ext',14)}在本地编辑器打开</button><button class="x" data-px aria-label="关闭">${ic('x')}</button></div>
 <div class="pnb"><div class="cfl">${files.map(([id,f,n,i])=>`<button class="${id===CFGCUR?'on':''}" data-cfgf="${id}">${tile(i,'#2b64fa',0,'sm')}${n}<small class="mono">${f}</small></button>`).join('')}</div>
  <div style="display:flex;align-items:center;gap:10px;margin-top:14px;flex-wrap:wrap"><b style="font-size:15px">${c.title}</b><span class="mono" style="color:var(--mute);font-size:12.5px">${c.file}</span><span class="sp" style="flex:1"></span>${chip('修订 '+c.rev+' · '+c.when+' · '+fmt(c.by))}</div>
  ${CFGCONF?`<div class="conf">${ic('warn',16)}<div style="flex:1;min-width:0"><b>这份文件在本地编辑器里改过（r15 · 15:31）</b><div style="color:var(--ink2);margin-top:2px">草稿和两边的内容都保留着，选一份为基础再保存。</div>
   <div class="cmp"><div><h5>本地编辑器 · r15</h5>- 委派说明里写明目标版本号。</div><div><h5>这里的草稿 · 基于 r14</h5>- 委派前核对目标版本。委派引用的目标版本已被取代时，退回协调者。</div></div>
   <div class="acts"><button class="btn" data-cfgres="r15">以 r15 为基础继续编辑</button><button class="btn solid" data-cfgres="draft">把草稿存为 r16</button></div></div></div>`:''}
  <div class="cdoc">${s4.map(([k,t,i])=>`<div class="secc${k==='cap'?' ro':''}${CFGCONF&&k==='norm'?' chg':''}"><h4>${tile(i,'#2b64fa',0,'xs')}${t}${k==='cap'?'<small>从群定义生成 · 只是说明，不授予权限</small>':''}</h4><textarea data-cfgk="${k}" ${k==='cap'?'readonly':''} spellcheck="false">${esc(c[k].replace(/\\n/g,'\n'))}${CFGCONF&&k==='norm'?'\n- 委派前核对目标版本。委派引用的目标版本已被取代时，退回协调者。':''}</textarea></div>`).join('')}</div>
  <div class="cbar">${ic('refresh',14)}<span>${CFGDIRTY?'有未保存的修改':'没有修改'}</span><span class="sp"></span><span>保存后下一项工作生效 · 每个成员只读到本群配置和本人的成员配置</span><button class="ghost vis" data-cfgreset>放弃修改</button><button class="btn solid" data-cfgsave ${CFGDIRTY&&!CFGCONF?'':'disabled'}>保存为 ${'r'+(parseInt(c.rev.slice(1))+1)}</button></div>
 </div>`)}
document.addEventListener('input',e=>{if(e.target.dataset?.cfgk!=null&&!CFGDIRTY){CFGDIRTY=true;const b=$('#panel [data-cfgsave]');if(b)b.disabled=false;$('#panel .cbar span').nextSibling&&($('#panel .cbar>span').textContent='有未保存的修改')}})
Object.assign(ACT,{cfgf:(b,v)=>{CFGCUR=v;CFGCONF=false;CFGDIRTY=false;renderCfg()},cfgreset:()=>{CFGDIRTY=false;CFGCONF=false;renderCfg()},
 cfgsave:()=>{const c=CFG[CFGCUR];$$('#panel [data-cfgk]').forEach(t=>{if(t.dataset.cfgk!=='cap')c[t.dataset.cfgk]=t.value});c.rev='r'+(parseInt(c.rev.slice(1))+1);c.when='刚刚';c.by='{U}';CFGDIRTY=false;EVENTS.push({m:nowM(),k:'cfg',tx:'保存 '+c.file+' '+c.rev,by:'{U}',refs:['core','me'],go:'core',sec:'config'});renderCfg();toast('已保存为 '+c.rev+'，下一项工作生效')},
 cfgres:(b,v)=>{CFGCONF=false;CFGDIRTY=v==='draft'?false:true;if(v==='draft'){CFG[CFGCUR].rev='r16';CFG[CFGCUR].when='刚刚'}renderCfg();toast(v==='draft'?'草稿已存为 r16，r15 的内容保留在修订记录里':'已载入 r15，草稿另存在修订记录里')}})

/* ---------- 签名密钥：恢复码与换钥 ---------- */
const RCODES_LEAD='换机、抹掉设备或更换主板后，凭这个恢复码登记新密钥。原码只在这里出现一次，宿主只保存加盐慢哈希；Time Machine 和迁移助理不能恢复密钥。'
const RECOV_LEAD='这几项在同一事务里完成；旧密钥的签名和用过的签名都不再接受。新的恢复码只显示这一次。'
const RECOV_DONE=(g,n)=>`<div class="rl">${[['登记新公钥',`密钥第 ${g} 代`],['旧恢复码','已作废'],['挂起的提议',n?`${n} 项已作废，需要时由提议方重新提交`:'没有'],['未用的换版许可','没有']].map(([a,b])=>`<div><span class="yes">${ic('check',15)}</span><span><b style="font-weight:600">${a}</b> · ${b}</span></div>`).join('')}</div>`
function codesHTML(code,title,lead,extra=''){return `<div class="sbrand">${LOGO(20)}e0</div><h1>${title}</h1><p class="lead">${lead}</p>${extra}
 <div class="codes" aria-label="恢复码，六组">${code.map((c,i)=>`<span><i>${i+1}</i>${c}</span>`).join('')}</div>
 <div class="acts" style="margin:0 0 12px"><button class="btn" data-copycodes>${ic('copy',14)}复制</button><button class="btn" data-savecodes>${ic('download',14)}存储为文本文件</button></div>
 <button class="cbx" data-cbx><i>${ic('check',12)}</i>已把恢复码存在安全的地方</button>
 <div class="sact"><span class="sp"></span><button class="primary" data-needcbx data-codesdone disabled>完成</button></div>`}
function openRecover(){clearTimeout(RT);RWAIT=0;openSheet(`<div class="sbrand">${LOGO(20)}e0</div><h1>${tile('key','#6a4ce2',1,'sm')}用恢复码登记新密钥</h1>
 <p class="lead">输入保存的恢复码，再用 Touch ID 生成新密钥，宿主同时核对两者。登记后旧恢复码和挂起的提议作废，旧密钥的签名不再接受。每次失败都留记录，记录不含输入。</p>
 <div class="fld"><span>恢复码 · 六组</span><div class="rcin" id="rcin">${[0,1,2,3,4,5].map(i=>`<input class="inp mono" maxlength="7" autocomplete="off" spellcheck="false" aria-label="第 ${i+1} 组"${i?'':' autofocus'}>`).join('')}</div></div>
 <div id="rerr"></div>
 <div class="sact"><button class="secondary" data-sx>取消</button><span class="sp"></span><button class="primary" id="rcgo" data-rcgo>${ic('finger',17)}用 Touch ID 登记</button></div>`,{cls:'mid'});rcinInit()}
function rcinInit(){const ins=$$('#rcin input')
 ins.forEach((x,i)=>{x.addEventListener('input',()=>{x.value=x.value.toUpperCase().replace(/[^0-9A-Z]/g,'');x.classList.remove('bad');if(x.value.length===7&&ins[i+1])ins[i+1].focus()})
  x.addEventListener('keydown',e=>{if(e.key==='Backspace'&&!x.value&&ins[i-1])ins[i-1].focus();else if(e.key==='Enter')ACT.rcgo()})
  x.addEventListener('paste',e=>{const t=(e.clipboardData.getData('text')||'').toUpperCase().replace(/[^0-9A-Z]/g,'');if(t.length<=7)return;e.preventDefault();ins.forEach((y,k)=>y.value=t.slice(k*7,k*7+7));ins[Math.min(5,Math.floor(t.length/7))].focus()})})}
let RTRY=0,RWAIT=0,RT
const fmtWait=s=>s<60?s+' 秒':s<3600?Math.ceil(s/60)+' 分钟':'1 小时'
function rcBad(){RTRY++;$$('#rcin input').forEach(x=>x.classList.add('bad'));const w=RTRY>=3?Math.min(3600,5*2**(RTRY-3)):0
 $('#rerr').innerHTML=`<div class="err" style="margin:-6px 0 14px">${ic('warn',13)}<span id="rmsg"></span></div>`
 if(!w){$('#rmsg').textContent='恢复码不对。连续输错 3 次后要等 5 秒才能再试。';return}
 RWAIT=w;const b=$('#rcgo');b.disabled=true;clearTimeout(RT)
 const tick=()=>{const m=$('#rmsg');if(!m)return;if(RWAIT<=0){m.textContent=`已连续输错 ${RTRY} 次，可以再试；下次输错要等 ${fmtWait(Math.min(3600,w*2))}。`;b.disabled=false;return}
  m.textContent=`已连续输错 ${RTRY} 次，${fmtWait(RWAIT)}后可以再试；之后每次等待加倍，最长 1 小时。`;RWAIT--;if(!STILL)RT=setTimeout(tick,1000)};tick()}
ACT.rcgo=()=>{if(RWAIT>0)return;const ins=$$('#rcin input'),v=ins.map(x=>x.value.trim())
 if(v.some(x=>x.length<7)){ins.forEach(x=>x.classList.toggle('bad',x.value.length<7));const f=ins.find(x=>x.value.length<7);if(f)f.focus();return}
 openTid({text:'e0 正在生成新的签名密钥，并核对恢复码。',onok:()=>{if(v.join('')!==RECOV.join('')){rcBad();return}
  RTRY=0;KEYS.state='ok';KEYS.gen++;KEYS.registered='今天 '+clock(new Date(nowT()));KEYS.codeAt=KEYS.registered;KEYS.pub='SE-P256 · 81d2 4f0a …3c9b'
  const n=propPending().length;Object.values(PROPS).forEach(p=>{if(p.state==='待确认'){p.state='已作废';p.done=nowM()}})
  openSheet(codesHTML(RECOV2,'新密钥已登记',RECOV_LEAD,RECOV_DONE(KEYS.gen,n)),{cls:'mid lock'});askchip();renderMsgs();renderCard(null,true)}})}
ACT.codesdone=()=>{closeSheet();if(FR_STEP===3){FR_STEP=0;startLive();toast('设置完成，可以开始和核心群对话')}}

/* ---------- 模型账号：登录 ---------- */
function openLogin(id){const a=ACCOUNTS.find(x=>x.id===id)
 openSheet(`<div class="sbrand">${LOGO(20)}e0</div><h1>重新登录 ${a.name}</h1><p class="lead">已在浏览器打开 ${id==='codex'?'ChatGPT':'Claude'} 的官方登录页。登录完成后会自动回到这里，凭据由官方客户端保管和刷新。</p>
 <div class="pv2"><div class="ph2">${tile('cpu',a.c,0,'')}<div class="t"><b>${a.name} · 等待登录完成</b><small>${a.client} · 完成通知到达后重新核对身份</small></div>${chip('等待中','acc')}</div>
 <div class="p4"><div class="wt"><i></i><span>登录</span></div><div class="off"><i></i><span>模型列表</span></div><div class="off"><i></i><span>可用额度</span></div><div class="off"><i></i><span>推理成功</span></div></div></div>
 <p class="hint" style="margin:12px 0 16px">身份变化时，原来的会话不再续用；未决动作会先核对，再交接可以继续的材料。</p>
 <div class="sact"><button class="secondary" data-toast="已重新打开登录页">重新打开登录页</button><span class="sp"></span><button class="primary" data-logindone="${id}">登录已完成</button></div>`,{cls:'mid'})}
ACT.logindone=(b,v)=>{const a=ACCOUNTS.find(x=>x.id===v);a.ok=[1,1,1,1];a.login='已登录 · ChatGPT 订阅';closeSheet();if(hostState==='login')setHost('ok');renderCard(null,true);toast(a.name+' 已登录，身份与原来一致，等待中的工作继续')}

/* ---------- 首次使用：称呼 → 接入模型 → 指纹与恢复码 ---------- */
let FR_STEP=0,draftAv={t:'g',i:0},upSrc=null
const steps=n=>`<span class="stepn">${[1,2,3].map(i=>`<i class="${i<=n?'on':''}"></i>`).join('')}<span>${n} / 3</span></span>`
function firstRun(n){FR_STEP=n;if(n===1)openSetup(false);else if(n===2)openAccounts();else openKey()}
function openSetup(edit){draftAv=PROFILE?.av?{...PROFILE.av}:{t:'g',i:0};upSrc=draftAv.t==='img'?draftAv.src:null
 openSheet(`<div class="sbrand">${LOGO(20)}e0${edit?'':steps(1)}</div>
 <h1>${edit?'称呼与头像':'先设置一个称呼'}</h1><p class="lead">核心群在对话、决定和记录里都会这样称呼。</p>
 <label class="fld"><span>称呼</span><input class="inp" id="sname" maxlength="12" placeholder="例如：阿青" autocomplete="off" value="${esc(PROFILE?.name||'')}" autofocus></label>
 <div class="fld"><span>头像</span><div id="savs"></div><input type="file" id="sfile" accept="image/*" hidden></div>
 <div class="sprev"><div class="pme" id="sprevMe"></div><svg width="12" height="30" viewBox="0 0 12 30" aria-hidden="true"><path d="M6 0V30" stroke="#a9bad6" stroke-width="1.5"/><path class="pp" d="M6 0V30" stroke="#2b64fa" stroke-width="2" stroke-linecap="round" stroke-dasharray="8 40"/></svg><div class="pcore"><span class="tile solid sm" style="--c:#2b64fa">${ic('spark',13)}</span>核心群</div></div>
 <div class="sact">${edit?'<button class="secondary" data-sx>取消</button>':''}<button class="primary" id="sgo" data-sgo disabled>${edit?'保存':'继续'}</button></div>`,{cls:edit?'':'lock'})
 renderSetup();const s=$('#sname');s.addEventListener('input',renderSetup);s.addEventListener('keydown',e=>{if(e.key==='Enter'&&!e.isComposing)ACT.sgo()})
 $('#sfile').addEventListener('change',e=>{const f=e.target.files[0];e.target.value='';if(!f)return;const r=new FileReader()
  r.onload=()=>{const img=new Image();img.onload=()=>{const c=document.createElement('canvas');c.width=c.height=160;const m=Math.min(img.width,img.height);c.getContext('2d').drawImage(img,(img.width-m)/2,(img.height-m)/2,m,m,0,0,160,160);upSrc=c.toDataURL('image/jpeg',.86);draftAv={t:'img',src:upSrc};renderSetup()};img.src=r.result};r.readAsDataURL(f)})}
function renderSetup(){const n=$('#sname').value.trim(),p={name:n,av:draftAv}
 $('#savs').innerHTML=GR.map((g,i)=>`<button class="avo${draftAv.t==='g'&&draftAv.i===i?' on':''}" data-av="${i}" aria-label="头像颜色 ${i+1}">${avHTML({name:n,av:{t:'g',i}},'lg')}</button>`).join('')+(upSrc?`<button class="avo${draftAv.t==='img'?' on':''}" data-av="img" aria-label="上传的图片">${avHTML({av:{t:'img',src:upSrc}},'lg')}</button>`:'')+`<button class="avo add" data-avup aria-label="${upSrc?'换一张图片':'上传图片'}">${ic('image',18)}</button>`
 $('#sprevMe').innerHTML=`${avHTML(p)}<b>${n?esc(n):'称呼'}</b>`;$('#sgo').disabled=!n}
Object.assign(ACT,{av:(b,v)=>{draftAv=v==='img'?{t:'img',src:upSrc}:{t:'g',i:+v};renderSetup()},avup:()=>$('#sfile').click(),
 sgo:()=>{const n=$('#sname')?.value.trim();if(!n)return;const first=FR_STEP===1;saveProfile({name:n,av:draftAv});renderMe();layoutEdges();renderCard(null,true);if(opened)renderMsgs();restart(W.dom.me,'rx');if(first)firstRun(2);else closeSheet()}})
function openAccounts(){openSheet(`<div class="sbrand">${LOGO(20)}e0${steps(2)}</div><h1>接入模型</h1><p class="lead">e0 使用本机已安装、已登录的官方客户端。登录状态、模型列表、可用额度和一次推理成功分别核对。</p>
 <div class="prov">${ACCOUNTS.map(a=>`<div class="pv2"><div class="ph2">${tile('cpu',a.c,0,'')}<div class="t"><b>${a.name}</b><small>${a.client} · ${a.login}</small></div>${chip('可用','ok')}</div><div class="p4">${[['登录',1],['模型列表',1],['可用额度',1],['推理成功',1]].map(([t])=>`<div><i></i><span>${t}</span></div>`).join('')}</div></div>`).join('')}</div>
 <div class="kv" style="margin:-4px 0 18px"><span>计费</span><b>订阅 · 付费超额未授权</b></div>
 <div class="sact"><button class="secondary" data-frback="1">上一步</button><span class="sp"></span><button class="primary" data-frnext="3">继续</button></div>`,{cls:'mid lock'})}
function openKey(){openSheet(`<div class="sbrand">${LOGO(20)}e0${steps(3)}</div><h1>${tile('finger','#6a4ce2',1,'sm')}登记签名密钥</h1>
 <p class="lead">这几类改动要${U()}在本机用指纹确认才生效：核心群修改自己的配置、放宽授权、减少监控、放宽评测、修改宿主内核。密钥在这台 Mac 的安全隔区里生成，不能导出，只能在本机桌面登记。</p>
 <div class="rl">${[['每次确认都先显示差异原文',1],['签名绑定改动摘要、提议号、一次性随机数、数据集、密钥代次和用途',1],['没有指纹传感器时改用登录密码',1]].map(([t])=>`<div><span class="yes">${ic('check',15)}</span><span>${t}</span></div>`).join('')}</div>
 <div class="sact"><button class="secondary" data-frback="2">上一步</button><span class="sp"></span><button class="primary" data-keygo>${ic('finger',17)}用 Touch ID 登记</button></div>`,{cls:'mid lock'})}
Object.assign(ACT,{frback:(b,v)=>firstRun(+v),frnext:(b,v)=>firstRun(+v),
 keygo:()=>openTid({text:'e0 正在登记签名密钥。',onok:()=>openSheet(codesHTML(RECOV,'恢复码只显示这一次',RCODES_LEAD),{cls:'mid lock'})})})

/* ---------- 对话胶囊 ---------- */
function talkInit(){const say=$('#say')
 $('#up').onclick=()=>opened?closeTalk():openTalk();$('#fold').onclick=closeTalk;$('#talkTile').onclick=()=>opened?closeTalk():openTalk()
 $('#askchip').onclick=()=>openTalk('dec');$('#peek').onclick=()=>openTalk()
 $('#clip').onclick=()=>$('#tfile').click()
 $('#tfile').addEventListener('change',e=>{addFiles([...e.target.files]);e.target.value=''})
 say.addEventListener('keydown',e=>{if(e.key==='Enter'&&!e.isComposing){e.preventDefault();send()}})
 say.addEventListener('paste',e=>{const f=[...(e.clipboardData?.files||[])];if(f.length){e.preventDefault();addFiles(f)}})
 let dc=0;addEventListener('dragenter',e=>{if(![...(e.dataTransfer?.types||[])].includes('Files'))return;dc++;openTalk();$('#talk').classList.add('drag')})
 addEventListener('dragleave',()=>{if(--dc<=0){dc=0;$('#talk').classList.remove('drag')}})
 addEventListener('dragover',e=>{if([...(e.dataTransfer?.types||[])].includes('Files'))e.preventDefault()})
 addEventListener('drop',e=>{if(!e.dataTransfer?.files?.length)return;e.preventDefault();dc=0;$('#talk').classList.remove('drag');addFiles([...e.dataTransfer.files])})
 setThread(EMPTY?'all':'p1')}
function setThread(t){thread=t;$('#say').placeholder=EMPTY?'告诉核心群想做的事…':'在「'+THREADS[t]+'」里和核心群说点什么…';$('#threads').innerHTML=Object.entries(THREADS).filter(([k])=>!EMPTY||k==='all').map(([k,v])=>`<button class="thr${k===t?' on':''}" data-thr="${k}">${v}</button>`).join('');if(opened)renderMsgs()}
function askchip(){const n=(decided||EMPTY?0:1)+propPending().length,c=$('#askchip');c.classList.toggle('gone',!n);c.querySelector('span').textContent='待决定 '+n}
const who=id=>MEM[id]
function msgFind(id){for(const k in MSGS){const m=MSGS[k].find(x=>x.id===id);if(m)return [k,m]}return [null,null]}
function quoteHTML(id){const [,o]=msgFind(id);if(!o)return '';const name=o.me?U():who(o.by).role+' '+o.by;const t=(o.tx||'').replace(/\{U\}/g,PROFILE?.name||'')
 return `<button class="qt" data-jump="${id}" style="--qc:${o.me?'#2b64fa':'#9fb3d3'}"><i></i><b>${o.me?esc(name):name}</b><span>${esc(t.slice(0,48))}${t.length>48?'…':''}</span></button>`}
function mstHTML(x){const s=x.st,cl=v=>v===1?'on':v==='cur'?'cur':''
 if(x.k==='video'||x.k==='audio')return `<span class="mst"><span><i class="${cl(s[0])}"></i>已保存</span><em>·</em><span><i class="${s[1]?'on':''}"></i>${s[1]==='meta'?'模型只收到文字和元数据':'已交给模型'}</span></span>`
 return `<span class="mst"><span><i class="${cl(s[0])}"></i>${s[0]==='cur'?'保存中':'已保存'}</span><em>·</em><span><i class="${cl(s[1])}"></i>已交给模型</span><em>·</em><span><i class="${cl(s[2])}"></i>${s[2]===1?'已有分析结果':s[2]==='cur'?'分析中':'未分析'}</span></span>`}
function mediaHTML(list,mid){return `<div class="md">${list.map((x,i)=>{const k=mid+':'+i
 if(x.k==='img')return `<button class="mdi" data-media="${k}"><span class="pv">${x.src?`<span style="position:absolute;inset:0;background:url('${x.src}') center/cover"></span>`:`<span class="${x.pv||'shot1'}"></span>`}</span>${mstHTML(x)}</button>`
 if(x.k==='video'||x.k==='audio')return `<button class="mdi" data-media="${k}"><span class="pv"><span class="vid">${ic(x.k==='video'?'film':'mic',24)}<em>${x.dur||x.size}</em></span></span>${mstHTML(x)}</button>`
 return `<button class="mdi file" data-media="${k}"><span class="pv">${tile('doc','#2b64fa',0,'sm')}<span class="t"><b>${esc(x.name)}</b><small>${x.size}</small></span></span>${mstHTML(x)}</button>`}).join('')}</div>`}
function rcHTML(rc){return `<div class="rc">${rc.map(([s,t,go],i)=>`${i?'<span class="sep">›</span>':''}${go?`<button data-${go==='follow'||GOALS[go]||GROUPS[go]||TASKS[go]||go.startsWith('m:')?'root':'toast'}="${go}"><i class="${s==='ok'?'':s}"></i>${t}</button>`:`<span><i class="${s==='ok'?'':s}"></i>${t}</span>`}`).join('')}</div>`}
function msgHTML(m,i,arr){const prev=arr[i-1],nw=m.seen?'':' new'
 if(m.me)return `<div class="m me${nw}" id="msg-${m.id}">${m.re?quoteHTML(m.re):''}${m.media?mediaHTML(m.media,m.id):''}${m.tx||m.refs?.length?`<div class="bub${m.fix?' fix':''}">${m.fix?'<b>纠正 · </b>':''}${esc(m.tx||'')}${(m.refs||[]).map(r=>` <span style="opacity:.85">〔${esc(wName(r))}〕</span>`).join('')}</div>`:''}<small>${hm(at(m.t))}</small>${m.rc?rcHTML(m.rc):''}</div>`
 const w=who(m.by)
 if(m.typing)return `<div class="m${nw}"><div class="mh"><span class="ri">${ic(w.ic,14)}</span><b>${w.role}</b>${w.id}</div><span class="typing">${w.role}正在回复…</span></div>`
 if(m.sys)return `<div class="sysm${m.sys==='失败'?' fail':''}${nw}" id="msg-${m.id}"><div class="mh"><span class="kt" style="--c:${{提醒:'#2b64fa',发现:'#7b5cff',等待:'#e39a2d',失败:'#c8463d'}[m.sys]}">${m.sys}</span><b>${w.role}</b>${w.id} · ${hm(at(m.t))}</div>${fmt(m.tx)}</div>`
 const cont=prev&&!prev.me&&!prev.sys&&!prev.typing&&prev.by===m.by&&m.t-prev.t<10&&!m.dec&&!m.prop&&!m.re
 const hd=cont?'':`<div class="mh"><span class="ri">${ic(w.ic,14)}</span><b>${w.role}</b>${w.id} · ${hm(at(m.t))}${m.over?' · '+chip('已被推翻','err'):''}<span class="mact"><button data-reply="${m.id}">回复</button><button data-fix="${m.id}">纠正</button></span></div>`
 const d=m.dec,p=m.prop&&PROPS[m.prop]
 let extra=''
 if(d)extra=`<div class="dec${decided?' done':''}"><div class="q">${decided?fmt('{U}的决定：')+decided:d.q}</div>${decided?`<small>${netOK?'已用指纹确认 · 授权修订 a7':'已转给回归维护群'} · ${DECT}</small>`:`<div class="dif">${d.dif.map(([a,b])=>`<div><span>${a}</span>${b}</div>`).join('')}</div><div class="ops">${d.ops.map((o,j)=>`<button class="op${j?'':' pri'}" data-op="${o}">${j?'':ic('finger',14)}${o}</button>`).join('')}<button class="op" data-op="其他">其他…</button></div>`}</div>`
 if(p){const st=p.state
  extra=st==='待确认'?`<div class="dec prop"><div class="kind">${ic('finger',13)}需要指纹确认 · 提议 ${p.id}</div><div class="q">${propTitle(p)}</div><div class="dif"><div><span>改动对象</span><span class="mono">${p.file}</span></div><div><span>差异</span>${p.diff.filter(x=>x[0]==='a').length} 行新增 · ${p.diff.filter(x=>x[0]==='d').length} 行删除 · ${p.rev}</div><div><span>确认前</span>团队照常工作，改动不生效</div></div><div class="ops"><button class="op pri" data-prop="${p.id}">查看差异并确认</button><button class="op plain" data-propno="${p.id}">不采纳</button></div></div>`
   :`<div class="dec ${st==='已生效'?'done':'void'}"><div class="q">${st==='已生效'?'已生效 · '+propTitle(p):st==='已作废'?'已作废 · 登记新密钥后挂起的提议全部作废':'未采纳 · 团队按现有配置继续'}</div><small>${st==='已生效'?'已用 Touch ID 签名 · '+(p.id==='P-7'?'下一项工作读取 r7 · ':''):''}${hm(at(p.done))}</small></div>`}
 return `<div class="m${cont?' cont':''}${nw}" id="msg-${m.id}">${hd}${m.re?quoteHTML(m.re):''}<div class="tx">${fmt(d?d.tx:m.tx)}</div>${m.media?mediaHTML(m.media,m.id):''}${m.ev?`<div class="ev2">${m.ev.map(([i2,t,go])=>`<button class="chip ok" data-root="${go}">${ic(i2,12)}${t}</button>`).join('')}</div>`:''}${extra}</div>`}
let DECT=''
function renderMsgs(smooth){const a=MSGS[thread]||[],box=$('#msgs');if(!box)return;const atBottom=box.scrollHeight-box.scrollTop-box.clientHeight<40
 box.innerHTML=a.length?a.map((m,i)=>msgHTML(m,i,a)).join(''):`<div class="hint" style="text-align:center;margin-top:40px">${fmt('这里是和核心群的对话。想法、问题、材料都可以直接发；核心群会说明由谁接手、正在做什么。')}</div>`
 a.forEach(m=>m.seen=1);if(smooth!==false||atBottom)box.scrollTo({top:box.scrollHeight,behavior:smooth&&motion?'smooth':'instant'})}
function setOpenLabels(t){$('#up').setAttribute('aria-label',t);$('#talkTile').setAttribute('aria-label',t)}
function openTalk(focus){if(!opened){opened=true;$('#talk').classList.add('open');setOpenLabels('收起对话');hidePeek()}
 const want=focus==='dec'?(decided?(propPending().length?'all':thread):'p1'):focus==='orig'?'all':focus==='orig2'?'p2':focus==='fix'?'p1':null
 if(want&&thread!==want)setThread(want)
 renderMsgs()
 if(focus==='dec')setTimeout(()=>{const x=decided?$('#msgs .dec.prop'):$('#msgs .dec');if(x){x.closest('.m').scrollIntoView({block:'center',behavior:motion?'smooth':'instant'});restart(x,'flash')}},motion?380:0)
 if(focus==='orig'||focus==='orig2')setTimeout(()=>jumpTo(focus==='orig'?'a1':'c1'),motion?380:0)
 if(focus==='fix')setTimeout(()=>jumpTo('b4'),motion?380:0)}
function closeTalk(){opened=false;$('#talk').classList.remove('open');setOpenLabels('展开对话')}
function jumpTo(id){const [k]=msgFind(id);if(!k)return;if(!opened)openTalk();if(k!==thread)setThread(k);setTimeout(()=>{const x=$('#msg-'+id);if(!x)return;x.scrollIntoView({block:'center',behavior:motion?'smooth':'instant'});restart(x.querySelector('.bub,.tx'),'hl')},60)}
function decide(o,fromTid){if(o==='其他'){openTalk();const s=$('#say');s.value='关于联网下载样本：';s.focus();return}
 if(o==='允许联网'&&!fromTid){PROPS['P-8'].state='待确认';confirmProp('P-8');return}
 decided=o;netOK=o==='允许联网';DECT=clock(new Date(nowT()));askchip()
 const g2=GROUPS.g2;g2.state='协作中';if(!netOK)g2.task='改用本机留存的旧版样本'
 EVENTS.push({m:nowM(),k:'dec',tx:netOK?'允许联网下载 0.3 版样本':'不联网，改用本机留存的样本',by:'{U}决定',refs:['p1','g2','me'],go:'p1',sec:'auth'})
 renderGroup('g2');renderMsgs();if(!sel||['p1','g2','me','auth:p1'].includes(sel))renderCard(null,true)
 route(['me','core','g2'],()=>{g2.prog=.46;renderGroup('g2')})
 if(!fromTid)toast('已告诉核心群：不联网，改用本机样本')}
/* 回复、纠正与引用 */
function setReply(id,fix){TALK.reply={id,fix};openTalk();renderTray();$('#say').focus()}
function addRef(id){if(!TALK.refs.includes(id))TALK.refs.push(id);renderTray()}
function clearTray(){TALK.atts=[];TALK.reply=null;TALK.refs=[];TALK.err='';renderTray()}
function renderTray(){const t=$('#tray'),has=TALK.atts.length||TALK.reply||TALK.refs.length;$('#talk').classList.toggle('tray',!!has)
 let h=''
 if(TALK.reply){const [,o]=msgFind(TALK.reply.id);const nm=o.me?U():who(o.by).role+' '+o.by;h+=`<div class="att reply${TALK.reply.fix?' fix':''}"><span class="th2" style="--bg:${TALK.reply.fix?'#ffe7c4':'#e4ecfa'}">${ic(TALK.reply.fix?'flag':'quote',17)}</span><span class="t"><b>${TALK.reply.fix?'纠正':'回复'} ${nm}</b><small>${esc(fmt(o.tx||'',1).slice(0,30))}…</small></span><button class="x" data-rmreply aria-label="移除">${ic('x',11)}</button></div>`}
 TALK.refs.forEach((r,i)=>h+=`<div class="att ref"><span class="th2">${ic('link',17)}</span><span class="t"><b>${esc(wName(r))}</b><small>对象引用</small></span><button class="x" data-rmref="${i}" aria-label="移除">${ic('x',11)}</button></div>`)
 TALK.atts.forEach((a,i)=>h+=`<div class="att"><span class="th2"${a.src?` style="background:url('${a.src}') center/cover"`:''}>${a.src?'':ic(a.k==='video'?'film':a.k==='audio'?'mic':a.k==='img'?'image':'doc',18)}</span><span class="t"><b>${esc(a.name)}</b><small>${a.size}${a.p<100?' · 暂存中':' · 已暂存'}</small></span>${a.p<100?`<span class="pr"><i style="--p:${a.p}%"></i></span>`:''}<button class="x" data-rmatt="${i}" aria-label="移除">${ic('x',11)}</button></div>`)
 if(TALK.atts.length)h+=`<span class="trayn">${TALK.atts.length} / ${MAXN} 件 · ${fBytes(TALK.atts.reduce((s,a)=>s+a.bytes,0))} / 32 MiB${TALK.err?`<br><span style="color:#a8362e">${TALK.err}</span>`:''}</span>`
 t.innerHTML=h}
const fBytes=b=>b>=1048576?(b/1048576).toFixed(1)+' MB':Math.max(1,Math.round(b/1024))+' KB'
function addFiles(files){openTalk();TALK.err=''
 for(const f of files){if(TALK.atts.length>=MAXN){TALK.err='每条消息最多 6 件，其余没有附加';break}
  const tot=TALK.atts.reduce((s,a)=>s+a.bytes,0);if(tot+f.size>MAXB){TALK.err='合计超过 32 MiB，「'+f.name+'」没有附加';continue}
  const k=/^image\//.test(f.type)?'img':/^video\//.test(f.type)?'video':/^audio\//.test(f.type)?'audio':'file'
  const a={k,name:f.name,size:fBytes(f.size),bytes:f.size,p:8};TALK.atts.push(a)
  if(k==='img'&&f.size<15e6){const r=new FileReader();r.onload=()=>{a.src=r.result;renderTray()};r.readAsDataURL(f)}
  const tick=()=>{a.p=Math.min(100,a.p+23+Math.random()*30);renderTray();if(a.p<100)setTimeout(tick,180)};setTimeout(tick,160)}
 renderTray()}
function send(){const say=$('#say'),tx=say.value.trim();if(!tx&&!TALK.atts.length&&!TALK.refs.length)return
 const th=thread,id='u'+Math.round(nowT()),rep=TALK.reply
 const m={id,me:1,t:nowM(),tx,fix:rep?.fix,re:rep?.id,refs:[...TALK.refs],media:TALK.atts.length?TALK.atts.map(a=>({k:a.k,name:a.name,size:a.size,src:a.src,st:[1,0,0]})):null,rc:[['ok','已收到'],['cur','等待接手']]}
 if(!m.media)delete m.media
 MSGS[th].push(m);say.value='';clearTray();renderMsgs(true);restart($('#talk'),'beat')
 const helper=m.media?'re-1':rep?.id&&msgFind(rep.id)[1]?.by||'co-1',hw=who(helper)
 route(['me','core'],()=>{m.rc=[['ok','已收到'],['ok',hw.role+' '+hw.id+' 接手','m:'+hw.id],['cur',rep?.fix?'重新判断受影响的工作':'在处理']]
  if(m.media)m.media.forEach(x=>x.st=x.k==='video'||x.k==='audio'?[1,'meta',0]:[1,1,'cur'])
  const tp={typing:1,by:helper};MSGS[th].push(tp);if(opened&&thread===th)renderMsgs(true)
  setTimeout(()=>{const i=MSGS[th].indexOf(tp);const r=rep?.fix?'收到纠正，已关联到原消息。受影响的结论先标为待重验，相关工作重新判断。':m.media?`收到 ${m.media.length} 件材料。${m.media.some(x=>x.k==='img'||x.k==='file')?'图片和文件已交给模型，正在看。':''}${m.media.some(x=>x.k==='video'||x.k==='audio')?'音视频原件留在本机，模型只收到文字和元数据。':''}`:'收到，我来接手。需要{U}决定的事会回到这里。'
   MSGS[th][i]={id:'r'+id,by:helper,t:nowM(),re:id,tx:r};if(m.media)m.media.forEach(x=>{if(x.st[2]==='cur')x.st=[1,1,1]})
   if(opened&&thread===th)renderMsgs(true);else showPeek(helper,r,th)},1500)})}
function showPeek(by,tx,t=thread){const w=who(by),p=$('#peek');p.innerHTML=`<small>${ic(w.ic,12)}${t===thread?'':THREADS[t]+' · '}${w.role} ${w.id} · 刚刚</small>${fmt(tx)}`;p.classList.add('show');restart($('#talk'),'beat');clearTimeout(peekT);peekT=setTimeout(hidePeek,6000)}
function hidePeek(){$('#peek').classList.remove('show')}
function openMedia(k){const [mid,i]=k.split(':'),[,m]=msgFind(mid),x=m.media[+i]
 const pv=x.k==='img'?`<div style="height:300px;border-radius:14px;overflow:hidden;position:relative;background:#eef3fb;margin-bottom:14px">${x.src?`<span style="position:absolute;inset:0;background:url('${x.src}') center/contain no-repeat #f4f7fc"></span>`:`<span class="${x.pv||'shot1'}" style="transform:scale(2.6);transform-origin:0 0;width:38%;height:38%"></span>`}</div>`
  :x.k==='file'?`<div class="pv2" style="margin-bottom:14px"><div class="ph2">${tile('doc','#2b64fa',0,'lg')}<div class="t"><b>${esc(x.name)}</b><small>${x.size} · application/json</small></div></div></div>`
  :`<div style="height:220px;border-radius:14px;overflow:hidden;position:relative;margin-bottom:14px"><span class="vid">${ic('film',40)}<em>${x.dur||''}</em></span></div>`
 openSheet(`<div class="sbrand">${LOGO(20)}e0<span class="stepn">消息 ${hm(at(m.t))}</span></div><h1 style="font-size:18px">${esc(x.name)}</h1>${pv}
 <div class="facts" style="margin-bottom:14px">${[['已保存原件',x.st[0]===1,'摘要 sha256:3f9a…d021 · '+x.size],[x.st[1]==='meta'?'模型只收到文字和元数据':'已交给模型',!!x.st[1],x.st[1]==='meta'?'原件留在本机':'会话 thr_77d0…19ab'],[x.k==='video'||x.k==='audio'?'画面和声音的分析结果':'已有分析结果',x.st[2]===1,x.st[2]===1?'研究者 re-1 · '+hm(at(m.t+6)):'还没有']].map(([a,ok,b])=>`<div class="fact"><span class="${ok?'yes':'unkn'}">${ic(ok?'check':'dot',ok?15:12)}</span><span>${a}</span><small>${b}</small></div>`).join('')}</div>
 <div class="sact"><button class="secondary" data-toast="已在访达中显示">在访达中显示</button><span class="sp"></span><button class="primary" data-toast="已下载原件">${ic('download',16)}下载原件</button></div>`,{cls:'mid',light:true})}

/* ---------- 搜索或前往 ---------- */
function wCmds(){return [
 {g:'对象',t:'核心群',k:'成员 配置 跟进',ic:'spark',c:'#2b64fa',run:()=>select('core')},
 ...MEMBERS.map(m=>({g:'对象',t:m.role+' '+m.id,k:'成员 核心群',ic:m.ic,c:'#2b64fa',run:()=>select('m:'+m.id)})),
 ...Object.entries(GOALS).map(([k,g])=>({g:'对象',t:g.name,s:'目标 · '+gState(k),k:'目标',ic:g.preset?'refresh':'frame',c:g.c,run:()=>select(k)})),
 ...['g1','g2','g3','g4','g5','sv'].map(id=>({g:'对象',t:GROUPS[id].name,s:GROUPS[id].goal?gname(GROUPS[id].goal):'服务群',k:'群',ic:GROUPS[id].ic,c:GROUPS[id].c,run:()=>select(id)})),
 {g:'前往',t:'目标与授权',s:'记录连续性核对',k:'授权 可写目录 联网 付费超额',ic:'lock',c:'#2b64fa',run:()=>select('auth:p1')},
 {g:'前往',t:'来龙去脉',s:'记录连续性核对',k:'原话 负责 纠正 介入 结果 追溯',ic:'route',c:'#0f9f9a',run:()=>select('p1','story')},
 {g:'前往',t:'目标与成果',s:'记录连续性核对',k:'成果 报告 复核依据 证据链',ic:'doc',c:'#1d9a62',run:()=>select('out:rep')},
 {g:'前往',t:'变更',s:'记录连续性核对',k:'变更日志 历史 记录 改动',ic:'pulse',c:'#2b64fa',run:()=>select('p1','chg')},
 {g:'前往',t:'待确认的改动',s:'指纹确认',k:'指纹 Touch ID 提议 签名',ic:'finger',c:'#6a4ce2',run:()=>select('me','props')},
 {g:'前往',t:'规范与配置',s:'GROUP.md · AGENT.md',k:'规范 配置 角色 能力 职责',ic:'doc',c:'#2b64fa',run:()=>openCfg('core')},
 {g:'前往',t:'宿主、模型与思考深度',s:'核心群',k:'模型 思考深度 宿主 Codex Claude',ic:'cpu',c:'#2b64fa',run:()=>openModel()},
 {g:'前往',t:'跟进与记忆',s:'提醒、持续关注、偏好',k:'提醒 关注 偏好 记忆',ic:'clock',c:'#2b64fa',run:()=>select('follow')},
 {g:'前往',t:'用量与花费',s:'按模型',k:'费用 额度 用量 模型 缓存',ic:'chart',c:'#2b64fa',run:()=>openUsage()},
 {g:'前往',t:'模型账号',s:'Codex · Claude',k:'登录 账号 额度',ic:'cpu',c:'#15243e',run:()=>select('me','acct')},
 {g:'前往',t:'签名密钥',s:'恢复码与换钥',k:'密钥 恢复码 指纹',ic:'key',c:'#6a4ce2',run:()=>select('me','key')},
 {g:'前往',t:'本机后台',s:'e0d',k:'后台 服务 版本 数据目录',ic:'cpu',c:'#1d9a62',run:()=>select('me','host')},
 {g:'前往',t:'称呼与头像',s:'个人',k:'称呼 头像 名字',ic:'user',c:'#15243e',run:()=>openSetup(true)},
 {g:'前往',t:'全部目标',s:(3+GOALS_MORE.length)+' 个',k:'目标 列表 已完成 已终止',ic:'frame',c:'#2b64fa',run:()=>select('goals')},
 {g:'前往',t:'协作网络',s:'观测区窗口',k:'监控 网络 消息板 连线 证据',ic:'net',c:'#5f6f88',ext:1,run:()=>openWin('mon')},
 {g:'前往',t:'研究',s:'研究区窗口',k:'三版对照 跨轮评价 领域迁移',ic:'flask',c:'#5f6f88',ext:1,run:()=>openWin('res')}]}
function wSearch(q,q0){const out=[]
 const ev=EVENTS.filter(e=>(fmt(e.tx,1)+' '+fmt(e.by,1)).toLowerCase().includes(q)).sort((a,b)=>b.m-a.m)
 out.push(...ev.slice(0,5).map(e=>({g:'变更',t:fmt(e.tx),s:wName(e.go)+' · '+fmt(e.by),ic:'pulse',c:KIND[e.k].c,run:()=>select(e.go,e.sec)})))
 const ms=[];for(const k in MSGS)for(const m of MSGS[k])if(m.tx&&fmt(m.tx,1).toLowerCase().includes(q))ms.push([k,m])
 out.push(...ms.slice(0,4).map(([k,m])=>({g:'对话',t:esc(fmt(m.tx,1).slice(0,40)),s:THREADS[k]+' · '+(m.me?U():who(m.by).role),ic:'chat',c:'#2b64fa',run:()=>jumpTo(m.id)})))
 if(out.length<2)out.push({g:'对话',t:'把「'+esc(q0)+'」发给核心群',ic:'chat',c:'#2b64fa',run:()=>{openTalk();$('#say').value=q0;$('#say').focus()}})
 return out}

/* ---------- 实时：新消息流进来 ---------- */
const LIVE=[{path:['g1','core','me'],thread:'p1',by:'ve-1',tx:'第二轮复跑完成 80%，第 14–15 条稳定报出缺口，其余衔接正常。'},{path:['g4','g5']},{path:['g3','core','me'],thread:'p2',by:'co-1',tx:'打包群预计 20 分钟后恢复额度，到时从已确认的进度继续。'},{path:['core','g1']},{path:['g5','g4']},{path:['sv','core']}]
let li=0,liveOn=false
function live(){const ev=LIVE[li++%LIVE.length];route(ev.path,()=>{if(ev.tx&&!ev.used){ev.used=1;MSGS[ev.thread].push({id:'l'+li,by:ev.by,t:nowM(),tx:ev.tx});if(opened&&thread===ev.thread)renderMsgs(true);else if(!opened)showPeek(ev.by,ev.tx,ev.thread)}});setTimeout(live,8000+Math.random()*3000)}
function startLive(){if(liveOn||!motion||EMPTY)return;liveOn=true;setTimeout(live,2600)}
