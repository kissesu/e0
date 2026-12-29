// 人工生成的历史负载。用多帧压缩保存大段无关记录，保留逐字节解压、跳过、续读的开销。
import {DatabaseSync} from 'node:sqlite'
import {zstdCompressSync} from 'node:zlib'
import {join} from 'node:path'
import {mkdir,writeFile,appendFile,open,utimes,realpath,stat} from 'node:fs/promises'
import {setTimeout as wait} from 'node:timers/promises'
import {type Page} from 'playwright-core'
import assert from 'node:assert/strict'
import {button,desktop} from './desktop'

const line=(object:unknown)=>JSON.stringify(object)+'\n'
const meta=(id:string)=>line({type:'session_meta',payload:{id}})+line({type:'turn_context',payload:{model:'gpt-6.2-sol'}})
const sample=(when:number,total:number)=>line({type:'event_msg',timestamp:new Date(when).toISOString(),
  payload:{type:'token_count',info:{total_token_usage:{total_tokens:total},
    last_token_usage:{total_tokens:50000,input_tokens:40000,cached_input_tokens:12000,output_tokens:10000}}}})
const filler=(type:string)=>{
  const template=line({type,payload:' '})
  const padding='a'.repeat(65536-template.length+1)
  return Buffer.from(line({type,payload:padding}).repeat(16))
}
export async function loadTest(suite:Awaited<ReturnType<typeof desktop>>,folder:string,sizing:string,big:boolean,before:boolean){
  const home=await realpath(join(suite.root,'..'))
  const fresh=join(home,'.codex','sessions','rollout-recent.jsonl')
  const packed=join(home,'.codex','archived_sessions','rollout-old.jsonl.zst')
  const old=join(home,'.claude','projects','load','old.jsonl')
  const count=big?8011:1280
  const blocks=big?630:24
  let started=0
  const prepare=async()=>{
    for(const f of [old,packed,fresh])await mkdir(join(f,'..'),{recursive:true})
    const at=Date.now()-12*86400000
    const claude=await open(old,'w')
    try{
      const buffer=filler('progress')
      for(let i=0;i<blocks;i++)await claude.writeFile(buffer)
      await claude.writeFile(line({type:'assistant',timestamp:new Date(at).toISOString(),requestId:'old',
        cwd:join(home,'terminal'),message:{id:'old',model:'claude-sonnet-4-6',usage:{input_tokens:1000,output_tokens:2000}}}))
    }finally{await claude.close()}
    const frame=zstdCompressSync(filler('response_item'))
    await writeFile(packed,Buffer.concat([zstdCompressSync(meta('archived')+sample(at,50000)),
      ...Array(count).fill(frame),zstdCompressSync(sample(at,100000))]))
    await writeFile(fresh,meta('recent')+sample(Date.now(),50000))
    await utimes(old,at/1000,at/1000)
    await utimes(packed,at/1000+1,at/1000+1)
    started=Date.now()
  }
  const {page:p}=await suite.restart(sizing,prepare)
  const when=()=>Date.now()-started
  const shot=async(page:Page,name:string)=>page.screenshot({path:join(folder,name+'.jpg'),quality:92,scale:'css'})
  await p.locator('#sname').waitFor()
  const account=when()
  await p.locator('#sname').fill('清禾')
  await button(p,'继续').click()
  await p.locator('.prov').waitFor()
  const first=when()
  const db=before?null:new DatabaseSync(join(home,'data','local-usage.sqlite'),{readOnly:true})
  const countRows=()=>db?.prepare('SELECT count(*) AS n FROM samples').get()?.n as number
  try {
    const opening=countRows()
    if(!before)assert(opening>=1&&opening<4,'进入接入模型时未处于建索引过程中 '+opening)
    await button(p,'继续').click()
    await button(p,'稍后登记').click()
    await p.locator('dialog').waitFor({state:'hidden'})
    await p.locator('#meter').click()
    await p.locator('#usage').waitFor()
    const panel=when()
    const beforeWrite=countRows()
    const delay=Date.now()
    await appendFile(fresh,sample(Date.now(),100000))
    if(!before){
      // 历史库的其他模型可能花费更高。按模型名和请求数定位，不能依赖排序。
      await p.waitForFunction(()=>[...document.querySelectorAll('#usage .ut.r')].some(row=>row.textContent?.includes('gpt-6.2-sol')&&row.children[1]?.textContent==='2'),undefined,{timeout:5000})
    }else await wait(1050)
    const added=Date.now()-delay
    const afterWrite=countRows()
    await shot(p,'19-indexing')
    await p.keyboard.press('Escape')
    await button(p.locator('#brand'),'新目标').click()
    await p.getByRole('dialog').waitFor()
    const active=when()
    const during=countRows()
    await wait(400)
    await shot(p,'19-active')
    if(!before){
      assert(added<=5000)
      assert(beforeWrite<4)
      if(big)assert(during<5&&afterWrite<5,'交互应早于历史数据读完')
      for(let i=0;i<2100&&countRows()<5;i++)await wait(100)
      assert.equal(countRows(),5)
    }
    const complete=when()
    const report={account,first,panel,added,active,complete,opening,beforeWrite,afterWrite,during,
      codexBytes:count*1048576,claudeBytes:blocks*1048576,packed:(await stat(packed)).size}
    await writeFile(join(folder,'load.json'),JSON.stringify(report,null,2))
    console.log('隔离历史负载',report)
    const meter=await p.evaluate(()=>window.e0.meter())
    assert.equal(meter.hours.filter(row=>row.model==='gpt-6.2-sol').reduce((n,r)=>n+r.tokens!,0),before?0:200000)
    assert.equal(meter.hours.filter(row=>row.model==='claude-sonnet-4-6'&&row.at<meter.as_of-10*86400000).reduce((n,r)=>n+r.tokens!,0),before?0:3000)
    await p.keyboard.press('Escape')
    await p.locator('dialog').waitFor({state:'hidden'})
    await p.locator('#meter').click()
    await p.locator('#usage').waitFor()
    if(meter.hours.length)await button(p.locator('#urange'),'30 天').click()
    if(!before)await p.locator('#usage .ut.r').filter({hasText:'gpt-6.2-sol'}).waitFor()
    await wait(450)
    await shot(p,'19-indexed')
  }finally{db?.close()}
}
