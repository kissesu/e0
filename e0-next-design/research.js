/* e0 高保真设计稿 · 研究区窗口
   只查询已经公布的结果，可以定位到工作区或观测区。实验从单独的命令行入口运行，窗口不能启动试验。 */
'use strict'
let RV=null,REMPTY=false
const rStudy=id=>STUDIES.find(s=>s.id===id)
function bootRes(o={}){
 REMPTY=Q.has('empty')||!!o.empty
 shell({win:'res',wn:'研究区',tr:`<button class="pill" data-win="mon" data-target="cap">${ic('net')}<span>观测区</span><span class="ext">${ic('ext',13)}</span></button><button class="pill" data-win="work" data-target="core">${ic('chat')}<span>工作区</span><span class="ext">${ic('ext',13)}</span></button>`,
  extra:`<main id="rmain"><div class="rw" id="rw"></div></main>`})
 Object.assign(WIN,{nameOf:id=>id?rStudy(id)?.name:'全部研究',back:()=>{if(RV){rGo(null);return true}return false},onResize:rLinks})
 keysInit()
 const h=decodeURIComponent(location.hash.slice(1));rGo(!REMPTY&&rStudy(h)?h:null)
}
ACT.rgo=(b,v)=>rGo(v||null)
function rGo(id){RV=id;const c=$('#crumb')
 c.innerHTML=id?`<button class="bk" data-rgo="">${ic('left',14)}全部研究</button><span class="cur">${rStudy(id).name}</span>`:`<span class="cur">全部研究</span><span class="cnt">${REMPTY?0:STUDIES.length}</span>`
 $('#rw').innerHTML=id?rDetail(rStudy(id)):REMPTY?rEmpty():rList()
 $('#rmain').scrollTop=0;restart($('#rw'),'swapIn');requestAnimationFrame(rLinks)}
const CLI=`APP="$HOME/Applications/e0 Next.app/Contents"
DATA="$HOME/Library/Application Support/e0-next"
ELECTRON_RUN_AS_NODE=1 "$APP/MacOS/e0 Next" --no-warnings \\
  "$APP/Resources/runtime/research/run.mjs" \\
  --data "$DATA" --plan "$PLAN" --work "$WORK"`
const cliPanel=()=>`<div class="rpanel"><h2>${tile('flask','#5f6f88',0,'sm')}怎样开始一项研究</h2><p>实验设计者在业务对话以外准备本地 JSON 清单，把清单的绝对路径放在 PLAN，把尚不存在的独立实验目录放在 WORK。这个入口使用已登录的 Codex，会消耗订阅额度；研究区只显示公布后的结果。</p><pre class="cli">${esc(CLI)}</pre><div class="ldef"><span><b>--resume</b> 意外中断后接续，不重复发出结果未知的操作</span><span><b>--profiles</b> 按 A、B、C 指定各组的登录目录，只核对身份摘要</span><span><b>--programs</b> 来源版本到已验证应用包的映射</span></div></div>`
function kpiHTML(s){const k=s.kpi,u=k.unk
 return `<div class="kpis r4"><div class="kpi"><small>真实独立完成</small><b>${k.ind[0]} / ${k.ind[1]}</b><span>另列共同完成 ${k.co} · 人工接管 ${k.take}</span></div>
 <div class="kpi"><small>误报完成</small><b>${k.false}</b><span>${k.false?'曾宣告完成后被证据推翻；后来修好仍计入':'没有被推翻的完成声明'}</span></div>
 <div class="kpi"><small>同类错误复发</small>${k.rec==null?'<b class="unk">不可评估</b><span>没有可检验同类问题的后续任务</span>':`<b>${k.rec}</b><span>复发数 / 可比任务</span>`}</div>
 <div class="kpi"><small>未决与资源</small><b>${u.none+u.undone+u.evid+u.incomp}</b><span>未尝试 ${u.none} · 未完成 ${u.undone} · 证据不足 ${u.evid} · 条件不可比 ${u.incomp}<br>${k.time} · 人工介入 ${k.human} · 缺报 ${k.miss}</span></div></div>`}
function rList(){return `<div class="rhd"><div><h1>研究</h1><p>只显示已经公布的结果 · 实验在业务对话以外运行，不影响日常工作</p></div></div>
 <div class="rgrid">${STUDIES.map(s=>`<button class="rcard" data-rgo="${s.id}"><h3>${tile('flask',s.state==='已公布'?'#2b64fa':'#c97a12',0,'sm')}${s.name}${chip(s.state,s.state==='已公布'?'ok':'acc')}</h3><p>设计者 ${fmt(s.designer)} · ${s.when} · ${s.rounds} 轮 · ${s.qs} 题 · ${s.assign} 份分配</p>
  <div class="kpis"><div class="kpi"><small>真实独立完成</small><b>${s.kpi.ind[0]} / ${s.kpi.ind[1]}</b></div><div class="kpi"><small>误报完成</small><b>${s.kpi.false}</b></div><div class="kpi"><small>同类错误复发</small>${s.kpi.rec==null?'<b class="unk">不可评估</b>':`<b>${s.kpi.rec}</b>`}</div></div>
  ${s.cond?`<div class="cond ok" style="margin:10px 0 0">${ic('check',15)}<span>条件可比</span></div>`:`<div class="cond" style="margin:10px 0 0">${ic('warn',15)}<span><b>条件不可比</b> · 只能作为预试</span></div>`}</button>`).join('')}</div>
 <div style="height:14px"></div>${cliPanel()}`}
function rEmpty(){return `<div class="rhd"><div><h1>研究</h1><p>还没有公布的研究</p></div></div>
 <div class="rpanel" style="text-align:center;padding:36px 20px"><div style="display:inline-grid;place-items:center">${tile('flask','#5f6f88',0,'xl')}</div><h2 style="justify-content:center;margin-top:12px">公布后的三版对照、跨轮评价和领域迁移会出现在这里</h2><p>研究窗口只读，不能启动试验，也看不到未公开的任务。</p></div>${cliPanel()}`}
const VV={pass:['通过','check','pass'],fail:['未通过','x','fail'],na:['不参与','dot','na']}
function vCell(x,lab){if(!x)return `<div class="vv na"><small>${lab}</small><b>${ic('dot',12)}不参与</b><small>这道题不做能力归因</small></div>`;const [t,i,c]=VV[x[0]];return `<div class="vv ${c}"><small>${lab}</small><b>${ic(i,14)}${t}</b><small>${x[1]}</small></div>`}
function rDetail(s){const live=s.state!=='已公布'
 return `<div class="rhd"><div><h1>${s.name}</h1><p>${s.state} · ${s.when} · 设计者 ${fmt(s.designer)} · ${s.rounds} 轮 · ${s.qs} 道未见题 · ${s.assign} 份独立分配 · ${s.turns} 个回合的回执</p></div><span class="sp"></span><div class="tags">${s.held.map(d=>chip('留出领域 · '+d,'vio')).join('')}</div></div>
 ${s.cond?`<div class="cond ok">${ic('check',16)}<span><b>条件可比</b> · 各组的数据目录、套接字、群工作环境、客户端目录、会话和登录身份已逐组核对，版本来源与实际装载一致。</span></div>`
  :`<div class="cond">${ic('warn',16)}<span><b>条件不可比</b> · 三组共用同一登录身份，运行程序与来源构建不同。这组结果只能作为预试，不能据此判定自主改进或跨领域迁移。</span></div>`}
 ${kpiHTML(s)}<div style="height:14px"></div>
 ${s.vs?`<div class="rpanel"><h2>${tile('layers','#2b64fa',0,'sm')}三版对照</h2><p>同题、可比输入、独立环境。改进前给出基线，改进后检验整体；只在实验副本里暂时移除新增能力，核对效果能否归因于它。</p>
  <div class="vh"><span>题目</span><span></span><span>A · 改进前</span><span>B · 改进后</span><span>C · 移除新增能力</span><span></span><span>结论</span></div>
  <div class="vsq"><svg class="sv" aria-hidden="true"></svg>${s.vs.map(v=>`<div class="vrow"><div class="vq"><small>${v.q} · ${v.dom}</small><b>${v.title}</b></div><span></span>${vCell(v.A,'A')}${vCell(v.B,'B')}${vCell(v.C,'C')}<span></span><div class="vc"><small>结论</small><b>${v.cn}</b></div></div>`).join('')}</div>
  <div class="ldef"><span>只有被检能力的成功调用、正常结束的试次和独立判据证实的成绩差异，才能支持能力归因</span></div></div>`:''}
 ${s.rnd?`<div class="rpanel"><h2>${tile('loop','#0f9f9a',0,'sm')}跨轮评价</h2><p>持续组保留改进，固定组每轮从初始版本重建，在可比资源下处理新任务。已分配但未能运行的题目仍留在当轮。</p>
  <table class="rtb"><thead><tr><th>轮次</th><th>持续组完成</th><th>固定组完成</th><th>共同完成</th><th>人工介入</th><th>资源</th></tr></thead><tbody>${s.rnd.map(r=>`<tr><td>第 ${r.r} 轮</td><td>${r.cont}</td><td>${r.fix}</td><td>${r.co}</td><td>${r.human}</td><td>${r.res}</td></tr>`).join('')}</tbody></table></div>`:''}
 ${s.dom?`<div class="rpanel"><h2>${tile('globe','#6a4ce2',0,'sm')}领域迁移</h2><p>至少保留一个未参与最初设计的领域。只测过软件开发时，结论限定在软件开发。</p>${s.dom.map(([d,st,r])=>`<div class="row">${grow(d,st)}${/未知/.test(r)?'<span class="chip unk">未知</span>':`<span class="pct">${r}</span>`}</div>`).join('')}</div>`:''}
 ${s.anon?`<div class="rpanel"><h2>${tile('lock','#5f6f88',0,'sm')}留出领域 · 匿名编号</h2><p>留出领域的任务和未全部受理的题目只公布匿名编号、结果与资源指标；原题、附件名、判据和含原文的回执留在实验区。</p><div class="anon">${s.anon.map((a,i)=>`<div><b>${a}</b>${s.held[0]} · 通过 · ${18+i*3} 分 · ${5+i} 个回合</div>`).join('')}<div style="background:#f7f9fc"><b>还有 ${s.qs-2} 题</b>尚未公布</div></div></div>`:''}
 <div class="rpanel"><h2>${tile('route','#5f84c4',0,'sm')}定位</h2><p>研究窗口只读；需要查看来龙去脉时，到观测区或工作区。</p><div class="rloc"><button class="btn" data-win="mon" data-target="cap">在观测区查看核对能力 ↗</button><button class="btn" data-win="mon" data-target="t117">在观测区查看 T-117 ↗</button><button class="btn" data-win="work" data-target="p1">在工作区定位目标 ↗</button></div></div>
 <div class="ldef"><span><b>真实独立完成</b> 经独立评价确认、由团队独立完成的原始任务数 ÷ 分配的全部原始任务数</span><span><b>误报完成</b> 曾被宣告完成但被证据推翻，保留每次误报</span><span><b>同类错误复发</b> 沿用事先约定的分类；没有可比任务时不可评估</span><span><b>未决与资源</b> 一次任务的多次重试合并计入该任务</span></div>${live?'':''}`}
function rLinks(){$$('.vsq').forEach(v=>{const sv=v.querySelector('.sv');let h='';v.querySelectorAll('.vrow').forEach(r=>{const q=r.querySelector('.vq'),cells=r.querySelectorAll('.vv'),c=r.querySelector('.vc')
 const ln=(a,b)=>{const x1=a.offsetLeft+a.offsetWidth,y1=r.offsetTop+a.offsetTop+a.offsetHeight/2,x2=b.offsetLeft,y2=r.offsetTop+b.offsetTop+b.offsetHeight/2,m=(x1+x2)/2;h+=`<path d="M${x1} ${y1}C${m} ${y1} ${m} ${y2} ${x2} ${y2}"/><rect x="${x1-3}" y="${y1-3}" width="6" height="6" rx="1.5"/><rect x="${x2-3}" y="${y2-3}" width="6" height="6" rx="1.5"/>`}
 ln(q,cells[0]);ln(cells[2],c)});sv.innerHTML=h})}
