// 用本机已登记的版本重建程序。默认核对后清理，指定 --app 时才移交宿主。
// 只还原程序。授权和业务记录始终取当前值，能力修订由群内的版本选择独立处理。
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { parseArgs } from 'node:util'

function rebuild() {
  const {values} = parseArgs({options:{data:{type:'string'},version:{type:'string'},app:{type:'string'}}})
  assert(values.version && values.data,'用法 node desktop/scripts/rebuild.mjs --version 版本号 --data 数据目录 [--app 本机应用包]')
  const root=realpathSync(values.data)
  const repo=resolve(import.meta.dirname,'../..')
  const installed=values.app ? realpathSync(values.app) : undefined
  const db=new DatabaseSync(join(root,'e0.sqlite'),{readOnly:true})
  let meta
  try {
    db.exec('PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA busy_timeout=3000')
    const tagged=db.prepare(`SELECT r.* FROM releases r JOIN release_choices c ON c.release_id=r.id
      JOIN events e ON e.id=c.event_id AND e.kind='version.adopted'
      WHERE r.id=? AND json_extract(e.data,'$.fingerprint')=r.fingerprint LIMIT 1`).get(values.version)
    assert(tagged,'找不到已生效版本的记录')
    meta=JSON.parse(tagged.manifest)
    const hash=createHash('sha256').update(JSON.stringify([meta,JSON.parse(tagged.abilities)])).digest('hex')
    assert(hash===tagged.fingerprint,'版本清单与采用回执不符')
    assert.equal(values.version,'v'+meta.version+'+'+hash.slice(0,12),'版本号不匹配')
  } finally {db.close()}

  function git(args,raw=false){
    const out=execFileSync('git',['--no-replace-objects',...args],{
      cwd:repo,env:{...process.env,GIT_NO_LAZY_FETCH:'1'},maxBuffer:128*1024*1024
    })
    return raw ? out : out.toString().trim()
  }
  for (const key of ['commit','tree']) {
    assert(/^([0-9a-f]{40}|[0-9a-f]{64})$/.test(meta[key] || ''),'此构建缺少可重建的本地源码记录')
  }
  assert.equal(git(['rev-parse','--verify','--end-of-options',meta.commit+'^{commit}']),meta.commit)
  assert.equal(git(['rev-parse','--verify','--end-of-options',meta.commit+'^{tree}']),meta.tree,'源码树与已登记提交不同')
  git(['merge-base','--is-ancestor',meta.commit,'HEAD'])
  const work=realpathSync(mkdtempSync(join(tmpdir(),'e0-rebuild-')))
  try {
    const archive=git(['archive','--format=tar',meta.tree,'desktop','e0d'],true)
    execFileSync('/usr/bin/tar',['-xf','-','-C',work],{input:archive})
    const desktop=join(work,'desktop')
    const env={...process.env,E0_SOURCE_COMMIT:meta.commit,E0_SOURCE_TREE:meta.tree,CARGO_NET_OFFLINE:'true'}
    delete env.CARGO_TARGET_DIR
    const run=(bin,args)=>execFileSync(bin,args,{cwd:desktop,env,stdio:'inherit'})
    if (readFileSync(join(desktop,'package-lock.json')).equals(readFileSync(join(repo,'desktop/package-lock.json')))) {
      symlinkSync(join(repo,'desktop/node_modules'),join(desktop,'node_modules'),'dir')
    } else {
      run('npm',['ci','--offline','--no-audit','--no-fund'])
    }
    run(process.execPath,['scripts/package.mjs'])
    const {productName}=JSON.parse(readFileSync(join(desktop,'package.json'),'utf8'))
    assert(['e0','e0 Next'].includes(productName),'历史应用包名无效')
    const candidate=join(desktop,'release',productName+'.app')
    const actual=JSON.parse(readFileSync(join(candidate,'Contents/Resources/release.json'),'utf8'))
    for(const key of ['source_hash','lock_hash','desktop_hash','main_hash','bridge_hash','git_version','git_hash','version','protocol','data_format']){
      assert.equal(actual[key],meta[key],'重建后与原记录不符 '+key)
    }
    run('/usr/bin/codesign',['--verify','--strict','--deep',candidate])
    console.log('已核对原提交、源码、依赖、数据格式、桌面和桥接内容',values.version)
    console.log('宿主构建',actual.build,'原版本',meta.build)
    assert(actual.build===meta.build,'宿主内容与原版本不同，需按新候选重新验证')
    if (installed) {
      const processes=execFileSync('/bin/ps',['-axo','comm='],{encoding:'utf8'}).split('\n')
      assert(!processes.includes(join(installed,'Contents/MacOS/e0')),'请在前台已关闭时移交程序')
      run(join(installed,'Contents/Resources/e0d'),['upgrade','--data',root,'--app',installed,'--candidate',candidate])
    }
  } finally {
    rmSync(work,{recursive:true,force:true})
  }
}
try {
  rebuild()
} catch(error) {
  const cause=error.code==='ERR_ASSERTION' && !error.generatedMessage ? error.message.split('\n')[0] : '无法核实所选版本的记录或重建材料'
  console.error('已停止重建。'+cause)
  process.exitCode=1
}
