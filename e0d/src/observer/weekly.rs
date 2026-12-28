//! 只在观测页读取已提交的账号采样和 Token 增量。以供应商重置时间划分订阅周。
use super::*;
use chrono::{Local, TimeZone};
use std::collections::BTreeMap;

const WEEK: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Copy)]
struct Reading {
    reset: i64,
    used: f64,
}

fn reading(provider: &str, limits: &Value, at: i64) -> Option<Reading> {
    if limits["overage"] == true {
        return None;
    }
    for key in ["primary", "secondary"] {
        let w = &limits[key];
        let weekly = match provider {
            "codex" => {
                limits["limitId"].as_str().is_none_or(|id| id == "codex")
                    && w["windowDurationMins"] == 10080
            }
            "claude" => w["rateLimitType"] == "seven_day",
            _ => false,
        };
        if !weekly {
            continue;
        }
        let Some(raw) = w["resetsAt"].as_i64() else {
            continue;
        };
        let reset = if raw < 1_000_000_000_000 {
            raw.saturating_mul(1000)
        } else {
            raw
        };
        if reset <= at || reset > at + WEEK {
            continue;
        }
        // SDK 的结构化周用量以百分数返回，限额事件的 utilization 为比例。
        let used = w["usedPercent"].as_f64().or_else(|| {
            if provider != "claude" {
                return None;
            }
            w["utilization"]
                .as_f64()
                .filter(|v| (0.0..=1.0).contains(v))
                .map(|v| v * 100.0)
        });
        if let Some(used) = used.filter(|v| (0.0..=100.0).contains(v)) {
            return Some(Reading { reset, used });
        }
    }
    None
}

// 以固定的标准短上下文文本单价比较各周。每百万 Token 的美元价依次为输入、缓存读取、输出。
// https://developers.openai.com/api/docs/pricing/ 及各模型价格页，2026-12-27。
// 仅按增量计价。缓存读取已含在 Codex 输入中，推理已含在输出中。
pub(super) fn rates(model: &str) -> Option<(f64, f64, f64)> {
    Some(match model {
        "gpt-6.3-astra" | "gpt-6.2-astra" => (8., 0.40, 40.),
        "gpt-6.2-sol" | "gpt-6.1-sol" => (2., 0.10, 10.),
        "gpt-6.1-terra" => (1., 0.05, 5.),
        "gpt-6-luna" => (0.10, 0.01, 0.50),
        "gpt-6-astra" => (10., 1., 50.),
        "gpt-6-sol" => (2., 0.20, 10.),
        "gpt-5.6-sol" => (5., 0.50, 30.),
        "gpt-5.6-terra" => (2., 0.20, 12.),
        "gpt-5.6-luna" => (0.20, 0.02, 1.20),
        _ => return None,
    })
}

pub(super) fn estimate(provider: &str, model: &str, usage: &Value) -> Option<f64> {
    if usage["billing"] == "subscription" {
        return None;
    }
    let delta = &usage["delta"];
    let tokens = delta["totalTokens"].as_u64()?;
    if tokens == 0 {
        return Some(0.0);
    }
    if provider == "claude" {
        return usage["estimatedCostUSD"]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.);
    }
    let (input, cached, output) = rates(model)?;
    let i = delta["inputTokens"].as_u64()?;
    let c = delta["cachedInputTokens"].as_u64()?;
    let o = delta["outputTokens"].as_u64()?;
    if i.checked_add(o)? != tokens {
        return None;
    }
    Some((i.checked_sub(c)? as f64 * input + c as f64 * cached + o as f64 * output) / 1_000_000.)
}

/// 订阅内回执不计价。只有应计价的回执全部齐全，合计才有金额。
#[derive(Clone, Copy, Default)]
pub(super) struct Spend {
    pub(super) usd: Option<f64>,
    included: bool,
    billed: bool,
}
impl Spend {
    pub(super) fn add(&mut self, usd: Option<f64>, subscription: bool) {
        if subscription {
            self.included = true;
            return;
        }
        self.usd = if self.billed {
            self.usd.zip(usd).map(|(a, b)| a + b)
        } else {
            usd
        };
        self.billed = true;
    }
    pub(super) fn subscription(&self) -> bool {
        self.included && !self.billed
    }
}

#[derive(Clone, Copy, Default)]
struct Bucket {
    tokens: Option<u64>,
    cost: Spend,
}
impl Bucket {
    fn add(&mut self, n: u64, e: &Entry) {
        self.cost.add(e.usd, e.subscription);
        self.tokens = Some(self.tokens.unwrap_or_default().saturating_add(n));
    }
}

struct Entry {
    subscription: bool,
    usd: Option<f64>,
    at: i64,
    reading: Option<Reading>,
    tokens: Option<u64>,
    cached: Option<u64>,
    overage: bool,
}

fn period(entries: &[Entry], reset: Option<i64>, now: i64) -> Value {
    let end = reset.unwrap_or(now);
    let start = end - WEEK;
    let mut total = Bucket::default();
    let mut cache = Some(0_u64);
    let mut first = None;
    let mut latest = None;
    let mut samples = 0;
    let mut suspect = false;
    let mut covered = 0;
    for e in entries {
        if e.at < start || e.at >= end && reset.is_some() {
            continue;
        }
        suspect |= e.overage;
        if let Some(n) = e.tokens {
            total.add(n, e);
            if n > 0 {
                cache = cache.zip(e.cached).map(|(a, b)| a + b);
            }
        }
        if let Some(r) = e.reading.filter(|r| Some(r.reset) == reset) {
            let tokens = total.tokens.unwrap_or_default();
            let (base, before) = *first.get_or_insert((r.used, tokens));
            if let Some((last, _)) = latest {
                // 同一重置周期内回退可能是并发旧读数，保留观测值，停止外推。
                suspect |= r.used < last;
            }
            if r.used > base {
                covered = tokens - before;
            }
            samples += 1;
            latest = Some((r.used, e.at));
        }
    }
    let used = latest.map(|(p, _)| p);
    let points = used.zip(first).map(|(p, (start, _))| p - start);
    // 两端以实际读数夹住，采样前和末次读数后的用量只进入实录。
    let rate = points
        .filter(|n| !suspect && *n >= 2.0 && covered > 0)
        .map(|n| covered as f64 / n);
    json!({
        "usd":total.cost.usd,"subscription":total.cost.subscription(),
        "start":start,"reset":reset,"sample_at":latest.map(|(_,t)|t),"used":used,
        "samples":samples,"points":points,"tokens":total.tokens,"cached":total.tokens.and(cache),
        "per_point":rate,"capacity":rate.map(|r| r*100.0),
        "remaining":rate.zip(used).map(|(r,p)|r*(100.0-p)),
        "unreliable":suspect
    })
}

// 日期按本地午夜划分，跨夏令时时一天不一定等于 24 小时。分钟按绝对时刻划分。
// 下标从旧到新，未收到回执保留 null，不能把它当成实际零消耗。
struct Series {
    daily: Vec<Bucket>,
    minutes: Vec<Bucket>,
    older: BTreeMap<chrono::NaiveDate, Bucket>,
    last_at: Option<i64>,
}

fn series(entries: &[Entry], now: i64) -> Series {
    let mut older = BTreeMap::<_, Bucket>::new();
    let mut days = vec![Bucket::default(); 30];
    let mut minutes = vec![Bucket::default(); 60];
    let mut last = None;
    let today = Local
        .timestamp_millis_opt(now)
        .single()
        .unwrap()
        .date_naive();
    for entry in entries {
        let Some(n) = entry.tokens else { continue };
        if entry.at > now {
            continue;
        }
        let Some(at) = Local.timestamp_millis_opt(entry.at).single() else {
            continue;
        };
        let age = today.signed_duration_since(at.date_naive()).num_days();
        last = Some(entry.at);
        if age >= 30 {
            older.entry(at.date_naive()).or_default().add(n, entry);
        }
        if !(0..30).contains(&age) {
            continue;
        }
        let day = &mut days[29 - age as usize];
        day.add(n, entry);
        let ago = now / 60000 - entry.at / 60000;
        if (0..60).contains(&ago) {
            let minute = &mut minutes[59 - ago as usize];
            minute.add(n, entry);
        }
    }
    Series {
        daily: days,
        minutes,
        older,
        last_at: last,
    }
}

fn report(entries: &[Entry], now: i64) -> Value {
    // 空闲时重置时间可能顺延，同一段用量只落入最近一次确认的窗口。
    let mut resets = vec![];
    for r in entries.iter().rev().filter_map(|e| e.reading) {
        if resets.last().is_none_or(|end| r.reset <= end - WEEK) {
            resets.push(r.reset);
        }
    }
    let current = resets.first().copied().filter(|end| *end > now);
    let history: Vec<_> = resets
        .into_iter()
        .filter(|end| *end <= now && *end >= now - 3 * WEEK)
        .take(3)
        .map(|end| period(entries, Some(end), now))
        .collect();
    let Series {
        daily,
        minutes,
        older,
        last_at,
    } = series(entries, now);
    let earlier: Vec<_> = older
        .into_iter()
        .map(|(day, b)| json!({"date":day.to_string(),"tokens":b.tokens,"usd":b.cost.usd,"subscription":b.cost.subscription()}))
        .collect();
    json!({"earlier":earlier,"current":period(entries,current,now),"history":history,
        "daily":daily.iter().map(|b|b.tokens).collect::<Vec<_>>(),
        "minutes":minutes.iter().map(|b|b.tokens).collect::<Vec<_>>(),
        "daily_subscription":daily.iter().map(|b|b.cost.subscription()).collect::<Vec<_>>(),
        "minutes_subscription":minutes.iter().map(|b|b.cost.subscription()).collect::<Vec<_>>(),
        "daily_usd":daily.iter().map(|b|b.cost.usd).collect::<Vec<_>>(),
        "minutes_usd":minutes.iter().map(|b|b.cost.usd).collect::<Vec<_>>(),"last_at":last_at})
}

pub(super) fn read(db: &Connection, now: i64) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT t.at,t.kind,a.provider,a.identity,e.data,a.model
         FROM timeline t JOIN host.events e ON e.seq=t.seq AND e.id=t.id
         JOIN host.attempts a ON a.id=t.attempt_id
         WHERE t.kind IN ('identity','limits','usage') AND t.at <= ?2 AND (t.at >= ?1 OR t.kind='usage')
           AND a.identity<>'' AND a.provider IN ('codex','claude') ORDER BY t.seq",
    )?;
    let mut rows = stmt.query(params![now - 31 * 86_400_000, now])?;
    let mut groups = BTreeMap::<(String, String), Vec<Entry>>::new();
    while let Some(row) = rows.next()? {
        let at = row.get(0)?;
        let kind: String = row.get(1)?;
        let provider: String = row.get(2)?;
        let identity: String = row.get(3)?;
        let data = parsed(&row.get::<_, String>(4)?);
        let limits = &data["limits"];
        let delta = &data["usage"]["delta"];
        let entry = Entry {
            subscription: data["usage"]["billing"] == "subscription",
            usd: estimate(&provider, row.get_ref(5)?.as_str()?, &data["usage"]),
            at,
            reading: reading(&provider, limits, at),
            tokens: if kind == "usage" {
                delta["totalTokens"].as_u64()
            } else {
                None
            },
            cached: delta["cachedInputTokens"].as_u64(),
            overage: limits["overage"] == true,
        };
        groups.entry((provider, identity)).or_default().push(entry);
    }
    let accounts: Vec<_> = groups
        .into_iter()
        .map(|((provider, identity), entries)| {
            let mut out = report(&entries, now);
            out["provider"] = json!(provider);
            out["account"] = json!(&sha(identity)[..8]);
            out
        })
        .collect();
    Ok(json!({"as_of":now,"accounts":accounts}))
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_800_000_000_000;

    fn sample(at: i64, reset: i64, used: f64) -> Entry {
        Entry {
            subscription: false,
            at,
            usd: None,
            reading: Some(Reading { reset, used }),
            tokens: None,
            cached: None,
            overage: false,
        }
    }
    fn usage(at: i64, n: u64) -> Entry {
        Entry {
            subscription: false,
            at,
            usd: Some(n as f64 / 100.),
            reading: None,
            tokens: Some(n),
            cached: None,
            overage: false,
        }
    }

    #[test]
    fn local_midnight_and_minute_boundaries_preserve_absent_values() {
        let midnight = Local
            .with_ymd_and_hms(2026, 12, 24, 0, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let now = midnight + 12345;
        let entries = [
            usage(midnight - 60 * 60000, 12),
            usage(midnight - 59 * 60000, 3),
            usage(midnight - 1, 4),
            usage(midnight, 7),
            usage(now, 8),
            usage(now + 1, 27),
        ];
        let Series {
            daily: days,
            minutes,
            last_at: last,
            ..
        } = series(&entries, now);
        assert!((days[29].cost.usd.unwrap() - 0.15).abs() < 1e-10);
        let days: Vec<_> = days.iter().map(|b| b.tokens).collect();
        let minutes: Vec<_> = minutes.iter().map(|b| b.tokens).collect();
        assert_eq!(days[27..], [None, Some(19), Some(15)]);
        assert_eq!(minutes[0], Some(3));
        assert_eq!(minutes[1], None);
        assert_eq!(minutes[58..], [Some(4), Some(15)]);
        assert_eq!(last, Some(now));
        let Series {
            daily: days,
            minutes,
            last_at: last,
            ..
        } = series(&[usage(now, 0)], now);
        assert_eq!(days[29].tokens, Some(0));
        assert_eq!(minutes[59].tokens, Some(0));
        assert_eq!(last, Some(now));
    }

    #[test]
    fn only_general_week_and_valid_reset() {
        let end = NOW + 60000;
        let limits = json!({"primary":{"usedPercent":90,"windowDurationMins":300,"resetsAt":end},
            "secondary":{"usedPercent":38,"windowDurationMins":10080,"resetsAt":end/1000}});
        assert_eq!(reading("codex", &limits, NOW).unwrap().used, 38.0);
        assert!(reading("codex", &limits, end).is_none());
        let mut alt = limits;
        alt["limitId"] = json!("other");
        assert!(reading("codex", &alt, NOW).is_none());
        for (kind, ratio, expected) in [
            ("seven_day", 0.3, Some(30.0)),
            ("seven_day_opus", 0.2, None),
            ("seven_day", 1.2, None),
        ] {
            let limits =
                json!({"primary":{"rateLimitType":kind,"utilization":ratio,"resetsAt":end}});
            assert_eq!(reading("claude", &limits, NOW).map(|r| r.used), expected);
        }
    }

    #[test]
    fn windows_do_not_mix_and_only_bracketed_usage_calibrates() {
        let split = NOW - 100;
        let end = split + WEEK;
        let entries = [
            sample(split - 100, split, 97.),
            usage(split - 1, 300),
            sample(split - 1, split, 100.),
            usage(split, 10),
            sample(split + 1, end, 2.),
            usage(split + 2, 400),
            sample(split + 3, end, 6.),
            usage(NOW, 20),
        ];
        let data = report(&entries, NOW);
        assert_eq!(data["history"][0]["tokens"], 300);
        let current = &data["current"];
        assert_eq!(current["tokens"], 430);
        assert!(current["cached"].is_null());
        assert_eq!(current["per_point"], 100.0);
        assert_eq!(current["capacity"], 10000.0);
        assert_eq!(current["remaining"], 9400.0);
        let after = report(&entries, end);
        assert!(after["current"]["used"].is_null());
        assert_eq!(after["history"][0]["tokens"], 430);
    }

    #[test]
    fn costs_exclude_replayed_tokens_and_do_not_hide_incomplete_prices() {
        let mut raw = json!({"delta":{"inputTokens":9000,"cachedInputTokens":3000,
            "outputTokens":3000,"reasoningOutputTokens":1500,"totalTokens":12000},
            "estimatedCostUSD":0.23});
        assert_eq!(estimate("codex", "gpt-6.3-astra", &raw), Some(0.1692));
        assert_eq!(estimate("claude", "default", &raw), Some(0.23));
        assert_eq!(estimate("codex", "other", &raw), None);
        raw["delta"]["cachedInputTokens"] = json!(9001);
        assert_eq!(estimate("codex", "gpt-6.3-astra", &raw), None);
        raw["delta"] = json!({"totalTokens":0});
        assert_eq!(estimate("codex", "other", &raw), Some(0.));
        let reset = NOW + 100;
        let mut entries = [
            usage(NOW - 5, 10),
            sample(NOW - 4, reset, 1.),
            usage(NOW - 3, 25),
            usage(NOW - 2, 50),
            sample(NOW - 1, reset, 6.),
        ];
        entries[0].usd = None;
        let result = report(&entries, NOW);
        assert!(result["current"]["usd"].is_null());
        entries[2].usd = None;
        let result = report(&entries, NOW);
        assert!(result["minutes_usd"][59].is_null());
    }

    #[test]
    fn subscription_preserves_usage_without_pricing_missing_samples() {
        let raw =
            json!({"billing":"subscription","delta":{"totalTokens":40},"estimatedCostUSD":5.25});
        assert!(estimate("claude", "default", &raw).is_none());
        let mut sub = usage(NOW, 40);
        sub.subscription = true;
        let single = report(std::slice::from_ref(&sub), NOW);
        assert_eq!(single["daily_subscription"][29], true);
        assert_eq!(single["minutes_subscription"][59], true);
        assert_eq!(single["current"]["subscription"], true);
        assert!(single["current"]["usd"].is_null());
        let mut entries = [sub, usage(NOW, 25)];
        let mixed = report(&entries, NOW);
        assert_eq!(mixed["current"]["tokens"], 65);
        assert_eq!(mixed["daily_usd"][29], 0.25);
        assert_eq!(mixed["current"]["subscription"], false);
        entries[1].usd = None;
        let incomplete = report(&entries, NOW);
        assert!(incomplete["current"]["usd"].is_null());
        assert_eq!(incomplete["daily_subscription"][29], false);
    }

    #[test]
    fn older_days_remain_in_history_without_entering_this_subscription() {
        let old = NOW - 60 * 86_400_000;
        let data = report(&[usage(old, 25), usage(old, 75), usage(NOW, 200)], NOW);
        assert_eq!(data["earlier"].as_array().unwrap().len(), 1);
        assert_eq!(data["earlier"][0]["tokens"], 100);
        assert_eq!(data["earlier"][0]["usd"], 1.);
        assert_eq!(data["current"]["usd"], 2.);
        assert_eq!(data["daily_usd"][29], 2.);
    }

    #[test]
    fn missing_flat_regressing_or_overage_samples_do_not_invent_a_rate() {
        let end = NOW + 60000;
        let mut entries = vec![sample(NOW - 6, end, 10.)];
        assert!(report(&entries, NOW)["current"]["tokens"].is_null());
        entries.push(usage(NOW - 5, 50));
        for (i, p) in [10., 11., 9., 17.].into_iter().enumerate() {
            entries.push(sample(NOW - 4 + i as i64, end, p));
            assert!(report(&entries, NOW)["current"]["capacity"].is_null());
        }
        entries.drain(2..5);
        entries[1].overage = true;
        assert!(report(&entries, NOW)["current"]["capacity"].is_null());
    }
}
