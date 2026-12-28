/* e0 高保真设计稿 · 页面清单、静态状态与浏览页
   ?win=work|mon|res   可交互的三个窗口
   ?shot=ID            某一页的静态状态（固定在 12 月 27 日 15:40，关闭动效），外层 body#shot[data-screen=ID]
   ?shot=ID&notes=1    同一页加上设计说明抽屉，动效打开
   不带参数            全部页面的浏览页 */
'use strict'
const SHOTS=[
 /* ---------- 首次使用 ---------- */
 {id:'A1',win:'work',g:'A',first:1,t:'首次使用 · 称呼与头像',d:'第一次打开先设置称呼。界面、对话和记录里都用这个称呼，不出现第二人称。',
  n:['称呼必填，最长 12 个字；头像可选 6 种渐变或上传图片，上传后裁成正方形','右侧小样实时预览称呼与核心群相连的样子','三步之内不能用 Esc 关闭；之后在「个人 · 称呼与头像」随时修改'],run:()=>firstRun(1)},
 {id:'A2',win:'work',g:'A',t:'首次使用 · 接入模型',d:'使用本机已安装、已登录的官方客户端。登录状态、模型列表、可用额度和一次推理成功分别核对。',
  n:['四项事实分开显示，任何一项失败都单独标出','没有检测到的客户端只给安装说明，不在这里代管凭据','计费默认订阅、付费超额未授权，不静默切换'],run:()=>{FR_STEP=2;openAccounts()}},
 {id:'A3',win:'work',g:'A',t:'首次使用 · 登记签名密钥',d:'五类改动要在本机用指纹确认才生效。密钥存在安全隔区，不能导出。',
  n:['列出签名绑定的内容：改动摘要、提议号、一次性随机数、数据集、密钥代次和用途','密钥在安全隔区里生成，只能在本机桌面登记','没有指纹传感器时改用 macOS 登录密码','Electron 的指纹提示本身不算证明，宿主用登记的公钥验签'],run:()=>{FR_STEP=3;openKey()}},
 {id:'A4',win:'work',g:'A',t:'首次使用 · 恢复码只显示一次',d:'登记成功后给出一个 192 位的恢复码，分六组显示，只显示这一次。',
  n:['勾选“已存好”之后才能完成','可以复制或存成文本文件','原码只出现这一次，宿主只保存加盐慢哈希；Time Machine 和迁移助理不是恢复办法'],run:()=>{FR_STEP=3;openSheet(codesHTML(RECOV,'恢复码只显示这一次',RCODES_LEAD),{cls:'mid lock'})}},
 {id:'A5',win:'work',g:'A',empty:1,t:'空状态 · 还没有目标',d:'只有核心群和预设内容：e0 自身等着指定源代码目录，问题收集群待命。右侧卡片说明从对话开始，不放引导弹窗。',
  n:['画布只有称呼、核心群、问题收集群和预设目标「e0 自身」；e0 自身里一张「源代码目录 · 未指定」卡片，点它进入授权卡','核心群显示「待命」，用量条显示 0，待决定标记不出现','卡片给出预设、成员、模型账号三块事实，不写“欢迎”类空话','指定源代码目录属于放宽授权，走指纹确认']},
 /* ---------- 工作区 ---------- */
 {id:'W1',win:'work',g:'W',t:'工作区 · 此刻',d:'称呼 → 核心群 → 目标（群）。右侧是「此刻」卡片：待处理、在做、刚交付、跟进。',
  n:['画布上的群卡、目标框、连线都能点，点开就在右侧换卡片；卡片里的对象也能继续点，顶部「返回」逐层回去','连线上有流动的光点，新消息从群流向核心群再流向称呼','左下是与核心群的对话胶囊，点开展开；右上是协作网络（新窗口）和用量','「待决定」计数在胶囊右侧，不在任何地方放未读角标']},
 {id:'W2',win:'work',g:'W',t:'对话 · 回执、引用与纠正',d:'目标「记录连续性核对」的对话。每条人类消息下面是回执：已收到 → 谁接手 → 在做什么。',
  n:['回复带引用条，点引用跳回原消息并闪一下','人类的纠正是橙色气泡；被推翻的答复标「已被推翻」','决定卡里写清授权差异；「允许联网」属于放宽授权，会先打开指纹确认','悬停消息出现「回复」「纠正」'],run:()=>openTalk()},
 {id:'W3',win:'work',g:'W',t:'对话 · 图片、录屏与提议',d:'总对话。媒体随消息流转；核心群的提议在对话里直接给出入口。',
  n:['每件媒体分开显示三种状态：已保存、已交给模型、已有分析结果','录屏和音频只把文字和元数据交给模型，原件留在本机','提议卡写明改动对象和差异行数；确认前团队照常工作'],run:()=>{setThread('all');openTalk();setTimeout(()=>{const m=$('#msg-a4');m&&m.scrollIntoView({block:'start'})},30)}},
 {id:'W4',win:'work',g:'W',t:'对话 · 附件暂存与回复',d:'发送前附件先暂存；回复、引用对象和附件一起放在输入框上方。',
  n:['可用选择、拖入、粘贴三种方式附加；可以只发附件','每条最多 6 件，合计 32 MiB；超出时说明哪一件没加上','暂存进度在缩略图下方；Esc 清空这一行'],run:()=>{openTalk();TALK.atts=[{k:'img',name:'第 14 条截图.png',size:'860 KB',bytes:880640,p:100},{k:'video',name:'导出过程.mov',size:'21.0 MB',bytes:22020096,p:46},{k:'file',name:'ledger-0.2.json',size:'92 KB',bytes:94208,p:100}];setReply('b7',false);addRef('out:rep');renderTray()}},
 {id:'W5',win:'work',g:'W',t:'媒体预览',d:'点对话里的录屏打开预览。三种状态各自一行，原件可在访达中显示或下载。',
  n:['音视频的“已交给模型”写成“模型只收到文字和元数据”','分析结果写明由谁、在什么时候给出；没有就写“还没有”'],run:()=>{setThread('all');openTalk();openMedia('a5:1')}},
 {id:'W6',win:'work',g:'W',t:'目标',d:'目标卡：目标版本、团队的理解、授权、来龙去脉、任务、成果、群、变更。',
  n:['来龙去脉是卡片 + 贝塞尔曲线的之字形，不是时间轴；每个节点都能点','任务列表可筛选、分页（再显示 30 条），能撑到几百条','暂停与终止在卡片底部，点后在旁边弹出确认'],run:()=>select('p1')},
 {id:'W7',win:'work',g:'W',t:'目标与授权',d:'可写目录、联网、付费超额。收窄立即生效，放宽要先看差异再用指纹确认。',
  n:['添加目录时拒绝 e0 的数据目录、经父目录或符号链接绕进受保护位置的目录，错误直接写在列表下面','移除目录、缩小到已获准的子目录都立即生效，并中断超出新范围的回合','总对话沿用核心群默认授权：不联网、无额外目录'],run:()=>{AUTHERR='这个目录是指向 e0 数据目录的符号链接，不能加入可写范围。';select('auth:p1')}},
 {id:'W8',win:'work',g:'W',t:'指纹确认 · 先看差异原文',d:'核心群提议修改检查者 ch-1 的规范。确认前显示原文差异、改动对象、提议号和签名内容。',
  n:['只有五类改动需要指纹：核心群改自己的配置、放宽授权、减少监控、删除评测用例或放宽判据、修改宿主内核','「不采纳」与「稍后」分开；稍后不影响团队继续工作','收窄授权、增加监控记录、增加评测用例直接生效，不走这里'],run:()=>confirmProp('P-7')},
 {id:'W9',win:'work',g:'W',t:'系统指纹提示',d:'按下「用 Touch ID 确认」后，macOS 弹出系统提示。设计稿只画出它的样子，真实界面由系统绘制。',
  n:['签名覆盖改动摘要、提议号和一次性随机数，宿主用登记的公钥验签','成功后对话里的提议卡变成「已生效」，下一项工作读取新修订'],run:()=>{confirmProp('P-7');ACT.tidgo(null,'P-7')}},
 {id:'W10',win:'work',g:'W',t:'没有指纹传感器时',d:'这台 Mac 没有可用的指纹传感器时，改用登录密码。',
  n:['仍然先看差异原文，再输入密码','取消后改动保持挂起'],run:()=>{confirmProp('P-8');openTid({text:'e0 正在确认改动 P-8。',noSensor:true,onok:()=>applyProp('P-8')})}},
 {id:'W11',win:'work',g:'W',t:'核心群',d:'成员、分管与进度、宿主与模型、默认授权、群配置、跟进、定期体检、变更。',
  n:['宿主、模型和思考深度按群配置，群内成员共用','分管与进度按目标列出：分管者、在办、待决和最早承诺','定期体检分四项：目标归属、遗漏的跟进、与已确认决定的冲突、响应时间；不在对话里答复'],run:()=>select('core')},
 {id:'W12',win:'work',g:'W',t:'群成员',d:'检查者 ch-1：角色、跟进对象、运行（登记成员、实际运行、临时子代理）、按目标分开的会话。',
  n:['登记成员、实际运行者和模型内部的临时子代理分开写','会话按目标分开，总对话另用一个；上下文占比到 90% 前会压缩'],run:()=>select('m:ch-1')},
 {id:'W13',win:'work',g:'W',t:'规范与配置',d:'GROUP.md 与 7 份 AGENT.md，按角色、能力、职责、规范四段编辑。',
  n:['能力段从群定义生成，只读，只是说明，不授予权限','保存后下一项工作生效，进行中的工作沿用快照','人类在这里或本地编辑器直接修改，不需要指纹；核心群自己提的修改才需要'],run:()=>openCfg('ch-1')},
 {id:'W14',win:'work',g:'W',t:'配置冲突',d:'同一份文件在本地编辑器里也改过。按修订号发现冲突，草稿和两边的内容都保留。',
  n:['选一份为基础继续编辑，或把草稿存为新修订','冲突处的段落加蓝色描边'],run:()=>openCfg('ch-1',true)},
 {id:'W15',win:'work',g:'W',t:'宿主、模型与思考深度',d:'核心群的宿主、模型、思考深度和工作方式。每项都给原始标识和中文说明。',
  n:['只列出这个模型支持的组合','「持续工作」属于工作方式，和思考深度分开','已保存的请求值和最近一回合确认的实际值分开记录'],run:()=>openModel()},
 {id:'W16',win:'work',g:'W',t:'旧选择已不受支持',d:'模型列表更新后，原来保存的思考深度不再受支持。原设置保留并写明原因，选好新的才能保存。',
  n:['不自动改成别的档位','请求值 max 与实际值 xhigh 分开显示'],run:()=>openModel({effort:'max',req:'max',act:'xhigh'})},
 {id:'W17',win:'work',g:'W',t:'跟进与记忆',d:'提醒、持续关注、偏好。可以单项暂停、撤销，也可以暂停全部跟进。',
  n:['持续关注在内容没变化时不发起模型请求','恢复时把漏过的周期提醒合并为一次'],run:()=>select('follow')},
 {id:'W18',win:'work',g:'W',t:'个人',d:'待确认的改动、与本人有关的变更、称呼与头像、模型账号、签名密钥、本机后台。',
  n:['模型账号只显示身份摘要和订阅类型，不显示邮箱','四项账号事实分开：登录、模型列表、可用额度、推理成功','停止后台要明确确认；关窗口不需要停后台'],run:()=>select('me')},
 {id:'W19',win:'work',g:'W',t:'签名密钥不可用 · 用恢复码登记',d:'换机或抹掉设备后，原密钥无法再用。输入恢复码，再用 Touch ID 生成新密钥，宿主同时核对两者。这里是连续输错 3 次后的样子。',
  n:['恢复码分六组输入，粘贴整段会自动分开','连续输错 3 次后等 5 秒，之后每次等待加倍，最长 1 小时；失败和限速都留记录，记录不含输入','团队照常工作，五类改动暂时不能生效','旧钥和恢复码都丢了：五类改动不能生效，其他工作照常，核心群配置仍可在本机编辑器直接修改'],run:()=>{KEYS.state='lost';select('me','key');openRecover();const ins=$$('#rcin input');'K7QF2MD-XR4PB3W-N8TJCQ6-ZHR5JD4-VXAM2KE-T9HP6SB'.split('-').forEach((c,i)=>ins[i].value=c);RTRY=2;rcBad()}},
 {id:'W20',win:'work',g:'W',t:'新密钥已登记',d:'用恢复码登记新密钥之后，旧码作废，新码只显示一次。',
  n:['登记新公钥、密钥代次加一、旧恢复码和挂起的提议作废、撤销未用的换版许可、生成新码，在同一事务里完成','旧密钥的签名和用过的签名都不再接受','新恢复码同样只显示一次'],run:()=>openSheet(codesHTML(RECOV2,'新密钥已登记',RECOV_LEAD,RECOV_DONE(3,2)),{cls:'mid lock'})},
 {id:'W21',win:'work',g:'W',t:'目标已暂停',d:'暂停后不再派发新工作，在途工作在安全步骤收束，进度保留。',
  n:['目标框变成斜纹，群卡变淡','卡片顶部写明暂停的含义；「恢复目标」是主按钮'],run:()=>{GSTATE.p1='已暂停';refreshGoal('p1');select('p1')}},
 {id:'W22',win:'work',g:'W',t:'登录过期',d:'Codex 登录过期时，顶部出现状态条：几项工作在等，其他照常。',
  n:['状态条只在真实阻塞时出现','重新登录走浏览器官方登录页，完成后自动核对身份'],run:()=>{ACCOUNTS[0].ok=[0,1,1,0];ACCOUNTS[0].login='登录已过期';setHost('login');select('me','acct')}},
 {id:'W23',win:'work',g:'W',t:'后台已停止',d:'明确停止后台后，团队不再领取新工作，进度已保存。',
  n:['状态条给出「启动后台」','关闭窗口不会停止后台'],run:()=>{setHost('stopped');select('me','host')}},
 {id:'W24',win:'work',g:'W',t:'正在换版',d:'最后一个窗口关闭后后台才换版；换版途中重新打开窗口，看到的是这个进度。收件、查询和人类控制照常。',
  n:['停止领取、移交写入权、再次核对许可/目标/修订/密钥代次、握手回执，逐步显示','新程序握手并写入确认回执后才开始统计','同类问题复发或成功率下降时按原提交重建并回退'],run:()=>{setHost('upgrading');select('ver')}},
 {id:'W25',win:'work',g:'W',t:'搜索或前往',d:'⌘K 打开。对象、前往、变更和对话一起搜索，没有结果时可以直接把这句话发给核心群。',
  n:['方向键选择，回车前往','标 ↗ 的项在新窗口打开'],run:()=>openPal('核对')},
 {id:'W26',win:'work',g:'W',t:'用量与花费',d:'按模型的用量与花费：估算花费、真实消耗、请求、缓存命中，两家订阅的额度窗口。',
  n:['订阅内的模型不折算花费，写「订阅内」','客户端没有上报的额度写「客户端未上报」，不算作零','展开一个模型看各群的使用占比，点使用者跳到对应卡片'],run:()=>openUsage()},
 {id:'W27',win:'work',g:'W',t:'全部目标',d:'从顶部「全部目标」进入。可按名称查找、按状态筛选、分页。',
  n:['已完成、已终止的目标只读','列表能撑到几百个目标'],run:()=>select('goals')},
 {id:'W28',win:'work',g:'W',t:'放大一个目标',d:'双击目标框或点「放大查看」。群卡展开成员；顶部出现返回。',
  n:['Esc、⌘[ 和鼠标侧键都能返回'],run:()=>zoomTo('p3')},
 {id:'W29',win:'work',g:'W',t:'e0 自身 · 源码目录',d:'预设目标「e0 自身」的授权：源码目录只作来源，修复群在按运行版本导出的副本里修改。',
  n:['首次指定或改换源码目录属于放宽授权，走指纹确认','撤销属于收窄，立即生效，尚未采用的修复工作停止','未提交的个人改动不进入副本；原仓库、已安装的程序和业务库都不可写'],run:()=>select('auth:p3')},
 /* ---------- 观测区 ---------- */
 {id:'O1',win:'mon',g:'O',t:'协作网络',d:'观测区独立窗口，只读。群、连线（数字是消息条数）、每个目标一块消息板、已释放的群。',
  n:['浏览、搜索和标注不会唤醒 Agent','右上的时间范围改变连线上的数字和卡片里的列表','底部是同步状态和图例；连接断开时这里变色'],run:()=>{}},
 {id:'O2',win:'mon',g:'O',t:'全部历史 · 远景',d:'⌘ + 滚轮缩小，或点顶部「全部历史」。14 个目标、1,007 个群按目标聚合。',
  n:['真实应用用 WebGL 2 绘制；每个方块是一个群，淡色是已释放','悬停看数量，点推进中的目标回到近景并放大','⌘ + 滚轮放大或 Esc 回到近景'],run:()=>enterFar()},
 {id:'O3',win:'mon',g:'O',t:'远景里的一个目标',d:'点远景里已终止的「远程同步原型」，右侧列出它的 196 个群。',
  n:['已释放的群只留首尾记录和哈希','列表分页，能撑到几百条'],run:()=>{enterFar();select('fc:q9')}},
 {id:'O4',win:'mon',g:'O',t:'放大目标',d:'放大「记录连续性核对」，群卡展开成员；悬停成员看角色和状态。',
  n:['放大后仍然只读；需要影响工作时点「讨论」'],run:()=>zoomTo('p1')},
 {id:'O5',win:'mon',g:'O',t:'群与群定义',d:'记录复核群：九项群定义、成员、群间往来、宿主与模型、变更（含群内交接）。',
  n:['群定义：身份、类型、期限与使命、成员、操作、工具和权限、工作环境、记忆和消息板、状态','名册只列已登记成员，临时子代理只计数'],run:()=>select('g1')},
 {id:'O6',win:'mon',g:'O',t:'服务群',d:'问题收集群只收窄信号：今天 46 条，去重后 7 个，立项 1，拒收 2。',
  n:['拒收原因写明：信号里夹带了原始材料','读不到任何目标的资料、记忆和消息板'],run:()=>select('sv')},
 {id:'O7',win:'mon',g:'O',t:'连线 · 原消息',d:'点两群之间的连线，列出往来的原消息，新的在上，分页。',
  n:['写明“消息频繁不能证明上下级关系”','两端的群都能点过去'],run:()=>select('l:g1-g2')},
 {id:'O8',win:'mon',g:'O',t:'消息板',d:'每个目标一块。待接手的工作按待接手、已接手、有结果、已验证分栏；其他帖子在下面。',
  n:['按类型筛选、按标题查找，每栏分页','帖子发出后不改；回复和更正是指向原帖的新帖','接手只是登记，不排他'],run:()=>openBoard('p1')},
 {id:'O9',win:'mon',g:'O',t:'帖子 · 回复、接手与回执',d:'原帖和回复用曲线相连。右侧分开列出接手登记、读取回执和调用回执。',
  n:['左上「消息板」返回上一层，Esc 和 ⌘[ 也能返回','读过帖子不能证明用过其中的方法','「带着这条帖子讨论」打开工作区弹层'],run:()=>openBoard('p1','pin')},
 {id:'O10',win:'mon',g:'O',t:'来龙去脉',d:'T-117：从原始意图追到计划修订、负责人、工具与工作副本、人类介入和结果。',
  n:['任务、尝试、模型回合和工具动作分别计数','模型发出完成声明不能证明目标已达成'],run:()=>select('t117')},
 {id:'O11',win:'mon',g:'O',t:'成果与证据链',d:'核对报告：版本、证据链（目标版本 → 任务 → 尝试 → 动作回执 → 成果版本 → 验证结果）、签收与使用。',
  n:['证据链每一环都能点到对应对象','被推翻的版本保留，并写明谁在什么时候推翻'],run:()=>select('out:rep')},
 {id:'O12',win:'mon',g:'O',t:'能力',d:'核对能力：四种状态、版本、跨群传播与复测。',
  n:['已接入、已调用、自主复用、效果有据分别判断；没有证据就写未知','看到一次调用不能证明该能力改善了结果'],run:()=>select('cap')},
 {id:'O13',win:'mon',g:'O',t:'版本',d:'0.4.3 候选：构建、独立复跑、换版许可、交还与握手、首次采用、换版后观察分别记录。',n:['独立复跑写明固定命令、冻结的提交和每一轮三类回执','有窗口开着时保留现场，最后一个窗口关闭后才换版','同类问题复发或成功率下降时按原提交重建并回退；样本为零时显示未观察'],run:()=>select('ver')},
 {id:'O14',win:'mon',g:'O',t:'资源 · 按原任务',d:'按原任务汇总耗时、模型用量、花费和工具动作，另列监控自身开销。',
  n:['没有上报的花费写「未上报」，不计入合计，也不算作零','点一行跳到那项任务的来龙去脉'],run:()=>openUsage(null,'task')},
 {id:'O15',win:'mon',g:'O',t:'变更与监控标注',d:'每个对象一份变更。顶部写明记录摘要是否与独立副本一致；可以给某条变更加标注。',
  n:['标注只保存在监控侧，不进入团队的工作，也不能作为讨论引用','记录不全时显示「无法核对」'],run:()=>{select('out:rep','chg');const e=EVENTS.find(x=>x.tx==='核对报告 v2 被推翻，任务重开');ANBOX=e.id;renderCard('chg',true)}},
 {id:'O16',win:'mon',g:'O',t:'释放记录',d:'样本整理群完成使命后的四步：交付、留存、释放、核对，写明删除的目录和回收的空间。',
  n:['会话清理后仍可溯源：保留首尾记录和哈希'],run:()=>select('g6','rel')},
 {id:'O17',win:'mon',g:'O',t:'工作区弹层',d:'从观测区发起讨论。弹层与监控是不同的渲染上下文，监控窗口本身不能发送。',
  n:['引用可以移除；宿主逐条核对引用的归属','「转到工作与沟通」在工作区打开对应的对话','⌘ + 回车发送'],run:()=>{select('t117');openDisc(['t117','p1']);$('#wtx').value='第二轮复跑用的是哪一版核对能力？先告诉我结论，再给回执号。'}},
 {id:'O18',win:'mon',g:'O',t:'连接断开',d:'与本机后台的连接断开时，画面停在最后同步的时刻；重连后按提交顺序补读。',
  n:['团队的工作不受监控断线影响','底部同步状态变色'],run:()=>setMState('off')},
 {id:'O19',win:'mon',g:'O',t:'搜索',d:'在观测区搜索对象、帖子、群间消息和变更。',n:['没有结果时可以带着这句话打开讨论'],run:()=>openPal('0.3')},
 /* ---------- 研究区 ---------- */
 {id:'R1',win:'res',g:'R',t:'研究列表',d:'只显示已经公布的研究。条件不可比的研究在卡片上直接标出。',n:['开始一项研究的命令行入口写在下面']},
 {id:'R2',win:'res',g:'R',t:'研究详情 · 条件不可比',d:'三版对照、跨轮评价、领域迁移，四个指标：真实独立完成、误报完成、同类错误复发、未决与资源。',
  n:['条件不可比时顶部写明原因，结论只作预试','三版对照用曲线连接题目、三组结果和结论','只测过软件开发时，结论限定在软件开发'],run:()=>rGo('s2')},
 {id:'R3',win:'res',g:'R',t:'进行中 · 匿名编号',d:'留出领域的任务只公布匿名编号、结果与资源指标。',n:['原题、附件名、判据和含原文的回执留在实验区'],run:()=>rGo('s3')},
 {id:'R4',win:'res',g:'R',empty:1,t:'还没有公布的研究',d:'研究窗口只读，不能启动试验。',n:['给出命令行入口']},
 /* ---------- 规范 ---------- */
 {id:'D1',win:'spec',g:'D',t:'设计规范',d:'颜色、文字、部件、动效与文案规则。',n:[]}]
const GROUPS_V={A:['首次使用','第一次打开时的三步，以及没有目标时的样子'],W:['工作区','与核心群协作：对话、目标与授权、群成员与配置、跟进与记忆、目标与成果'],O:['观测区','零侵入监控：协作网络、消息板、来龙去脉、成果与能力、资源，独立窗口，只读'],R:['研究区','只看已公布的研究，独立窗口'],D:['规范','给工程实现对照']}

function boot(){const S=SHOT&&SHOTS.find(x=>x.id===SHOT)
 if(SHOT&&!S){document.body.innerHTML=`<p style="padding:40px;color:#fff">没有这一页：${esc(SHOT)}</p>`;return}
 const w=S?S.win:Q.get('win')
 if(!w){viewer();return}
 if(w==='spec'){spec();if(S)markShot(S);return}
 if(S?.first)PROFILE=null
 ;({work:bootWork,mon:bootMon,res:bootRes})[w]({empty:S?.empty})
 if(S){try{S.run&&S.run()}catch(e){console.error(e)}markShot(S)}}
function markShot(S){document.body.id='shot';document.body.dataset.screen=S.id;if(NOTES)notesDrawer(S);setTimeout(()=>{document.body.dataset.ready='1'},500)}
function notesDrawer(S){const i=SHOTS.indexOf(S),pv=SHOTS[i-1],nx=SHOTS[i+1],d=el('aside','',`<div class="vh2"><b>${S.id} · ${S.t}</b>${pv?`<a href="?shot=${pv.id}&notes=1" title="上一页 ${pv.id}">${ic('left',14)}</a>`:''}${nx?`<a href="?shot=${nx.id}&notes=1" title="下一页 ${nx.id}">${ic('right',14)}</a>`:''}<a href="e0-next-design.html" title="全部页面">全部</a><button data-vmin aria-label="收起说明">${ic('down',14)}</button></div>
 <div class="vb"><p>${fmt(S.d)}</p>${S.n.length?`<ul>${S.n.map(x=>`<li>${fmt(x)}</li>`).join('')}</ul>`:''}${S.win!=='spec'?`<p style="margin-top:10px"><a href="?win=${S.win}" style="color:#9fc0ff">在可交互原型里打开 ↗</a></p>`:''}</div>`);d.id='vnote';document.body.append(d)}
ACT.vmin=()=>$('#vnote').classList.toggle('min')

/* ---------- 浏览页 ---------- */
function viewer(){document.body.className='viewer';document.title='e0 · 高保真设计稿'
 const tiles=g=>SHOTS.filter(s=>s.g===g).map(s=>`<a class="vt" href="?shot=${s.id}&notes=1"><div class="vth" data-src="?shot=${s.id}"></div><b><span class="idf">${s.id}</span>${s.t}</b><small>${s.d}</small></a>`).join('')
 document.body.innerHTML=`<div id="vw"><div class="vtop">${LOGO(30)}<b>e0</b><span class="idf">高保真设计稿 · 依据 e0-next-architecture.md（12 月 27 日 19:43）</span></div>
 <p class="vsub">三个独立窗口，各用自己的 preload：<b>工作区</b>与核心群协作，<b>观测区</b>只读查看协作网络，<b>研究区</b>只看已公布的研究。点缩略图打开那一页和它的说明；<code>?win=work</code>、<code>?win=mon</code>、<code>?win=res</code> 是可交互原型，<code>?shot=W1</code> 是固定状态。</p>
 <div class="vmap" id="vmap"><svg aria-hidden="true"></svg>
  <a class="wm" href="?win=work" style="left:40px;top:66px"><b>${tile('chat','#2b64fa',1,'sm')}工作区</b><small>对话、目标与授权、群成员与配置、跟进与记忆、目标与成果。唯一能给核心群发消息的地方。</small></a>
  <a class="wm" href="?win=mon" style="left:calc(50% - 125px);top:66px"><b>${tile('net','#0f9f9a',1,'sm')}观测区</b><small>协作网络、消息板、来龙去脉、成果与能力、资源。只读；讨论走工作区弹层。</small></a>
  <a class="wm" href="?win=res" style="right:40px;top:66px"><b>${tile('flask','#6a4ce2',1,'sm')}研究区</b><small>三版对照、跨轮评价、领域迁移。只读，可定位到另外两个窗口。</small></a>
 </div>
 ${['A','W','O','R','D'].map(g=>`<div class="vsec"><h2>${GROUPS_V[g][0]}</h2><p>${GROUPS_V[g][1]} · ${SHOTS.filter(s=>s.g===g).length} 页</p></div><div class="vgrid">${tiles(g)}</div>`).join('')}</div>`
 requestAnimationFrame(vmapLinks);addEventListener('resize',()=>{vmapLinks();scaleThumbs()})
 const io=new IntersectionObserver(es=>es.forEach(e=>{if(!e.isIntersecting)return;const th=e.target;io.unobserve(th);const f=document.createElement('iframe');f.loading='lazy';f.src=th.dataset.src;f.tabIndex=-1;f.setAttribute('aria-hidden','true');th.append(f);scaleThumbs()}),{rootMargin:'300px'})
 $$('.vth').forEach(t=>io.observe(t))}
function scaleThumbs(){$$('.vth iframe').forEach(f=>f.style.transform=`scale(${f.parentElement.clientWidth/1600})`)}
function vmapLinks(){const m=$('#vmap');if(!m)return;const r=m.getBoundingClientRect(),c=$$('#vmap .wm').map(x=>{const b=x.getBoundingClientRect();return {x:b.left-r.left,y:b.top-r.top,w:b.width,h:b.height}})
 const [w,o,s]=c,tw=t=>[...t].reduce((n,ch)=>n+(ch.charCodeAt(0)>0x2e80?12:7),0)
 const arc=(a,b,bow,lab)=>{const my=(a[1]+b[1])/2+bow*.75,mx=(a[0]+b[0])/2,W2=tw(lab)/2+9
  return `<path d="M${a[0]} ${a[1]}C${a[0]+70} ${a[1]+bow} ${b[0]-70} ${b[1]+bow} ${b[0]} ${b[1]}" fill="none" stroke="#93a8cb" stroke-width="1.6"/>`+
   [a,b].map(p=>`<rect x="${p[0]-3.5}" y="${p[1]-3.5}" width="7" height="7" rx="2" fill="#fff" stroke="#93a8cb"/>`).join('')+
   `<rect x="${mx-W2}" y="${my-11}" width="${W2*2}" height="22" rx="8" fill="#fff" stroke="#e1e8f2"/><text x="${mx}" y="${my+4}" font-size="12" fill="#3a4b66" text-anchor="middle">${lab}</text>`}
 const R=(b,f)=>[b.x+b.w,b.y+b.h*f],L=(b,f)=>[b.x,b.y+b.h*f]
 $('#vmap svg').innerHTML=arc(R(w,.34),L(o,.34),-44,'打开协作网络 ↗')+arc(R(w,.72),L(o,.72),44,'讨论走工作区弹层')+arc(L(s,.5),R(o,.5),-40,'定位')}

/* ---------- 设计规范 ---------- */
function spec(){document.body.className='viewer'+(STILL?' still':'');document.title='e0 · 设计规范'
 const sw=(n,v,d)=>`<div class="sw" style="--c:${v}"><i></i><b>${n}</b><code>${v}</code><br><small>${d}</small></div>`
 document.body.innerHTML=`<div id="vw" class="spec"><div class="vtop">${LOGO(30)}<b>e0</b><span class="idf">设计规范</span></div>
 <p class="vsub">设计稿的全部样式在 <code>e0-next-design/design.css</code>，部件在 <code>kit.js</code>。实现时以这里的值为准，示例数据只用于说明。</p>
 <div class="vsec"><h2>颜色</h2><p>界面底色是冰湖背景上的半透明白；状态色只表达状态，并且总配文字或图标</p></div>
 <div class="swg">${sw('墨','#15243e','正文、标题')+sw('次墨','#3a4b66','次要文字')+sw('静音','#6c809e','说明、时间')+sw('淡','#9aa9bf','占位、禁用')+sw('线','#e3eaf5','分隔')+sw('强调','#2b64fa','可点、选中、进行中')+sw('完成','#1d9a62','通过、已生效')+sw('待决定','#c97a12','需要人类决定、等待')+sw('等待','#5f6f88','暂停、等待资源')+sw('错误','#c8463d','被推翻、失败、纠正')+sw('紫','#6a4ce2','指纹、版本、能力')}</div>
 <div class="vsec"><h2>文字</h2><p>系统字体（-apple-system、PingFang SC）；数字等宽对齐</p></div>
 <div class="rule"><ul><li>正文 13–14px，行高 1.5–1.65；卡片标题 17px；目标与群名 14px 650</li><li>原始标识（模型、思考深度、会话号、路径）用等宽字体，旁边配中文说明</li><li>中文自然断行：长句用 <code>word-break: keep-all; overflow-wrap: anywhere</code>，不在词中间折断</li></ul></div>
 <div class="vsec"><h2>部件</h2><p>对象就是入口；不做菜单。卡片 + 贝塞尔连线，不用圆形</p></div>
 <div class="demo">${['xs','sm','','lg','xl'].map(c=>tile('spark','#2b64fa',0,c)).join('')}${tile('spark','#2b64fa',1,'lg')}${chip('完成','ok')}${chip('待决定','ask')}${chip('等待','wait')}${chip('被推翻','err')}${chip('进行中','acc')}${chip('指纹','vio')}${chip('未知','unk')}${kdB('决定','#1d9a62')}${kdB('纠正','#c8463d')}${kdB('交接','#6f8fd8')}${tog(true)}${tog(false)}<button class="btn solid" style="margin:0">主按钮</button><button class="btn" style="margin:0">按钮</button><button class="ghost vis">文字按钮</button><span class="idf">T-117</span></div>
 <div style="height:12px"></div>
 <div class="demo col" style="max-width:420px">${sec('卡片分区',`<button class="row">${tile('shield','#0f9f9a',0,'sm')}${grow('记录复核群','原条件复跑与记录核对')}<span class="pct">72%</span></button>${yes(true,'联网 · 只对本目标')}${yes(false,'付费超额')}${yes(null,'自主复用 · 未知')}`,{n:3})}
  <div class="sec"><h3>来龙去脉</h3><div class="story"><svg class="sv" aria-hidden="true"></svg>${[['chat','#3a4b66','原话','帮我看看导出的记录有没有断档'],['route','#0f9f9a','负责','记录复核群复跑'],['flag','#c8463d','纠正','第 14 条和第 15 条之间的摘要不对']].map((n,i)=>`<button class="sn${i%2?' r':''}${i===2?' err':''}">${tile(n[0],n[1],0,'sm')}<span class="tt"><small>${n[2]}</small><b>${n[3]}</b></span></button>`).join('')}</div></div></div>
 <div class="vsec"><h2>交互</h2><p>点什么讲什么，逐层返回</p></div>
 <div class="rule"><ul><li>画布对象、卡片里的对象都能点；看起来能点的必须能点</li><li>下钻一定能返回：卡片顶部「返回」、Esc、⌘[、鼠标侧键</li><li>⌘K 搜索或前往；⌘ + 滚轮缩放，滚轮和拖动平移</li><li>收窄授权立即生效；放宽和其他四类改动先看差异，再用指纹确认</li><li>列表先给几条，再按 30 条一页展开，并写明共多少条</li><li>媒体可选择、拖入、粘贴；每条最多 6 件、合计 32 MiB</li></ul></div>
 <div class="vsec"><h2>动效</h2><p>灵动但不打扰；系统要求减少动态效果时全部关闭</p></div>
 <div class="rule"><ul><li>连线上的光点表示真实的消息流向，新消息沿路径从发送方流到接收方，到达时卡片轻弹</li><li>卡片切换 0.42–0.45s，前进从右进、返回从左进；弹簧曲线 <code>cubic-bezier(.3,1.35,.5,1)</code> 只用在小部件</li><li>进行中的进度条有流光；等待的状态点闪烁；静态截图（?shot）关闭全部动效</li></ul></div>
 <div class="vsec"><h2>文案</h2><p>直接、具体、不写防御性说明</p></div>
 <div class="rule"><ul><li>界面不出现第二人称，称呼一律用首次设置的称呼</li><li>不知道就写「未知」「未上报」「无法核对」，不写 0</li><li>只有真实阻塞才出现状态条；不放未读角标；不写“请注意”类提醒</li><li>先后关系用卡片和贝塞尔曲线表达，不排成按时刻展开的轴线</li><li>账号只显示身份摘要和订阅类型，不显示邮箱</li></ul></div>
 </div>`
 requestAnimationFrame(()=>drawLinks($('#vw')))}

boot()
