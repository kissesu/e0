// 只处理已知历史提交新增、此后从未改过且本人逐项选中的路径。默认只读。
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { lstatSync, realpathSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'

function clean() {
  const { positionals: [path, ...paths], values } = parseArgs({allowPositionals:true,options:{apply:{type:'string'}}})
  assert(path,'用法 node desktop/scripts/clean-legacy-core.mjs 工作仓库 [--apply 核对码] [-- 相对路径…]')
  const repo = realpathSync(path)
  assert(repo===resolve(path) && repo.endsWith('/work/core') && lstatSync(join(repo,'.git')).isDirectory(),
    '请指定工作资料库中独立的 work/core 仓库，不能经过链接')
  for (const part of paths) assert(part.split('/').every(p=>p && p!=='.' && p!=='..'),'请逐个指定相对路径，不要选择整个仓库')
  function git(args,input) {
    const bytes=execFileSync('/usr/bin/git',['--no-replace-objects','--literal-pathspecs','-c','core.hooksPath=/dev/null',
      '-c','core.fsmonitor=false','-c','user.name=e0','-c','user.email=local@e0.invalid','-c','commit.gpgsign=false',...args],{
      cwd:repo,input,maxBuffer:128*1024*1024,env:{PATH:'/usr/bin:/bin',HOME:'/var/empty',GIT_CONFIG_NOSYSTEM:'1',
        GIT_CONFIG_GLOBAL:'/dev/null',GIT_OPTIONAL_LOCKS:'0',GIT_ALLOW_PROTOCOL:'',GIT_NO_LAZY_FETCH:'1'}
    })
    return new TextDecoder('utf-8',{fatal:true}).decode(bytes)
  }
  assert.equal(git(['rev-parse','--show-toplevel']).trim(),repo,'工作仓库根目录不符')
  const head=git(['rev-parse','HEAD']).trim()
  const title='保留任务 T-e681d347a1fb4818 的工作进度'
  const commits=git(['log','--no-merges','--format=%H %s','--fixed-strings','--grep='+title,head])
    .split('\n').filter(line=>line.slice(line.indexOf(' ')+1)===title)
  assert.equal(commits.length,1,'无法唯一确定带入独立版的历史提交')
  const source=commits[0].split(' ')[0]
  const names=args=>git(args).split('\0').filter(Boolean)
  const added=names(['diff-tree','--root','--no-commit-id','--name-only','--no-renames','--diff-filter=A','-r','-z',source])
  const changed=new Set([
    ...names(['log','--format=','--name-only','--no-renames','-z',source+'..'+head]),
    ...names(['diff','--no-renames','--name-only','-z',source,'HEAD']),
    ...names(['diff','--no-renames','--name-only','-z','HEAD']),
    ...names(['diff','--no-renames','--cached','--name-only','-z','HEAD']),
    ...names(['ls-files','-v','-z']).filter(line=>!line.startsWith('H ')).map(line=>line.slice(2))
  ])
  const selected=added.filter(file=>!paths.length || paths.some(dir=>file===dir || file.startsWith(dir+'/')))
  const remove=selected.filter(file=>!changed.has(file)).sort()
  const token=createHash('sha256').update(JSON.stringify([repo,source,head,paths,remove])).digest('hex')
  if (values.apply===undefined) {
    const groups=new Map()
    for (const file of remove) {
      const group=paths.length ? file : file.split('/')[0]
      groups.set(group,(groups.get(group)??0)+1)
    }
    console.log('来源提交',source)
    for (const [name,n] of groups) console.log(paths.length?'待移除':'可选路径',JSON.stringify(name),n)
    console.log('保留有后续改动的文件数',selected.length-remove.length)
    if (paths.length && remove.length) console.log('核对码',token)
    return
  }
  assert(paths.length && remove.length && token===values.apply,'选择或工作内容已变化，请先重新预览')
  const files=remove.join('\0')+'\0'
  const spec=['--pathspec-from-file=-','--pathspec-file-nul']
  git(['rm','-q',...spec],files)
  git(['commit','-q','--only','-m','移除旧独立版源码和安装包，保留后续改动',...spec],files)
  console.log('已清理文件数',remove.length,'本地提交',git(['rev-parse','HEAD']).trim())
}
try {clean()} catch (e) {console.error(e.message); process.exitCode=1}
