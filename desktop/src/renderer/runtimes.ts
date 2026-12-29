import type { Grant } from '../api'

export const environments = [
  { id: 'ios_simulator', name: 'iOS 模拟器', detail: '允许成员使用 xcrun simctl 和模拟器服务。' },
  { id: 'docker', name: 'Docker', detail: '允许成员连接本机 Docker，在容器里运行任意程序。' },
] as const

export function runtimeNames(grant?: Grant) {
  return environments.filter(e=>grant?.runtimes?.[e.id]).map(e=>e.name).join('、') || '全部关闭'
}
