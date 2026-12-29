const get=id=>document.getElementById(id)
const groups={
  '18':[
    ['unused','首次打开','Claude 尚无成员回合，额度保持空白。打开面板只核对登录和模型。'],
    ['entry','接入模型','离线测试客户端发出一条正式额度事件，接入模型页显示已用 29.1%。'],
    ['personal','个人页','在个人卡片的模型账号区查看同一笔额度，无需手动刷新。'],
    ['core','核心群卡片','同时打开核心群的模型账号区，Claude 一行同步亮起。'],
    ['model','选模型','选模型时也能看到刚收到的 Claude 额度。'],
    ['restart','重新启动','关闭并重启隔离应用，刚刚核对的账号仍显示上次读数。'],
    ['changed','更换账号','重新核对后从 Claude team 切到 Claude max，新账号没有沿用 29.1%。']
  ],
  '19':[
    ['first','写入日志','同一笔 Codex 累计和同一条 Claude 子代理回复分别出现两次。两个面板各增加 2 个请求，共 2,550,000 Token。'],
    ['work','顶栏用量','将普通日志归档并保留压缩副本，再追加一帧压缩记录和一条多行回复。两轮合计新增 4 个请求，折算 $14.488。'],
    ['drawer','抽屉用量','主窗口与抽屉各自读取同一份按小时汇总的数据。逐项核对金额、请求、缓存命中、模型行与图表。'],
    ['detail','顶栏明细','切换到 Token 图表，展开 Claude 模型行。单价和用量明细保留，使用者名单已经移除。'],
    ['drawer-detail','抽屉明细','展开抽屉中的同一模型。模型表合并计算，不按会话来自哪个应用分列。'],
    ['tasks','原任务','新增日志前后，原任务的编号、Token 与花费逐项一致，团队事件游标未推进。'],
    ['week','订阅窗口','写入、归档和删除本机日志前后，订阅账号、周用量、恢复时间和历史窗口读数一致。'],
    ['kept','清理后重启','删除已计入的日志，关闭并重启应用。模型行、今日 Token、请求、金额与删除前完全一致。'],
    ['indexing','首次建索引','先读刚修改的文件。历史数据仍在回填时，再追加一笔 50,000 Token，面板自动显示新数字。'],
    ['active','回填中操作','回填尚未读完时，已完成初次接入、打开用量面板、看到追加记录，并能正常打开新目标。'],
    ['indexed','回填完成','30 天视图包含 5 笔测试记录，Codex 200,000 Token，Claude 3,000 Token。历史库另含原有回执。']
  ]
}
const number=n=>n.toLocaleString('zh-CN')
const ms=n=>number(n)+' ms'
const sec=n=>(n/1000).toFixed(2)+' 秒'
const dialog=document.querySelector('dialog')
let view,side='after'
function route(patch){
  const {item,db,size,scene}={...view,...patch}
  location.hash=item+'/'+db+'-'+size+'/'+scene
}
function press(id,value){
  for(const button of get(id).querySelectorAll('button')) button.setAttribute('aria-pressed',String(button.value===String(value)))
}
function show(){
  const [n,r,s]=location.hash.slice(1).split('/')
  const item=n==='19'?'19':'18'
  const run=Object.hasOwn(runs,r)?r:'history-1280'
  const [db,size]=run.split('-')
  const scenes=groups[item]
  const scene=scenes.some(([k])=>k===s)?s:scenes[item==='18'?1:2][0]
  const [id,name,description]=scenes.find(([k])=>k===scene)
  const data=runs[run]
  if(view?.item!==item){
    get('scenes').replaceChildren(...scenes.map(([k,v])=>{
      const el=document.createElement('button')
      el.value=k
      el.textContent=v
      return el
    }))
  }
  view={item,db,size,scene}
  for(const [key,v] of Object.entries(view))press(key==='scene'?'scenes':key,v)
  get('scene').textContent=name
  get('description').textContent=description
  for(const phase of ['before','after']){
    const image=get(phase)
    image.src=run+'/'+phase+'/'+item+'-'+id+'.jpg'
    image.alt=name+' · '+(phase==='before'?'改前':'改后')
    image.width=Number(size)
    image.height=Number(size)===1920?1080:Number(size)*5/8
  }
  const {quota:q,load:load,firstMs:first,appendMs:append}=data
  const measure=item==='18'
  const isLoad=['indexing','active','indexed'].includes(id)
  const details=measure?
    [['接入模型',ms(q.entry)],['个人页',ms(q.personal)],['核心群',ms(q.core)],['选模型',ms(q.model)]]:
    isLoad?
    [['启动至打开用量',sec(load.panel)],['回填期间的新增延迟',ms(load.added)],['启动至打开新目标',sec(load.active)],['启动至读完历史',sec(load.complete)]]:
    [['首次写入 · 顶栏',ms(first[0])],['首次写入 · 抽屉',ms(first[1])],['再追加 · 顶栏',ms(append[0])],['再追加 · 抽屉',ms(append[1])]]
  get('values').replaceChildren(...details.map(([key,value])=>{
    const element=document.createElement('div')
    const text=document.createElement('span'),figure=document.createElement('b')
    text.textContent=key
    figure.textContent=value
    element.append(text,figure)
    return element
  }))
  const today=id==='first'?data.first:data.combined
  get('outcome').textContent=measure?'四处最慢 '+ms(Math.max(...Object.values(q))):isLoad?'回填中新增 '+ms(load.added):'今日 '+number(today.tokens)+' Token · $'+today.usd.toFixed(2)
  get('method').textContent=measure?
    '四个窗口同时等待一条 rate_limit_event。从离线客户端发出事件计时，到各窗口显示新读数的第一帧为止。验收上限为 1 秒。':
    isLoad?'独立负载场景使用约 8.40 GB 解压后 Codex 日志与 0.66 GB Claude 日志。压缩填充采用可重复数据，不能由此推断个人日志的首建耗时。':
    '耗时从写入假日志开始，计至面板显示新增请求。四笔合计增加 3,210,000 Token。成员回执另增 34 Token，只计一次。金额为官方标准单价折算的估计值。'
  if(dialog.open)zoom(side)
}
function zoom(which){
  side=which
  get('large').src=get(side).src
  get('large').alt=get(side).alt
  get('focus').textContent=get(side).alt
  if(!dialog.open)dialog.showModal()
}
function step(delta){
  const scenes=groups[view.item]
  const index=scenes.findIndex(([id])=>id===view.scene)
  route({scene:scenes[(index+delta+scenes.length)%scenes.length][0]})
}
function scale(){
  const exact=get('full').classList.toggle('exact')
  get('scale').textContent=exact?'适应窗口':'原寸'
}
for(const id of ['item','db','size','scenes']){
  get(id).onclick=event=>{
    const button=event.target.closest('button')
    if(button)route({[id==='scenes'?'scene':id]:button.value})
  }
}
for(const phase of ['before','after'])get(phase).parentElement.onclick=()=>zoom(phase)
get('flip').onclick=()=>zoom(side==='before'?'after':'before')
get('scale').onclick=get('large').onclick=scale
get('close').onclick=()=>dialog.close()
dialog.onclose=()=>{if(get('full').classList.contains('exact'))scale()}
document.addEventListener('keydown',event=>{
  if(event.altKey||event.metaKey||event.ctrlKey)return
  if(event.code==='Space'&&dialog.open){event.preventDefault();get('flip').click()}
  if(event.key==='ArrowLeft'||event.key==='ArrowRight'){
    event.preventDefault()
    step(event.key==='ArrowLeft'?-1:1)
  }
})
addEventListener('hashchange',show)
show()
