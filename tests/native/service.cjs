// 由 run.cjs 启动。普通任务经正式服务程序真实执行，需要系统保护可用。
const { test } = require('node:test')
const { ordinary, repaired } = require('../ordinary.cjs')
const { switched } = require('../j2b-switch.cjs')
const { services } = require('./suite.cjs')

test(services[0], (t) => ordinary(t))
test(services[1], (t) => switched(t, ordinary))
test(services[2], (t) => repaired(t, 'claude'))
test(services[3], (t) => repaired(t, 'codex'))
