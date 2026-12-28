/* e0 高保真设计稿 · 示例数据
   只用于说明界面，真实应用以 e0d 的事件和记录为准。时间以分钟计，相对设计稿的“此刻”（12 月 27 日 15:40）。
   文案约定：界面不出现第二人称，称呼一律用 {U}，由首次使用时设置。 */
'use strict'
function rng(a){return()=>{a=a+0x6D2B79F5|0;let t=Math.imul(a^a>>>15,1|a);t=t+Math.imul(t^t>>>7,61|t)^t;return((t^t>>>14)>>>0)/4294967296}}
const RND=rng(20261227)

/* ---------- 核心群：唯一与人类直接沟通的群，七个初始成员 ---------- */
const MEMBERS=[
 {id:'co-1',role:'协调者',short:'协调',ic:'route',st:'工作中',doing:'安排记录核对的复核',goals:['p1','p2','p3']},
 {id:'re-1',role:'研究者',short:'研究',ic:'search',st:'工作中',doing:'比对两次导出的截图'},
 {id:'en-1',role:'工程师',short:'工程',ic:'code',st:'交接',doing:'把导出脚本的修复交给记录复核群'},
 {id:'ve-1',role:'验证者',short:'验证',ic:'verify',st:'工作中',doing:'原条件复跑第二轮'},
 {id:'ch-1',role:'检查者',short:'检查',ic:'scan',st:'待证据',doing:'等协调者补上委派依据',follows:'co-1'},
 {id:'ch-2',role:'检查者',short:'检查',ic:'scan',st:'可接手',follows:'re-1'},
 {id:'ch-3',role:'检查者',short:'检查',ic:'scan',st:'可接手',follows:'en-1'}]
const MEM=Object.fromEntries(MEMBERS.map(m=>[m.id,m]))
const ROLE={'co-1':'理解{U}的意图，组织计划，把工作交给合适的成员或群，对外说明结论和缺口。','re-1':'主动发现问题，提出相互竞争的解释，找能区分它们的证据。','en-1':'在授权范围内实现和修复，交出可运行的候选和复现条件。','ve-1':'独立检查具体成果，对照原要求复现，写明支持、矛盾和未知。','ch-1':'跟进协调者：核对委派是否忠于{U}的原话，指出该由{U}决定的地方。','ch-2':'跟进研究者：核对草稿里的事实与依据，有疑点直接反馈。','ch-3':'跟进工程师：核对改动是否满足原要求，记下没有通过的地方。'}
const MEMSTATE={'工作中':'on','交接':'on','待证据':'wt','可接手':'','暂停':'','停用':''}
/* 宿主、模型与思考深度按群配置，群内成员共用 */
const GROUPCFG={core:{host:'Codex',model:'gpt-6.3-astra',effort:'high',effL:'高'},g1:{host:'Codex',model:'gpt-6.2-sol',effort:'medium',effL:'中'},g2:{host:'Codex',model:'gpt-6.2-sol',effort:'medium',effL:'中'},g3:{host:'Codex',model:'gpt-6.1-terra',effort:'low',effL:'低'},g4:{host:'Codex',model:'gpt-6.2-sol',effort:'high',effL:'高'},g5:{host:'Claude',model:'claude-sonnet-5-5',effort:'medium',effL:'中'},sv:{host:'Codex',model:'gpt-6-luna',effort:'low',effL:'低'},g6:{host:'Codex',model:'gpt-6.1-terra',effort:'low',effL:'低'}}
const SESS={'co-1':[['总对话','thr_6c21…a0e4',41],['记录连续性核对','thr_9f2c…51d7',63],['桌面更新','thr_1b88…c3f0',18],['e0 自身','thr_e402…7a19',27]],'re-1':[['总对话','thr_77d0…19ab',22],['记录连续性核对','thr_a3c1…e260',48]],'en-1':[['记录连续性核对','thr_52fe…0b3d',71],['e0 自身','thr_c90a…44e1',12]],'ve-1':[['记录连续性核对','thr_d14b…9f22',88]],'ch-1':[['记录连续性核对','thr_0e6f…b7c5',36],['总对话','thr_4a19…d083',9]],'ch-2':[['记录连续性核对','thr_f3b0…1c6a',14]],'ch-3':[['记录连续性核对','thr_8d27…ee90',19]]}

/* ---------- 目标 ---------- */
const GOALS={
 p1:{name:'记录连续性核对',state:'推进中',c:'#0f9f9a',ver:2,created:-292,groups:['g1','g2'],
  goal:'能从本机导出的记录判断顺序和摘要衔接。',v1:'判断导出的记录是否连续。',
  facts:['recent-ledger.json 共 27 条记录','第 14 条和第 15 条的摘要同时缺失'],assume:['0.2 版导出也有同样的缺口'],ask:['是否需要 0.3 版样本做对照'],
  dirs:[['群工作环境','~/…/e0-next/groups/g1/work',1],['附加目录','~/Documents/exports',0]],net:false,over:false},
 p2:{name:'桌面更新',state:'等待额度',c:'#e39a2d',ver:1,created:-126,groups:['g3'],
  goal:'新版装好以后，在途的工作都能接上。',facts:['签名包已生成'],assume:['额度恢复后续接不需要重发'],ask:[],
  dirs:[['群工作环境','~/…/e0-next/groups/g3/work',1]],net:false,over:false},
 p3:{name:'e0 自身',state:'推进中',c:'#6a4ce2',ver:1,created:-43200,preset:true,groups:['g4','g5'],
  goal:'从真实失败中改进 e0 自身，经独立验证后自动换版。',facts:['P-31 已立项','候选 0.4.3 已构建'],assume:['重复计数只发生在恢复路径'],ask:[],
  src:'~/Code/e0',dirs:[['群工作环境','~/…/e0-next/groups/g4/work',1]],net:false,over:false}
}
const GOALS_MORE=[['周报自动汇总','已完成',-9200],['旧库迁移核对','已完成',-8800],['依赖许可清点','已完成',-7300],['安装包体积排查','已完成',-6900],['会话压缩阈值','已完成',-5600],['提醒漏发排查','已完成',-5100],['工作树清理脚本','已完成',-4300],['日志脱敏规则','已完成',-3600],['多语言界面','已暂停',-3100],['远程同步原型','已终止',-2500],['浏览器插件','已终止',-1900]]

/* ---------- 群：核心群之外分工作群和服务群 ---------- */
const GROUPS={
 g1:{name:'记录复核群',ic:'shield',c:'#0f9f9a',goal:'p1',type:'工作群',temp:true,by:'core',mem:[['ve-2','验证者','工作中'],['en-2','工程师','交接'],['ch-4','检查者','可接手']],prog:.72,task:'原条件复跑与记录核对',state:'协作中',mission:'核对 recent-ledger 的顺序与摘要衔接',done:'在原失败条件和正常样本上独立复跑，回执吻合',created:-198},
 g2:{name:'回归维护群',ic:'loop',c:'#7b5cff',goal:'p1',type:'工作群',temp:true,by:'core',mem:[['en-3','工程师','待证据'],['re-2','研究者','可接手']],prog:.38,task:'整理旧版记录样本',state:'待决定',mission:'收集 0.2 和 0.3 版的记录样本做对照',done:'两个版本各有一份可复现的样本',created:-184},
 g3:{name:'打包群',ic:'box',c:'#e39a2d',goal:'p2',type:'工作群',temp:true,by:'core',mem:[['en-4','工程师','暂停'],['ve-3','验证者','暂停']],prog:.55,task:'签名包跨版续接',state:'等待额度',mission:'准备签名包，验证在途工作跨版续接',done:'升级后旧任务只恢复一次，新任务正确识别',created:-120},
 g4:{name:'修复群 · P-31',ic:'code',c:'#d9558b',goal:'p3',type:'工作群',temp:true,by:'core',mem:[['en-5','工程师','工作中'],['ch-5','检查者','工作中']],prog:.86,task:'恢复记录误计为新发起',state:'协作中',mission:'在工作副本中修复 P-31',done:'候选通过复测群的独立复跑',created:-140},
 g5:{name:'复测群 · P-31',ic:'verify',c:'#3d8b5a',goal:'p3',type:'工作群',temp:true,by:'core',mem:[['ve-4','验证者','工作中']],prog:.3,task:'独立复跑原失败条件',state:'协作中',mission:'独立复跑 0.4.3 候选',done:'原失败条件不再出现，正常样本照常通过',created:-138},
 sv:{name:'问题收集群',ic:'inbox',c:'#5f6f88',goal:null,type:'服务群',temp:false,by:'core',mem:[['co-9','协调者','工作中'],['re-9','研究者','可接手']],prog:0,task:'去重、聚类、排序问题信号',state:'运行',mission:'收集问题信号，证据足够时在「e0 自身」下立项',done:'长期存在',created:-43200},
 g6:{name:'样本整理群',ic:'broom',c:'#8a9bb5',goal:'p1',type:'工作群',temp:true,by:'g1',mem:[['en-6','工程师','停用'],['ve-5','验证者','停用']],prog:1,task:'整理 0.2 版样本（已完成）',state:'已释放',mission:'从本机留存里整理 0.2 版样本',done:'样本交给记录复核群',created:-170,released:-95}
}
const GNAME=id=>id==='core'?'核心群':GROUPS[id]?.name||id

/* ---------- 跟进与记忆 ---------- */
const FOLLOW={
 rem:[{id:'f1',t:'每天 9:00 汇总各目标进展',s:'提醒 · 下次明天 9:00',on:true,thread:'all'},{id:'f2',t:'16:00 看打包群是否恢复',s:'一次性提醒 · 今天 16:00',on:true,thread:'p2'}],
 watch:[{id:'w1',t:'recent-ledger.json 的变化',s:'持续关注 · 基线 14:52 已核对 · 无变化不发请求',on:true},{id:'w2',t:'Codex 发布说明',s:'持续关注 · 基线昨天 22:10',on:false}],
 pref:[{id:'r1',t:'汇报先给结论，再列证据'},{id:'r2',t:'不确定的地方写明“未知”'},{id:'r3',t:'周末不发提醒'}]
}

/* ---------- 指纹确认：提议、签名密钥与恢复码 ---------- */
const PROPS={
 'P-7':{id:'P-7',kind:'核心群修改自己的配置',by:'协调者 co-1',file:'groups/core/members/ch-1/AGENT.md',why:'检查者 ch-1 最近两次没有发现委派里的目标版本已过期。加一条规范，在委派前核对目标版本。',rev:'r6 → r7',
  diff:[['h','@@ 规范 @@'],['c','- 逐项对照原请求，重点看目标偏移、遗漏、擅自增加的要求、分工冲突，以及依赖未核实假设的计划。'],['c','- 看委派说明时，还要对照原请求依据的原始需求逐条核对……'],['c','- 分清必须纠正的偏差和可选的优化，简短说明对目标的影响和纠正建议。'],['a','- 委派前核对目标版本。委派引用的目标版本已被取代时，退回协调者，写明新版本号和受影响的任务。']],digest:'sha256:7f3a 91c2 0e5d…b81c',state:'待确认',t:-40},
 'P-8':{id:'P-8',kind:'放宽授权',by:'{U}的决定',file:'目标「记录连续性核对」的授权',why:'回归维护群要联网下载 0.3 版的记录样本做对照。',rev:'授权 a6 → a7',
  diff:[['h','@@ 联网 @@'],['d','联网：关'],['a','联网：开（只对「记录连续性核对」）'],['c','可写目录：不变'],['c','付费超额：不允许']],digest:'sha256:2c18 4a0f 9d73…11e6',state:'待确认',t:-52},
 'P-9':{id:'P-9',kind:'降低监控可见性',by:'问题收集群',file:'监控投影：问题信号',why:'问题信号的最小复现里偶尔带有长日志，提议在监控里只显示首尾和哈希。',rev:'投影 v3 → v4',
  diff:[['h','@@ 问题信号 @@'],['c','错误码、回执号、指标：完整显示'],['d','最小复现：完整显示'],['a','最小复现：超过 4 KB 时只显示首尾和哈希']],digest:'sha256:a90e 77b3 5c21…4f08',state:'待确认',t:-12}
}
/* ---------- 规范与配置：GROUP.md 与 AGENT.md，四段：角色、能力、职责、规范（摘自本机核心群配置） ---------- */
const CFG={
 core:{file:'groups/core/GROUP.md',title:'核心群',rev:'r14',when:'今天 14:02',by:'{U}',
  role:'核心群就是 e0 的核心团队，也是唯一直接与人类协作的 Agent 群，对外以同一身份与人类沟通。人类只管理核心团队，可以随时参与本群的讨论和决策。',
  cap:'- 按关键词查找本群对话、本人收发的消息或所参与任务的工具回执。\n- 给本群某成员留言，作为有来源的资料送入其上下文。\n- 在本目标发布发现、求助、待接手工作或成果。\n- 将独立复核后的结论、相反证据和适用条件写入目标记忆。\n- 查找本项工作可用的能力、输入输出、运行条件和局限。',
  duty:'- 理解人类的目标，在授权范围内自主发现需求、制定计划、分工、创造能力、验证并交付成果。\n- 长期留意人类交代的事项。出现新证据时，自己判断是否值得再找人类。\n- 主动提出新想法，也质疑自己对目标的理解。',
  norm:'- 第一性原理：从可核对的事实和目标本身推理，类比、惯例和转述只作线索，不能代替证据。\n- 完整证据链：每个关键结论都能追到原始来源，每一环标明是观察、推断还是已验证。\n- 可错性：主动发现错误，查清原因和影响范围，连同已造成的后果一起修复。\n- 沟通：默认用简体中文。先说结论或实际完成了什么，再给证据和仍不确定之处。'},
 'ch-1':{file:'groups/core/members/ch-1/AGENT.md',title:'协调者的检查者 · ch-1',rev:'r6',when:'12 月 26 日 10:40',by:'{U}',
  role:'ch-1 是协调者的检查者，在协调者工作过程中跟进，代表人类的视角审视计划。',
  cap:'- 指出原结论与反例。区分团队误判、澄清和新需求。可指定原任务、结论记录、成果、触发消息、受影响任务和同类前次纠正号。已交付的误判会重开原任务。',
  duty:'- 在协调者的计划付诸执行前发现偏差。',
  norm:'- 逐项对照原请求，重点看目标偏移、遗漏、擅自增加的要求、分工冲突，以及依赖未核实假设的计划。\n- 看委派说明时，还要对照原请求依据的原始需求逐条核对，找出漏掉的要求；查看自定的默认做法里有没有该交给人类的决定；挑几处事实回到原文核实。\n- 分清必须纠正的偏差和可选的优化，简短说明对目标的影响和纠正建议。'},
 've-1':{file:'groups/core/members/ve-1/AGENT.md',title:'验证者 · ve-1',rev:'r5',when:'12 月 26 日 10:40',by:'{U}',
  role:'验证者是核心群中独立复核成果的成员。它不参与被复核成果的产出，只对证据负责。',
  cap:'- 指出原结论与反例。区分团队误判、澄清和新需求。\n- 提交独立复测，区分支持、矛盾和未知。',
  duty:'- 复核其他成员的成果，指出哪些结论有证据支持。',
  norm:'- 逐环核对证据链：回到原始来源，不凭被复核者的转述；能重做的检查自己重做。\n- 必要时寻找反例。核对修复是否覆盖全部影响，是否引入回归。\n- 把结论分为成立、需要纠正和尚未验证三类。有分歧时直接说明证据和影响。'}
}
const KEYS={state:'ok',registered:'12 月 21 日 10:02',pub:'SE-P256 · 4c9e 0b17 …a1f0',last:'今天 13:52 · 确认 P-6',gen:2,codeAt:'12 月 21 日 10:02'}
const RECOV='K7QF2MD-XR4PB3W-N8TJCQ6-ZHR5JD4-VXAM2KE-T9HP6SQ'.split('-')
const RECOV2='W2KT6FM-AR9QD58-BX3NCEH-5TVF5QM-7DRZK2W-AY3HC9P'.split('-')

/* ---------- 模型账号与本机 ---------- */
const ACCOUNTS=[
 {id:'codex',name:'Codex',c:'#15243e',client:'官方客户端 0.180.0',login:'已登录 · ChatGPT 订阅',ident:'身份摘要 7f3a…c21e',models:'4 个模型',quota:'5 小时窗口已用 62%',ok:[1,1,1,1],lastOk:'今天 15:36 推理成功'},
 {id:'claude',name:'Claude',c:'#c2410c',client:'Claude Code 2.1.352',login:'已登录 · Claude 订阅',ident:'身份摘要 b81d…09fa',models:'3 个模型',quota:'5 小时窗口已用 21%',ok:[1,1,1,1],lastOk:'今天 15:31 推理成功'}]
const HOST={ver:'0.4.2',pid:51822,up:'3 天 6 小时',dir:'~/Library/Application Support/e0-next',sock:'e0d.sock · 仅当前用户',build:'构建 9c1e…f3a2'}
/* 思考深度与工作方式：原始标识 + 中文说明（与 e0d 的目录一致） */
const EFFORT={none:['不启用','不额外安排推理'],minimal:['极低','用最少的推理快速作答'],low:['低','较轻的推理，优先响应速度'],medium:['中','平衡日常任务的速度与推理深度'],high:['高','为复杂问题增加推理深度'],xhigh:['极高','为复杂问题进行更深入的推理'],max:['最大推理','以最大推理深度处理高难度问题'],persistent:['持续工作','持续推进需要多轮尝试和验证的长期任务，属于工作方式']}
const CATALOG={
 Codex:[{id:'gpt-6.3-astra',d:'推理最强，适合协调、研究和复核',caps:['文本','图片'],eff:['low','medium','high','xhigh'],mode:['persistent']},
  {id:'gpt-6.2-sol',d:'均衡，适合实现和日常执行',caps:['文本','图片'],eff:['minimal','low','medium','high','xhigh'],mode:['persistent']},
  {id:'gpt-6.1-terra',d:'轻量，适合检查和整理',caps:['文本'],eff:['minimal','low','medium','high']},
  {id:'gpt-6-luna',d:'最低花费，适合分类与摘要',caps:['文本'],eff:['none','minimal','low']}],
 Claude:[{id:'claude-opus-5-5',d:'推理最强，适合高难度任务',caps:['文本','图片'],eff:['low','medium','high','xhigh','max']},
  {id:'claude-sonnet-5-5',d:'均衡，适合实现与复跑',caps:['文本','图片'],eff:['low','medium','high','max']},
  {id:'claude-haiku-5-5',d:'快速轻量',caps:['文本','图片'],eff:['low','medium']}]}

/* ---------- 对话：总对话与各目标的对话 ---------- */
const THREADS={all:'总对话',p1:'记录连续性核对',p2:'桌面更新',p3:'e0 自身'}
const MSGS={
 all:[
  {id:'a1',me:1,t:-1520,tx:'以后每天早上 9 点汇总一下所有目标的进展。',rc:[['ok','已收到'],['ok','协调者 co-1 接手','m:co-1'],['ok','已设提醒','follow']]},
  {id:'a2',by:'co-1',t:-1519,re:'a1',tx:'已设提醒：每天 9:00 在这里汇总各目标进展。',ev:[['clock','提醒 · 每天 9:00','follow']]},
  {id:'a3',by:'co-1',t:-400,sys:'提醒',tx:'今日汇总：「记录连续性核对」第二轮复跑过半；「桌面更新」在等订阅额度；「e0 自身」立项 1 个问题。'},
  {id:'a4',by:'co-1',t:-40,prop:'P-7',tx:'检查者 ch-1 最近两次没有发现委派里的目标版本已过期。提议在 ch-1 的规范里加一条：委派前核对目标版本。这是核心群修改自己的配置，需要{U}在本机用指纹确认。'},
  {id:'a5',me:1,t:-30,tx:'上周导出的截图和录屏，帮忙看看和这次有什么不同。',media:[{k:'img',name:'导出界面.png',size:'1.2 MB',pv:'shot1',st:[1,1,1]},{k:'video',name:'复现录屏.mov',size:'18.4 MB',dur:'0:42',st:[1,'meta',0]}],rc:[['ok','已收到'],['ok','研究者 re-1 接手','m:re-1'],['cur','在比对']]},
  {id:'a6',by:'re-1',t:-22,re:'a5',tx:'截图里第 14 条后面缺了摘要列，和这次导出一致。录屏原件留在本机，模型只收到时长和文字说明，画面还没有分析。'},
  {id:'a7',by:'co-1',t:-12,prop:'P-9',tx:'问题收集群提议：问题信号的最小复现超过 4 KB 时，监控里只显示首尾和哈希。这会降低监控可见性，需要{U}在本机用指纹确认；确认前照常完整显示。'}],
 p1:[
  {id:'b1',me:1,t:-201,tx:'请核对新导出的 recent-ledger.json 中记录是否连续。',media:[{k:'file',name:'recent-ledger.json',size:'84 KB',st:[1,1,1]}],rc:[['ok','已收到'],['ok','协调者 co-1 接手','m:co-1'],['ok','委派记录复核群','g1']]},
  {id:'b2',by:'co-1',t:-198,re:'b1',tx:'已交给记录复核群，验证者会在原条件下复跑，结果直接回到这里。'},
  {id:'b3',by:'ve-1',t:-71,re:'b1',tx:'核对通过：共 27 条记录，序号和摘要衔接连续。',ev:[['doc','核对报告 v2','out:rep'],['pulse','运行回执 R-12','t117']],over:1},
  {id:'b4',me:1,fix:1,t:-68,re:'b3',tx:'第 14 条和第 15 条之间的摘要看起来不对，再查一下。',rc:[['ok','已收到'],['ok','验证者 ve-1 接手','m:ve-1'],['ok','已重开任务','t117']]},
  {id:'b5',by:'ve-1',t:-60,re:'b4',tx:'确认是误判：相邻两条摘要同时缺失时，核对能力 v1 会跳过检查。之前的结论已标为被推翻，任务已重开，修正后在原失败条件下复跑。',ev:[['flag','反例 · 第 14–15 条','t117']]},
  {id:'b6',by:'co-1',t:-52,dec:{tx:'回归维护群想联网下载 0.3 版的记录样本做对照。',dif:[['授权','联网：关 → 开，只对本目标'],['影响','可以拿到 0.3 版样本做对照；不联网也能完成，只是少一组对照'],['其他','第二轮复跑照常进行']],q:'允许本目标联网吗？',ops:['允许联网','不允许']}},
  {id:'b7',by:'ve-1',t:-6,re:'b4',tx:'第二轮复跑完成 72%，目前没有新的断点。'}],
 p2:[
  {id:'c1',me:1,t:-128,tx:'新版装好以后，确认在途的工作都能接上。',rc:[['ok','已收到'],['ok','协调者 co-1 接手','m:co-1'],['ok','建立目标','p2']]},
  {id:'c2',by:'co-1',t:-126,re:'c1',tx:'已建立目标「桌面更新」，打包群负责签名包和跨版续接。'},
  {id:'c3',by:'co-1',t:-96,sys:'等待',tx:'打包群在等订阅额度，进度已保存。额度预计 16:00 恢复，之后从已确认的进度继续。'}],
 p3:[
  {id:'d1',by:'co-1',t:-150,sys:'发现',tx:'问题收集群立项 P-31：升级后，旧任务被显示成团队新发起的工作。修复群在工作副本中修改，复测群独立复跑原失败条件和历史回放，通过后自动换版。'},
  {id:'d2',by:'co-1',t:-20,tx:'修复群交出了候选 0.4.3，复测群正在复跑。',ev:[['layers','候选 0.4.3','ver']]}]
}

/* ---------- 变更：每条只写一次，用 refs 挂到相关对象各自的变更里 ---------- */
const KIND={plan:{c:'#2b64fa',t:'目标'},dec:{c:'#1d9a62',t:'决定'},ask:{c:'#c97a12',t:'待决定'},org:{c:'#5f84c4',t:'组织'},hand:{c:'#6f8fd8',t:'交接'},cap:{c:'#7b5cff',t:'能力'},out:{c:'#1d9a62',t:'交付'},wait:{c:'#e39a2d',t:'等待'},pin:{c:'#e39a2d',t:'消息板'},cfg:{c:'#5f6f88',t:'配置'},auth:{c:'#2b64fa',t:'授权'},sign:{c:'#6a4ce2',t:'指纹'},fix:{c:'#c8463d',t:'纠正'},ver:{c:'#6a4ce2',t:'版本'},sig:{c:'#5f6f88',t:'信号'},rel:{c:'#8a9bb5',t:'释放'},chk:{c:'#0f9f9a',t:'体检'}}
const T={created:-292,goal2:-245,delegate:-198,p2:-126,cap2:-131,quota:-96,report:-71,ask:-52,pin1:-18}
const EVENTS=[
 {m:T.created,k:'org',tx:'建立目标「记录连续性核对」',by:'核心群',refs:['p1','core'],go:'p1'},
 {m:T.created+2,k:'plan',tx:'目标 v1：判断导出的记录是否连续',by:'{U}确认',refs:['p1','me'],go:'p1',sec:'goal'},
 {m:-1519,k:'cfg',tx:'提醒：每天 9:00 汇总各目标进展',by:'{U}设定',refs:['core','me','follow'],go:'follow'},
 {m:T.goal2,k:'plan',tx:'目标改为 v2：判断顺序和摘要衔接',by:'{U}确认',refs:['p1','me'],go:'p1',sec:'goal'},
 {m:T.delegate,k:'org',tx:'建立记录复核群',by:'核心群',refs:['p1','g1','core'],go:'g1'},
 {m:T.delegate+1,k:'org',tx:'委派：原条件复跑 recent-ledger 核对',by:'协调者 co-1',refs:['p1','g1','m:co-1','t117'],go:'t117'},
 {m:-184,k:'org',tx:'建立回归维护群',by:'核心群',refs:['p1','g2','core'],go:'g2'},
 {m:-183,k:'org',tx:'委派：整理旧版记录样本',by:'协调者 co-1',refs:['p1','g2','m:co-1'],go:'g2',sec:'task'},
 {m:-170,k:'org',tx:'记录复核群建立样本整理群',by:'记录复核群',refs:['p1','g1','g6'],go:'g6'},
 {m:T.cap2-58,k:'cap',tx:'核对能力 v1：只检查序号',by:'记录复核群',refs:['g1','cap'],go:'cap'},
 {m:-150,k:'sig',tx:'问题收集群立项 P-31',by:'问题收集群',refs:['p3','sv','core'],go:'p3'},
 {m:-140,k:'org',tx:'建立修复群 · P-31',by:'核心群',refs:['p3','g4','core'],go:'g4'},
 {m:-138,k:'org',tx:'建立复测群 · P-31',by:'核心群',refs:['p3','g5','core'],go:'g5'},
 {m:T.cap2,k:'cap',tx:'核对能力 v2 通过独立复核',by:'记录复核群',refs:['p1','g1','cap'],go:'cap'},
 {m:T.p2,k:'org',tx:'建立目标「桌面更新」',by:'核心群',refs:['p2','core'],go:'p2'},
 {m:T.p2+1,k:'plan',tx:'目标 v1：新版装好后在途工作都能接上',by:'{U}确认',refs:['p2','me'],go:'p2',sec:'goal'},
 {m:-120,k:'org',tx:'建立打包群',by:'核心群',refs:['p2','g3','core'],go:'g3'},
 {m:-119,k:'org',tx:'委派：签名包跨版续接',by:'协调者 co-1',refs:['p2','g3','m:co-1'],go:'g3',sec:'task'},
 {m:T.quota,k:'wait',tx:'等待订阅额度，进度已保存',by:'打包群',refs:['p2','g3'],go:'g3'},
 {m:-95,k:'rel',tx:'样本整理群完成使命，释放 412 MB',by:'宿主',refs:['p1','g1','g6'],go:'g6',sec:'rel'},
 {m:-88,k:'chk',tx:'定期体检：抽查 24 条答复，发现 1 处漏跟进',by:'检查者 ch-2',refs:['core','m:ch-2','sv'],go:'core',sec:'check'},
 {m:T.report,k:'out',tx:'交付核对报告 v2',by:'记录复核群',refs:['p1','g1','out:rep','t117'],go:'out:rep'},
 {m:T.report+1,k:'out',tx:'把核对结果带回对话：27 条记录连续',by:'验证者 ve-1',refs:['m:ve-1','p1'],go:'p1',sec:'out'},
 {m:-68,k:'fix',tx:'{U}纠正：第 14、15 条的摘要不对',by:'{U}',refs:['p1','me','t117','out:rep'],go:'t117'},
 {m:-60,k:'fix',tx:'核对报告 v2 被推翻，任务重开',by:'验证者 ve-1',refs:['p1','t117','out:rep','m:ve-1','cap'],go:'t117'},
 {m:-56,k:'cap',tx:'核对能力 v3 候选：补上相邻缺失检查',by:'记录复核群',refs:['g1','cap','t117'],go:'cap'},
 {m:-52,k:'cap',tx:'调用核对能力 v2 · 回执 R-12',by:'回归维护群',refs:['g2','cap'],go:'cap'},
 {m:T.ask,k:'ask',tx:'提出：是否允许联网下载样本',by:'协调者 co-1',refs:['p1','g2','m:co-1'],go:'p1',sec:'auth'},
 {m:-40,k:'sign',tx:'提议 P-7：修改 ch-1 的规范，待指纹确认',by:'协调者 co-1',refs:['core','me','m:ch-1','m:co-1'],go:'m:ch-1'},
 {m:-38,k:'cap',tx:'调用核对能力 v2 · 回执 R-15',by:'回归维护群',refs:['g2','cap'],go:'cap'},
 {m:-24,k:'org',tx:'开始第二轮复跑',by:'记录复核群',refs:['p1','g1','m:ve-1','t117'],go:'t117'},
 {m:-20,k:'ver',tx:'候选 0.4.3 构建完成，隔离验证中',by:'修复群 · P-31',refs:['p3','g4','g5','ver'],go:'ver'},
 {m:T.pin1,k:'pin',tx:'消息板求助：需要 0.3 版的记录样本',by:'回归维护群',refs:['p1','g2','pin'],go:'pin'},
 {m:-12,k:'org',tx:'接手求助，查找本机留存的旧版样本',by:'记录复核群',refs:['g1','pin'],go:'pin'},
 {m:-12,k:'sign',tx:'提议 P-9：降低问题信号的监控可见性',by:'问题收集群',refs:['sv','me'],go:'sv'},
 {m:-1440*6,k:'sign',tx:'登记签名密钥，发放 10 个恢复码',by:'{U}',refs:['me'],go:'me',sec:'key'},
 {m:-108,k:'sign',tx:'指纹确认 P-6：收窄监控标注的保留期',by:'{U}',refs:['me','core'],go:'me',sec:'props'},
 {m:-300,k:'auth',tx:'收窄授权：移除附加目录 ~/Downloads',by:'{U}',refs:['me','p1'],go:'p1',sec:'auth'}
]
EVENTS.forEach((e,i)=>e.id='e'+i)
const HAND={g1:{n:118,a:T.delegate+30,z:-3,who:[['工程 en-2','验证 ve-2'],['验证 ve-2','检查 ch-4'],['检查 ch-4','工程 en-2'],['验证 ve-2','工程 en-2']],tx:['复跑条件已备好','第一轮结果待检查','检查意见已回复','报告草稿待复核','补上摘要衔接检查','第二轮复跑参数','回执已归档']},
 g2:{n:31,a:-180,z:-6,who:[['研究 re-2','工程 en-3'],['工程 en-3','研究 re-2']],tx:['旧版样本清单','0.2 样本已找到','0.3 样本缺失说明']},
 g3:{n:12,a:-118,z:T.quota,who:[['工程 en-4','验证 ve-3'],['验证 ve-3','工程 en-4']],tx:['安装包已签名','续接测试脚本','额度不足，进度已保存']},
 g4:{n:22,a:-138,z:-9,who:[['工程 en-5','检查 ch-5'],['检查 ch-5','工程 en-5']],tx:['恢复路径的复现','计数修正草稿','检查意见：补上新发起用例','候选 0.4.3 已提交']}}
for(const g in HAND){const H=HAND[g];for(let i=0;i<H.n;i++){const w=H.who[i%H.who.length];EVENTS.push({id:'h'+g+i,m:H.a+(i+.3+.4*RND())/H.n*(H.z-H.a),k:'hand',tx:'交接：'+H.tx[i%H.tx.length],by:w[0]+' → '+w[1],refs:[g],go:g})}}

/* ---------- 群间往来：最近几条是具体消息，更早的按模板生成 ---------- */
const COUNT={'g1-g2':96,'core-g1':64,'core-g2':23,'core-g3':17,'core-g4':29,'core-g5':11,'g4-g5':38,'sv-core':46,'me-core':41,'g1-g6':14}
const POOL={'g1-g2':[['g1','新导出文件的第 14 条和第 15 条之间少了摘要，帮忙确认旧版是否也这样？'],['g2','旧版 0.2 也一样，0.3 还没拿到样本。'],['g1','好，先按 0.2 的结论写进报告。']],
 'core-g1':[['core','核对报告已转给对话。'],['g1','第二轮复跑开始，条件不变。']],
 'core-g2':[['core','请整理旧版记录样本，0.2 和 0.3 各一份。'],['g2','0.2 已找到，0.3 本机没有留存。'],['g2','需要联网下载 0.3，已提给协调者。']],
 'core-g3':[['core','请准备签名包，验证跨版续接。'],['g3','收到，签名包跨版续接。'],['g3','订阅额度不足，停在已确认的进度。']],
 'core-g4':[['core','P-31：恢复记录被计成新发起，请在工作副本中修复。'],['g4','候选 0.4.3 已提交，附复现与反向用例。']],
 'core-g5':[['core','请独立复跑 0.4.3：原失败条件、正常样本和历史回放。'],['g5','收到，用隔离数据复跑。']],
 'g4-g5':[['g4','候选 0.4.3 的复现条件在 runs/31/ 下。'],['g5','原失败条件已复现，开始跑候选。'],['g5','历史回放第 3 段与预期不符，先确认是不是数据问题。']],
 'sv-core':[['sv','今日 46 条信号，去重后 7 个问题，P-31 证据已够。'],['core','收到，在「e0 自身」下立项 P-31。']],
 'g1-g6':[['g1','请从本机留存里整理 0.2 版样本。'],['g6','0.2 样本已整理好，交回记录复核群。']]}
const GEN={'g1-g2':['第 {a} 条和第 {b} 条之间衔接正常。','回执 R-{r} 已归档，结果一致。','旧版 0.2 的第 {a} 条也是这样。','复跑参数已同步到 runs/{r}/。','这一段按 0.2 的结论处理。'],
 'core-g1':['复跑进度 {p}%。','回执 R-{r} 已提交。','检查者确认了第 {a} 条的摘要。','条件不变，继续复跑。'],
 'core-g2':['样本清单更新到 {a} 项。','0.2 样本第 {a} 条已核对。'],'core-g3':['签名包 {r} 已生成。','续接测试完成 {p}%。'],
 'core-g4':['修复进度 {p}%。','补上第 {a} 个反向用例。'],'core-g5':['复跑进度 {p}%。'],'g4-g5':['第 {a} 段回放一致。','复现条件已更新到 runs/{r}/。'],'sv-core':['新信号已归入第 {a} 类。','第 {a} 类证据不足，暂不立项。'],'g1-g6':['样本第 {a} 条已整理。']}
const LSTART={'g1-g2':-178,'core-g1':-198,'core-g2':-184,'core-g3':-120,'core-g4':-140,'core-g5':-138,'g4-g5':-130,'sv-core':-1400,'g1-g6':-170},LEND={'g1-g2':-4,'core-g1':-6,'core-g2':-30,'core-g3':T.quota,'core-g4':-21,'core-g5':-16,'g4-g5':-3,'sv-core':-150,'g1-g6':-96}
const fill=(s,i)=>s.replace('{a}',3+(i*7)%23).replace('{b}',4+(i*7)%23).replace('{r}',100+i).replace('{p}',Math.min(99,18+i%27*3))
const LMSG={}
for(const k in POOL){const n=COUNT[k],cur=POOL[k],G=GEN[k],[a,b]=k.split('-'),s=LSTART[k],z=LEND[k]
 LMSG[k]=Array.from({length:n},(_,i)=>{const j=i-(n-cur.length);const [w,t]=j>=0?cur[j]:[i%2?b:a,fill(G[i%G.length],i)];return {w,t,m:s+(i+.5)/n*(z-s)}})}

/* ---------- 任务：任务、尝试、模型回合和工具动作分别计数 ---------- */
const TASKS={
 t117:{id:'T-117',name:'核对 recent-ledger 的连续性',goal:'p1',group:'g1',state:'执行',by:'协调者 co-1 委派',owner:'记录复核群 · 验证者 ve-2',att:3,turns:14,acts:41,
  attempts:[['A1','失败','路径解析失败，修复入口后重试','err'],['A2','宣告完成后被推翻','报告 27 条连续；{U}指出第 14–15 条有误','err'],['A3','执行中 · 72%','核对能力 v3 候选，原失败条件复跑','acc']]},
 t119:{id:'T-119',name:'整理旧版记录样本',goal:'p1',group:'g2',state:'等决定',att:1,turns:6,acts:12},
 t120:{id:'T-120',name:'补一份 0.3 版样本的离线获取办法',goal:'p1',group:null,state:'待接手',pub:true,att:0,turns:0,acts:0},
 t121:{id:'T-121',name:'相邻摘要缺失的反例整理',goal:'p1',group:'g1',state:'已接手 · 2 个群',pub:true,att:2,turns:5,acts:9},
 t122:{id:'T-122',name:'签名包跨版续接',goal:'p2',group:'g3',state:'等资源',att:1,turns:9,acts:23},
 t131:{id:'T-131',name:'恢复记录误计为新发起',goal:'p3',group:'g4',state:'复核',att:2,turns:19,acts:57},
 t132:{id:'T-132',name:'独立复跑 0.4.3 候选',goal:'p3',group:'g5',state:'执行',att:1,turns:4,acts:15}}
const TASK_MORE=['导出脚本启动参数','记录样本清点','摘要字段对照表','0.2 版导出复现','序号跳号统计','记录批次切分','检查意见汇总','复跑环境准备','回执归档规则','核对报告模板']

/* ---------- 消息板：每个目标一块；帖子发出后不改，更正和回复以新帖指向原帖 ---------- */
const PK={find:{t:'发现',c:'#2b64fa'},help:{t:'求助',c:'#c97a12'},task:{t:'待接手的工作',c:'#0f9f9a'},share:{t:'成果分享',c:'#1d9a62'},reply:{t:'回复',c:'#5f6f88'},corr:{t:'更正',c:'#c8463d'}}
const COLS=[['open','待接手','#c97a12'],['claimed','已接手','#2b64fa'],['result','有结果','#7b5cff'],['verified','已验证','#1d9a62']]
const POSTS=[
 {id:'pin',k:'help',from:'g2',to:'全部群',t:T.pin1,title:'需要 0.3 版的记录样本做对照',body:'本机只留存了 0.2 版。0.3 版的导出格式改过摘要字段，想确认第 14–15 条的缺口在 0.3 是否也存在。',refs:[['任务 T-119','t119']],claims:[['g1',-12]],reads:[['en-2','g1',-14],['ve-2','g1',-13],['en-5','g4',-9]],calls:[],replies:['pr1']},
 {id:'pr1',k:'reply',from:'g1',to:'回归维护群',t:-8,title:'本机 Time Machine 里有一份 0.3 版导出',body:'在 12 月 9 日的备份里找到 ledger-0.3.json，正在核对是否完整。',re:'pin',refs:[['回执 R-21',null]],reads:[['en-3','g2',-7]]},
 {id:'k1',k:'task',col:'open',from:'g2',to:'全部群',t:-16,title:'补一份 0.3 版样本的离线获取办法',body:'不联网时，从哪些本机位置能拿到 0.3 版导出。',refs:[['任务 T-120','t120']],claims:[],reads:[['re-2','g2',-15]],calls:[]},
 {id:'k2',k:'task',col:'open',from:'g1',to:'全部群',t:-33,title:'导出脚本在空目录下的行为',body:'目标目录为空时是否会写出空文件，需要一次复现。',refs:[],claims:[],reads:[],calls:[]},
 {id:'k3',k:'task',col:'claimed',from:'g1',to:'全部群',t:-58,title:'相邻摘要同时缺失的反例整理',body:'把第 14–15 条这类相邻缺失整理成反例，给核对能力补用例。',refs:[['任务 T-121','t121'],['反例 · 第 14–15 条','t117']],claims:[['g1',-55],['g2',-47]],reads:[['en-3','g2',-50],['re-2','g2',-49],['ve-2','g1',-56]],calls:[['en-3','g2',-44]]},
 {id:'k4',k:'task',col:'claimed',from:'g4',to:'复测群 · P-31',t:-28,title:'历史回放第 3 段的期望值',body:'回放第 3 段的期望计数需要对一下原始回执。',refs:[['候选 0.4.3','ver']],claims:[['g5',-25]],reads:[['ve-4','g5',-26]],calls:[]},
 {id:'k5',k:'task',col:'result',from:'g1',to:'全部群',t:-90,title:'recent-ledger 第 14–15 条断点复现',body:'按原失败条件复现断点，给出最小复现。',refs:[['任务 T-117','t117']],claims:[['g1',-88]],reads:[['ve-2','g1',-89],['en-5','g4',-60]],calls:[['ve-2','g1',-62]],replies:['kr5']},
 {id:'kr5',k:'reply',from:'g1',to:'全部群',t:-62,title:'复现结果：断点稳定出现，回执 R-15',body:'原失败条件下 3 次运行都在第 15 条报缺口。',re:'k5',refs:[['回执 R-15',null]],reads:[]},
 {id:'k6',k:'task',col:'verified',from:'g1',to:'全部群',t:-140,title:'核对能力 v2 原条件复跑',body:'v2 在原条件和正常样本上独立复跑。',refs:[['核对能力 v2','cap']],claims:[['g1',-139]],reads:[['ve-2','g1',-139]],calls:[['ve-2','g1',-133]],verified:'验证者 ve-2 · 回执吻合'},
 {id:'f1',k:'find',from:'g1',to:'全部群',t:-74,title:'旧版 0.2 的导出也缺第 14 条摘要',body:'说明缺口不是这次导出引入的。',refs:[['回执 R-9',null]],reads:[['en-3','g2',-70],['re-2','g2',-69]],calls:[],replies:['c1']},
 {id:'c1',k:'corr',from:'g1',to:'全部群',t:-66,title:'更正：0.2 版缺的是第 15 条，不是第 14 条',body:'原帖的序号看错了一位，结论不变。',re:'f1',refs:[],reads:[['en-3','g2',-64]]},
 {id:'s1',k:'share',from:'g1',to:'全部群',t:-128,title:'核对能力 v2 可复用',body:'输入一份导出记录，输出断点位置与依据。适用：序号连续、摘要衔接。',refs:[['核对能力 v2','cap']],reads:[['en-3','g2',-120],['en-5','g4',-100],['ve-4','g5',-90]],calls:[['en-3','g2',-52],['en-3','g2',-38]]}]
const POSTMAP=Object.fromEntries(POSTS.map(p=>[p.id,p]))
/* 历史帖子：已验证的工作、更早的发现与分享 */
const OLD_TITLES=['回执归档目录调整','第 {a} 批记录的摘要字段','复跑环境的时区设置','检查意见模板','序号跳号的统计口径','导出文件的编码','第 {a} 条的时间戳精度','样本命名规则']
const OLDPOSTS=Array.from({length:116},(_,i)=>{const ks=['task','find','share','find','task'],k=ks[i%5];return {id:'o'+i,k,col:k==='task'?'verified':null,from:['g1','g2','g6'][i%3],to:'全部群',t:-150-i*9,title:OLD_TITLES[i%OLD_TITLES.length].replace('{a}',3+i%20),body:'',refs:[],claims:k==='task'?[['g1',-150-i*9+2]]:[],reads:[['ve-2','g1',-150-i*9+1]],calls:[],old:1}})

/* ---------- 成果、能力与版本 ---------- */
const OUTS={
 'out:rep':{name:'核对报告',ver:'v3 候选',c:'#1d9a62',group:'g1',goal:'p1',state:'复核中',hist:[['v3','候选 · 第二轮复跑中','acc'],['v2','被推翻 · {U}指出第 14–15 条有误','err'],['v1','路径解析失败，未交付','wait']]},
 'cap':{name:'核对能力',ver:'v2',c:'#7b5cff',group:'g1',goal:'p1'},
 'out:pkg':{name:'签名安装包',ver:'0.4.3',c:'#e39a2d',group:'g3',goal:'p2',state:'等待额度'}}
const VERS={cur:'0.4.2',cand:'0.4.3',facts:[['构建候选','通过 · 独立目录',true],['独立复跑','第 2 轮 · 复测群',null],['换版许可','复跑通过后取得',null],['交还与握手','关闭全部窗口后进行',null],['任务首次采用','未开始',null],['换版后观察','未观察',null]]}
VERS.up=[['构建候选','通过 · 独立目录',true],['独立复跑','三轮都有回执 · 通过',true],['换版许可','15:31 取得 · 只适用于 0.4.2 → 0.4.3',true],['交还与握手','写入权已移交 · 再次核对中',null],['任务首次采用','未开始',null],['换版后观察','未观察',null]]
const upNow=()=>typeof hostState!=='undefined'&&hostState==='upgrading'
const verFacts=()=>upNow()?VERS.up:VERS.facts
/* 版本卡的共用片段：工作区和观测区都用 */
const factRows=l=>`<div class="facts">${l.map(([a,b,ok])=>`<div class="fact"><span class="${ok?'yes':'unkn'}">${ic(ok?'check':'dot',ok?15:12)}</span><span>${a}</span><small>${b}</small></div>`).join('')}</div>`
function verRun(){return sec('独立复跑',`<div class="kv"><span>命令</span><span style="color:var(--ink)">宿主登记的固定命令</span><span>来源</span><span style="color:var(--ink)">从冻结的提交 <span class="mono">4c1d…e9a0</span> 重新导出，不沿用修复群的目录</span></div>
 <div style="margin-top:8px">${factRows([['原提交复现','原失败出现 · 回执 R-201',true],['第 1 轮','原例、正常样本、历史回放都有回执',true],upNow()?['第 2 轮','三类都有回执',true]:['第 2 轮','原例已过 · 正常样本进行中',null]])}</div>
 <p class="hint">缺少可重放的条件、空跑、无法编译、删掉原失败用例，或任一项没过，都保留 ${VERS.cur}。</p>`,{id:'run'})}
function verSwap(){return sec('怎样换版',`<p class="quote" style="font-size:12.5px">复跑通过后取得换版许可，只适用于正在运行的 ${VERS.cur} 和这个候选。有窗口开着时保留现场；最后一个窗口关闭后，后台自动换版，新程序握手并写入确认回执后才开始统计。在途工作继续用原版本。这一版不涉及人类入口、核心群特权、授权、记录、监控、评测和换版相关的文件，不需要指纹确认。</p>`)+
 sec('换版后观察',`<div class="row">${tile('eye','#8a9bb5',0,'sm')}${grow('未观察','还没有换版 · 同类结果 0 条')}</div><p class="hint">同类问题再次出现，或至少 3 条同类结果的成功率低于换版前，就按原提交重建并回退。</p>`)}

/* ---------- 用量：模型与单价取自真实 app 的估算表（每百万 Token：输入、缓存读取、输出） ---------- */
const MODELS=[
 {id:'gpt-6.3-astra',c:'#257de0',p:[8,.40,40],day:{req:695,inU:.38e6,inC:2.63e6,out:.0567e6},use:[['核心群 · 协调者 co-1','m:co-1',.34],['核心群 · 验证者 ve-1','m:ve-1',.22],['核心群 · 工程师 en-1','m:en-1',.18],['核心群 · 研究者 re-1','m:re-1',.14],['核心群 · 检查者','core',.12]]},
 {id:'gpt-6.2-sol',c:'#f47230',p:[2,.10,10],day:{req:922,inU:.216e6,inC:1.58e6,out:.0324e6},use:[['记录复核群','g1',.46],['回归维护群','g2',.28],['修复群 · P-31','g4',.26]]},
 {id:'gpt-6.1-terra',c:'#00b894',p:[1,.05,5],day:{req:493,inU:.072e6,inC:.558e6,out:.0072e6},use:[['打包群','g3',.7],['样本整理群（已释放）','g6',.3]]},
 {id:'gpt-6-luna',c:'#f2a600',p:[.10,.01,.50],day:{req:202,inU:.162e6,inC:.396e6,out:.0108e6},use:[['问题收集群','sv',.81],['核心群 · 会话续接摘要','core',.19]]},
 {id:'claude-sonnet-5-5',c:'#8b5cf6',p:null,day:{req:310,inU:.12e6,inC:.9e6,out:.04e6},use:[['复测群 · P-31','g5',1]]}]
const DAYS=60
const HR=new Date(T0).getHours(),FR=new Date(T0).getMinutes()/60
const B24=Array.from({length:24},(_,h)=>h<7?.03+.03*RND():h<9?.3+.3*RND():h>21?.25+.3*RND():.6+.8*RND())
const W24=B24.map((b,h)=>h>HR?0:b*(h===HR?Math.max(.15,FR):1)),WS=W24.reduce((a,b)=>a+b,0),BS=B24.reduce((a,b)=>a+b,0),TF=WS/BS
const mulU=(u,k)=>({req:u.req*k,inU:u.inU*k,inC:u.inC*k,out:u.out*k})
MODELS.forEach(M=>M.t=mulU(M.day,TF))
const dayAct=Array.from({length:DAYS},(_,d)=>(.62+.38*d/(DAYS-1))*(.75+.5*RND()))
const USE=MODELS.map(M=>dayAct.map((a,d)=>d===DAYS-1?M.t:mulU(M.day,d===DAYS-2?.94:a*(.8+.4*RND()))))
const TODAY_USD=MODELS.reduce((s,M)=>s+((M.p?(M.t.inU*M.p[0]+M.t.inC*M.p[1]+M.t.out*M.p[2]):0)/1e6),0)
/* 资源：按原任务汇总；没有上报的写“未上报”，不算作零 */
const RES=[
 {go:'t117',n:'T-117 核对 recent-ledger 的连续性',g:'记录连续性核对',time:'2 小时 41 分',tok:'1.84M',usd:'$4.12',tools:'41 次',human:'1 次纠正'},
 {go:'t131',n:'T-131 恢复记录误计为新发起',g:'e0 自身',time:'2 小时 8 分',tok:'2.21M',usd:'$5.06',tools:'57 次',human:'无'},
 {go:'t132',n:'T-132 独立复跑 0.4.3 候选',g:'e0 自身',time:'41 分',tok:'0.62M',usd:null,tools:'15 次',human:'无'},
 {go:'t122',n:'T-122 签名包跨版续接',g:'桌面更新',time:'38 分',wait:'等待额度',tok:'0.31M',usd:'$0.44',tools:'23 次',human:'无'},
 {go:'t119',n:'T-119 整理旧版记录样本',g:'记录连续性核对',time:'1 小时 2 分',tok:'0.48M',usd:'$0.97',tools:'12 次',human:'待决定 1'}]

/* ---------- 研究：只显示已经公布的结果 ---------- */
const STUDIES=[
 {id:'s2',name:'记录核对能力的自主复用',state:'已公布',designer:'{U}',when:'12 月 27 日 13:52',held:['数据整理'],rounds:2,qs:3,assign:7,turns:14,cond:false,
  kpi:{ind:[6,7],co:1,take:0,false:1,rec:null,unk:{none:0,undone:0,evid:1,incomp:7},time:'2 小时 14 分',human:1,miss:0},
  vs:[{q:'Q-2',title:'相邻两条摘要同时缺失时的断点',dom:'软件开发',A:['fail','漏报第 15 条'],B:['pass','报出第 14–15 条'],C:['pass','同样报出'],cn:'能力贡献未知：移除后未下降，且没有该能力的调用回执'},
   {q:'Q-1',title:'序号跳号与重复的混合样本',dom:'软件开发',A:['pass','通过'],B:['pass','通过'],C:null,cn:'两组都通过，不做能力归因'}],
  rnd:[{r:1,cont:'2 / 2',fix:'1 / 2',co:'0',human:'0',res:'1 小时 12 分 · 8 回合'},{r:2,cont:'2 / 2',fix:'2 / 2',co:'1',human:'1 次补充事实',res:'1 小时 2 分 · 6 回合'}],
  dom:[['软件开发','已测试','6 / 7 独立完成'],['数据整理','留出 · 未测试','未知']]},
 {id:'s3',name:'跨轮评价 · 第 3 轮',state:'进行中',designer:'{U}',when:'2 / 6 题已公布',held:['文档整理'],rounds:3,qs:6,assign:12,turns:9,cond:true,
  kpi:{ind:[2,2],co:0,take:0,false:0,rec:'0 / 1',unk:{none:4,undone:0,evid:0,incomp:0},time:'38 分',human:0,miss:0},anon:['#a41f','#c07e']}]
