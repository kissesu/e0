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

struct Entry {
    at: i64,
    reading: Option<Reading>,
    tokens: Option<u64>,
    cached: Option<u64>,
    overage: bool,
}

fn period(entries: &[Entry], reset: Option<i64>, now: i64) -> Value {
    let end = reset.unwrap_or(now);
    let start = end - WEEK;
    let mut total = None;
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
            *total.get_or_insert(0_u64) += n;
            if n > 0 {
                cache = cache.zip(e.cached).map(|(a, b)| a + b);
            }
        }
        if let Some(r) = e.reading.filter(|r| Some(r.reset) == reset) {
            let tokens = total.unwrap_or_default();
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
        "start":start,"reset":reset,"sample_at":latest.map(|(_,t)|t),"used":used,
        "samples":samples,"points":points,"tokens":total,"cached":total.and(cache),
        "per_point":rate,"capacity":rate.map(|r| r*100.0),
        "remaining":rate.zip(used).map(|(r,p)|r*(100.0-p)),
        "unreliable":suspect
    })
}

// 日期按本地午夜划分，跨夏令时时一天不一定等于 24 小时。分钟按绝对时刻划分。
// 下标从旧到新，未收到回执保留 null，不能把它当成实际零消耗。
fn series(entries: &[Entry], now: i64) -> (Vec<Option<u64>>, Vec<Option<u64>>, Option<i64>) {
    let mut days = vec![None; 30];
    let mut minutes = vec![None; 60];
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
        if !(0..30).contains(&age) {
            continue;
        }
        let day = &mut days[29 - age as usize];
        *day = Some(day.unwrap_or(0_u64).saturating_add(n));
        let ago = now / 60000 - entry.at / 60000;
        if (0..60).contains(&ago) {
            let minute = &mut minutes[59 - ago as usize];
            *minute = Some(minute.unwrap_or(0_u64).saturating_add(n));
        }
        last = Some(entry.at);
    }
    (days, minutes, last)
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
    let (daily, minutes, last_at) = series(entries, now);
    json!({"current":period(entries,current,now),"history":history,
        "daily":daily,"minutes":minutes,"last_at":last_at})
}

pub(super) fn read(db: &Connection, now: i64) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT t.at,t.kind,a.provider,a.identity,e.data
         FROM timeline t JOIN host.events e ON e.seq=t.seq AND e.id=t.id
         JOIN host.attempts a ON a.id=t.attempt_id
         WHERE t.kind IN ('identity','limits','usage') AND t.at BETWEEN ?1 AND ?2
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
            at,
            reading: Some(Reading { reset, used }),
            tokens: None,
            cached: None,
            overage: false,
        }
    }
    fn usage(at: i64, n: u64) -> Entry {
        Entry {
            at,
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
        let (days, minutes, last) = series(&entries, now);
        assert_eq!(days[27..], [None, Some(19), Some(15)]);
        assert_eq!(minutes[0], Some(3));
        assert_eq!(minutes[1], None);
        assert_eq!(minutes[58..], [Some(4), Some(15)]);
        assert_eq!(last, Some(now));
        let (days, minutes, last) = series(&[usage(now, 0)], now);
        assert_eq!(days[29], Some(0));
        assert_eq!(minutes[59], Some(0));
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
