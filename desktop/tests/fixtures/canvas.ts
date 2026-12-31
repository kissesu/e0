import type {CheckSection, Role, View, WorkFlow, WorkItem} from '../../src/api'

// 与画布样稿同一组委托。只提供宿主快照里的事实，由实际渲染器判断步骤、颜色和耗时。
export function canvasFixture(view:View) {
  const now=Date.now(),minute=60000
  const names=['进度修复群','布局修复群','修复群','思路标签群']
  const c=view.collaboration!
  const titles=['进度一直显示 0%；临时群 7 个人只有 1 个在干活','布局有问题：确认窗口按钮挡住正文',
    '所有群成员使用中文名称；增加群卡的内边距','思路标签是英文，而且回复顺序反了','手机上收到的通知太多，能不能合并成一条']
  const durations=[108,25,21,8,2]
  const roles={co:'协调者',en:'工程师',ve:'验证者',ch:'检查者',re:'研究者'}
  view.human_name='e0'
  view.members=view.members.map(m=>({...m,name:roles[m.role]}))
  view.goals[0].name='改进 e0'
  c.groups=c.groups.map((g,i)=>i<4?{...g,name:names[i],status:'active',released_at:undefined}:g)
  c.roster=c.groups.slice(0,4).flatMap((g,i)=>{
    const team:Role[][]=[['en','en','co','ve','ch','re','ch'],['en','ch','ve'],['en','ch'],['en','en']]
    return team[i].map((role,n)=>({group_id:g.id,id:g.id+'-'+role+'-'+team[i].slice(0,n+1).filter(r=>r===role).length,
      name:roles[role],role,status:'active'}))
  })
  const active:WorkFlow[]=titles.map((title,i)=>{
    const start=now-durations[i]*minute,assigned=start+(i===0?3:i===1?1:2)*minute,group=c.groups[i].id
    const candidate=i===0?now-62*minute:i===1?start+10*minute:i===2?start+17*minute:undefined
    const verified=i===1?start+16*minute+15000:undefined
    const engineer=(n:number)=>group+'-en-'+n
    const items:WorkItem[]=[]
    function add(section:CheckSection,kind:string,text:string,reason:string,completed_at?:number,owner='',proof=''){
      items.push({id:'WI-'+i+'-'+items.length,section,kind,title:text,reason,created_at:assigned,completed_at,owner,proof})
    }
    if(i!==4){
      const manual=[['进度按清单打勾数计算','进度变化时宿主立刻更新','协调者派活时每项指定一人'],['确认窗口的按钮移到正文下方','正文太长时在窗口里滚动'],
        ['成员显示名改为中文','群卡内边距 8 → 12px'],['思路标签改成中文','思路展开后的标题改成中文','回复按发出先后排列']]
      manual[i].forEach((t,n)=>add('do','work',t,'协调者拆分',i===3&&n<2?now-60000:candidate,engineer(1+Number(i===0&&n===2))))
      if(i===2)for(const item of items)item.commit_id='a3f91c2'
      add('check','environment','环境检查','每件都查',i>0&&candidate?candidate+(i===1?15000:20000):undefined)
      add('check','reproduce','复现用例','改代码都要',i===2?now-220000:verified)
      if(i===1||i===2){
        add('check','host','类型检查','改了界面代码',verified??now-220000,'host','EV-1020304')
        add('check','host','群卡测试','改了界面代码',verified??now-220000,'host','EV-5060708')
      }
      add('check','independent','截图核对','改代码都要',verified)
      if(i===2)add('check','custom','深色、浅色各截一张','独立验证者逐项实测',undefined,'human')
      add('check','full','全量测试','合并前跑一次')
      add('deliver','commit','候选提交','工作树的提交号',candidate,'',['c71e0d4','e82c4d0','a3f91c2',''][i])
      add('deliver','reply','回复 e0','正式回复的消息编号',i===1?start+17*minute:undefined)
      add('deliver','rollout','合并并换版','改进 e0 需要核对实际运行版本')
      add('clean','session',names[i]+'的会话','宿主自动登记',candidate)
      if(i!==3)add('clean','draft','临时目录','宿主自动登记',candidate)
      if(i!==1)add('clean','tree','工作树和分支','合并后回收')
    }
    return {task_id:'T-'+i,rev:3,origin:'human',state:'running',goal_id:view.goals[0].id,goal:view.goals[0].name,mode:i===4?'planning':'fix',title,items,
      group_ids:i===4?[]:[group],started_at:start,taken_at:start,assigned_at:i===4?undefined:assigned,
      candidate_at:candidate,first_reply_ms:i===1?17*minute:null,member_ms:[41,33,26,11,2][i]*minute,
      blocked:i===0?'temporary':undefined,blocked_at:i===0?candidate:undefined,reason:i===0?'临时目录不可写，恢复可写后自动接着验证':undefined,
      merge:i===1?'queued':undefined,queued_at:i===1?now-8*minute:undefined,
      people:i===4?[{group_id:'core',id:'co-1',kind:'human',state:'running',since:start}]:
        i===2?[{group_id:'core',id:'ve-1',kind:'verify',state:'running',since:now-220000},
          {group_id:group,id:engineer(1),kind:'delegate',state:'done',since:assigned}]:
        i===3?[1,2].map(n=>({id:engineer(n),group_id:group,kind:'delegate',state:'running',since:assigned})):[]}
  })
  c.now=active.flatMap(f=>f.people.filter(p=>p.state==='running').map(p=>({group_id:p.group_id,member_id:p.id,goal_id:f.goal_id,
    since:p.since,state:'working' as const,action:p.kind==='verify'?'做截图核对':p.kind==='human'?'拆清单':'改代码'})))
  const finished:WorkFlow[]=['为什么叫设置？它能设置什么？','手机图标不要用 sips 处理','设置里的图标改成彩色',
    '提示条移到顶部','画布详情卡随内容变高','为什么要分两个入口','目标怎么删除'].map((title,i)=>({
      task_id:'old-'+i,rev:1,origin:'human',state:'done',goal_id:'',title,mode:i===0||i>4?'question':'code',items:[],people:[],
      started_at:now-60*minute,first_reply_ms:(i+1)*minute,finished_at:now-i*minute,member_ms:minute,
      group_ids:i===0||i>4?[]:[c.groups[4+i].id]}))
  view.canvas={active,finished,issue_lists:[],batch:{at:now-8*minute,number:1,lists:['T-1'],phase:'宿主测试',step:2,total:4}}
  return now
}
