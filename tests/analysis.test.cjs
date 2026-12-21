const { test } = require('node:test'),
  a = require('node:assert/strict'),
  fs = require('node:fs'),
  path = require('node:path')
const { temp, start } = require('./client.cjs')
const { codex } = require('../dist/adapter.js')
test('独立适配器校验线程、回合、模型，拒绝工具授权', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const fake = path.join(folder, 'fake')
  fs.writeFileSync(
    fake,
    `#!/usr/bin/env node
const send=v=>console.log(JSON.stringify(v))
require('readline').createInterface({input:process.stdin}).on('line',s=>{
 const m=JSON.parse(s)
 if(m.id===1)send({id:1,result:{}})
 if(m.id===2)send({id:2,result:{thread:{id:'t'},model:'match'}})
 if(m.id===3){
 send({id:3,result:{turn:{id:'r'}}})
 send({id:4,method:'item/commandExecution/requestApproval',params:{}})
 }
 if(m.id===4&&m.error){
 const params={threadId:'t',turnId:'r'}
 send({method:'item/agentMessage/delta',params:{...params,threadId:'wrong',delta:'错'}})
 send({method:'item/agentMessage/delta',params:{...params,turnId:'wrong',delta:'错'}})
 send({method:'item/agentMessage/delta',params:{...params,delta:'对'}})
 send({method:'item/completed',params:{...params,item:{type:'agentMessage',text:'对'}}})
 send({method:'turn/completed',params:{...params,turn:{id:'r',status:'completed'}}})
 }
})
`,
    { mode: 0o700 },
  )
  await a.rejects(
    codex({ model: 'match', prompt: '测试' }, () => {}, new AbortController(), fake),
    /缺少交接许可/,
  )
  const events = []
  await codex(
    { model: 'match', prompt: '测试' },
    (v) => events.push(v),
    new AbortController(),
    fake,
    async () => {},
  )
  a.deepEqual(
    events.map((v) => v.kind),
    ['accepted', 'delta', 'final'],
  )
  a.equal(events.at(-1).text, '对')
  await a.rejects(
    codex({ model: 'other', prompt: '测试' }, () => {}, new AbortController(), fake),
    /不匹配/,
  )
})
test('双供应商缺凭据均保留问题，同键重试不发第二次', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const c = await start(t, folder)
  await c.project()
  const { id } = await c.run('create', { title: '分析任务' })
  for (const provider of ['codex', 'claude']) {
    const body = { id, provider, model: 'fixture', question: '只分析这句话', rev: 1 }
    const r = await c.run('ask', body, provider)
    a.deepEqual(await c.run('ask', body, provider), r)
    await c.until((s) =>
      s.feed.some((x) => x.text.includes(provider === 'codex' ? 'OPENAI_API_KEY' : 'ANTHROPIC_API_KEY')),
    )
  }
  const entries = await c.run('history', { id })
  a.equal(entries.length, 2)
  a.ok(entries.every((x) => x.status === 'interrupted' && x.question === '只分析这句话'))
  await c.close()
})
test('合成协议经过真实适配器、队列、分片与终稿，重启无重发', async (t) => {
  const tools = temp(),
    folder = temp()
  t.after(() => {
    for (const f of [folder, tools]) fs.rmSync(f, { recursive: true })
  })
  fs.writeFileSync(
    path.join(tools, 'codex'),
    `#!/usr/bin/env node
const send=v=>console.log(JSON.stringify(v))
require('readline').createInterface({input:process.stdin}).on('line',s=>{
 const m=JSON.parse(s)
 if(m.id===1)send({id:1,result:{}})
 if(m.id===2)send({id:2,result:{thread:{id:'t'},model:'fixture'}})
 if(m.id===3){
 send({id:3,result:{turn:{id:'r'}}})
 const params={threadId:'t',turnId:'r'}
 for(let i=0;i<20;i++)send({method:'item/agentMessage/delta',params:{...params,delta:'片段'+i}})
 setTimeout(()=>{
 send({method:'item/completed',params:{...params,item:{type:'agentMessage',text:'最终回复'}}})
 send({method:'turn/completed',params:{...params,turn:{id:'r',status:'completed'}}})
 },450)
 }
})
`,
    { mode: 0o700 },
  )
  const c = await start(t, folder, tools)
  const p = await c.project()
  const { id } = await c.run('create', { title: '校验' })
  const body = { provider: 'codex', model: 'fixture', question: '合成输入', id, rev: 1 }
  const first = await c.run('ask', body, 'once')
  const cancel = await c.run('ask', body, 'cancel')
  await c.run('interrupt', { id: cancel.id })
  const state = await c.until((s) => s.feed.some((x) => x.text.includes('最终回复')))
  a.equal(state.feed.filter((x) => x.type === 'delta').length, 20)
  const history = await c.run('history', { id })
  a.equal(history.find((x) => x.id === first.id).answer, '最终回复')
  a.equal(history.find((x) => x.id === cancel.id).status, 'cancelled')
  await c.close()
  const again = await start(t, folder)
  again.choose(p)
  a.deepEqual(await again.run('ask', body, 'once'), first)
  a.deepEqual(await again.run('history', { id }), history)
  await again.close()
})
test('按项目配置模型、排队修订保持原模型、旧内容不能覆盖或重发', async (t) => {
  const folder = temp()
  t.after(() => fs.rmSync(folder, { recursive: true }))
  const c = await start(t, folder)
  const p = await c.project()
  const profile = { provider: 'claude', model: 'fixture-one', rev: 1 }
  await c.run('profile', profile)
  await a.rejects(c.run('profile', profile))
  await a.rejects(c.run('profile', { provider: 'other', model: 'bad', rev: 2 }))
  await c.project()
  a.equal((await c.run('read')).profile.provider, null)
  c.choose(p)
  const { id } = await c.run('create', { title: '排队' })
  const view = await c.run('read')
  a.equal(view.profile.model, profile.model)
  const entries = await Promise.all(
    Array.from({ length: 6 }, (_, i) => c.run('ask', { ...profile, id, question: '问题' + i })),
  )
  await c.run('pause', { enabled: true, rev: 1 })
  const last = entries.at(-1)
  await c.run('profile', { provider: 'codex', model: 'fixture-two', rev: 2 })
  const edit = { id: last.id, messageRev: 1, question: '新问题' }
  await c.run('reviseQuestion', edit, 'edit')
  await c.run('reviseQuestion', edit, 'edit')
  await a.rejects(c.run('reviseQuestion', { ...edit, question: '旧覆盖' }))
  const revised = (await c.run('history', { id })).find((x) => x.id === last.id)
  a.equal(revised.question, edit.question)
  a.equal(revised.requested, profile.model)
  a.equal(revised.messageRev, 2)
  await c.run('interrupt', { id: last.id })
  await a.rejects(c.run('reviseQuestion', { ...edit, messageRev: 2 }))
  await c.close()
})
