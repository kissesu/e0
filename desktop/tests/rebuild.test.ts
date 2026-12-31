import { test } from 'node:test'
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readdirSync, rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { DatabaseSync } from 'node:sqlite'

test('重建只接受已采用的内容和可核实的本地提交', t => {
  const root=mkdtempSync(join(tmpdir(),'e0-rebuild-test-'))
  t.after(()=>rmSync(root,{recursive:true,force:true}))
  const db=new DatabaseSync(join(root,'e0.sqlite'))
  t.after(()=>db.close())
  db.exec(`CREATE TABLE releases(id TEXT,fingerprint TEXT,manifest TEXT,abilities TEXT);
    CREATE TABLE release_choices(release_id TEXT,event_id TEXT);
    CREATE TABLE events(id TEXT,kind TEXT,data TEXT);`)
  const meta={version:'0.1.0'}
  const hash=createHash('sha256').update(JSON.stringify([meta,[]])).digest('hex')
  const version='v0.1.0+'+hash.slice(0,12)
  function rejects(reason:string){
    const run=spawnSync(process.execPath,['--no-warnings',resolve('scripts/rebuild.mjs'),
       '--data',root,'--version',version],{encoding:'utf8',env:{...process.env,TMPDIR:root}})
    assert.equal(run.status,1)
    assert.ok(run.stderr.includes(reason),run.stderr)
    assert.doesNotMatch(run.stderr,/未公开字段/)
    assert.equal(readdirSync(root).filter(f=>f.startsWith('e0-rebuild-')).length,0)
  }
  db.prepare('INSERT INTO releases VALUES(?,?,?,?)').run(version,hash,JSON.stringify(meta),'[]')
  rejects('找不到已生效版本')
  db.prepare('INSERT INTO release_choices VALUES(?,?)').run(version,'采用')
  db.prepare('INSERT INTO events VALUES(?,?,?)').run('采用','version.adopted',JSON.stringify({fingerprint:hash}))
  rejects('缺少可重建的本地源码记录')
  db.prepare('UPDATE releases SET manifest=?').run(JSON.stringify({...meta,extra:'未公开字段'}))
  rejects('版本清单与采用回执不符')
})
