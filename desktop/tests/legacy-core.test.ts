import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

test('旧独立版清理只移除所选的原始新增文件，核对后变化则停下', t => {
  const root=mkdtempSync(join(tmpdir(),'旧版-'))
  t.after(()=>rmSync(root,{recursive:true,force:true}))
  const repo=join(root,'work/core')
  mkdirSync(join(repo,'源码'),{recursive:true})
  const git=(...args:string[])=>execFileSync('/usr/bin/git',['-c','user.name=e0','-c','user.email=local@e0.invalid',...args],
    {cwd:repo,encoding:'utf8',env:{HOME:root,PATH:'/usr/bin:/bin',GIT_CONFIG_NOSYSTEM:'1'}}).trim()
  const run=(...args:string[])=>execFileSync(process.execPath,['scripts/clean-legacy-core.mjs',repo,...args],
    {encoding:'utf8',stdio:'pipe'})
  const write=(name:string,text=name)=>writeFileSync(join(repo,name),text)
  git('init','-q','-b','main')
  write('源码/原有')
  git('add','.')
  git('commit','-qm','原有内容')
  for (const f of ['源码/旧文件','源码/个人改过','源码/未提交','源码/已暂存','源码/曾修改','e0 Next.dmg','其他']) write(f)
  write('源码/原有','覆盖')
  git('add','.')
  git('commit','-qm','保留任务 T-e681d347a1fb4818 的工作进度')
  write('源码/个人改过','保留')
  write('源码/曾修改','后来修改')
  git('commit','-qam','后续修改')
  write('源码/曾修改')
  git('commit','-qam','又改回去')
  write('源码/未提交','个人草稿')
  write('源码/已暂存','个人暂存')
  git('add','源码/已暂存')
  write('源码/本地文件')
  assert.match(run(),/可选路径 "源码" 1/)
  const paths=['--','源码','e0 Next.dmg']
  const preview=run(...paths)
  const token=preview.match(/核对码 (\w+)/)![1]
  assert.equal(preview.match(/待移除/g)?.length,2)
  assert.throws(()=>run('--apply',token,'--','.'))
  write('源码/旧文件','预览后编辑')
  assert.throws(()=>run('--apply',token,...paths))
  assert(existsSync(join(repo,'e0 Next.dmg')))
  write('源码/旧文件')
  assert.match(run('--apply',token,...paths),/已清理文件数 2/)
  for (const f of ['源码/旧文件','e0 Next.dmg']) assert(!existsSync(join(repo,f)))
  for (const f of ['源码/本地文件','源码/曾修改','源码/原有','其他']) assert(existsSync(join(repo,f)))
  assert.equal(readFileSync(join(repo,'源码/个人改过'),'utf8'),'保留')
  assert.equal(readFileSync(join(repo,'源码/未提交'),'utf8'),'个人草稿')
  assert.equal(git('-c','core.quotePath=false','diff','--cached','--name-only'),'源码/已暂存')
  assert.doesNotMatch(run(...paths),/待移除/)
})
