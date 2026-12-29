#!/usr/bin/env node
// 沿用应用的真实桥接和 SDK。只在隔离目录替换 CLI 的路径，原样收发所有协议帧。
const {spawn}=require('node:child_process')
const {readFileSync,realpathSync}=require('node:fs')
const {join}=require('node:path')
const {createInterface}=require('node:readline')
const home=realpathSync(process.env.HOME)
if(!home.startsWith('/private/tmp/e0-workspace-'))process.exit(41)
const bridge=readFileSync(join(home,'.fixture'),'utf8')
const client=spawn(process.execPath,[bridge],{env:{...process.env,E0_CLAUDE_TEST_HOME:process.env.HOME,E0_CLAUDE_CASE:'localUsage'},
  stdio:['pipe','inherit','inherit']})
client.on('exit',n=>process.exit(n??1))
const input=createInterface({input:process.stdin})
input.on('line',line=>{
  const frame=JSON.parse(line)
  if(['run','delete','catalog'].includes(frame.op))frame.cli=join(__dirname,'claude-code.cjs')
  client.stdin.write(JSON.stringify(frame)+'\n')
})
input.on('close',()=>client.stdin.end())
