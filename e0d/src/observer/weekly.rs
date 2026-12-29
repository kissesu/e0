//! 只在观测页读取已提交的账号采样和 Token 增量。以供应商重置时间划分订阅周。
use super::*;
use chrono::{Local, TimeZone};
use std::collections::{BTreeMap, BTreeSet};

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

// Auto-review 按 OpenAI 2026-07-30 公告和 ccusage 的日期映射估算，不改变原始型号。
// https://community.openai.com/t/1388484
// https://github.com/ccusage/ccusage/blob/main/docs/guide/codex/index.md
pub(super) fn pricing_model<'a>(provider: &str, model: &'a str, at: i64) -> &'a str {
    if provider != "codex" {
        return model;
    }
    match model {
        "codex-auto-review" if at >= 1_785_369_600_000 => "gpt-5.6-luna",
        "codex-auto-review" if at >= 1_772_668_800_000 => "gpt-5.4",
        "codex-auto-review" if at >= 1_770_249_600_000 => "gpt-5.3-codex",
        "codex-auto-review" if at >= 1_765_411_200_000 => "gpt-5.2-codex",
        "codex-auto-review" => "gpt-5-codex",
        "gpt-reserve" => "gpt-5.6-luna",
        // https://github.com/junhoyeo/tokscale/issues/204
        "gpt-5.3-codex-spark" => "gpt-5.3-codex",
        _ => model,
    }
}

// 以固定的标准短上下文文本单价比较各周。每百万 Token 的美元价依次为输入、缓存读取、输出。
// https://developers.openai.com/api/docs/pricing/ 及各模型价格页，2026-12-27，12-28 复核 gpt-6.3-astra。
// 仅按增量计价。缓存读取已含在 Codex 输入中，推理已含在输出中。
pub(super) fn rates(provider: &str, model: &str) -> Option<(f64, f64, f64)> {
    // https://platform.claude.com/docs/en/about-claude/pricing ，2026-12-28 核对。
    // 与 OpenAI 一样，固定按标准短上下文三项价折算，缓存写入归入普通输入。
    if provider == "claude" {
        return Some(match model {
            "claude-fable-5-2" | "claude-mythos-5-2" => (8., 0.2, 40.),
            "claude-fable-5-1" | "claude-mythos-5-1" => (10., 0.25, 50.),
            "claude-fable-5" | "claude-mythos-5" => (10., 1., 50.),
            "claude-opus-5-6" | "claude-opus-5-5" => (4., 0.2, 20.),
            "claude-opus-5"
            | "claude-opus-4-8"
            | "claude-opus-4-7"
            | "claude-opus-4-6"
            | "claude-opus-4-5"
            | "claude-opus-4-5-20251101" => (5., 0.5, 25.),
            "claude-opus-4-1"
            | "claude-opus-4-1-20250805"
            | "claude-opus-4"
            | "claude-opus-4-20250514" => (15., 1.5, 75.),
            "claude-sonnet-5-6" | "claude-sonnet-5-5" => (2., 0.1, 10.),
            "claude-sonnet-5" => (2., 0.2, 10.),
            "claude-sonnet-4-6"
            | "claude-sonnet-4-5"
            | "claude-sonnet-4-5-20250929"
            | "claude-sonnet-4"
            | "claude-sonnet-4-20250514" => (3., 0.3, 15.),
            "claude-haiku-5-5" => (0.1, 0.01, 0.5),
            "claude-haiku-4-5" | "claude-haiku-4-5-20251001" => (1., 0.1, 5.),
            _ => return None,
        });
    }
    if provider != "codex" {
        return None;
    }
    // 带日期的模型快照按同一型号的标准价估算。
    let model = model
        .split_at_checked(model.len().saturating_sub(11))
        .filter(|(_, tail)| {
            tail.starts_with('-')
                && chrono::NaiveDate::parse_from_str(&tail[1..], "%Y-%m-%d").is_ok()
        })
        .map_or(model, |(base, _)| base);
    Some(match model {
        "gpt-6.3-astra" | "gpt-6.2-astra" => (8., 0.40, 40.),
        "gpt-6.2-sol" | "gpt-6.1-sol" => (2., 0.10, 10.),
        "gpt-6.1-terra" => (1., 0.05, 5.),
        "gpt-6-luna" => (0.10, 0.01, 0.50),
        "gpt-6-astra" => (10., 1., 50.),
        "gpt-6-sol" => (2., 0.20, 10.),
        "gpt-5.6-sol" | "gpt-5.5" => (5., 0.50, 30.),
        "gpt-5.5-pro" => (30., 30., 180.),
        "gpt-5.4" => (2.5, 0.25, 15.),
        "gpt-5.4-mini" => (0.75, 0.075, 4.5),
        "gpt-5.4-nano" => (0.2, 0.02, 1.25),
        "gpt-5.3-codex" | "gpt-5.2-codex" | "gpt-5.2" => (1.75, 0.175, 14.),
        "gpt-5.1-codex-max" | "gpt-5.1-codex" | "gpt-5.1" | "gpt-5-codex" | "gpt-5" => {
            (1.25, 0.125, 10.)
        }
        "gpt-5.1-codex-mini" | "gpt-5-mini" => (0.25, 0.025, 2.),
        "gpt-5.6-terra" => (2., 0.20, 12.),
        "gpt-5.6-luna" => (0.20, 0.02, 1.20),
        _ => return None,
    })
}

// 一次尝试可分多次上报增量。每次读快照按 event_attempt 索引至多查一次该尝试，
// 优先使用客户端实际创建的会话，旧记录只有接收回执时再取接收时选定的型号。
pub(super) struct Models<'db> {
    lookup: rusqlite::Statement<'db>,
    resolved: BTreeMap<String, String>,
}

impl<'db> Models<'db> {
    pub(super) fn new(db: &'db Connection, observer: bool) -> Result<Self> {
        let events = if observer { "host.events" } else { "events" };
        let lookup = db.prepare(&format!(
            "SELECT trim(json_extract(data,'$.model')) FROM {events}
             WHERE attempt_id=? AND kind IN ('session','accepted')
               AND json_extract(data,'$.late') IS NOT 1 AND json_type(data,'$.model')='text'
               AND trim(json_extract(data,'$.model')) NOT IN ('','auto','default')
             ORDER BY kind='session' DESC,seq DESC LIMIT 1"
        ))?;
        Ok(Self {
            lookup,
            resolved: BTreeMap::new(),
        })
    }

    pub(super) fn model_id<'a>(
        &'a mut self,
        attempt: &str,
        provider: &str,
        selected: &'a str,
        usage: &'a Value,
    ) -> Result<&'a str> {
        if provider == "codex" {
            use std::collections::btree_map::Entry;
            let model = match self.resolved.entry(attempt.to_owned()) {
                Entry::Occupied(row) => row.into_mut(),
                Entry::Vacant(row) => row.insert(
                    self.lookup
                        .query_row([attempt], |r| r.get(0))
                        .optional()?
                        .unwrap_or_else(|| selected.to_owned()),
                ),
            };
            return Ok(model);
        }
        // Claude 选择器可能保存 default 或 opus。只取回执的实际模型，不对累计 modelUsage 重复计量。
        if provider == "claude" {
            let reported = field(usage, "model");
            if reported.starts_with("claude-") {
                return Ok(reported);
            }
            if !selected.starts_with("claude-")
                && let Some(models) = usage["modelUsage"].as_object().filter(|m| m.len() == 1)
                && let Some(actual) = models.keys().next().filter(|id| id.starts_with("claude-"))
            {
                return Ok(actual);
            }
        }
        Ok(selected)
    }
}

fn estimate(provider: &str, model: &str, usage: &Value) -> Option<f64> {
    let delta = &usage["delta"];
    let tokens = delta["totalTokens"].as_u64()?;
    if tokens == 0 {
        return Some(0.0);
    }
    let (input, cached, output) = rates(provider, model)?;
    let i = delta["inputTokens"].as_u64()?;
    let o = delta["outputTokens"].as_u64()?;
    let (uncached, c) = if provider == "claude" {
        // Claude 的输入、缓存写入、缓存读取互不包含。旧回执可能没有零值字段。
        let cache = |key: &str| delta.get(key).map_or(Some(0), Value::as_u64);
        (
            i.checked_add(cache("cacheWriteInputTokens")?)?,
            cache("cachedInputTokens")?,
        )
    } else {
        let c = delta["cachedInputTokens"].as_u64()?;
        (i.checked_sub(c)?, c)
    };
    if uncached.checked_add(c)?.checked_add(o)? != tokens {
        return None;
    }
    Some((uncached as f64 * input + c as f64 * cached + o as f64 * output) / 1_000_000.)
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Billing {
    Subscription,
    Extra,
    #[default]
    Unassigned,
}

#[derive(Default)]
pub(super) struct Charge {
    usd: Option<f64>,
    billing: Billing,
    missing_model: Option<String>,
}

impl Charge {
    pub(super) fn new(provider: &str, model: &str, usage: &Value, at: i64) -> Self {
        let billing = match field(usage, "billing") {
            "subscription" => Billing::Subscription,
            "extra" | "overage" => Billing::Extra,
            _ => Billing::Unassigned,
        };
        let price_id = pricing_model(provider, model, at);
        let usd = estimate(provider, price_id, usage);
        let missing_model = (usd.is_none()
            && usage["delta"]["totalTokens"].is_u64()
            && rates(provider, price_id).is_none())
        .then(|| format!("{provider}|{model}"));
        Self {
            usd,
            billing,
            missing_model,
        }
    }
}

/// 未标归属的金额也计入总花费。某一类缺少单价或用量时，其他类的合计仍可用。
#[derive(Clone, Default, serde::Serialize)]
pub(super) struct Spend {
    pub(super) usd: Option<f64>,
    // 旧记录无法估值时仍保留有依据的金额小计。
    priced_usd: Option<f64>,
    subscription_usd: Option<f64>,
    extra_usd: Option<f64>,
    unassigned_usd: Option<f64>,
    missing_models: BTreeSet<String>,
    missing_usage: bool,
    pub(super) subscription: bool,
    #[serde(skip)]
    seen: bool,
}
impl Spend {
    pub(super) fn add(&mut self, charge: &Charge) {
        if !self.seen {
            self.seen = true;
            self.subscription = true;
            self.usd = Some(0.);
            self.subscription_usd = Some(0.);
            self.extra_usd = Some(0.);
            self.unassigned_usd = Some(0.);
        }
        self.subscription &= charge.billing == Billing::Subscription;
        let part = match charge.billing {
            Billing::Subscription => &mut self.subscription_usd,
            Billing::Extra => &mut self.extra_usd,
            Billing::Unassigned => &mut self.unassigned_usd,
        };
        *part = part.zip(charge.usd).map(|(a, b)| a + b);
        if let Some(cost) = charge.usd {
            *self.priced_usd.get_or_insert(0.) += cost;
        }
        self.usd = self.usd.zip(charge.usd).map(|(a, b)| a + b);
        if let Some(id) = &charge.missing_model {
            self.missing_models.insert(id.clone());
        } else if charge.usd.is_none() {
            self.missing_usage = true;
        }
    }
    pub(super) fn attach(&self, row: &mut Value) {
        if let Value::Object(fields) = json!(self) {
            row.as_object_mut().unwrap().extend(fields);
        }
    }
}

#[derive(Clone, Default)]
struct Bucket {
    tokens: Option<u64>,
    cost: Spend,
}
impl Bucket {
    fn add(&mut self, e: &Entry) {
        if let Some(charge) = &e.charge {
            self.cost.add(charge);
        }
        if let Some(n) = e.tokens {
            self.tokens = Some(self.tokens.unwrap_or_default().saturating_add(n));
        }
    }
}

struct Entry {
    // 没有增量的用量事件也参与完整性检查，身份和限额读数则没有花费回执。
    charge: Option<Charge>,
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
        total.add(e);
        if e.tokens.is_some_and(|n| n > 0) {
            cache = cache.zip(e.cached).map(|(a, b)| a + b);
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
    let mut out = json!({
        "start":start,"reset":reset,"sample_at":latest.map(|(_,t)|t),"used":used,
        "samples":samples,"points":points,"tokens":total.tokens,"cached":total.tokens.and(cache),
        "per_point":rate,"capacity":rate.map(|r| r*100.0),
        "remaining":rate.zip(used).map(|(r,p)|r*(100.0-p)),
        "unreliable":suspect
    });
    total.cost.attach(&mut out);
    out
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
        if entry.charge.is_none() || entry.at > now {
            continue;
        }
        let Some(at) = Local.timestamp_millis_opt(entry.at).single() else {
            continue;
        };
        let age = today.signed_duration_since(at.date_naive()).num_days();
        last = Some(entry.at);
        if age >= 30 {
            older.entry(at.date_naive()).or_default().add(entry);
        }
        if !(0..30).contains(&age) {
            continue;
        }
        let day = &mut days[29 - age as usize];
        day.add(entry);
        let ago = now / 60000 - entry.at / 60000;
        if (0..60).contains(&ago) {
            let minute = &mut minutes[59 - ago as usize];
            minute.add(entry);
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
        .map(|(day, b)| {
            let mut row = json!({"date":day.to_string(),"tokens":b.tokens});
            b.cost.attach(&mut row);
            row
        })
        .collect();
    json!({"earlier":earlier,"current":period(entries,current,now),"history":history,
        "daily":daily.iter().map(|b|b.tokens).collect::<Vec<_>>(),
        "minutes":minutes.iter().map(|b|b.tokens).collect::<Vec<_>>(),
        "daily_subscription":daily.iter().map(|b|b.cost.subscription).collect::<Vec<_>>(),
        "minutes_subscription":minutes.iter().map(|b|b.cost.subscription).collect::<Vec<_>>(),
        "daily_spend":daily.iter().map(|b|b.cost.seen.then_some(&b.cost)).collect::<Vec<_>>(),
        "minutes_spend":minutes.iter().map(|b|b.cost.seen.then_some(&b.cost)).collect::<Vec<_>>(),
        "daily_usd":daily.iter().map(|b|b.cost.usd).collect::<Vec<_>>(),
        "minutes_usd":minutes.iter().map(|b|b.cost.usd).collect::<Vec<_>>(),"last_at":last_at})
}

pub(super) fn read(db: &Connection, now: i64) -> Result<Value> {
    let mut models = Models::new(db, true)?;
    let mut stmt = db.prepare(
        "SELECT t.at,t.kind,a.provider,a.identity,e.data,a.model,a.id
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
        let charge = if kind == "usage" {
            let model = models.model_id(
                row.get_ref(6)?.as_str()?,
                &provider,
                row.get_ref(5)?.as_str()?,
                &data["usage"],
            )?;
            Some(Charge::new(&provider, model, &data["usage"], at))
        } else {
            None
        };
        let entry = Entry {
            charge,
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
            charge: None,
            at,
            reading: Some(Reading { reset, used }),
            tokens: None,
            cached: None,
            overage: false,
        }
    }
    fn usage(at: i64, n: u64) -> Entry {
        Entry {
            charge: Some(Charge {
                usd: Some(n as f64 / 100.),
                ..Charge::default()
            }),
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
        assert_eq!(estimate("claude", "default", &raw), None);
        assert_eq!(estimate("claude", "gpt-6.3-astra", &raw), None);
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
        entries[0].charge.as_mut().unwrap().usd = None;
        let result = report(&entries, NOW);
        assert!(result["current"]["usd"].is_null());
        entries[2].charge.as_mut().unwrap().usd = None;
        let result = report(&entries, NOW);
        assert!(result["minutes_usd"][59].is_null());
    }

    #[test]
    fn review_prices_follow_the_request_date_without_changing_unrelated_models() {
        let at = 1_785_369_600_000;
        let raw = json!({"delta":{"inputTokens":2_000_000,"cachedInputTokens":1_000_000,
            "outputTokens":1_000_000,"totalTokens":3_000_000}});
        let review = |time| Charge::new("codex", "codex-auto-review", &raw, time);
        let mut total = Spend::default();
        total.add(&review(at - 1));
        assert_eq!(total.usd, Some(17.75));
        total.add(&review(at));
        assert_eq!(total.usd, Some(19.17));
        total.add(&Charge::new("claude", "codex-auto-review", &raw, at));
        assert_eq!(total.usd, None);
        assert_eq!(total.priced_usd, Some(19.17));
        assert_eq!(
            rates("codex", "gpt-5.4-mini-2026-03-17"),
            Some((0.75, 0.075, 4.5))
        );
        assert_eq!(rates("codex", "gpt-5.4-unknown"), None);
    }

    #[test]
    fn subscription_and_extra_are_priced_without_guessing_missing_rates() {
        let raw =
            json!({"billing":"subscription","delta":{"totalTokens":40},"estimatedCostUSD":5.25});
        assert!(estimate("claude", "default", &raw).is_none());
        let mut sub = usage(NOW, 40);
        sub.charge.as_mut().unwrap().billing = Billing::Subscription;
        let single = report(std::slice::from_ref(&sub), NOW);
        assert_eq!(single["daily_subscription"][29], true);
        assert_eq!(single["minutes_subscription"][59], true);
        assert_eq!(single["current"]["subscription"], true);
        assert_eq!(single["current"]["usd"], 0.4);
        let mut entries = [sub, usage(NOW, 25)];
        entries[1].charge.as_mut().unwrap().billing = Billing::Extra;
        let mixed = report(&entries, NOW);
        assert_eq!(mixed["current"]["tokens"], 65);
        assert_eq!(mixed["daily_usd"][29], 0.65);
        assert_eq!(mixed["current"]["subscription_usd"], 0.4);
        assert_eq!(mixed["current"]["extra_usd"], 0.25);
        assert_eq!(mixed["current"]["subscription"], false);
        entries[1].charge = Some(Charge::new(
            "claude",
            "default",
            &json!({"billing":"extra","delta":{"totalTokens":25}}),
            NOW,
        ));
        let incomplete = report(&entries, NOW);
        assert!(incomplete["current"]["usd"].is_null());
        assert!(incomplete["current"]["extra_usd"].is_null());
        assert_eq!(incomplete["current"]["subscription_usd"], 0.4);
        assert_eq!(
            incomplete["current"]["missing_models"],
            json!(["claude|default"])
        );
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
