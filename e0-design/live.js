/* 实时群卡：Mac 画布样稿 live.html 和手机样稿 phone.html 共用的演示数据、卡片模板和节拍。
   「正在做什么」由宿主按工具回执的类型用固定规则生成，不调用模型；这里用一组节拍模拟回执到达。
   动效全部用 anime.js（anime.umd.min.js，v5）：换行滑入、状态方块弹一下、进度数字滚动、展开时逐行出现。
   卡片有三种排法：grid（Mac 核心群，两列）、rows（Mac 其他群）、fold（手机，默认收起，只露一行最新动态）。
   宿主页面通过 init 传入：flow(from,to,color,done) 画群间消息，changed() 在卡片高度变化后重排，tick() 每秒一次，money() 在花费变化后。 */
const LIVE=(()=>{
'use strict'
const A=globalThis.anime
if(typeof P==='object'&&!P.chev)P.chev='<path d="m9 6 6 6-6 6"/>'
const RI={协调者:'route',研究者:'search',工程师:'code',验证者:'verify',检查者:'scan'}
const RC={协调者:'#2b64fa',研究者:'#0f9f9a',工程师:'#d9558b',验证者:'#3d8b5a',检查者:'#c97a12'}
const GL={p1:{name:'记录连续性核对',st:'推进中',c:'#0f9f9a'},p3:{name:'改进 e0',st:'推进中',c:'#6a4ce2'},p2:{name:'桌面更新',st:'等待额度',c:'#e39a2d'}}
const OUT={
 rerun:['ledger-check --from 0.3 --round 2','#01–#08  一致','#09  摘要缺失','#10–#13  一致','#14  摘要缺失','#15  摘要缺失','#16–#27  一致'],
 pytest:['pytest tests/test_restore.py -q','test_resume_keeps_summary PASSED','test_resume_counts_once PASSED','test_order_after_crash PASSED','3 passed in 4.21s'],
 cargo:['cargo test -p e0d recover','test recover::resume_counts_once ... ok','test recover::resume_after_crash ... ok','test ledger::order_is_kept ... ok','test follow::retry_not_new ... ok','test result: ok. 14 passed; 0 failed'],
 replay:['replay sample-03 · resume=1 · ok','replay sample-04 · resume=1 · ok','replay sample-05 · resume=1 · ok','replay sample-06 · resume=1 · ok']}
let NOW=15*3600+40*60,G=null,H={}
const OPEN=new Set(),OPENC=new Set()
const two=n=>String(n).padStart(2,'0')
const hm=()=>`${two(Math.floor(NOW/3600))}:${two(Math.floor(NOW/60)%60)}`
const hms=()=>`${hm()}:${two(NOW%60)}`
const M=(id,r,st,a,t,tl,out)=>({id,r,st,a,t:t||0,tl:tl||[],out:out||null,oi:0})
function build(){const u=U();G={
 core:{name:'核心群',ic:'spark',c:'#2b64fa',sub:'唯一与'+u+'直接对话 · 7 名成员',
  m:[M('co-1','协调者','do','正在给记录复核群写委派：第 9 条一起核对',48,['回复'+u+'：0.2 版同样缺第 14、15 条','读取 记录复核群的回执 2 条']),
   M('re-1','研究者','do','正在搜索 恢复路径里重复写入摘要的提交',95,['读取 0.2 版发布说明','列出 export/ 目录 · 12 个文件']),
   M('ve-1','验证者','do','正在复核 候选 0.4.3 的复跑证据',132,['读取 复测群的回执 3 条']),
   M('ch-1','检查者','do','正在检查 co-1 的委派',21,['检查 co-1 的上一条委派 · 通过']),
   M('en-1','工程师','idle'),M('ch-2','检查者','idle'),M('ch-3','检查者','idle')],
  msg:['ch-1','co-1','委派里的目标版本已核对，可以发出','15:39'],tools:63,tok:.62,usd:1.12},
 g1:{name:'记录复核群',ic:'shield',c:'#0f9f9a',sub:'原条件复跑与记录核对',goal:'p1',prog:.72,
  m:[M('ve-2','验证者','do','正在运行 原条件复跑 · 第 2 轮',72,['比对 27 条摘要 · 第 14、15 条不一致','读取 exports/0.3/ledger.jsonl'],'rerun'),
   M('en-2','工程师','do','正在修改 export/restore.py',41,['定位 恢复时写入旧摘要的位置','读取 export/restore.py']),
   M('ch-4','检查者','wait','在等 en-2 的补丁',190,['读取 原条件复跑第 1 轮的结果'])],
  msg:['ve-2','en-2','第 9 条也缺，补丁要一起覆盖','15:38'],tools:41,tok:.48,usd:.97},
 g2:{name:'回归维护群',ic:'loop',c:'#7b5cff',sub:'整理旧版记录样本',goal:'p1',prog:.38,ask:'联网',
  m:[M('re-2','研究者','do','正在比对 本机 0.2 版样本',64,['列出 samples/0.2 · 27 条记录']),
   M('en-3','工程师','ask','在等'+u+'决定：联网下载 0.3 版样本',720,['列出 要补的 0.3 版样本 · 27 条'])],
  msg:['re-2','en-3','本机只有 0.2 版样本，0.3 版要联网下载','15:31'],tools:12,tok:.15,usd:.31},
 g4:{name:'修复群 · P-31',ic:'code',c:'#d9558b',sub:'恢复记录误计为新发起',goal:'p3',prog:.86,
  m:[M('en-5','工程师','do','正在运行 cargo test -p e0d recover',38,['修改 e0d/src/recover.rs · +31 −9','读取 e0d/src/ledger.rs'],'cargo'),
   M('ch-5','检查者','do','正在检查 en-5 的补丁范围',55,['读取 差异 · 3 个文件'])],
  msg:['ch-5','en-5','改动范围没问题，测试过了就交给复测群','15:36'],tools:57,tok:.44,usd:.88},
 g5:{name:'复测群 · P-31',ic:'verify',c:'#3d8b5a',sub:'独立复跑原失败条件',goal:'p3',prog:.3,
  m:[M('ve-4','验证者','do','正在复跑 原失败条件 · 样本 3/10',83,['复跑 样本 2/10 · 通过','准备 独立副本 0.4.3'],'replay')],
  msg:['ve-4','修复群','样本 2/10 通过，原失败没有复现','15:39'],tools:19,tok:.14,usd:.29},
 g3:{name:'打包群',ic:'box',c:'#e39a2d',sub:'签名包跨版续接',goal:'p2',wait:'额度用完，停在第 3 步，约 16:00 恢复后接着做',
  m:[M('en-4','工程师','pause'),M('ve-3','验证者','pause')],tools:23,tok:.06,usd:.12},
 sv:{name:'问题收集群',ic:'inbox',c:'#5f6f88',sub:'服务群 · 今日 46 条信号 · 去重后 7 个问题',
  m:[M('co-9','协调者','do','正在聚类 3 条新信号',12,['去重 今日第 46 条信号']),M('re-9','研究者','idle')],
  msg:['co-9','核心群','新信号 3 条，2 条与 P-31 同类','15:35'],tools:88,tok:.06,usd:.12}}
 /* 收起时露出的一行：最近开始的动作 */
 for(const k in G){const g=G[k],d=g.m.filter(m=>m.st==='do').sort((a,b)=>a.t-b.t)[0];g.ev=d?{m:d.id}:null}}
const tile=(n,c,cls='xs')=>`<span class="tile ${cls}" style="--c:${c}">${ic(n,cls==='xs'?11:cls==='sm'?13:16)}</span>`
const live=m=>m.st!=='idle'&&m.st!=='pause'
const fmt=m=>m.st==='do'?`${Math.floor(m.t/60)}:${two(m.t%60)}`:`已 ${Math.max(1,Math.round(m.t/60))} 分`
const el=k=>document.querySelector(`[data-g="${k}"]`)
const sub=(k,q)=>{const c=el(k);return c&&c.querySelector(q)}
const RM=matchMedia('(prefers-reduced-motion: reduce)').matches
const play=(t,p)=>A&&!RM&&t&&A.animate(t,p)
const SH={},WV={}
/* 新文字用 ░▒ 从左到右解码出来（anime.js scrambleText），读得清又看得出刚变过 */
function decode(e){if(!e||!A||RM)return;A.animate(e,{textContent:A.scrambleText({text:e.textContent,chars:'░▒',cursor:'▒',settleDuration:260,revealRate:70})})}
/* 数字滚到新值 */
function roll(e,to,dp){if(!e)return;const from=parseFloat(e.textContent)||0,f=v=>v.toFixed(dp);if(!A||RM||from===to){e.textContent=f(to);return}const o={v:from};A.animate(o,{v:to,duration:900,ease:'out(3)',onUpdate:()=>{e.textContent=f(o.v)}})}
/* 有人在做的群：进度条上一道光来回扫，在做的人越多扫得越快；收起时标题里在做的方块依次呼吸 */
function motion(k){if(!A||RM)return;const g=G[k],c=el(k);if(!c)return;const busy=g.m.filter(m=>m.st==='do').length,sh=c.querySelector('.vsh')
 if(SH[k]&&(SH[k].t!==sh||!busy)){SH[k].a.revert();delete SH[k]}
 if(sh&&busy&&!SH[k])SH[k]={t:sh,a:A.animate(sh,{translateX:['-120%','300%'],duration:Math.max(1100,2300-busy*300),ease:'inOut(2)',loop:true,loopDelay:600})}
 if(WV[k]){WV[k].revert();delete WV[k]}
 const ds=[...c.querySelectorAll('.vst i.do')];if(ds.length)WV[k]=A.animate(ds,{opacity:[1,.28],scale:[1,.82],duration:720,delay:A.stagger(150),loop:true,alternate:true,ease:'inOut(2)'})}
function rowHTML(m){return `<button class="vmr ${m.st}${OPEN.has(m.id)?' open':''}" data-m="${m.id}">`+
 `<span class="vl">${tile(RI[m.r],RC[m.r])}<b>${m.id}</b><span class="va" title="${m.a}">${m.a}</span><span class="vtm"><i></i><span data-t>${fmt(m)}</span></span></span>`+
 (m.out?`<span class="vo" data-o>${OUT[m.out][m.oi]}</span>`:'')+
 (m.tl.length?`<span class="vtl">${m.tl.map(s=>`<span>${ic('check',11)}${s}</span>`).join('')}</span>`:'')+`</button>`}
const msgHTML=([w,to,tx,at])=>`<b>${w}</b><em>→ ${to}</em><span title="${tx}">${tx}</span><small>${at}</small>`
const footHTML=g=>`<span>工具 <b data-n="tools">${g.tools}</b> 次</span><span><b data-n="tok">${g.tok.toFixed(2)}</b>M Token</span><span>$<b data-n="usd">${g.usd.toFixed(2)}</b></span>`
const dotsHTML=g=>g.m.map(m=>`<i class="${m.st}" data-d="${m.id}"></i>`).join('')
function evHTML(k){const g=G[k],e=g.ev
 if(e&&e.m){const m=g.m.find(x=>x.id===e.m);return `${tile(RI[m.r],RC[m.r])}<b>${m.id}</b><span class="va">${m.a}</span><span class="vtm ${m.st}"><i></i><span data-lt>${fmt(m)}</span></span>`}
 if(e&&e.msg){const [w,to,tx,at]=e.msg;return `<span class="vmi">${ic('chat',12)}</span><b>${w}</b><em>→ ${to}</em><span class="va">${tx}</span><small>${at}</small>`}
 return `<span class="vmi">${ic('clock',12)}</span><span class="va">${g.wait||'没有成员在做'}</span>`}
function cardHTML(k,mode){const g=G[k],act=g.m.filter(live),rest=g.m.filter(m=>!live(m)),fold=mode==='fold'
 const right=k==='core'?`<span class="vpc acc">${act.length} 人在工作</span>`:g.ask?`<span class="vpc ask">${ic('flag',12)}待决定 · ${g.ask}</span>`:g.prog!=null?`<span class="vpc" data-p>${Math.round(g.prog*100)}%</span>`:''
 const head=`${tile(g.ic,g.c,'')}<span class="vnm"><b>${g.name}</b><small>${g.sub}</small></span>`+(fold?`<span class="vst">${dotsHTML(g)}</span>`:'')+right
 const body=(g.wait?`<div class="vwait">${ic('clock',13)}${g.wait}</div>`:'')+
  (act.length?`<div class="${mode==='grid'?'lgrid':'vrows'}">${act.map(rowHTML).join('')}</div>`:'')+
  (rest.length?`<div class="vidle">${rest.map(m=>`<span>${tile(RI[m.r],'#8a9bb5')}${m.id} ${m.st==='pause'?'暂停':'空闲'}</span>`).join('')}</div>`:'')+
  (g.msg?`<div class="vmsg" data-msg>${msgHTML(g.msg)}</div>`:'')+
  `<div class="vft" data-ft>${footHTML(g)}</div>`
 const bar=g.prog!=null?`<div class="vbar"><i data-b style="width:${g.prog*100}%;--gc:${g.c}"><b class="vsh"></b></i></div>`:''
 return fold?`<button class="vhd" data-fold="${k}">${head}<span class="vchev">${ic('chev',15)}</span></button>${bar}<div class="vlive" data-live><div class="vlr">${evHTML(k)}</div></div><div class="vfull" data-full>${body}</div>`
  :`<div class="vhd">${head}</div>${bar}${body}`}
const total=()=>'$'+Object.values(G).reduce((s,g)=>s+g.usd,0).toFixed(2)
/* 收起时那一行：旧的一行向上滑走，新的一行从下面滑进来 */
function swapLive(k){const box=sub(k,'[data-live]');if(!box)return
 const kids=[...box.children],cur=kids.pop();kids.forEach(o=>o.remove())
 const nu=document.createElement('div');nu.className='vlr';nu.innerHTML=evHTML(k);box.appendChild(nu)
 if(cur){if(A&&!RM){A.animate(cur,{translateY:[0,-28],opacity:[1,0],duration:300,ease:'in(2)',onComplete:()=>cur.remove()});setTimeout(()=>cur.remove(),420)}else cur.remove()}
 play(nu,{translateY:[28,0],opacity:[0,1],duration:560,delay:90,ease:'out(4)'});decode(nu.querySelector('.va'))
 play(nu.querySelector('.tile,.vmi'),{scale:[.4,1],duration:700,delay:160,ease:'outBack(2)'})}
/* 回执到达：换掉这一行，底色闪一下，文字从下面滑上来 */
function row(k,id){const m=G[k].m.find(x=>x.id===id),e=sub(k,`[data-m="${id}"]`);if(e){e.outerHTML=rowHTML(m);const n=sub(k,`[data-m="${id}"]`)
  play(n,{backgroundColor:['rgba(43,100,250,.16)','rgba(43,100,250,0)'],duration:1700,ease:'out(3)'});decode(n&&n.querySelector('.va'))}
 const d=sub(k,`[data-d="${id}"]`);if(d&&d.className!==m.st){d.className=m.st;play(d,{scale:[2,1],duration:600,ease:'outBack(3)'})}
 motion(k);H.changed&&H.changed()}
function foot(k){const g=G[k];roll(sub(k,'[data-n="tools"]'),g.tools,0);roll(sub(k,'[data-n="tok"]'),g.tok,2);roll(sub(k,'[data-n="usd"]'),g.usd,2)
 if(g.prog!=null&&!g.ask){const p=sub(k,'[data-p]'),b=sub(k,'[data-b]'),to=Math.round(g.prog*100);if(b)b.style.width=g.prog*100+'%'
  if(p){const from=parseInt(p.textContent)||to,o={v:from};A&&from!==to?A.animate(o,{v:to,duration:900,ease:'out(3)',onUpdate:()=>{p.textContent=Math.round(o.v)+'%'}}):p.textContent=to+'%'}}
 H.money&&H.money()}
function done(k,id,step,a,out,st){const g=G[k],m=g.m.find(x=>x.id===id);const i=m.tl.indexOf(step);if(i>=0)m.tl.splice(i,1);m.tl.unshift(step);m.tl.length=Math.min(m.tl.length,8);m.a=a;m.t=0;m.st=st||'do';m.out=out||null;m.oi=0
 g.tools+=1+Math.floor(Math.random()*3);g.tok+=.01+Math.random()*.02;g.usd+=.01+Math.random()*.03;if(g.prog!=null&&!g.ask&&g.prog<.97)g.prog+=.01
 g.ev={m:id};row(k,id);foot(k);swapLive(k)}
function state(k,id,st,a){const m=G[k].m.find(x=>x.id===id);m.st=st;m.a=a;m.t=0;G[k].ev={m:id};row(k,id);swapLive(k)}
function setMsg(k,msg,news){const g=G[k];g.msg=msg;const e=sub(k,'[data-msg]');if(e){e.innerHTML=msgHTML(msg);play(e,{backgroundColor:['#dce7ff','#f2f5fa'],duration:1700,ease:'out(3)'})}
 if(news){g.ev={msg};swapLive(k)}}
const inner=(k,w,to,tx)=>setMsg(k,[w,to,tx,hm()],true)
function send(from,to,w,tx){setMsg(from,[w,G[to].name,tx,hm()],false);const fin=()=>{setMsg(to,[w,G[to].name,tx,hm()],true)};H.flow?H.flow(from,to,G[from].c,fin):setTimeout(fin,700)}
function beats(){const u=U();return [
 ()=>{send('core','g1','co-1','第 9 条一起核对，按原条件复跑');done('core','co-1','发出委派给记录复核群：第 9 条一起核对','在等记录复核群接手',null,'wait')},
 ()=>done('g1','en-2','修改 export/restore.py · +18 −4','正在运行 pytest tests/test_restore.py','pytest'),
 ()=>{inner('g1','en-2','ch-4','补丁好了，请检查');setTimeout(()=>state('g1','ch-4','do','正在检查 en-2 的补丁'),1100)},
 ()=>done('g4','en-5','cargo test · 14 项通过','正在打包 候选 0.4.3-r2'),
 ()=>{send('g4','g5','en-5','候选 0.4.3-r2 好了，请独立复跑');setTimeout(()=>done('g5','ve-4','复跑 样本 3/10 · 通过','正在复跑 样本 4/10','replay'),1600)},
 ()=>{send('sv','core','co-9','新信号 3 条，2 条与 P-31 同类');done('sv','co-9','聚类 3 条新信号 · 2 条并入 P-31','正在去重 今日第 47 条信号')},
 ()=>{done('g2','re-2','比对完成 · 0.2 版缺第 9、14、15 条','正在整理 两个版本的对照表');send('g2','g1','re-2','0.2 版对照：缺第 9、14、15 条')},
 ()=>{done('core','ve-1','复核 候选 0.4.3 的复跑证据 · 吻合','正在复核 记录复核群第 2 轮回执');setTimeout(()=>done('core','ch-1','检查 co-1 的委派 · 通过','正在检查 re-1 的结论'),1100)},
 ()=>done('g1','ve-2','原条件复跑第 2 轮 · 第 9、14、15 条缺失','正在比对 两轮复跑的差异'),
 ()=>{send('g1','core','ve-2','第 2 轮复跑完成：第 9、14、15 条缺失');setTimeout(()=>done('core','co-1','接手回执：记录复核群第 2 轮','正在给'+u+'写进展'),1600)},
 ()=>done('g4','ch-5','检查 补丁范围 · 通过','正在检查 测试是否覆盖恢复路径'),
 ()=>done('core','re-1','找到提交 7c1e9a2 · 恢复时重复写入','正在读取 7c1e9a2 的差异'),
 ()=>{inner('g1','ch-4','en-2','补丁覆盖了第 9 条，可以合入');setTimeout(()=>done('g1','ch-4','检查 en-2 的补丁 · 通过','在等 ve-2 的复跑结果',null,'wait'),1100)}]}
function start(){const B=beats();let i=0
 setTimeout(()=>{B[i++%B.length]();setInterval(()=>B[i++%B.length](),2400)},900)
 setInterval(()=>{NOW++;for(const k in G){const g=G[k];for(const m of g.m)if(live(m)){m.t++;const e=sub(k,`[data-m="${m.id}"] [data-t]`);if(e)e.textContent=fmt(m)
   if(g.ev&&g.ev.m===m.id){const l=sub(k,'.vlr:last-child [data-lt]');if(l)l.textContent=fmt(m)}}}H.tick&&H.tick()},1000)
 setInterval(()=>{for(const k in G)for(const m of G[k].m)if(m.out){m.oi=(m.oi+1)%OUT[m.out].length;const e=sub(k,`[data-m="${m.id}"] [data-o]`);if(e){e.textContent=OUT[m.out][m.oi];play(e,{opacity:[.25,1],translateY:[3,0],duration:420,ease:'out(3)'})}}},850)}
function toggleRow(b){const id=b.dataset.m;OPEN.has(id)?OPEN.delete(id):OPEN.add(id);b.classList.toggle('open');H.changed&&H.changed()}
/* 手机上点群卡展开：高度展开，里面的行依次出现；再点收起 */
function toggleCard(k){const c=el(k),full=c&&c.querySelector('[data-full]');if(!full)return
 if(!c.classList.contains('open')){OPENC.add(k);c.classList.add('open');if(!A)return
  play(c,{scale:[.975,1],ease:A.spring?A.spring({bounce:.4,duration:620}):'out(3)'})
  const h=full.scrollHeight;A.animate(full,{height:[0,h],ease:A.spring?A.spring({bounce:.22,duration:520}):'out(3)',onComplete:()=>{full.style.height=''}})
  A.animate(full.querySelectorAll('.vwait,.vmr,.vidle,.vmsg,.vft'),{translateY:[12,0],opacity:[0,1],delay:A.stagger(45,{start:60}),duration:460,ease:'out(3)'})}
 else{OPENC.delete(k);if(!A){c.classList.remove('open');return}
  A.animate(full,{height:[full.scrollHeight,0],opacity:[1,0],duration:320,ease:'in(2)',onComplete:()=>{c.classList.remove('open');full.style.height='';full.style.opacity=''}})}}
const isOpen=k=>OPENC.has(k)
/* 页面渲染完卡片后调用：启动扫光和呼吸；进入时卡片依次浮上来 */
const animateCards=()=>{for(const k in G)motion(k)}
const enter=els=>play(els,{translateY:[16,0],opacity:[0,1],delay:A?A.stagger(55):0,duration:560,ease:'out(3)',onComplete:()=>els.forEach(e=>{e.style.removeProperty('transform');e.style.removeProperty('opacity')})})
return {init(h){H=h||{};build();return G},cardHTML,total,hms,start,toggleRow,toggleCard,isOpen,animateCards,enter,GL,tile,RI,OUT}
})()
