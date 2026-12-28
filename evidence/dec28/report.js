'use strict'
const $=id=>document.getElementById(id)
const names=['观测区抽屉','直接建立新目标','按轮折叠对话','已释放的群','成员工作与交流','右侧摘要卡片','按单价折算花费','搜索分组与去重','改进 e0','画布完整可见','启动首帧','外观设置','连接线与穿卡交互','目标框与群卡','移除设计规范页','统一节点排版','模型账号']
const sizes={1280:800,1600:1000,1920:1080}
const rank=n=>String(n).padStart(2,'0')
function item(n,m,hist){
  const old=hist?'old/group':'old/canvas'
  const rows=[
    ['观测区收进主窗口底部，研究仍独立打开',
     '抽屉依次放协作网络、消息板、能力和版本。拖动把手可调整高度，收起后记住所在页面和高度。从研究跳回观测时，主窗口会来到前面。',
     [['初始高度',m.heights[0]+' px'],['拖动范围',m.heights[3]+'–'+m.heights[5]+' px'],['观测页签','4 个'],['新增窗口','0 个']],
     '从顶栏、搜索的四个目的地和对象详情进入。检查 50%、78% 与最高处吸附，用 Esc、把手、画布收起，重开核对记忆。检查观测视图没有工作区发送、确认和授权接口。发起讨论后，工作区输入框带入对象引用。研究窗口保持独立，测了返回观测和工作区。',
     [['协作网络','old/network','drawer/network'],['消息板','old/network','drawer/board'],['能力','old/network','drawer/abilities'],['版本','old/network','drawer/versions'],['50% 吸附','old/network','drawer/half'],['最低','old/network','drawer/low'],['最高','old/network','drawer/tall'],hist&&['对象定位','old/group','drawer/locate'],['讨论引用','old/network','drawer/discussion'],['研究窗口','old/research','drawer/research'],['研究跳回','old/research','drawer/return']]],
    ['从四个入口直接建立目标',
     '顶栏、画布虚线框、「全部目标」头部和搜索都能打开「新目标」。提交就建立 v1，原话和附件作为第一条消息，自动切换到目标对话。保留「开始一件事」的原有行为。',
     [['实际建立',m.goals.length+' 个'],['初始版本','v1'],['原件','清单.json'],['新增授权','无']],
     '用四个入口分别提交。核对画布、列表、当前对话、接手回执与人类决定的来源。首个目标留空名称，检查核心群拟名、改名，以及理解里的事实、假设、待确认问题。建立本身不扩大授权。',
     [['画布入口','old/canvas','goals/goal-entries'],['名称和附件','old/create','goals/create-canvas'],['自动拟名','old/conversation','goals/created-canvas'],['修改名称','old/goals','goals/goal-renamed'],['顶栏入口','old/create','goals/create-brand'],['顶栏建立','old/canvas','goals/created-brand'],['列表入口','old/goals','work/goals'],['已建目标','old/goals','goals/goal-list'],['列表面板','old/create','goals/create-list'],['列表建立','old/goals','goals/created-list'],['搜索入口','old/search','goals/goal-search'],['搜索面板','old/create','goals/create-search'],['搜索建立','old/canvas','goals/created-search'],['原有入口','old/create','goals/start-unchanged']]],
    ['对话框加高，最近三轮默认展开',
     '宽度不变。拖动上边缘调整高度，收起后仍是一行。每轮保留人的原话与最终答复，回执、委派和工具进展可按需展开。长消息和连续更新分别折叠。',
     [['前后宽度',m.width+' px'],['初始高度',m.talkHeight+' px'],['最小高度','320 px'],['总对话',hist?'405 条':'0 条']],
     hist?'从 81 轮历史打开总对话，检查无需滚动就能看到最后一轮。测单轮、全部展开与折叠，向上翻页并检查滚动锚点。展开上边缘调整后再开，保持 320 px。':'从空库打开、缩到 320 px、收起再打开。切到历史库可查看过程折叠、完整答复与向上翻页。',
     [['默认高度','old/conversation','work/conversation'],hist&&['展开过程','old/conversation','work/process'],hist&&['向上翻页','old/conversation','work/earlier'],['记住高度','old/conversation','work/short']]],
    ['工作区把已释放的群收进目标角标',
     '工作区只给在做的群留位置。点击角标先看在做的群，再看已释放群和各自的释放记录。观测区仍保留汇总节点。',
     [['在做',hist?'2 个':'0 个'],['已释放',hist?'10 个':'0 个'],['工作区角标',hist?'1 个':'0 个'],['已释放群卡','0 张']],
     hist?'检查目标框内恰有两张群卡与一个角标，依次打开 12 个群的列表、释放记录和返回路径。旧工作区画出的四张已释放群卡及其连线随角标收起。':'空库检查没有多余的群卡、角标和释放连线。历史库展示含十个已释放群的正向路径。',
     [['工作区','old/canvas','work/canvas'],hist&&['分组列表','old/group','work/released'],hist&&['释放记录','old/group','work/release-record'],['观测区汇总','old/network','drawer/network']]],
    ['看到成员在做什么、在交流什么',
     '群卡显示当前动作和耗时，右卡「此刻」列出在做的成员。群内交流展示委派、检查、结果与可用的思路摘要。忙碌连线可悬停看摘要、点击看原消息。',
     [['群卡更新',m.receipt.node+' ms'],['右卡更新',m.receipt.sidebar+' ms'],['验收上限','1,000 ms']],
     '让隔离宿主实际建立群、分派任务。离线客户端发回工具开始事件，同机比较宿主回执与两处界面更新的时间。核对悬停全文、原消息、回复、思路折叠与跳转。改前以原有群卡或空工作区为参照，实时样本为此次启动后新增。',
     [['成员回执',old,'live/live-receipt'],['开始工作',old,'live/live-start'],hist&&['核对意见',old,'work/members'],['连线摘要',old,'live/live-hover'],['原消息',old,'live/live-pair'],['展开思路',old,'live/live-thread'],['群间回复',old,'live/live-reply'],['在观测区查看','old/network','live/live-location']]],
    ['右侧先显示摘要和入口，细节逐层返回',
     '核心群、目标、群卡片把长列表收进下一层。「此刻」保留在主卡。交接按内容预览，结构化结果按字段显示，技术编号收进详情。',
     [['核心群溢出',m.coreOverflow+' px'],['摘要入口',m.menu+' 个'],['有滚动条','否']],
     '比较核心群摘要的内容高度和可视高度，检查目标卡与群卡。历史库打开交接、翻页、按标题查找并返回。自动用例另覆盖同毫秒的多页记录、字段展开和编号详情。',
     [['核心群','old/core','work/core'],hist&&['交接详情','old/core','work/handoffs'],['目标','old/improve','work/improve'],['群卡片',old,hist?'work/group':'live/live-start']]],
    ['按官方单价折算用量，单列订阅与额外付费',
     '订阅覆盖的用量也换算成美元。模型行、合计、历史累计与花费图表共享计价规则，缺单价会标明未计全。折算金额不代表实际账单。',
     [['核对模型',hist?'$65.84':'无用量'],['双客户端合计',hist?'$67.84':'无用量'],['额外付费','$0']],
     'gpt-6.3-astra 的输入为 101M，其中缓存命中 98.8M，输出 0.218M。按每百万 Token 计算，2.2 × 8 + 98.8 × 0.40 + 0.218 × 40 = 65.84 美元。历史库还含 Claude 样本，合计按美分显示。空库核对无用量状态。',
     [['工作区用量','old/usage','work/usage'],['观测区资源','old/resources','drawer/resources'],['按模型','old/resources','drawer/models']]],
    ['搜索按类型分组，同目标下的同名项可以展开',
     '空输入只显示最近和前往。搜索结果按目标、群、成员、对话、交付、问题和前往归类，每组先列五条，可继续查看。相同条目合并后保留各自的定位入口。',
     [['空输入',m.blank+' 行'],['空输入上限','16 行'],['每组首屏','≤ 5 条'],['命中分组',m.matches.length+' 组']],
     '搜索「修复」，检查每组条数、数量提示与同名行。历史库展开同名的三个群并在对话组翻页。自动测试覆盖 176 条记录、同名帖子和通知、跨页最近记录、单目标范围。最近记录只持久化定位键。',
     [['空输入','old/search','work/search'],['搜索修复','old/results','work/results'],hist&&['展开同名','old/results','work/duplicate']]],
    ['统一使用「改进 e0」与可读的问题标题',
     '预设目标、画布、搜索、提示和架构文档统一用「改进 e0」。修复和复跑的群用问题摘要命名。保留「预设」「源码目录」和原有授权边界。',
     [['预设目标','改进 e0'],['历史事件','保留原文'],['技术编号','仅详情']],
     '检查目标框标题、副标题、搜索、详情与旧库迁移。对比迁移前后的事件原文，验证旧任务的交接仍能定位原对象。用户提供的方案和历史截图按原样保留。',
     [['预设目标','old/improve','work/improve'],['画布名称','old/canvas','work/canvas'],hist&&['问题摘要','old/results','work/duplicate']]],

    ['画布铺满窗口，右下角不再渐隐',
     '初始视角按顶栏、右卡和输入条让出的范围居中。平移后，卡片可以经过浮层下方，右卡下方原先被遮住的画布也能看见。',
     [['画布宽',m.size[0]+' px'],['画布高',m.size[1]+' px'],['遮罩','无'],['右、下间距','5 px']],
     '检查舞台外框与窗口四边重合，初始节点都在可用范围内。实际拖动画布，把预设目标的群卡移动到距右侧和底部各 5 px 的位置，并核对卡片右下角能命中。',
     [['窗口右下角','old/canvas','work/corner'],['初始适配','old/canvas','work/canvas']]],
    ['第一帧就能看到完整工作区',
     '图像先解码，等待渲染进程绘出工作区外框再显示窗口。连接中保留顶栏、布局骨架、右卡和输入条，数据到达后原位填入。极端情况下有 4 秒显示兜底。',
     [['改前采样',m.oldFrames+' 帧'],['改后采样',m.frames+' 帧'],['改后缺少外框','0 帧'],['居中加载','0 帧']],
     '保存布局后结束桌面和独立宿主，重新启动两个进程。自窗口显示起连续采样至少 1.25 秒，同时检查每帧对应的画布、卡片和对话框。时间以显示时刻为零。视频按实测时间间隔合成，逐帧图片保留全部采样点。该检查不涵盖窗口显示前的系统启动画面。',
     [['首帧','start/before/f001','start/after/f001'],['数据到达','old/canvas','work/canvas']]],
    ['保留冰湖默认背景，允许自选图片与浮层外观',
     '在个人页选择图片、纯色或恢复默认。背景和弹层模糊分别可调，弹层支持六种预设颜色、自选颜色与不透明度。不同窗口读取同一组值。',
     [['图片格式',m.formats.length+' 种'],['模糊范围','0–40 px'],['不透明度','55%–100%'],['同步位置',m.surfaces+' 处']],
     '逐项改动控件，检查右卡、对话、搜索、面板、抽屉、观测视图和研究窗口。导入 PNG、WebP、JPG、HEIC，检查保存的是本地副本，HEIC 转成 JPEG。重启检查持久化，再恢复默认冰湖。',
     [['外观入口','old/personal','look/look'],['颜色与透明度','old/personal','look/look-color'],['对话','old/conversation','look/look-talk'],['搜索','old/search','look/look-search'],['面板','old/usage','look/look-sheet'],['抽屉','old/network','look/look-drawer'],['研究','old/research','look/look-research'],['自选图片','old/personal','look/look-image'],['重启恢复','old/personal','look/look-restart'],['恢复默认','old/personal','look/look-reset']]],
    ['连线从卡片下方经过，起点和终点不变',
     '所有可见连线都画在底层 canvas。保留称呼、核心群、服务群、每个群和群间往来的原有连接。忙碌时有流动光点，新消息到达时有拖尾和落点提示。没有为避开卡片删线或改道。',
     [['六群工作区',m.sixWorkspace.kept.length+' 条'],['六群观测区',m.sixObserver.kept.length+' 条'],['端点差异','0 条'],['穿卡交互','悬停与点击']],
     '对同一组活跃卡片，实测路径两端与卡片边界相交的位置，逐条按有方向的对象对比。坐标随布局改变，连接对象不变。另让首行与第三行的群直接通信，在连线穿过中间群卡的点先悬停再点击，验证提示和详情均属于中间卡片。普通历史库因第 4 项收起已释放群，移走的四条旧边单独列出。',
     [['六群协作网络','old-cross/network','cross/network'],['六群工作区','old-cross/canvas','cross/canvas'],['穿卡悬停','old-cross/network','cross/cross-hover'],['穿卡点击','old-cross/network','cross/cross-click'],['常规工作区','old/canvas','work/canvas'],['常规观测区','old/network','drawer/network'],hist&&['远景','old/network','drawer/far']]],
    ['目标框随群卡和成员行的实测尺寸增长',
     '标题、列间距、行间距和内边距统一计算。卡片换行、放大目标或展开成员行时重新测量。只有完全没有卡片的目标使用空状态。',
     [['穿线场景',m.groupCount+' 张群卡'],['越界卡片','0 张'],['列宽','232 px'],['行列间距','16 px']],
     '逐一比较群卡与所属框的四边。实测工作区与观测区全景、六群多行布局，以及历史库放大目标、展开成员行后的矩形。自动回归另覆盖仅剩预设目标和已释放群的情况。',
     [['工作区','old/canvas','work/canvas'],hist&&['目标放大','old/zoom','work/zoom'],hist&&['成员展开','old/network','drawer/network-zoom'],['多行目标框','old-cross/network','cross/network']]],
    ['个人页和应用内不再提供设计规范',
     '个人页保留设置、模型账号、密钥与本机状态。移除设计规范入口、页面、跳转和应用内样式。D1 留在设计稿，旧截图作为历史对照。',
     [['产品入口','0 个'],['产品页面','0 个'],['设计稿','保留 D1']],
     '打开个人页检查没有设计规范或源码文件名。核对桌面构建产物、设计稿引用、对照清单与历史证据。旧版页面截图仅用于标明移除范围。',
     [['个人页','old/personal','work/personal'],['原规范页','old/spec','work/personal']]],
    ['消息板和已释放群使用同一节点模板',
     '标题与右上角标签对齐。图标、内边距、文字起点和两行副标题遵守相同尺寸，节点高度随内容变化。保留观测区汇总卡和「空」字。',
     [['图标','40 × 40 px'],['文字起点','68 px'],['最小高度','72 px'],['副标题','最多 2 行']],
     hist?'读取消息板和「已释放的群 · 10 个」的图标矩形、文本缩进、标签与标题的顶边，并核对每段副标题底边在卡内。':'检查空库协作网络，再在同一空库基底上增加六个群检查消息板。历史库提供长文案、已有帖子和已释放群汇总并排对照。',
     [['协作网络','old/network','drawer/network'],['多行布局','old-cross/network','cross/network'],hist&&['目标放大','old/network','drawer/network-zoom']]],
    ['模型账号先显示已有记录，再在原处更新',
     '宿主启动时预先核对。读取列表先返回最近结果，同客户端合并后台请求，一分钟内不重复刷新。成员回合的账号和额度通知也会更新记录。主动核对、保存模型和成员开工仍向客户端现场确认。',
     [['四处最慢',Math.max(...['entry','personal','core','model'].map(k=>m.accounts[k]))+' ms'],['四处新增核对','0 次'],['个人页重新核对',m.accounts.recheck+' ms'],['选模型换号',m.accounts.change+' ms']],
     '两版使用相同的离线客户端与固定响应延迟，账号、额度、模型列表分别为 1650、1350、5 毫秒。记录从真实点击到出现完整内容后一帧的耗时，等待期间逐帧检查已显示的内容。变更测试账号后，分别从模型面板和个人页重新核对。旧版个人页可能复用前一步的结果，核心群没有单独的账号入口。此为受控时延验证，不能替代本机真实网络测速。',
     [['接入模型','old-account/account-entry-early','account/account-entry'],['个人页','old-account/account-personal','account/account-personal'],['核心群','old-account/account-core','account/account-core'],['选模型','old-account/account-model-early','account/account-model'],['模型面板换号','account/account-change-early','account/account-change'],['个人页重新核对','account/account-recheck-early','account/account-recheck'],['接入模型加载后','old-account/account-entry','account/account-entry'],['个人页首屏','old-account/account-personal-early','account/account-personal'],['选模型加载后','old-account/account-model','account/account-model']]]
  ]
  return rows[n-1]
}

function table(header,rows){
  return '<div class="scroll"><table><thead><tr>'+header.map(s=>'<th>'+s+'</th>').join('')+'</tr></thead><tbody>'+
    rows.map(row=>'<tr>'+row.map(cell=>'<td>'+cell+'</td>').join('')+'</tr>').join('')+'</tbody></table></div>'
}
function extra(n,m,base){
  if(n===2)return table(['入口','建立版本','目标名称','点击到原话出现'],m.goals.map(g=>[g.route,'v'+g.revision,g.title,g.ms+' ms']))
  if(n===7)return '<p>按标准文本单价，核对于 2026 年 12 月 28 日。查看 <a href="https://developers.openai.com/api/docs/pricing/">OpenAI 价格</a> 和 <a href="https://platform.claude.com/docs/en/about-claude/pricing">Anthropic 价格</a>。</p>'
  if(n===8&&m.matches.length)return table(['命中类型','首屏条目','该组总数'],m.matches)
  if(n===11){
    const versions=[['before','改前'],['after','改后']]
    return '<h2>从窗口显示时刻开始播放</h2><div class="pair">'+versions.map(([key,label])=>
      '<figure><figcaption>'+label+' · '+m.samples[key].length+' 帧</figcaption><video preload="metadata" playsinline controls muted poster="'+base+'/start/'+key+'/f001.webp" src="'+base+'/start/'+key+'/startup.mp4"></video></figure>').join('')+'</div>'+
      versions.map(([key,label])=>'<details><summary>'+label+'逐帧截图 · '+m.samples[key].length+' 帧</summary><div class="frames">'+
        m.samples[key].map(([file,ms],i)=>'<button data-src="'+base+'/start/'+key+'/'+file+'.webp" data-title="'+label+'第 '+(i+1)+' 帧 · '+ms+' ms"><img loading="lazy" alt="" src="'+base+'/start/'+key+'/'+file+'.webp">'+rank(i+1)+' · '+ms+' ms</button>').join('')+'</div></details>').join('')
  }
  if(n===13){
    const sets=[['sixWorkspace','六群工作区'],['sixObserver','六群观测区'],['workspace','常规工作区'],['observer','常规观测区']]
    return table(['同一组可见节点','原有连接','保留原端点','按第 4 项归档'],sets.map(([key,label])=>[label,m[key].kept.length+m[key].archived.length,m[key].kept.length,m[key].archived.length]))+
      '<details><summary>逐条核查起点和终点</summary><p>以下均为隔离样本的定位键。方向取自真实连线路径。</p>'+
      sets.map(([key,label])=>'<b>'+label+'</b><p>'+m[key].kept.join('　·　')+'</p>'+(m[key].archived.length?'<p>随已释放群归档　'+m[key].archived.join('　·　')+'</p>':'')).join('')+'</details>'
  }
  if(n===17)return table(['打开位置或操作','改前','改后','验收上限'],
    [['entry','接入模型'],['personal','个人页'],['core','核心群的模型账号'],['model','选模型'],['change','模型面板刷新'],['recheck','个人页重新核对']].map(([key,label])=>
      [label,m.oldAccounts[key]?m.oldAccounts[key]+' ms':key==='core'?'无该入口':'未单测',m.accounts[key]+' ms',key==='change'||key==='recheck'?'2,500 ms':'200 ms']))
  return ''
}
function additionalEvidence(n,m,base){
  const r=m.review
  const rows={
    1:['抽屉讨论时转到另一目标','在总对话的引用讨论中加入正文、附件和两条引用，再打开新目标的待决定事项。新目标没有带入旧引用。返回后的发送记录见第 3 项。',[['讨论草稿','discuss'],['另一目标的待决定事项','decision']]],
    2:['先回答、后补交理解','首轮已答出缺项，第二次只补交理解。补交完成后，原答复在对话里出现 '+r.delivered+' 次。',[['首轮答复','delivery']]],
    3:['跨目标返回后继续发送','接续第 1 项。回来时正文、'+r.files+' 个附件和 '+r.refs+' 条引用仍在。实际发送后，从宿主读回同一段正文、附件名和两条引用。另用同毫秒的 65 条活动测试翻页边界。',[['返回原讨论','returned']]],
    6:['临时标题与用户原话分开显示','不填名称直接建立目标，分别输入带格式的文字、长单行和多行 JSON。自动命名前，先提取可读标题再截短。手填名称和用户原话完整保留。',[['未填名称的目标','title'],['单行结构化输入','single'],['多行结构化输入','multiline']]],
    7:['自动选型的实际花费','保持自动选型，回执中的实际模型为 '+r.auto.model+'。两处统计都计入新增的 $'+r.auto.usd+'。历史库连同原有记录显示 $133.68，空库从零开始。',[['工作区用量','priced'],['观测区按模型查看','priced-model']]],
    17:['后台预热期间换号','将过期的后台查询特意延长到 5,400 毫秒，期间切换账号并点「重新核对」。新查询仍用 1,650、1,350 和 5 毫秒的响应延迟。从点击到显示新账号的时间由 '+r.first.ms+' 毫秒降到 '+r.latest.ms+' 毫秒。等待时沿用原记录，完成后只显示新账号。',[['刷新进行中','pending'],['新套餐和新额度','switched']]]
  }
  if(!rows[n])return ''
  const [title,summary,scenes]=rows[n]
  return '<h2>补充复验 · '+title+'</h2><p>'+summary+'</p><p>本组对照首轮候选 <code>cdf4ba6</code> 和修正版，均使用同一组离线客户端和操作。</p>'+
    scenes.map(([title,path])=>'<div class="pair review">'+['first','latest'].map((version,i)=>{
      const src=base+'/'+(['single','multiline'].includes(path)?'name':'review')+'-'+version+'/'+path+'.webp'
      const time=path==='switched'?' · '+(i?r.latest.ms:r.first.ms).toLocaleString('zh-CN')+' ms':''
      const label=(i?'修正版':'首轮候选')+time,description=label+' · '+title
      return '<figure><figcaption><b>'+label+'</b><span>'+title+'</span></figcaption><button class="pic" data-src="'+src+'" data-title="'+description+'"><img loading="lazy" width="'+m.size[0]+'" height="'+m.size[1]+'" src="'+src+'" alt="'+description+'"></button></figure>'
    }).join('')+'</div>').join('')
}
let pos=1,lib='history',width=1600,scene=0,pictures=[],viewing=[],active=0
function route(n=pos,l=lib,w=width,idx=0){return '#'+n+'/'+l+'-'+w+'/'+idx}
function go(n,l,w,idx){
  const next=route(n,l,w,idx)
  if(location.hash===next)render()
  else location.hash=next
}
function render(){
  const [num,data,index]=location.hash.slice(1).split('/')
  const [origin,requested]=(data||'').split('-')
  const previous=pos
  pos=Number.isInteger(+num)&&+num>=1&&+num<=17?+num:1
  lib=origin==='empty'?'empty':'history'
  width=sizes[+requested]?+requested:1600
  const hist=lib==='history',base=lib+'-'+width,m=measurements[base]
  const [title,result,metrics,method,choices]=item(pos,m,hist)
  const list=choices.filter(Boolean)
  scene=list[+index]?+index:0
  $('issues').innerHTML=names.map((label,i)=>'<a href="'+route(i+1)+'"'+(pos===i+1?' aria-current="page"':'')+'><small>'+rank(i+1)+'</small>'+label+'</a>').join('')
  const current=$('issues').querySelector('[aria-current]')
  const bar=$('issues').parentElement
  if(matchMedia('(max-width:900px)').matches)$('issues').scrollLeft=current.offsetLeft-12
  else if(current.offsetTop<bar.scrollTop||current.offsetTop+current.offsetHeight>bar.scrollTop+bar.clientHeight)bar.scrollTop=current.offsetTop-80
  for(const el of $('dataset').children)el.setAttribute('aria-pressed',el.dataset.lib===lib)
  for(const el of $('viewport').children)el.setAttribute('aria-pressed',+el.dataset.width===width)
  document.title=rank(pos)+' · '+names[pos-1]+' · e0 桌面验收'
  $('number').textContent='反馈 '+rank(pos)+' / 17'
  $('range').textContent=(hist?'历史库':'空库')+'　'+width+' × '+sizes[width]
  $('title').textContent=title
  $('result').textContent=result
  $('metrics').innerHTML=metrics.map(([label,v])=>'<div><b>'+v+'</b><span>'+label+'</span></div>').join('')
  $('method').textContent=method
  $('basis').textContent=hist?'历史库含 81 轮总对话、长目标与成员名、两种客户端、10 个已释放群与 2 个在做的群。六群穿线检查另增加四个在做的群。':'空库从只有预设目标的初始状态开始。新建目标、成员回执和六群穿线专项分别从该基底生成操作所需的数据。'
  $('choices').innerHTML=list.map(([label],i)=>'<button aria-pressed="'+(i===scene)+'" data-scene="'+i+'">'+label+'</button>').join('')
  const [step,left,right]=list[scene]
  const labels=left.startsWith('account/')?['核对中沿用原记录','新结果到达']:['改前','改后']
  pictures=[left,right].map((path,i)=>({url:base+'/'+path+'.webp',label:labels[i]+' · '+step}))
  $('pair').innerHTML=pictures.map(({url,label},i)=>'<figure><figcaption><b>'+labels[i]+'</b><span>'+step+'</span></figcaption><button class="pic" data-index="'+i+'" title="放大查看"><img src="'+url+'" width="'+width+'" height="'+sizes[width]+'" alt="'+label+'"></button></figure>').join('')
  $('special').innerHTML=extra(pos,m,base)+additionalEvidence(pos,m,base)
  $('prev').disabled=pos===1
  $('next').disabled=pos===17
  if(previous!==pos)window.scrollTo(0,0)
}
function enlarge(src,title,side){
  active=side
  $('scale').textContent='原始尺寸'
  $('image').parentNode.classList.remove('zoom')
  $('image').src=src
  $('image').alt=$('caption').textContent=title
  $('switch').hidden=side<0
  if(!$('viewer').open)$('viewer').showModal()
}
function show(side){enlarge(viewing[side].url,viewing[side].label,side)}
$('pair').addEventListener('click',e=>{
  const target=e.target.closest('button')
  if(target){viewing=pictures;show(+target.dataset.index)}
})
$('special').addEventListener('click',e=>{
  const target=e.target.closest('[data-src]')
  if(!target)return
  const pair=target.closest('.review')
  if(!pair)return enlarge(target.dataset.src,target.dataset.title,-1)
  const buttons=[...pair.querySelectorAll('[data-src]')]
  viewing=buttons.map(el=>({url:el.dataset.src,label:el.dataset.title}))
  show(buttons.indexOf(target))
})
$('switch').onclick=()=>show(1-active)
$('scale').onclick=$('image').onclick=()=>{
  const zoom=$('image').parentNode.classList.toggle('zoom')
  $('scale').textContent=zoom?'适应窗口':'原始尺寸'
}
$('close').onclick=()=>$('viewer').close()
$('viewer').addEventListener('keydown',e=>{
  if(active>=0&&['ArrowLeft','ArrowRight'].includes(e.key)){
    e.preventDefault()
    show(e.key==='ArrowLeft'?0:1)
  }
})
$('viewer').addEventListener('click',e=>{if(e.target.className==='preview')$('viewer').close()})
$('prev').onclick=()=>go(pos-1)
$('next').onclick=()=>go(pos+1)
for(const el of $('dataset').children)el.onclick=()=>go(pos,el.dataset.lib,width,scene)
for(const el of $('viewport').children)el.onclick=()=>go(pos,lib,+el.dataset.width,scene)
$('choices').addEventListener('click',e=>{
  if(e.target.matches('button'))go(pos,lib,width,+e.target.dataset.scene)
})
window.addEventListener('hashchange',render)
render()
