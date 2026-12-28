/* e0 高保真设计稿 · 共用引擎
   画布（卡片 + 贝塞尔曲线）、对象卡片与返回栈、浮层、搜索、用量、指纹确认的系统提示。
   三个窗口（工作区、观测区、研究区）共用这一套；每个窗口在 WIN 上提供自己的卡片和关系。 */
'use strict'
const Q=new URLSearchParams(location.search)
const SHOT=Q.get('shot'),NOTES=Q.has('notes')
const STILL=!!SHOT&&!NOTES
const $=(s,r=document)=>r.querySelector(s),$$=(s,r=document)=>[...r.querySelectorAll(s)]
const NS='http://www.w3.org/2000/svg'
const mk=(t,a={},p)=>{const e=document.createElementNS(NS,t);for(const k in a)e.setAttribute(k,a[k]);if(p)p.append(e);return e}
const el=(t,cls,html)=>{const e=document.createElement(t);if(cls)e.className=cls;if(html!=null)e.innerHTML=html;return e}
const motion=!STILL&&!matchMedia('(prefers-reduced-motion: reduce)').matches
const pad=n=>String(n).padStart(2,'0')
/* 设计稿使用固定的“此刻”，截图稳定；交互时从这里往后走 */
const T0=new Date(2026,11,27,15,40,0).getTime(),START=performance.now()
const nowT=()=>T0+(STILL?0:performance.now()-START)
const at=m=>T0+m*60000,nowM=()=>(nowT()-T0)/60000
const clock=d=>pad(d.getHours())+':'+pad(d.getMinutes())
function hm(t){const d=new Date(t),n=new Date(T0),dd=Math.round((new Date(n.getFullYear(),n.getMonth(),n.getDate())-new Date(d.getFullYear(),d.getMonth(),d.getDate()))/864e5)
 return dd<=0?clock(d):dd===1?'昨天 '+clock(d):(d.getMonth()+1)+' 月 '+d.getDate()+' 日'}
const esc=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]))
const sv=(p,w=16)=>`<svg width="${w}" height="${w}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${p}</svg>`
const P={
 spark:'<path d="M12 3.5 13.9 9 19.5 11 13.9 13 12 18.5 10.1 13 4.5 11 10.1 9z"/><path d="M18.5 3.5v3M17 5h3"/>',
 user:'<path d="M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8Z"/><path d="M5 20.5c1.1-3.6 3.8-5.4 7-5.4s5.9 1.8 7 5.4"/>',
 shield:'<path d="M12 3.2 19 6v5.6c0 4.2-2.9 7.5-7 9.2-4.1-1.7-7-5-7-9.2V6z"/><path d="m8.8 12 2.3 2.3 4.2-4.5"/>',
 loop:'<path d="M19.5 10.5A7.5 7.5 0 0 0 6.2 6.8L4.5 8.5"/><path d="M4.5 4.5v4h4"/><path d="M4.5 13.5a7.5 7.5 0 0 0 13.3 3.7l1.7-1.7"/><path d="M19.5 19.5v-4h-4"/>',
 box:'<path d="m12 3 8 4.5v9L12 21l-8-4.5v-9z"/><path d="m4 7.5 8 4.5 8-4.5M12 12v9"/>',
 route:'<path d="M6 4.5v4a3 3 0 0 0 3 3h6a3 3 0 0 1 3 3v5"/><path d="M15.5 17 18 19.5 20.5 17"/><path d="M4 6.5 6 4.5l2 2"/>',
 search:'<path d="M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z"/><path d="m20 20-3.6-3.6"/>',
 code:'<path d="m8 8-4 4 4 4M16 8l4 4-4 4M13.5 5l-3 14"/>',
 verify:'<rect x="4" y="4" width="16" height="16" rx="4.5"/><path d="m8.5 12.2 2.4 2.4 4.6-5"/>',
 scan:'<path d="M4 8.5V6a2 2 0 0 1 2-2h2.5M15.5 4H18a2 2 0 0 1 2 2v2.5M20 15.5V18a2 2 0 0 1-2 2h-2.5M8.5 20H6a2 2 0 0 1-2-2v-2.5"/><path d="M8 12h8"/>',
 frame:'<rect x="3.5" y="5" width="17" height="14" rx="3.5"/><path d="M3.5 9.5h17"/>',
 link:'<path d="M7 8h11.5l-3-3M17 16H5.5l3 3"/>',
 hex:'<path d="m12 3 8 4.5v9L12 21l-8-4.5v-9z"/><path d="m12 9 3 1.7v3.6L12 16l-3-1.7v-3.6z"/>',
 flag:'<path d="M6 21V4M6 4h11l-2.2 4L17 12H6"/>',
 pulse:'<path d="M3 12h4l3-7 4 14 3-7h4"/>',
 doc:'<path d="M7 3.5h7l4 4v13H7z"/><path d="M14 3.5v4h4M10 13h5M10 16.5h5"/>',
 clock:'<path d="M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17Z"/><path d="M12 7.5V12l3 2"/>',
 eye:'<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12Z"/><path d="M12 14.8a2.8 2.8 0 1 0 0-5.6 2.8 2.8 0 0 0 0 5.6Z"/>',
 chart:'<path d="M5 20V11M12 20V5M19 20v-6"/>',
 flask:'<path d="M9 3.5h6M10 3.5v6L4.5 19a1.5 1.5 0 0 0 1.3 2h12.4a1.5 1.5 0 0 0 1.3-2L14 9.5v-6"/>',
 pause:'<path d="M9 5v14M15 5v14"/>',
 play:'<path d="M7 4.5v15l12-7.5z"/>',
 stop:'<rect x="5.5" y="5.5" width="13" height="13" rx="3"/>',
 check:'<path d="m5 12.5 4.2 4.2L19 7"/>',
 x:'<path d="M6 6l12 12M18 6 6 18"/>',
 up:'<path d="m6 15 6-6 6 6"/>',down:'<path d="m6 9 6 6 6-6"/>',left:'<path d="m14.5 6-6 6 6 6"/>',right:'<path d="m9.5 6 6 6-6 6"/>',
 chat:'<path d="M4.5 5.5h15v10h-9.5l-5.5 4z"/>',
 target:'<path d="M12 20a8 8 0 1 0 0-16 8 8 0 0 0 0 16Z"/><path d="M12 15.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7Z"/>',
 image:'<rect x="3.5" y="4.5" width="17" height="15" rx="3.5"/><path d="m4 17 5-5 4 4 3-3 4 4"/><path d="M15.5 9.5h.01"/>',
 gauge:'<path d="M4 17a8 8 0 1 1 16 0"/><path d="m12 17 4-5"/>',
 clip:'<path d="m20 11.5-7.8 7.8a5 5 0 0 1-7.1-7.1l8.5-8.5a3.4 3.4 0 0 1 4.8 4.8l-8.5 8.5a1.7 1.7 0 0 1-2.4-2.4l7.8-7.8"/>',
 file:'<path d="M7 3.5h7l4 4v13H7z"/><path d="M14 3.5v4h4"/>',
 film:'<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="m10.5 9.5 4 2.5-4 2.5z"/>',
 mic:'<rect x="9" y="3.5" width="6" height="11" rx="3"/><path d="M6 11.5a6 6 0 0 0 12 0M12 17.5v3"/>',
 finger:'<path d="M12 11.2v3.3c0 2 .5 3.9 1.5 5.5"/><path d="M9 11.5a3 3 0 0 1 6 0v2c0 2.6.6 4.6 1.6 6.2"/><path d="M6.2 10.3a6 6 0 0 1 11.6 1.4v1.9c0 1.6.2 3.1.7 4.5"/><path d="M4.3 7.3A8.7 8.7 0 0 1 19.7 7.6"/><path d="M9.1 16.6c.3 1.6.9 3 1.8 4.3"/><path d="M6.1 13.6c0 2.2.4 4.1 1.3 5.7"/>',
 key:'<path d="M14.5 14a5 5 0 1 0-4.6-3.1L3.5 17.3v3.2h3.2l1.1-1.1v-1.9h1.9l1.6-1.6A5 5 0 0 0 14.5 14Z"/><path d="M16 8.2h.01"/>',
 lock:'<rect x="5" y="10.5" width="14" height="10" rx="3"/><path d="M8.5 10.5V7.5a3.5 3.5 0 0 1 7 0v3"/>',
 folder:'<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>',
 globe:'<path d="M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17Z"/><path d="M3.5 12h17M12 3.5c2.3 2.4 3.5 5.2 3.5 8.5s-1.2 6.1-3.5 8.5c-2.3-2.4-3.5-5.2-3.5-8.5s1.2-6.1 3.5-8.5Z"/>',
 power:'<path d="M12 3.5v8"/><path d="M7.2 6.3a7.5 7.5 0 1 0 9.6 0"/>',
 upload:'<path d="M12 15.5V4.5M7.5 9 12 4.5 16.5 9"/><path d="M4.5 15v3a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-3"/>',
 download:'<path d="M12 4.5v11M7.5 11 12 15.5 16.5 11"/><path d="M4.5 15v3a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-3"/>',
 copy:'<rect x="8.5" y="8.5" width="11" height="11" rx="2.5"/><path d="M15.5 8.5V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v7.5a2 2 0 0 0 2 2h2.5"/>',
 pen:'<path d="m14.5 5.5 4 4L8 20H4v-4z"/><path d="m12.5 7.5 4 4"/>',
 board:'<rect x="3.5" y="4.5" width="17" height="15" rx="3"/><path d="M9.5 4.5v15M15 4.5v15"/>',
 branch:'<path d="M6.5 4v10.5M6.5 14.5a3 3 0 1 0 0 .01M17.5 9.5a3 3 0 1 0 0-.01M17.5 9.5c0 3.5-3 5-8 5"/>',
 trash:'<path d="M4.5 7h15M9.5 7V4.5h5V7M6.5 7l1 13h9l1-13"/>',
 refresh:'<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4.5v4h-4"/>',
 inbox:'<path d="M3.5 13.5 6 5.5h12l2.5 8v5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/><path d="M3.5 13.5h5l1 2h5l1-2h5"/>',
 ext:'<path d="M14 4.5h5.5V10M19.5 4.5 11 13"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/>',
 plus:'<path d="M12 5v14M5 12h14"/>',
 warn:'<path d="M12 4 21 19.5H3z"/><path d="M12 10v4M12 16.8h.01"/>',
 layers:'<path d="m12 4 8.5 4.5L12 13 3.5 8.5z"/><path d="m3.5 12.5 8.5 4.5 8.5-4.5M3.5 16.5 12 21l8.5-4.5"/>',
 cpu:'<rect x="6" y="6" width="12" height="12" rx="2.5"/><path d="M9.5 9.5h5v5h-5zM9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3"/>',
 swap:'<path d="M4.5 8.5h13l-3.5-3.5M19.5 15.5h-13l3.5 3.5"/>',
 merge:'<path d="M7 4v4a4 4 0 0 0 4 4h2a4 4 0 0 1 4 4v4"/><path d="M17 4v4a4 4 0 0 1-2 3.4"/><path d="m4.5 6.5 2.5-2.5 2.5 2.5"/>',
 broom:'<path d="M14.5 3.5 10 12"/><path d="M6.5 12h7l2.5 8.5H4.5z"/><path d="M8.5 16.5v4M12 16.5v4"/>',
 signal:'<path d="M4 20v-3M9 20v-7M14 20V9M19 20V4"/>',
 win:'<rect x="3.5" y="4.5" width="17" height="15" rx="3"/><path d="M3.5 9h17M7 6.8h.01M9.5 6.8h.01"/>',
 net:'<rect x="9" y="3.5" width="6" height="5" rx="1.6"/><rect x="3.5" y="15.5" width="6" height="5" rx="1.6"/><rect x="14.5" y="15.5" width="6" height="5" rx="1.6"/><path d="M12 8.5v3.5M6.5 15.5c0-2.2 1.3-3.5 3.5-3.5h4c2.2 0 3.5 1.3 3.5 3.5"/>',
 note:'<path d="M5 4.5h14v10.5l-5 4.5H5z"/><path d="M14 19.5V15h5M8.5 9h7M8.5 12h4"/>',
 quote:'<path d="M5 18.5h14M5 13.5h9M5 8.5h14M5 4.5v0"/>',
 bolt:'<path d="M13 3.5 5.5 13.5H12l-1 7 7.5-10H12z"/>',
 dot:'<rect x="9" y="9" width="6" height="6" rx="1.2"/>'
}
const ic=(n,w)=>sv(P[n]||P.dot,w)
const LOGO=(w=26)=>`<svg width="${w}" height="${w}" viewBox="0 0 42 42" aria-hidden="true"><defs><linearGradient id="lg0" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#7aa5ff"/><stop offset="1" stop-color="#2b64fa"/></linearGradient></defs><path fill="url(#lg0)" d="M20 2Q21 1 23 2L39 11Q41 12 41 14V19L23 9Q21 8 20 9L8 16V28L2 25V14Q2 12 4 11Z"/><path fill="#174cd6" d="M12 18 21 13 40 23 40 29 22 40Q21 41 19 40L2 30 2 26 21 35 34 27 21 20 16 23 26 28 21 31 12 26Z"/></svg>`

/* ---------- 称呼与头像：所有界面都用这里的称呼，不出现第二人称 ---------- */
const GR=['linear-gradient(145deg,#6b9bff,#2b54d8)','linear-gradient(145deg,#3fd0bd,#0f8f88)','linear-gradient(145deg,#b39dff,#6a4ce2)','linear-gradient(145deg,#ffbd6b,#e0761f)','linear-gradient(145deg,#ff9cbf,#e24d8b)','linear-gradient(145deg,#5a6884,#1d2840)']
const DEMO_PROFILE={name:'阿青',av:{t:'g',i:1}}
let PROFILE=null,IDLE=false
if(SHOT)PROFILE=Q.has('first')?null:DEMO_PROFILE
else{try{PROFILE=JSON.parse(localStorage.getItem('e0.profile'))}catch(e){}}
const U=()=>esc(PROFILE?.name||'')
const isCJK=c=>/[\u3400-\u9fff\uf900-\ufaff]/.test(c||''),isLat=c=>/[A-Za-z0-9]/.test(c||'')
function fmt(s,raw){const n=PROFILE?.name||'',a=[...n];return String(s).replace(/\{U\}/g,(m,o,str)=>(isLat(a[0])&&isCJK(str[o-1])?' ':'')+(raw?n:esc(n))+(isLat(a[a.length-1])&&isCJK(str[o+3])?' ':''))}
function initial(n){const c=[...(n||'').trim()][0]||'';return /[a-z]/i.test(c)?c.toUpperCase():c}
function avHTML(p,cls=''){const a=p?.av||{t:'g',i:0};if(a.t==='img')return `<span class="av ${cls}" style="background-image:url('${a.src}')"></span>`
 const ch=initial(p?.name);return `<span class="av ${cls}" style="--g:${GR[a.i]||GR[0]}">${ch?esc(ch):ic('user',cls==='lg'?20:14)}</span>`}
function saveProfile(p){PROFILE=p;if(!SHOT){try{localStorage.setItem('e0.profile',JSON.stringify(p))}catch(e){}}}

/* ---------- 小部件 ---------- */
const tile=(n,c,solid,cls='')=>`<span class="tile ${solid?'solid ':''}${cls}" style="--c:${c}">${ic(n,cls==='lg'?19:cls==='xl'?24:cls==='sm'?13:cls==='xs'?11:16)}</span>`
const chip=(t,c='')=>`<span class="chip ${c}">${t}</span>`
const grow=(b,s,wr)=>`<span class="grow${wr?' wr':''}"><b>${b}</b>${s!=null?`<small>${s}</small>`:''}</span>`
const head=(t,c,solid,h,p)=>`<div class="ch">${tile(t,c,solid,'lg')}<div><h2>${h}</h2><p>${p}</p></div></div>`
const sec=(title,body,o={})=>`<div class="sec"${o.id?` id="s-${o.id}"`:''}><h3>${title}${o.n!=null?`<small>${o.n}</small>`:''}${o.r||''}</h3>${body}</div>`
const yes=(ok,t,extra='')=>`<div class="row">${ok===true?`<span class="yes">${ic('check',15)}</span>`:ok===false?`<span class="no">${ic('x',13)}</span>`:`<span class="unkn">${ic('dot',12)}</span>`}<span class="grow">${t}</span>${extra}</div>`
const kdB=(t,c)=>`<span class="kd" style="--c:${c}">${t}</span>`
const tog=(on,attrs='',lock)=>`<button class="tog${on?' on':''}${lock?' lock':''}" role="switch" aria-checked="${on}" ${attrs}></button>`

/* ---------- 悬停与提示 ---------- */
function hover(e,t,s){hoverHTML(e,'<b>'+t+'</b>'+(s?'<small>'+s+'</small>':''))}
function hoverHTML(e,h){const hov=$('#hov');if(!hov)return;const r=e.getBoundingClientRect();hov.classList.remove('side','flip');hov.innerHTML=h;hov.style.left=(r.left+r.width/2)+'px';hov.style.top=r.top+'px';hov.classList.add('show')}
function hoverAt(x,y,t,s){const hov=$('#hov');hov.classList.remove('side','flip');hov.innerHTML='<b>'+t+'</b>'+(s?'<small>'+s+'</small>':'');hov.style.left=x+'px';hov.style.top=y+'px';hov.classList.add('show')}
function unhover(){$('#hov')?.classList.remove('show')}
function hoverOn(e,t,s){e.addEventListener('mouseenter',()=>hover(e,t(),s?s():''));e.addEventListener('mouseleave',unhover)}
let toastT
function toast(t){const x=$('#toast');x.textContent=fmt(t);x.classList.add('show');clearTimeout(toastT);toastT=setTimeout(()=>x.classList.remove('show'),STILL?1e9:2400)}
function restart(x,c){if(!x)return;x.classList.remove(c);void x.offsetWidth;x.classList.add(c)}

/* ---------- 窗口外壳 ---------- */
const WIN={}
function shell(o){
 document.body.className=o.win+(STILL?' still':'')
 document.title='e0 · '+o.wn
 document.body.innerHTML=`<div id="frame" class="glass"></div>
 <header id="brand">${LOGO(26)}<b>e0</b>${o.wn?`<span class="wn">${o.wn}</span>`:''}<nav id="crumb" aria-label="当前范围"></nav></header>
 ${o.cmd?`<button id="cmd" class="pill" data-pal aria-label="搜索或前往">${ic('search')}<span>${o.cmd}</span><kbd>⌘K</kbd></button>`:''}
 <div id="tr">${o.tr||''}</div>
 <div id="state" role="status"></div>
 ${o.stage?`<main id="stage"><div id="world"><div id="frames"></div><svg id="edges"><defs id="defs"></defs><g id="eL"></g><g id="cL"></g><g id="pL"></g></svg><div id="nodes"></div><svg id="ports"></svg></div><canvas id="far"></canvas><div id="farl"></div></main>`:''}
 ${o.card?'<aside id="card" aria-live="polite"><div class="in"></div></aside>':''}
 ${o.extra||''}
 <div id="hov"></div><div id="scrim"></div>
 <div id="palette" class="pop" role="dialog" aria-label="搜索或前往"><div class="q">${ic('search')}<input id="pq" placeholder="${o.pq||'搜索对象、变更或消息，或直接前往…'}" autocomplete="off"><kbd>esc</kbd></div><div id="pl"></div></div>
 <div id="usage" class="pop" role="dialog" aria-label="用量与花费"></div>
 <div id="menu" class="pop" role="menu"></div>
 <div id="confirm" class="pop" role="dialog"></div>
 <div id="panel" class="pop" role="dialog"></div>
 <div id="toast" role="status"></div>
 <div id="sheet" role="dialog"></div>
 <div id="tid" role="dialog" aria-label="系统确认"></div>`
 if(o.stage){const st=$('#stage');st.addEventListener('click',e=>{if(W.dragged){W.dragged=false;return}if(e.target.closest('.nd,.fl,.fr,.ehit'))return;select(null)})}
}

/* ---------- 浮层 ---------- */
let popOpen=null
function openPop(id){closePop();popOpen=$(id);popOpen.classList.add('show');$('#scrim').classList.add('show')}
function closePop(){if(popOpen){popOpen.classList.remove('show');popOpen=null}$('#scrim')?.classList.remove('show');unhover();WIN.onPopClose?.()}
function popAt(id,anchor,html,align='left'){openPop(id);const p=$(id);if(html!=null)p.innerHTML=html;const r=anchor.getBoundingClientRect(),pw=p.offsetWidth,ph=p.offsetHeight
 let x=align==='right'?r.right-pw:r.left,y=r.bottom+8;if(y+ph>innerHeight-16)y=r.top-ph-8;x=Math.max(16,Math.min(innerWidth-pw-16,x));p.style.left=x+'px';p.style.top=y+'px'}
let sheetClose=null
function openSheet(html,o={}){const s=$('#sheet');s.className='';if(o.light)s.classList.add('light');s.innerHTML=`<div class="sbox ${o.cls||''}">${html}</div>`;sheetClose=o.onclose||null;void s.offsetWidth;s.classList.add('show');unhover();setTimeout(()=>{const f=s.querySelector('[autofocus]');f&&f.focus()},80)}
function closeSheet(){const s=$('#sheet');if(!s.classList.contains('show'))return;s.classList.remove('show');const f=sheetClose;sheetClose=null;f&&f()}
const sheetOpen=()=>$('#sheet')?.classList.contains('show')
function openPanel(html){openPop('#panel');$('#panel').innerHTML=html;requestAnimationFrame(()=>drawLinks($('#panel')))}

/* 系统指纹提示：由 macOS 绘制，这里只画出它出现时的样子 */
let tidOk=null
function openTid(o){tidOk=o.onok;const t=$('#tid');t.innerHTML=`<div class="tbox"><div class="app">${LOGO(34)}</div><b>e0</b><p>${o.text}</p>
 <div id="tidBody"><button class="fpb" data-tidtouch aria-label="触控 Touch ID">${ic('finger',34)}</button><small>${o.noSensor?'这台 Mac 没有可用的指纹传感器':'用 Touch ID 继续'}</small></div>
 <div class="tb"><button data-tidpw>使用密码…</button><button data-tidx>取消</button></div></div>`
 if(o.noSensor)tidPw();t.classList.add('show')}
function tidPw(){$('#tidBody').innerHTML=`<input class="pw" type="password" placeholder="登录密码" autofocus>`;$('#tid .tb').innerHTML=`<button data-tidx>取消</button><button class="p" data-tidok>好</button>`;setTimeout(()=>$('#tid .pw')?.focus(),40)}
function closeTid(){$('#tid').classList.remove('show')}
function tidDone(){const f=tidOk;tidOk=null;const b=$('#tid .fpb');if(b){b.classList.add('ok');b.innerHTML=ic('check',34)}setTimeout(()=>{closeTid();f&&f()},motion?520:0)}

/* ---------- 动作分发：data-* 属性就是动作名 ---------- */
const ACT={
 back:()=>back(),
 go:(b,v,d)=>select(v,d.sec,'push'),
 root:(b,v,d)=>select(v||null,d.sec,'root'),
 flash:(b,v)=>flashSec(v),
 toast:(b,v)=>toast(v),
 pal:()=>openPal(),
 usage:(b,v)=>openUsage(v),
 x:()=>{closeSheet();closePop()},
 sx:()=>closeSheet(),
 px:()=>closePop(),
 chg:(b,v,d)=>{chgLim[d.id]=v==='less'?4:((chgLim[d.id]||4)===4?30:chgLim[d.id]+30);renderCard(null,true)},
 hd:(b,v)=>{hdOpen[v]=!hdOpen[v];renderCard(null,true)},
 hdmore:(b,v)=>{hdLim[v]=(hdLim[v]||30)+30;renderCard(null,true)},
 lim:(b,v)=>{LIM[v]=(LIM[v]||0)+30;renderCard(null,true)},
 cf:(b,v,d)=>{FILT[d.key]=v;LIM[d.key]=0;renderCard(null,true)},
 tidtouch:()=>tidDone(),tidok:()=>tidDone(),tidx:()=>closeTid(),tidpw:()=>tidPw(),
 an:(b,v)=>{ANBOX=ANBOX===v?null:v;renderCard(null,true);setTimeout(()=>$('#card .anbox input')?.focus(),30)},
 ansave:(b,v)=>{const i=$('#card .anbox input');const t=i&&i.value.trim();if(!t)return;(NOTES_[v]=NOTES_[v]||[]).push({t,m:nowM()});ANBOX=null;renderCard(null,true);toast('已保存为监控标注，不进入团队的工作')}
}
const LIM={},FILT={}
let ANBOX=null
const NOTES_={}
function dispatch(e){let t=e.target
 while(t&&t!==document.body&&t.nodeType===1){
  if(t.closest('#world')&&!t.closest('#card'))return
  if(t.dataset){for(const k in t.dataset){if(ACT[k]){if(t.disabled||t.getAttribute('aria-disabled')==='true')return;ACT[k](t,t.dataset[k],t.dataset,e);return}}}
  t=t.parentElement}}
document.addEventListener('click',dispatch)

/* ---------- 对象卡片：点什么讲什么，逐层返回 ---------- */
let sel=null,stack=[]
function select(id,section,how='root'){
 if(how==='push'){if(id===sel){if(section)flashSec(section);return}stack.push(sel)}else if(how==='root')stack=[]
 sel=id;highlight();renderCard(section,false,how==='push'?'fwd':how==='back'?'bk':'');WIN.onSelect?.(id)}
function back(){if(!stack.length)return false;select(stack.pop(),null,'back');return true}
function flashSec(s){const x=$('#card .in')?.querySelector('#s-'+s);if(x){setTimeout(()=>{x.scrollIntoView({block:'nearest',behavior:motion?'smooth':'auto'});restart(x,'flash')},motion?220:0)}}
function renderCard(section,quiet,dir=''){const card=$('#card');if(!card)return;const cin=card.querySelector('.in'),top=cin.scrollTop
 cin.innerHTML=(stack.length?`<button class="back" data-back>${ic('left',15)}${WIN.nameOf(stack[stack.length-1])}</button>`:'')+WIN.cardFor(sel)
 drawLinks(cin)
 if(quiet)cin.scrollTop=top;else{card.classList.remove('fwd','bk');if(dir)card.classList.add(dir);restart(card,'swap');cin.scrollTop=0}
 if(section)flashSec(section)}

/* 卡片里的曲线：来龙去脉（之字形）与回复指向原帖 */
function drawLinks(root){if(!root)return
 root.querySelectorAll('.story').forEach(st=>{const ns=[...st.querySelectorAll(':scope>.sn')];let h=''
  for(let i=0;i<ns.length-1;i++){const a=ns[i],b=ns[i+1],R=b.offsetLeft>a.offsetLeft
   const x1=R?a.offsetLeft+26:a.offsetLeft+a.offsetWidth-26,y1=a.offsetTop+a.offsetHeight,x2=R?b.offsetLeft:b.offsetLeft+b.offsetWidth,y2=b.offsetTop+b.offsetHeight/2,d=`M${x1} ${y1}C${x1} ${y2} ${x1} ${y2} ${x2} ${y2}`
   h+=`<path class="slink" d="${d}"/><path class="spulse" d="${d}" style="animation-delay:${(i*.5).toFixed(1)}s"/><rect class="sport" x="${x1-3}" y="${y1-3}" width="6" height="6" rx="1.5"/><rect class="sport" x="${x2-3}" y="${y2-3}" width="6" height="6" rx="1.5"/>`}
  st.querySelector(':scope>.sv').innerHTML=h})
 root.querySelectorAll('.thd').forEach(th=>{const o=th.querySelector('.post.og');if(!o)return;let h=''
  th.querySelectorAll('.post.rp').forEach((r,i)=>{const x1=o.offsetLeft+14,y1=o.offsetTop+o.offsetHeight,x2=r.offsetLeft,y2=r.offsetTop+22,d=`M${x1} ${y1}C${x1} ${y2} ${x1} ${y2} ${x2} ${y2}`
   h+=`<path class="slink" d="${d}"/>${i===0?`<path class="spulse" d="${d}"/>`:''}<rect class="sport" x="${x2-3}" y="${y2-3}" width="6" height="6" rx="1.5"/>`})
  h+=`<rect class="sport" x="${o.offsetLeft+11}" y="${o.offsetTop+o.offsetHeight-3}" width="6" height="6" rx="1.5"/>`
  th.querySelector(':scope>.sv').innerHTML=h})
 WIN.drawExtra?.(root)}
addEventListener('resize',()=>{drawLinks($('#card .in'));drawLinks($('#panel'));WIN.onResize?.()})

/* ---------- 对象自己的变更：一份事实，多处查阅 ---------- */
const chgLim={},hdOpen={},hdLim={}
const changes=id=>EVENTS.filter(e=>e.refs.includes(id)).sort((a,b)=>b.m-a.m)
function cgRow(e,cur,sub){const K=KIND[e.k],same=e.go===cur,tag=same&&!e.sec?'div':'button'
 const attr=same?(e.sec?`data-flash="${e.sec}"`:''):`data-go="${e.go}"${e.sec?` data-sec="${e.sec}"`:''}`
 const key=e.id||(cur+':'+Math.round(e.m*10)),notes=WIN.annot?(NOTES_[key]||[]):[]
 return `<${tag} class="cg${sub?' sub':''}" ${attr}>${sub?'':kdB(K.t,K.c)}<span class="ct">${fmt(sub?e.tx.replace(/^交接：/,''):e.tx)}<em> · ${fmt(e.by)}</em></span>${WIN.annot&&!sub?`<span class="an" data-an="${key}">标注</span>`:''}<small>${hm(at(e.m))}</small></${tag}>`+
  notes.map(n=>`<div class="note">${ic('pen',13)}<span>${esc(n.t)}<small>监控标注 · ${U()} · ${hm(at(n.m))}</small></span></div>`).join('')+
  (WIN.annot&&ANBOX===key?`<div class="anbox"><input placeholder="写一条说明或更正，只保存在监控侧" data-key="${key}"><button class="btn" style="margin:0;height:32px" data-ansave="${key}">保存</button></div>`:'')}
function chgSec(id,title='变更',o={}){const all=changes(id);if(!all.length)return ''
 const main=all.filter(e=>e.k!=='hand'),hd=all.filter(e=>e.k==='hand'),base=main.length<=5?5:4,lim=chgLim[id]||base
 let h=o.cons||''
 h+=main.slice(0,lim).map(e=>cgRow(e,id)).join('')
 if(o.gap)h+=o.gap
 if(main.length>5)h+=lim>=main.length?`<button class="more2" data-chg="less" data-id="${id}">收起</button>`:`<button class="more2" data-chg="more" data-id="${id}">${lim===4?'全部 '+main.length+' 条':'再显示 '+Math.min(30,main.length-lim)+' 条'}</button>`
 if(hd.length){const ho=hdOpen[id],hl=hdLim[id]||30
  h+=`<button class="cg" data-hd="${id}">${kdB('交接',KIND.hand.c)}<span class="ct"><em>群内交接 ${hd.length} 次</em></span><span class="chev${ho?' on':''}">${ic('down',14)}</span></button>`
  if(ho){h+=hd.slice(0,hl).map(e=>cgRow(e,id,1)).join('');if(hd.length>hl)h+=`<button class="more2" data-hdmore="${id}">再显示 ${Math.min(30,hd.length-hl)} 条</button>`}}
 return `<div class="sec" id="s-chg"><h3>${title}<small>${all.length}</small></h3>${h}</div>`}
/* 长列表：先给前几条，再按 30 条一页展开 */
function paged(key,items,render,first=6){const n=(LIM[key]||0)+first,show=items.slice(0,n)
 return show.map(render).join('')+(items.length>n?`<button class="more2" data-lim="${key}">再显示 ${Math.min(30,items.length-n)} 条 · 共 ${items.length.toLocaleString('en-US')} 条</button>`:'')}
function filt(key,opts,def){const cur=FILT[key]??def;return `<div class="cf">${opts.map(([v,t,n])=>`<button class="${cur===v?'on':''}" data-cf="${v}" data-key="${key}">${t}${n!=null?`<small>${n}</small>`:''}</button>`).join('')}</div>`}

/* ---------- 画布引擎 ---------- */
const W={w:1100,h:700,dom:{},edges:[],zoomed:null,frames:{},view:null,k:1,tx:0,ty:0,fitK:1,dragged:false}
function worldInit(w,h,view){W.w=w;W.h=h;W.view=view||{x:20,y:8,w:w-40,h:h-28};const wd=$('#world');wd.style.width=w+'px';wd.style.height=h+'px'
 for(const s of ['#edges','#ports']){const e=$(s);e.setAttribute('viewBox',`0 0 ${w} ${h}`);e.style.width=w+'px';e.style.height=h+'px'}
 wheelPan()}
function addFrame(id,f){W.frames[id]=f;const fr=el('div','fr'+(f.cls?' '+f.cls:''));Object.assign(fr.style,{left:f.x+'px',top:f.y+'px',width:f.w+'px',height:f.h+'px'});fr.dataset.k=id
 fr.onclick=e=>{e.stopPropagation();if(W.dragged){W.dragged=false;return}select(id)};fr.ondblclick=e=>{e.stopPropagation();zoomTo(id)};$('#frames').append(fr)
 const l=el('button','fl');l.style.top=f.y+'px';l.style.setProperty('--c',f.c);l.dataset.k=id
 l.onclick=e=>{e.stopPropagation();select(id)};l.ondblclick=e=>{e.stopPropagation();zoomTo(id)};$('#nodes').append(l)
 W.dom[id]=fr;W.dom[id+'L']=l;return l}
function placeLabel(id){const f=W.frames[id],l=W.dom[id+'L'];l.style.left=(f.side==='r'?f.x+f.w-18-l.offsetWidth:f.x+18)+'px'}
function addNode(id,cls,x,y,w,c,onclick){const d=el(cls.startsWith('button')?'button':'div','nd '+cls.replace(/^button\s*/,''));d.dataset.k=id;d.style.left=x+'px';d.style.top=y+'px';if(w)d.style.width=w+'px';if(c)d.style.setProperty('--c',c)
 d.onclick=e=>{e.stopPropagation();if(W.dragged){W.dragged=false;return}onclick?onclick(e):select(id)};$('#nodes').append(d);W.dom[id]=d;return d}
const box=id=>{const d=W.dom[id];return {x:d.offsetLeft,y:d.offsetTop,w:d.offsetWidth,h:d.offsetHeight}}
function geom(e){const A=box(e.a),B=box(e.b)
 if(e.k==='v'){const sx=A.x+A.w*(e.pa??.5),sy=A.y+A.h,ex=B.x+B.w*(e.pb??.5),ey=B.y,k=Math.max(36,(ey-sy)*.55);return {d:`M${sx} ${sy}C${sx} ${sy+k} ${ex} ${ey-k} ${ex} ${ey}`,s:[sx,sy],e:[ex,ey]}}
 if(e.k==='h'){const R=B.x>A.x,sx=R?A.x+A.w:A.x,sy=A.y+A.h*(e.pa??.5),ex=R?B.x:B.x+B.w,ey=B.y+B.h*(e.pb??.5),k=Math.max(30,Math.abs(ex-sx)*.5)*(R?1:-1);return {d:`M${sx} ${sy}C${sx+k} ${sy} ${ex-k} ${ey} ${ex} ${ey}`,s:[sx,sy],e:[ex,ey]}}
 const R=B.x>A.x+A.w/2,sx=A.x+A.w*(e.pa??(R?.72:.28)),sy=A.y+A.h,ex=R?B.x:B.x+B.w,ey=B.y+B.h*(e.pb??.5),bx=R?ex-30:ex+30;return {d:`M${sx} ${sy}C${sx} ${ey} ${sx} ${ey} ${bx} ${ey}L${ex} ${ey}`,s:[sx,sy],e:[ex,ey]}}
const lid=e=>e.id||e.a+'-'+e.b
function addEdges(list,colorOf){const defs=$('#defs'),eL=$('#eL'),pr=$('#ports'),cL=$('#cL')
 list.forEach((e,i)=>{const gr=mk('linearGradient',{id:'eg'+W.edges.length,gradientUnits:'userSpaceOnUse'},defs)
  mk('stop',{offset:'0','stop-color':colorOf(e.a)},gr);mk('stop',{offset:'1','stop-color':colorOf(e.b)},gr);e.gr=gr
  e.p=mk('path',{class:'eg'+(e.dash?' dash':'')},eL);e.h=mk('path',{class:'ehit'},eL)
  e.ps=mk('rect',{class:'port',width:7,height:7,rx:2},pr);e.pe=mk('rect',{class:'port',width:7,height:7,rx:2},pr)
  if(e.cnt!=null){e.t=mk('text',{class:'ecount','text-anchor':'middle'},cL)}
  e.h.addEventListener('click',ev=>{ev.stopPropagation();WIN.edgeClick?WIN.edgeClick(e):select('l:'+lid(e))})
  e.h.addEventListener('mouseenter',ev=>{const t=WIN.edgeHover?.(e);if(t)hoverAt(ev.clientX,ev.clientY,t[0],t[1])});e.h.addEventListener('mouseleave',unhover)
  W.edges.push(e)})}
function layoutEdges(){W.edges.forEach(e=>{if(!W.dom[e.a]||!W.dom[e.b])return;const g=geom(e);e.p.setAttribute('d',g.d);e.h.setAttribute('d',g.d);e.L=e.p.getTotalLength()
 e.ps.setAttribute('x',g.s[0]-3.5);e.ps.setAttribute('y',g.s[1]-3.5);e.pe.setAttribute('x',g.e[0]-3.5);e.pe.setAttribute('y',g.e[1]-3.5)
 e.gr.setAttribute('x1',g.s[0]);e.gr.setAttribute('y1',g.s[1]);e.gr.setAttribute('x2',g.e[0]);e.gr.setAttribute('y2',g.e[1])
 if(e.t){const p=e.p.getPointAtLength(e.L*(e.tp??.5));e.t.setAttribute('x',p.x.toFixed(1));e.t.setAttribute('y',(p.y+3.5).toFixed(1));e.t.textContent=WIN.edgeCount?WIN.edgeCount(e):e.cnt}})}
function seg(a,b){const e=W.edges.find(e=>e.a===a&&e.b===b||e.a===b&&e.b===a);return e?[e,e.a===a?1:-1]:[null,1]}
function flow(e,dir,big,done){if(!e||!motion||!e.L){done&&done();return}const to=dir>0?e.b:e.a
 const s=big?46:26,L=e.L,dur=(big?760:1100)+L*(big?2.1:3),col=`url(#${e.gr.id})`,pL=$('#pL')
 const glow=mk('path',{d:e.p.getAttribute('d'),class:'pz',stroke:col,'stroke-width':big?8:6,opacity:big?.22:.14,'stroke-dasharray':`${s} ${L+s}`},pL)
 const core=mk('path',{d:e.p.getAttribute('d'),class:'pz',stroke:col,'stroke-width':big?2.6:1.9,'stroke-dasharray':`${s} ${L+s}`},pL)
 const kf=dir>0?[{strokeDashoffset:s},{strokeDashoffset:-L}]:[{strokeDashoffset:-L},{strokeDashoffset:s}]
 const opt={duration:dur,easing:'cubic-bezier(.45,0,.2,1)',fill:'forwards'}
 glow.animate(kf,opt);const a=core.animate(kf,opt)
 a.onfinish=()=>{glow.remove();core.remove();if(big&&W.dom[to]&&W.dom[to].classList.contains('nd'))restart(W.dom[to],'rx');done&&done()}}
function route(path,done){if(path.length<2){done&&done();return}const [e,d]=seg(path[0],path[1]);if(!e){done&&done();return}flow(e,d,true,()=>route(path.slice(1),done))}
function ambient(skip){if(!motion)return;setInterval(()=>{if(document.hidden||$('#stage')?.classList.contains('farview'))return;const es=W.edges.filter(e=>e.w&&!e.dash&&!(skip&&skip(e)));if(!es.length)return;const tot=es.reduce((s,e)=>s+e.w,0);let r=Math.random()*tot,i=0;for(;i<es.length;i++){r-=es[i].w;if(r<=0)break}
 flow(es[Math.min(i,es.length-1)],Math.random()<.55?1:-1,false)},900)}
function highlight(){const world=$('#world');if(!world)return;const s=WIN.relSet?WIN.relSet(sel):new Set();world.classList.toggle('focus',s.size>0)
 world.querySelectorAll('.nd,.fr,.fl').forEach(x=>{x.classList.toggle('rel',s.has(x.dataset.k));x.classList.toggle('sel',x.dataset.k===sel)})
 W.edges.forEach(e=>{const k='l:'+lid(e),on=!!(sel&&sel.startsWith('l:')?sel===k:s.has(e.a)&&s.has(e.b));for(const x of [e.p,e.ps,e.pe,e.t])x&&x.classList.toggle('rel',on);e.p.style.stroke=on?`url(#${e.gr.id})`:''})
 WIN.highlightExtra?.(s)}
function applyT(){$('#world').style.transform=`translate(${W.tx.toFixed(1)}px,${W.ty.toFixed(1)}px) scale(${W.k.toFixed(4)})`}
function fit(){const st=$('#stage');if(!st)return;const sw=st.clientWidth,sh=st.clientHeight,f=W.zoomed&&W.frames[W.zoomed],b=f?{x:f.x-30,y:f.y-40,w:f.w+60,h:f.h+70}:W.view
 const k=Math.min(sw/b.w,sh/b.h,f?1.7:1.25);W.k=k;W.fitK=k;W.tx=sw/2-(b.x+b.w/2)*k;W.ty=sh/2-(b.y+b.h/2)*k;applyT()}
function zoomTo(id){if(!W.frames[id])return;W.zoomed=id;$('#world').classList.add('zoomed');fit();WIN.crumb?.();if(sel!==id)select(id);setTimeout(layoutEdges,motion?820:0)}
function zoomOut(){if(!W.zoomed)return false;W.zoomed=null;$('#world').classList.remove('zoomed');fit();WIN.crumb?.();setTimeout(layoutEdges,motion?820:0);return true}
function wheelPan(){const st=$('#stage'),wd=$('#world');let drag=null
 st.addEventListener('wheel',e=>{e.preventDefault();wd.style.transition='none';const r=st.getBoundingClientRect()
  if(e.ctrlKey||e.metaKey){const k0=W.k,k=Math.max(W.fitK*.35,Math.min(2.4,k0*Math.exp(-e.deltaY*.01))),mx=e.clientX-r.left,my=e.clientY-r.top;W.tx=mx-(mx-W.tx)*k/k0;W.ty=my-(my-W.ty)*k/k0;W.k=k;WIN.onZoom?.(k/W.fitK)}
  else{W.tx-=e.deltaX;W.ty-=e.deltaY}applyT();clearTimeout(W.wt);W.wt=setTimeout(()=>wd.style.transition='',120)},{passive:false})
 st.addEventListener('pointerdown',e=>{if(e.button!==0||e.target.closest('.nd,.fl,.ehit'))return;drag={x:e.clientX,y:e.clientY,tx:W.tx,ty:W.ty,moved:false}})
 addEventListener('pointermove',e=>{if(!drag)return;const dx=e.clientX-drag.x,dy=e.clientY-drag.y;if(!drag.moved&&Math.hypot(dx,dy)<5)return;if(!drag.moved){drag.moved=true;wd.style.transition='none';st.style.cursor='grabbing'}W.tx=drag.tx+dx;W.ty=drag.ty+dy;applyT()})
 addEventListener('pointerup',()=>{if(drag?.moved){W.dragged=true;setTimeout(()=>W.dragged=false,30);wd.style.transition='';st.style.cursor=''}drag=null})}

/* ---------- 搜索或前往 ---------- */
let pIdx=0,pRows=[]
function renderPal(){const q0=$('#pq').value.trim(),q=q0.toLowerCase()
 pRows=WIN.cmds().filter(c=>!q||(c.t+(c.s||'')+(c.k||'')+c.g).toLowerCase().includes(q))
 if(q&&WIN.search)pRows.push(...WIN.search(q,q0))
 pIdx=Math.min(pIdx,Math.max(0,pRows.length-1));let g='',h=''
 pRows.forEach((c,i)=>{if(c.g!==g){g=c.g;h+=`<div class="pg">${g}</div>`}h+=`<button class="pi${i===pIdx?' on':''}" data-i="${i}">${tile(c.ic,c.c,0,'sm')}<span>${c.t}</span>${c.s?`<small>${c.s}</small>`:''}${c.ext?`<span class="ext">${ic('ext',13)}</span>`:''}</button>`})
 $('#pl').innerHTML=h||'<div class="pg">没有找到</div>'}
function openPal(q=''){openPop('#palette');$('#pq').value=q;pIdx=0;renderPal();setTimeout(()=>$('#pq').focus(),30)}
function runPal(i){const c=pRows[i];if(!c)return;closePop();c.run()}
function palInit(){$('#pq').addEventListener('input',()=>{pIdx=0;renderPal()})
 $('#pq').addEventListener('keydown',e=>{if(e.key==='ArrowDown'){pIdx=Math.min(pRows.length-1,pIdx+1);renderPal();e.preventDefault()}else if(e.key==='ArrowUp'){pIdx=Math.max(0,pIdx-1);renderPal();e.preventDefault()}else if(e.key==='Enter'&&!e.isComposing)runPal(pIdx)})
 $('#pl').addEventListener('click',e=>{const b=e.target.closest('[data-i]');if(b)runPal(+b.dataset.i)})
 $('#pl').addEventListener('mousemove',e=>{const b=e.target.closest('[data-i]');if(b&&+b.dataset.i!==pIdx){pIdx=+b.dataset.i;$$('#pl .pi').forEach((x,i)=>x.classList.toggle('on',i===pIdx))}})}

/* ---------- 键盘与鼠标侧键 ---------- */
function keysInit(){addEventListener('keydown',e=>{
 const typing=/INPUT|TEXTAREA/.test(document.activeElement?.tagName||'')
 if($('#tid')?.classList.contains('show')){if(e.key==='Escape')closeTid();if(e.key==='Enter'&&$('#tid .pw'))tidDone();return}
 if(sheetOpen()){if(e.key==='Escape'&&!WIN.sheetLocked?.())closeSheet();return}
 if((e.metaKey||e.ctrlKey)&&e.key.toLowerCase()==='k'&&WIN.cmds){e.preventDefault();popOpen?.id==='palette'?closePop():openPal();return}
 if(e.metaKey&&e.key==='['&&!popOpen&&!typing){if(WIN.back?WIN.back():back())e.preventDefault();return}
 if(e.key==='Escape'){if(WIN.escape?.(typing))return;if(popOpen)closePop();else if(typing&&document.activeElement.value){document.activeElement.value='';document.activeElement.dispatchEvent(new Event('input'))}else if(WIN.back?WIN.back():back());else if(zoomOut());else if(sel)select(null)}})
 addEventListener('mouseup',e=>{if(e.button===3&&!sheetOpen()){e.preventDefault();WIN.back?WIN.back():back()}})}

/* ---------- 用量与花费：按模型，观测区另有按原任务 ---------- */
const UP={range:'今日',metric:'花费',hot:null,exp:null,hi:null,view:'model'}
const mval=(u,M)=>UP.metric==='花费'?cost(u,M):UP.metric==='Token'?tok(u):u.req
const sumU=a=>a.reduce((s,u)=>({req:s.req+u.req,inU:s.inU+u.inU,inC:s.inC+u.inC,out:s.out+u.out}),{req:0,inU:0,inC:0,out:0})
const cost=(u,M)=>M.p?(u.inU*M.p[0]+u.inC*M.p[1]+u.out*M.p[2])/1e6:0
const tok=u=>u.inU+u.inC+u.out
const fTok=v=>(v=Math.round(v))>=1e6?(v/1e6).toFixed(v>=1e8?0:v>=1e7?1:2)+'M':v>=1e3?(v/1e3).toFixed(v>=1e5?0:1)+'K':String(v)
const fInt=v=>Math.round(v).toLocaleString('en-US')
const fUSD=v=>'$'+v.toFixed(2)
const WK=['周日','周一','周二','周三','周四','周五','周六']
let UB=[]
function daysBack(n,skip=0){return MODELS.map((M,mi)=>sumU(USE[mi].slice(DAYS-n-skip,DAYS-skip)))}
function bucketsFor(r){
 if(r==='今日')return Array.from({length:24},(_,h)=>({label:h%6===0?pad(h)+':00':'',tip:'今天 '+pad(h)+':00–'+pad((h+1)%24)+':00',u:MODELS.map(M=>mulU(M.day,W24[h]/BS))}))
 const n=r==='7 天'?7:30
 return Array.from({length:n},(_,i)=>{const d=DAYS-n+i,bk=DAYS-1-d,dt=new Date(T0-bk*864e5)
  return {label:bk===0?'今天':n===7?WK[dt.getDay()]:(i%5===0?(dt.getMonth()+1)+'/'+dt.getDate():''),tip:bk===0?'今天':(dt.getMonth()+1)+' 月 '+dt.getDate()+' 日 · '+WK[dt.getDay()],u:MODELS.map((M,mi)=>USE[mi][d])}})}
function nice(v){if(v<=0)return 1;const e=Math.pow(10,Math.floor(Math.log10(v))),f=v/e;return (f<=1?1:f<=2?2:f<=2.5?2.5:f<=5?5:10)*e}
const yfmt=v=>UP.metric==='花费'?'$'+(+v.toFixed(2)):UP.metric==='Token'?(v>=1e6?+(v/1e6).toFixed(2)+'M':v>=1e3?+(v/1e3).toFixed(1)+'K':String(v)):fInt(v)
const vfmt=v=>UP.metric==='花费'?'$'+v.toFixed(v<1?3:2):UP.metric==='Token'?fTok(v):fInt(v)
const rtop=(x,y,w,h,r)=>`M${x} ${y+h}V${y+r}Q${x} ${y} ${x+r} ${y}H${x+w-r}Q${x+w} ${y} ${x+w} ${y+r}V${y+h}Z`
function drawChart(p=1){const svg=$('#uchart');if(!svg)return;const Wd=svg.clientWidth||640,H=172,L=46,R=4,Tp=8,Bt=22,pw=Wd-L-R,ph=H-Tp-Bt
 svg.setAttribute('viewBox',`0 0 ${Wd} ${H}`)
 const n=UB.length,tots=UB.map(b=>b.u.reduce((s,u,mi)=>s+mval(u,MODELS[mi]),0)),ymax=nice(Math.max(...tots,1e-9)*1.06)
 let h=''
 for(const f of [0,.5,1]){const y=(Tp+ph-f*ph).toFixed(1);h+=`<line x1="${L}" x2="${Wd-R}" y1="${y}" y2="${y}" stroke="${f?'#e8edf5':'#cfd9e8'}"/><text class="ax" x="${L-8}" y="${+y+3.5}" text-anchor="end">${yfmt(ymax*f)}</text>`}
 const slot=pw/n,bw=Math.min(24,slot*.62)
 UB.forEach((b,i)=>{const cx=L+slot*(i+.5),x=+(cx-bw/2).toFixed(1);let y=Tp+ph
  if(UP.hi===i)h+=`<rect x="${(L+slot*i+1).toFixed(1)}" y="${Tp}" width="${(slot-2).toFixed(1)}" height="${ph}" rx="6" fill="#2b64fa" opacity=".06"/>`
  const segs=MODELS.map((M,mi)=>({mi,v:mval(b.u[mi],M)})).filter(s=>s.v>0)
  segs.forEach((s,k)=>{const hh=s.v/ymax*ph*p,top=k===segs.length-1;y-=hh;const op=UP.hot&&UP.hot!==MODELS[s.mi].id?.2:1,c=MODELS[s.mi].c
   if(top){if(hh>=.6)h+=`<path d="${rtop(x,+y.toFixed(2),bw,+hh.toFixed(2),Math.min(4,hh,bw/2))}" fill="${c}" opacity="${op}"/>`}
   else if(hh>2.3)h+=`<rect x="${x}" y="${(y+2).toFixed(2)}" width="${bw}" height="${(hh-2).toFixed(2)}" fill="${c}" opacity="${op}"/>`})
  if(b.label)h+=`<text class="ax" x="${cx.toFixed(1)}" y="${H-6}" text-anchor="middle">${b.label}</text>`
  h+=`<rect class="hit" data-ui="${i}" x="${(L+slot*i).toFixed(1)}" y="${Tp}" width="${slot.toFixed(1)}" height="${ph}" fill="transparent"/>`})
 svg.innerHTML=h}
function growChart(){if(!motion){drawChart(1);return}const t=performance.now(),f=n=>{const p=Math.min(1,(n-t)/480);drawChart(1-Math.pow(1-p,3));if(p<1)requestAnimationFrame(f)};requestAnimationFrame(f)}
function resetText(m){const d=new Date(m),diff=Math.max(0,Math.round((m-T0)/60000));return diff<24*60?`${Math.floor(diff/60)} 小时 ${diff%60} 分后重置`:`${WK[d.getDay()]} ${clock(d)} 重置`}
function renderUsage(){const r=UP.range,u=$('#usage')
 if(IDLE){u.innerHTML=`<div class="uhd"><b>用量与花费</b></div><div class="uidle">${tile('gauge','#2b64fa',0)}<b>今天还没有用量</b><small>第一次对话后，这里按模型显示请求、Token、缓存命中和估算花费。</small></div>`;return}
 const views=WIN.usageViews?`<div class="seg l" id="uview">${[['model','按模型'],['task','按原任务']].map(([k,t])=>`<button class="${UP.view===k?'on':''}" data-uv="${k}">${t}</button>`).join('')}</div>`:''
 if(UP.view==='task'&&WIN.usageTask){u.innerHTML=`<div class="uhd"><b>资源</b>${views}<span class="est">按原任务汇总</span><div class="seg" id="urange">${['今日','7 天','30 天'].map(x=>`<button class="${x===r?'on':''}" data-ur="${x}">${x}</button>`).join('')}</div></div>${WIN.usageTask()}`;return}
 UB=bucketsFor(r)
 const per=MODELS.map((M,mi)=>sumU(UB.map(b=>b.u[mi])))
 const totC=per.reduce((s,x,mi)=>s+cost(x,MODELS[mi]),0),totR=per.reduce((s,x)=>s+x.req,0),inAll=per.reduce((s,x)=>s+x.inU+x.inC,0),cAll=per.reduce((s,x)=>s+x.inC,0),outAll=per.reduce((s,x)=>s+x.out,0),totT=inAll+outAll
 const saved=per.reduce((s,x,mi)=>s+(MODELS[mi].p?x.inC*(MODELS[mi].p[0]-MODELS[mi].p[1])/1e6:0),0)
 const prev=r==='今日'?daysBack(1,1):r==='7 天'?daysBack(7,7):daysBack(30,30),prevC=prev.reduce((s,x,mi)=>s+cost(x,MODELS[mi]),0)*(r==='今日'?TF:1),dl=prevC?(totC-prevC)/prevC:0
 const cmp=`${r==='今日'?'昨天此时':'上期'} ${fUSD(prevC)} · ${dl>=0?'↑':'↓'}${Math.abs(dl*100).toFixed(0)}%`
 const d5=T0+135*60000,wk=new Date(T0);wk.setDate(wk.getDate()+((8-wk.getDay())%7||7));wk.setHours(9,0,0,0)
 u.innerHTML=`<div class="uhd"><b>用量与花费</b>${views}<span class="est" id="uest">估算</span><div class="seg" id="urange">${['今日','7 天','30 天'].map(x=>`<button class="${x===r?'on':''}" data-ur="${x}">${x}</button>`).join('')}</div></div>
 <div class="kpis"><div class="kpi"><small>估算花费</small><b>${fUSD(totC)}</b><span>${cmp}</span></div>
  <div class="kpi"><small>真实消耗</small><b>${fTok(totT)}</b><span>输入 ${fTok(inAll)} · 输出 ${fTok(outAll)}</span></div>
  <div class="kpi"><small>请求</small><b>${fInt(totR)}</b><span>平均每次 ${fTok(totT/Math.max(1,totR))} Token</span></div>
  <div class="kpi"><small>缓存命中</small><b>${(cAll/Math.max(1,inAll)*100).toFixed(1)}%</b><span>缓存读取省下约 ${fUSD(saved)}</span></div></div>
 <div class="quota"><span class="who">${tile('gauge','#15243e',0,'sm')}Codex 订阅</span>
  <div class="qm"><small>5 小时窗口<b>62%</b></small><div class="qbar"><i data-w="62"></i></div><span>${resetText(d5)}</span></div>
  <div class="qm"><small>本周<b>38%</b></small><div class="qbar"><i data-w="38"></i></div><span>${resetText(wk.getTime())}</span></div>
  <span class="chip wait">付费超额 未授权</span></div>
 <div class="quota"><span class="who">${tile('gauge','#c2410c',0,'sm')}Claude 订阅</span>
  <div class="qm"><small>5 小时窗口<b>21%</b></small><div class="qbar"><i data-w="21"></i></div><span>${resetText(T0+262*60000)}</span></div>
  <div class="qm"><small>7 天<b>—</b></small><div class="qbar"><i data-w="0"></i></div><span>客户端未上报</span></div>
  <span class="chip wait">付费超额 未授权</span></div>
 <div class="uch"><div class="uch-h"><div class="seg sm" id="umetric">${['花费','Token','请求'].map(x=>`<button class="${x===UP.metric?'on':''}" data-um="${x}">${x}</button>`).join('')}</div>
  <div id="ulegend">${MODELS.map(M=>`<button class="lgd" data-ul="${M.id}" style="opacity:${UP.hot&&UP.hot!==M.id?.45:1}"><i class="sq" style="--c:${M.c}"></i><span class="mono">${M.id}</span></button>`).join('')}</div></div>
  <svg id="uchart" aria-label="按模型堆叠的用量"></svg></div>
 <div class="utable" id="utable"><div class="ut h"><span>模型</span><span>请求</span><span>输入</span><span>缓存命中</span><span>输出</span><span>花费</span><span>占比</span></div>`+
  MODELS.map((M,mi)=>{const x=per[mi],c=cost(x,M),sh=totC?c/totC:0,hit=(x.inU+x.inC)?x.inC/(x.inU+x.inC):0
   return `<div class="ut r${UP.hot===M.id?' hot':''}" data-ux="${M.id}" style="--c:${M.c}"><span class="mname"><i class="sq" style="--c:${M.c}"></i><span class="mono">${M.id}</span><span class="chev${UP.exp===M.id?' on':''}">${ic('down',14)}</span></span><span>${fInt(x.req)}</span><span>${fTok(x.inU+x.inC)}</span><span>${(hit*100).toFixed(1)}%</span><span>${fTok(x.out)}</span><span>${M.p?fUSD(c):'<span class="na">订阅内</span>'}</span><span class="share"><i><b style="width:${(sh*100).toFixed(1)}%"></b></i>${Math.round(sh*100)}%</span></div>
   <div class="uexp${UP.exp===M.id?' open':''}" data-uxp="${M.id}"><div><div class="in2"><div class="price">${M.p?`每百万 Token：输入 $${M.p[0].toFixed(2)} · 缓存读取 $${M.p[1].toFixed(2)} · 输出 $${M.p[2].toFixed(2)}`:'Claude Code 订阅内用量，不折算花费'}</div><div class="uh">使用者</div>${M.use.map(([n,go,s])=>`<button class="uu" data-uu="${go}" style="--c:${M.c}"><span class="nm">${n}</span><i class="ub"><b style="width:${s*100}%"></b></i><span class="pc">${Math.round(s*100)}%</span></button>`).join('')}</div></div></div>`}).join('')+
  `<div class="ut f"><span>合计</span><span>${fInt(totR)}</span><span>${fTok(inAll)}</span><span>${(cAll/Math.max(1,inAll)*100).toFixed(1)}%</span><span>${fTok(outAll)}</span><span>${fUSD(totC)}</span><span></span></div></div>
 <div class="ufoot"><span>历史累计 ${fUSD(MODELS.reduce((s,M,mi)=>s+USE[mi].reduce((a,x)=>a+cost(x,M),0),0)+48.6)}</span><span>按模型标准单价估算</span></div>`
 requestAnimationFrame(()=>requestAnimationFrame(()=>$$('#usage .qbar i').forEach(i=>i.style.width=i.dataset.w+'%')))
 const est=$('#uest');est.addEventListener('mouseenter',()=>hover(est,'怎么估算的','按各模型标准单价计；缓存读取按缓存价，推理计入输出'));est.addEventListener('mouseleave',unhover)
 const ch=$('#uchart')
 ch.addEventListener('mousemove',e=>{const t=e.target.closest('.hit');if(!t){if(UP.hi!=null){UP.hi=null;drawChart(1);unhover()}return}const i=+t.dataset.ui;if(UP.hi===i)return;UP.hi=i;drawChart(1)
  const b=UB[i],rows=MODELS.map((M,mi)=>({M,v:mval(b.u[mi],M)})),tot=rows.reduce((s,x)=>s+x.v,0),rr=ch.getBoundingClientRect(),slot=(rr.width-50)/UB.length,hov=$('#hov')
  hov.innerHTML=`<b>${b.tip}</b>${rows.slice().reverse().map(x=>`<span class="tr"><i style="background:${x.M.c}"></i>${x.M.id}<em>${vfmt(x.v)}</em></span>`).join('')}<span class="tr sum">合计<em>${vfmt(tot)}</em></span>`
  const bx=rr.left+46+slot*(i+.5),fl=i>=UB.length*.6;hov.classList.add('side');hov.classList.toggle('flip',fl);hov.style.left=(fl?bx-slot/2-8:bx+slot/2+8)+'px';hov.style.top=(rr.top+10)+'px';hov.classList.add('show')})
 ch.addEventListener('mouseleave',()=>{UP.hi=null;drawChart(1);unhover()})
 $('#ulegend').addEventListener('mouseover',e=>{const b=e.target.closest('.lgd');if(b)setHot(b.dataset.ul)});$('#ulegend').addEventListener('mouseleave',()=>setHot(null))
 $('#utable').addEventListener('mouseover',e=>{const r2=e.target.closest('.ut.r');if(r2&&UP.hot!==r2.dataset.ux)setHot(r2.dataset.ux)});$('#utable').addEventListener('mouseleave',()=>setHot(null))}
function setHot(id){UP.hot=id;$$('#utable .ut.r').forEach(r=>r.classList.toggle('hot',r.dataset.ux===id));$$('#ulegend .lgd').forEach(l=>l.style.opacity=id&&l.dataset.ul!==id?.45:1);drawChart(1)}
function openUsage(mid,view){UP.exp=mid||UP.exp;UP.hot=null;UP.hi=null;if(view)UP.view=view;openPop('#usage');renderUsage();if(UP.view==='model')growChart()
 if(mid)setTimeout(()=>{const r=$(`#utable .ut.r[data-ux="${mid}"]`);if(r){r.scrollIntoView({block:'nearest',behavior:'smooth'});restart(r,'flash')}},260)}
Object.assign(ACT,{
 ur:(b,v)=>{if(v===UP.range)return;UP.range=v;renderUsage();if(UP.view==='model')growChart()},
 um:(b,v)=>{if(v===UP.metric)return;UP.metric=v;renderUsage();growChart()},
 uv:(b,v)=>{if(v===UP.view)return;UP.view=v;renderUsage();if(v==='model')growChart()},
 ux:(b,v)=>{UP.exp=UP.exp===v?null:v;$$('#utable .uexp').forEach(x=>x.classList.toggle('open',x.dataset.uxp===UP.exp));$$('#utable .chev').forEach(c=>c.classList.toggle('on',c.closest('.ut').dataset.ux===UP.exp))},
 uu:(b,v)=>{closePop();WIN.usageGo?WIN.usageGo(v):select(v)},
 ul:()=>{}
})
function meterHTML(){return `<button id="meter" class="pill" data-usage aria-label="用量与花费"><span class="rt" id="mrt">${IDLE?'实时 0/分':'实时 18.4K/分'}</span><svg id="mspark" width="58" height="20" aria-hidden="true"></svg><small>今日</small><b id="mday">${fUSD(IDLE?0:TODAY_USD)}</b></button>`}
function sparkInit(){const spark=$('#mspark');if(!spark)return;if(IDLE){spark.innerHTML='<path d="M1 15H57" fill="none" stroke="#b9c6da" stroke-width="1.6" stroke-linecap="round"/>';return}let SP=Array.from({length:24},(_,i)=>8+6*Math.sin(i*.6)+((i*37)%11)/3)
 const draw=()=>{const Wd=58,H=20,mx=Math.max(...SP),mn=Math.min(...SP);const pts=SP.map((v,i)=>[i/(SP.length-1)*Wd,H-3-(v-mn)/(mx-mn||1)*(H-6)])
  let d='M'+pts[0][0].toFixed(1)+' '+pts[0][1].toFixed(1);for(let i=1;i<pts.length;i++){const [x0,y0]=pts[i-1],[x1,y1]=pts[i],cx=(x0+x1)/2;d+=`C${cx.toFixed(1)} ${y0.toFixed(1)} ${cx.toFixed(1)} ${y1.toFixed(1)} ${x1.toFixed(1)} ${y1.toFixed(1)}`}
  spark.innerHTML=`<defs><linearGradient id="spg" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="#2b64fa" stop-opacity=".22"/><stop offset="1" stop-color="#2b64fa" stop-opacity="0"/></linearGradient></defs><path d="${d}L${Wd} ${H}L0 ${H}Z" fill="url(#spg)"/><path d="${d}" fill="none" stroke="#2b64fa" stroke-width="1.6" stroke-linecap="round"/>`}
 draw();if(motion)setInterval(()=>{SP.push(8+6*Math.sin(Date.now()/4000)+Math.random()*5);SP.shift();draw();$('#mrt').textContent='实时 '+(16+Math.random()*5).toFixed(1)+'K/分'},2000)}

/* 状态条：后台、登录、换版、断线这类真实阻塞 */
function showState(html){const s=$('#state');if(!html){s.classList.remove('show');return}s.innerHTML=html;s.classList.add('show')}
/* 在另一个窗口打开（设计稿里用新标签页模拟独立窗口） */
function openWin(win,target){const u='e0-next-design.html?win='+win+(target?'#'+encodeURIComponent(target):'');if(SHOT){toast(win==='mon'?'在观测区窗口打开：'+(target?WIN.nameOf(target):'协作网络'):win==='res'?'在研究区窗口打开':'在工作区定位');return}window.open(u,'e0-'+win)}
ACT.win=(b,v,d)=>openWin(v,d.target)
