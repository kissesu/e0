import type { Spend } from '../api'

export const basis = '按官方标准短上下文的输入、缓存读取、输出单价折算。Claude 缓存写入按普通输入计。实际扣费以供应商账单为准。'
export const money = (n: number | null | undefined) =>
  n == null ? '未计全' : n > 0 && n < .01 ? '<$0.01' : '$' + n.toFixed(2)

export function sumSpend(rows: Partial<Spend>[]): Spend {
  const missing = new Set<string>()
  let total: number | null = 0, sub: number | null = 0, extra: number | null = 0, unknown: number | null = 0
  const add = (a: number | null, b: number | null | undefined) => a == null || b == null ? null : a + b
  for (const r of rows) {
    for (const id of r.missing_models ?? []) missing.add(id)
    total = add(total,r.usd)
    sub = add(sub,r.subscription_usd === undefined ? (r.subscription ? r.usd : 0) : r.subscription_usd)
    extra = add(extra,r.extra_usd === undefined ? 0 : r.extra_usd)
    // 无计费标记的旧回执只计入折算总额，不能将它当作已发生的额外扣费。
    unknown = add(unknown,r.unassigned_usd === undefined ?
      (r.subscription || r.extra_usd !== undefined ? 0 : r.usd) : r.unassigned_usd)
  }
  return {usd:total, subscription_usd:sub, extra_usd:extra, unassigned_usd:unknown,
    missing_models:[...missing], missing_usage:rows.some(r=>r.missing_usage)}
}

export function amountLabel(row: Partial<Spend>, model = false) {
  const n = row.missing_models?.length
  if (n) return model ? '缺单价' : '未计全 · ' + n + ' 个模型缺单价'
  return money(row.usd)
}

export function breakdown(row: Spend) {
  const part = (n?: number | null) => n === 0 ? '$0' : money(n)
  const {subscription_usd:sub,extra_usd:extra,unassigned_usd:unknown} = row
  return '订阅额度内 ' + part(sub) + ' · 额外付费 ' + part(extra)
    + (unknown === 0 || unknown === undefined ? '' : ' · 归属未明 ' + part(unknown))
}
