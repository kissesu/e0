#!/usr/bin/env node
// 只替换临时测试副本里的辅助程序，正式应用没有切换软件密钥的入口。
const {generateKeyPairSync,createHash,sign}=require('node:crypto')
const {readFileSync,writeFileSync,mkdirSync,unlinkSync,existsSync}=require('node:fs')
const {join}=require('node:path')
const req=JSON.parse(readFileSync(0,'utf8'))
if (!req.directory.includes('/e0-workspace-') || !req.directory.endsWith('/data/approval-keys')) process.exit(1)
mkdirSync(req.directory,{recursive:true,mode:0o700})
const path=pub=>join(req.directory,createHash('sha256').update(pub).digest('hex')+'.test')
const reply=v=>process.stdout.write(JSON.stringify(v))
if (req.operation==='generate'){
  const {publicKey,privateKey}=generateKeyPairSync('ec',{namedCurve:'P-256'})
  const {x,y}=publicKey.export({format:'jwk'})
  const pub=Buffer.concat([Buffer.from([4]),Buffer.from(x,'base64url'),Buffer.from(y,'base64url')]).toString('base64')
  writeFileSync(path(pub),privateKey.export({format:'pem',type:'pkcs8'}),{mode:0o600})
  reply({publicKey:pub})
}else if(req.operation==='sign'){
  if(req.action==='phone'&&existsSync(join(req.directory,'..','missing-signature')))reply({signature:''})
  else if(existsSync(join(req.directory,'..','hold-sign'))){
    process.once('SIGTERM',()=>{writeFileSync(join(req.directory,'cancelled'),'');process.exit(1)})
    setTimeout(()=>process.exit(1),12000)
    writeFileSync(join(req.directory,'waiting'),'')
  }else reply({signature:sign('sha256',Buffer.from(req.payload,'base64'),{key:readFileSync(path(req.publicKey)),dsaEncoding:'ieee-p1363'}).toString('base64')})
}else if(req.operation==='check')reply({biometry:'Touch ID'})
else if(req.operation==='available'){
  readFileSync(path(req.publicKey))
  reply({available:'yes',biometry:'Touch ID'})
}else if(req.operation==='retire'){
  unlinkSync(path(req.publicKey))
  reply({retired:'yes'})
}else process.exit(1)
