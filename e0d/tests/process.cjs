#!/usr/bin/env node
// 只在隔离测试里运行。两层工具各自脱离父进程组，忽略温和停止，异常时也自行到期。
'use strict'
const fs = require('node:fs')
const {spawn} = require('node:child_process')
const {createInterface} = require('node:readline')

function detach(mode, ready) {
  const child = spawn(process.execPath, [__filename, mode], {
    detached: true, stdio: ['ignore', 'pipe', 'ignore']
  })
  child.stdout.once('data', line => {
    child.stdout.destroy()
    child.unref()
    ready([child.pid, ...JSON.parse(line)])
  })
}

function tools(ready) {
  detach('parent', pids => {
    fs.writeFileSync(process.env.E0_PROCESS_MARKER, JSON.stringify(pids))
    ready()
  })
}

if (process.argv[2] === 'parent' || process.argv[2] === 'leaf') {
  process.on('SIGTERM', () => {})
  setTimeout(() => process.exit(0), 12000)
  if (process.argv[2] === 'parent') {
    detach('leaf', pids => process.stdout.write(JSON.stringify(pids) + '\n'))
  } else {
    process.stdout.write('[]\n')
  }
} else if (require.main === module) {
  const emit = v => process.stdout.write(JSON.stringify(v) + '\n')
  const session = '隔离会话', turn = '隔离回合', identity = '隔离身份'
  createInterface({input: process.stdin}).on('line', line => {
    const input = JSON.parse(line)
    if (input.op === 'run') {
      emit({kind:'identity', identity})
      emit({kind:'session', session, model:input.model, effort:input.effort})
    } else if (input.op === 'dispatch') {
      emit({kind:'accepted', session, turn})
      tools(() => {
        emit({kind:'delta', session, turn, text:'就绪'})
        emit({kind:'result', session, turn, text:'就绪', identity})
      })
    }
  })
} else {
  exports.turn = ({p, complete}) => {
    tools(() => {
      if (p.input[0].text === '断线') process.exit(71)
      if (p.input[0].text === '挂起') {
        process.on('SIGTERM', () => {})
        fs.writeFileSync(process.env.E0_PROCESS_MARKER + '.client', String(process.pid))
        setTimeout(() => process.exit(0), 12000)
      }
      complete('就绪')
    })
    return true
  }
}
