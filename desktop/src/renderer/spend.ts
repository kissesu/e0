import type { Spend } from '../api'

export const basis = '按每百万 Token 的输入、缓存读取和输出价格估算'
export const money = (n: number | null | undefined) =>
  n == null ? '—' : n > 0 && n < .01 ? '<$0.01' : '$' + n.toFixed(2)

export function sumSpend(rows: Partial<Spend>[]): Spend {
  const missing = new Set<string>()
  let total: number | null = 0, sub: number | null = 0, extra: number | null = 0, unknown: number | null = 0
  let priced: number | null = null
  const add = (a: number | null, b: number | null | undefined) => a == null || b == null ? null : a + b
  for (const r of rows) {
    for (const id of r.missing_models ?? []) missing.add(id)
    total = add(total,r.usd)
    const value = r.usd ?? r.priced_usd ?? ((r.subscription_usd ?? 0) + (r.extra_usd ?? 0) + (r.unassigned_usd ?? 0) || null)
    if (value != null) priced = (priced ?? 0) + value
    sub = add(sub,r.subscription_usd === undefined ? (r.subscription ? r.usd : 0) : r.subscription_usd)
    extra = add(extra,r.extra_usd === undefined ? 0 : r.extra_usd)
    unknown = add(unknown,r.unassigned_usd === undefined ?
      (r.subscription || r.extra_usd !== undefined ? 0 : r.usd) : r.unassigned_usd)
  }
  return {usd:total, priced_usd:priced, subscription_usd:sub, extra_usd:extra, unassigned_usd:unknown,
    missing_models:[...missing], missing_usage:rows.some(r=>r.missing_usage)}
}

export function amountLabel(row: Partial<Spend>) {
  if (row.usd != null) return money(row.usd)
  const known = row.priced_usd ?? ((row.subscription_usd ?? 0)+(row.extra_usd ?? 0)+(row.unassigned_usd ?? 0))
  return known > 0 ? (known < .01 ? '>$0' : '≥$'+(Math.floor((known+known*Number.EPSILON)*100)/100).toFixed(2)) : '—'
}

export function breakdown(row: Spend) {
  return [row.subscription_usd ? '订阅额度内 '+money(row.subscription_usd) : '',
    row.extra_usd ? '额外付费 '+money(row.extra_usd) : ''].filter(Boolean).join(' · ')
}
