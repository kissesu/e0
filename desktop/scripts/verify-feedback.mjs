// 核对两版真实窗口的取景记录。基线端点由旧版路径与实际卡片边界相交得到，不能只比较线条数。
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync,statSync } from 'node:fs'
import { join } from 'node:path'

const dir=process.argv[2]
assert(dir,'请提供 12 月 28 日隔离取景目录')

function endpoints(shot,after=false){
  return shot.edges.map(({from,to,source,target})=>{
    for(const end of [from,to]){
      assert(end.key&&end.distance<1,JSON.stringify(end))
    }
    if(after)assert.deepEqual([source,target],[from.key,to.key])
    return {from:from.key,to:to.key,released:to.past}
  })
}
function compare(old,current,folded=0){
  const before=endpoints(old),after=endpoints(current,true)
  const archived=before.filter(edge=>edge.released)
  assert.equal(archived.length,folded)
  const pairs=rows=>rows.map(e=>e.from+' → '+e.to).sort()
  const kept=pairs(before.filter(edge=>!edge.released))
  assert.deepEqual(pairs(after),kept)
  return {kept,archived:pairs(archived)}
}
// 首个候选与修正版另做一组相同操作，不混入基线的测量值。
function recheck(first,last,w,h){
  for(const run of [first,last]){
    assert(run.frames>0)
    for(const name of ['pending','switched','priced','priced-model','title','delivery','discuss','decision','returned']){
      assert.deepEqual(run[name].size,[w,name==='priced-model'?Math.round(h*.78)-20:h])
    }
    assert(run.manual.started>0&&run.manual.started<4350)
    assert.equal(run.manual.count,2)
    assert.equal(run.manual.blank,false)
    assert.equal(run.actual.selected,'')
  }
  assert(first.manual.ms>2500&&last.manual.ms>0&&last.manual.ms<=2500)
  assert.equal(first.actual.usd,null)
  assert.deepEqual(last.actual,{selected:'',model:'gpt-6.3-astra',usd:65.84})
  assert.match(first.repair.title,/\*\*催款清单\*\*/)
  assert.match(last.repair.title,/催款清单/)
  assert.doesNotMatch(last.repair.title,/\*\*|## /)
  assert.deepEqual(first.repair.visible,['已补交理解。'])
  assert.deepEqual(last.repair.visible,['第十项缺少日期，其他条目齐全。'])
  assert.deepEqual(first.transfer,{text:'',files:0,refs:0})
  assert.deepEqual(last.transfer,{text:'保留附件与原始引用，再核对一次。',files:1,refs:2,sent:true})
  return {
    first:first.manual,latest:last.manual,auto:last.actual,
    delivered:last.repair.visible.length,files:last.transfer.files,refs:last.transfer.refs,sent:last.transfer.sent
  }
}
function structured(first,last,w,h){
  for(const run of [first,last]){
    assert(run.frames>0)
    for(const name of ['single','multiline'])assert.deepEqual(run[name].size,[w,h])
  }
  assert.equal(first.singleTitle,'{"conclusion":"请核对所有门店的月度催款清')
  assert.equal(first.multilineTitle,'{')
  assert.equal(last.singleTitle,'请核对所有门店的月度催款清单')
  assert.equal(last.multilineTitle,'核对各店本月的缺失日期')
  return [last.singleTitle,last.multilineTitle]
}
const checks={}
for(const data of ['history','empty'])for(const [w,h] of [[1280,800],[1600,1000],[1920,1080]]){
  const id=data+'-'+w
  const read=(label,file='checks.json')=>JSON.parse(readFileSync(join(dir,label,id,file),'utf8'))
  const frameCount=(label,after)=>{
    const frames=read(label,'startup/frames.json')
    assert(frames[0].at<=16&&frames.at(-1).at>=1250)
    for(const f of frames){
      assert(statSync(join(dir,label,id,'startup',f.path)).size>0)
      if(after)assert(f.stage&&f.card&&f.talk&&!f.loading,JSON.stringify(f))
    }
    return frames.length
  }
  const old=read('before-wire'),work=read('final-work'),drawer=read('final-drawer')
  const original=read('before-cross'),six=read('final-cross')
  const goals=read('final-goals'),live=read('final-live'),look=read('final-look')
  const accounts=read('final-account','account-checks.json'),prior=read('before-account','account-checks.json')
  assert.deepEqual(accounts.delays,prior.delays)
  for(const page of [old,work,drawer,original,six,goals,live,look]){
    assert(page.frames>0,'采样未完成 '+id)
    for(const [name,sample] of Object.entries(page)){
      if(!sample?.edges)continue
      // 抽屉的 DOM 尺寸扣除 20 px 把手。原图均为整个窗口。
      const view=page===drawer&&!['research','discussion'].includes(name)
        ||page===six&&name!=='canvas'||name==='live-location'||name==='look-drawer'
      const height=({half:h*.5,low:h*.4,tall:h-60})[name]??Math.round(h*.78)
      assert.deepEqual(sample.size,[w,view?height-20:h],id+' '+name)
    }
  }
  const width=old.conversation.elements.find(el=>el[0]==='talk')[4]
  assert.equal(work.talk.box.width,width)
  assert.equal(work.talk.small.width,width)
  assert.equal(work.coreSummary.overflow,0)
  assert.deepEqual(goals.created.map(g=>g.from),['brand','search'])
  assert.deepEqual([six.crossing.hit,six.crossing.opened],['unit-2','unit-2'])
  assert.deepEqual([six.crossing.cardZ,six.crossing.canvasZ,six.crossing.pointerEvents],['1','0','none'])
  assert.equal(accounts.queriesBefore,accounts.queriesAfter)
  assert.equal(accounts.queriesAfterRecheck,accounts.queriesBefore+2)
  const timings={}
  for(const name of ['entry','personal','core','model','change','recheck']){
    const record=accounts['account-'+name]
    const limit=['change','recheck'].includes(name)?2500:200
    assert(!record.loading&&record.next>0&&record.next<=limit)
    timings[name]=record.next
  }
  assert(live.timings.node<1000&&live.timings.sidebar<1000)
  checks[id]={
    size:[w,h],width,accounts:timings,
    oldAccounts:Object.fromEntries(['entry','personal','core','model'].map(k=>[k,prior['account-'+k].next??null])),
    requestCounts:[accounts.queriesBefore,accounts.queriesAfter,accounts.queriesAfterRecheck],
    review:recheck(read('rc-recheck'),read('final-recheck'),w,h),
    provisionalTitles:structured(read('rc-structured'),read('final-structured'),w,h),
    receipt:live.timings,heights:drawer.heights,templates:drawer.templates,tabs:drawer.boundary.tabs,
    talkHeight:work.talk.box.height,turns:work.turns,coreOverflow:work.coreSummary.overflow,menu:work.coreSummary.menu.length,
    blank:work.searchGroups.total,matches:work.searchGroups.groups.map(g=>[g.name,g.titles.length,g.total||g.titles.length]),
    formats:look.formats.map(f=>f.ext),surfaces:Object.keys(look.surfaces).length,
    spend:work.spend,observerSpend:drawer.monitorSpend,
    goals:goals.created.map(({from,revision,title,milliseconds})=>({
      route:({canvas:'画布',brand:'顶栏',list:'全部目标',search:'搜索'})[from],revision,title,ms:milliseconds
    })),
    groupCount:six.crossingLayout.frames.flatMap(f=>f.cards).filter(c=>c.id.startsWith('unit-')).length,
    corner:work.cornerRect,
    samples:Object.fromEntries(['before-wire','final-work'].map((d,i)=>{
      const seen=new Map()
      const frames=read(d,'startup/frames.json').map(({path,at},j)=>{
        const bytes=readFileSync(join(dir,d,id,'startup',path))
        const hash=createHash('sha256').update(bytes).digest('hex')
        if(!seen.has(hash))seen.set(hash,'f'+String(j+1).padStart(3,'0'))
        return [seen.get(hash),at]
      })
      return [i?'after':'before',frames]
    })),
    oldFrames:frameCount('before-wire',false),frames:frameCount('final-work',true),
    workspace:compare(old.canvas,work.canvas,data==='history'?4:0),
    observer:compare(old.network,drawer.network),
    sixWorkspace:compare(original.canvas,six.canvas),
    sixObserver:compare(original.network,six.network),
    crossing:six.crossing
  }
}
console.log(JSON.stringify(checks,null,2))
