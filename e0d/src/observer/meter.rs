//! 用已提交的用量增量按小时、模型汇总。一次尝试的多次上报只算一个请求。
//! 账号只带身份摘要，不复用工作区的对话或工作目录。
use super::*;
use crate::local_usage;
use chrono::{Days, Local, TimeZone};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Bucket {
    tokens: u64,
    cached: u64,
    input: u64,
    output: u64,
    missing_input: bool,
    missing_output: bool,
    missing_cache: bool,
    missing_tokens: bool,
    cost: weekly::Spend,
    requests: u64,
}

fn charge(row: &local_usage::Summary) -> weekly::Charge {
    let c = row.counts;
    // 索引中均为含缓存的总输入，Claude 原生的缓存写入已并入普通输入。
    let input = if row.provider == "claude" {
        c.input - c.cached
    } else {
        c.input
    };
    weekly::Charge::new(
        &row.provider,
        &row.model,
        &json!({"delta":{"totalTokens":c.tokens(),
        "inputTokens":input,"cachedInputTokens":c.cached,"outputTokens":c.output}}),
        row.hour,
    )
}

// 群卡和用量面板共用同一套增量、实际模型及价格口径，不读取个人客户端索引。
pub(crate) fn group_usage(db: &Connection) -> Result<BTreeMap<String, (u64, Option<f64>)>> {
    let mut models = weekly::Models::new(db, false)?;
    let mut costs: BTreeMap<String, (u64, weekly::Spend)> = BTreeMap::new();
    let mut stmt=db.prepare("SELECT e.group_id,e.at,a.id,a.provider,a.model,e.data FROM events e
        JOIN attempts a ON a.id=e.attempt_id JOIN groups g ON g.id=e.group_id AND g.status<>'released'
        WHERE e.kind='usage' AND e.at>=strftime('%s','now','localtime','start of day','utc')*1000 ORDER BY e.seq")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let provider = r.get_ref(3)?.as_str()?;
        let usage = &parsed(r.get_ref(5)?.as_str()?)["usage"];
        let model = models.model_id(
            r.get_ref(2)?.as_str()?,
            provider,
            r.get_ref(4)?.as_str()?,
            usage,
        )?;
        let (tokens, cost) = costs.entry(r.get(0)?).or_default();
        *tokens += usage["delta"]["totalTokens"].as_u64().unwrap_or(0);
        cost.add(&weekly::Charge::new(provider, model, usage, r.get(1)?));
    }
    Ok(costs
        .into_iter()
        .map(|(id, (n, c))| (id, (n, c.usd)))
        .collect())
}

pub(crate) fn meter(
    db: &Connection,
    observer: bool,
    root: Option<&std::path::Path>,
) -> Result<Value> {
    let mut models = weekly::Models::new(db, observer)?;
    let at = now();
    // 30 天视图还展示上一周期。多取一天，完整覆盖本地午夜和夏令时切换。
    let from = at - 61 * 86_400_000;
    let mut minutes = [0u64; 60];
    let mut lifetime = weekly::Spend::default();
    let prior = Local
        .timestamp_millis_opt(at)
        .single()
        .and_then(|v| v.checked_sub_days(Days::new(1)));
    let mut yesterday = None;
    let source = if observer {
        "timeline t JOIN host.events e ON e.seq=t.seq AND e.id=t.id JOIN host.attempts a ON a.id=t.attempt_id"
    } else {
        "events e JOIN attempts a ON a.id=e.attempt_id"
    };
    let mut statement = db.prepare(&format!(
        "SELECT e.at,e.kind,a.id,a.provider,a.model,a.identity,e.data FROM {source}
        WHERE (e.kind='usage' OR (e.kind IN ('limits','identity') AND e.at>=?)) AND e.at<=? ORDER BY e.seq"
    ))?;
    let mut rows = statement.query(params![from, at])?;
    let mut buckets = BTreeMap::new();
    let mut limits = BTreeMap::new();
    let mut seen = BTreeSet::new();
    while let Some(row) = rows.next()? {
        let time: i64 = row.get(0)?;
        let kind: String = row.get(1)?;
        let provider: String = row.get(3)?;
        let data = parsed(row.get_ref(6)?.as_str()?);
        if kind != "usage" {
            let identity = row.get_ref(5)?.as_str()?;
            if provider == "codex"
                && data["limits"]["limitId"]
                    .as_str()
                    .is_some_and(|id| id != "codex")
            {
                continue;
            }
            for key in ["primary", "secondary"] {
                let value = &data["limits"][key];
                let Some(raw) = value["resetsAt"].as_i64() else {
                    continue;
                };
                let reset = if raw < 1_000_000_000_000 {
                    raw.saturating_mul(1000)
                } else {
                    raw
                };
                let Some(used) = value["usedPercent"]
                    .as_f64()
                    .or_else(|| value["utilization"].as_f64().map(|v| v * 100.0))
                else {
                    continue;
                };
                if reset <= at || !(0.0..=100.0).contains(&used) {
                    continue;
                }
                let account = if identity.is_empty() {
                    ""
                } else {
                    &sha(identity)[..8]
                };
                let duration =
                    value["windowDurationMins"]
                        .as_u64()
                        .or(match field(value, "rateLimitType") {
                            "five_hour" => Some(300),
                            "seven_day" => Some(10080),
                            _ => None,
                        });
                limits.insert(
                    (provider.clone(), account.to_owned(), duration, key),
                    json!({"provider":provider,"account":account,"at":time,
                    "reset":reset,"used":used,"duration":duration,"name":key}),
                );
            }
            continue;
        }
        let usage = &data["usage"];
        let selected = row.get_ref(4)?.as_str()?;
        let model = models.model_id(row.get_ref(2)?.as_str()?, &provider, selected, usage)?;
        let charge = weekly::Charge::new(&provider, model, usage, time);
        lifetime.add(&charge);
        if time < from {
            continue;
        }
        let Some(local) = Local.timestamp_millis_opt(time).single() else {
            continue;
        };
        if prior.is_some_and(|end| local.date_naive() == end.date_naive() && local <= end) {
            yesterday
                .get_or_insert_with(weekly::Spend::default)
                .add(&charge);
        }
        // 按本地整点归档，半小时和四分之一小时时区也不会把零点后的用量移到前一天。
        let Some(hour) = local_usage::hour(time) else {
            continue;
        };
        let bucket: &mut Bucket = buckets
            .entry((
                hour,
                provider.clone(),
                model.to_owned(),
                selected.to_owned(),
                usage["billing"] == "subscription",
            ))
            .or_default();
        if seen.insert(row.get::<_, String>(2)?) {
            bucket.requests += 1;
        }
        let delta = &usage["delta"];
        if let Some(n) = delta["totalTokens"].as_u64() {
            let age = (at - time) / 60_000;
            if age < 60 {
                let slot = &mut minutes[59 - age as usize];
                *slot = slot.saturating_add(n);
            }
            bucket.tokens = bucket.tokens.saturating_add(n)
        } else {
            bucket.missing_tokens = true
        }
        if let (Some(c), Some(i)) = (
            delta["cachedInputTokens"].as_u64(),
            delta["inputTokens"].as_u64(),
        ) {
            let input = if provider == "claude" {
                i.saturating_add(c)
                    .saturating_add(delta["cacheWriteInputTokens"].as_u64().unwrap_or_default())
            } else {
                i
            };
            bucket.cached = bucket.cached.saturating_add(c);
            bucket.input = bucket.input.saturating_add(input);
            bucket.missing_cache |= c > input;
        } else {
            bucket.missing_cache = true;
        }
        if let Some(o) = delta["outputTokens"].as_u64() {
            bucket.output = bucket.output.saturating_add(o)
        } else {
            bucket.missing_output = true
        }
        if !delta["cachedInputTokens"].is_u64() {
            if let Some(i) = delta["inputTokens"]
                .as_u64()
                .filter(|_| provider == "codex")
            {
                bucket.input = bucket.input.saturating_add(i)
            } else {
                bucket.missing_input = true
            }
        } else if !delta["inputTokens"].is_u64() {
            bucket.missing_input = true
        }
        bucket.cost.add(&charge);
    }
    if let Some(root) = root {
        let comparison = prior.and_then(|v| {
            let start = v
                .date_naive()
                .and_hms_opt(0, 0, 0)?
                .and_local_timezone(Local)
                .earliest()?;
            Some((start.timestamp_millis(), v.timestamp_millis()))
        });
        let totals = local_usage::read(root, from, at, comparison)?;
        for (age, tokens) in totals.minutes {
            let slot = &mut minutes[59 - age];
            *slot = slot.saturating_add(tokens);
        }
        for row in totals.yesterday {
            yesterday
                .get_or_insert_with(weekly::Spend::default)
                .add(&charge(&row));
        }
        for row in totals.older {
            lifetime.add(&charge(&row))
        }
        for row in totals.hours {
            let cost = charge(&row);
            lifetime.add(&cost);
            let b = buckets
                .entry((row.hour, row.provider, row.model.clone(), row.model, false))
                .or_default();
            b.requests += row.requests;
            b.tokens = b.tokens.saturating_add(row.counts.tokens());
            b.input = b.input.saturating_add(row.counts.input);
            b.cached = b.cached.saturating_add(row.counts.cached);
            b.output = b.output.saturating_add(row.counts.output);
            b.cost.add(&cost);
        }
    }
    let hours:Vec<_>=buckets.into_iter().map(|((time,provider,model,selected,_),b)| {
        let price_id=weekly::pricing_model(&provider,&model,time);
        let mut row=json!({"at":time,"provider":provider,"model":model,"selected_model":selected,"rates":weekly::rates(&provider,price_id),
            "priced_as":(price_id!=model).then_some(price_id),
            "requests":b.requests,"tokens":(!b.missing_tokens).then_some(b.tokens),
            "cached":(!b.missing_cache).then_some(b.cached),"input":(!b.missing_input).then_some(b.input),"output":(!b.missing_output).then_some(b.output)});
        b.cost.attach(&mut row);
        row
    }).collect();
    Ok(
        json!({"as_of":at,"hours":hours,"yesterday":yesterday,"lifetime":lifetime.usd,
        "lifetime_spend":lifetime,"subscription_only":lifetime.subscription,
        "minutes":minutes.as_slice(),"limits":limits.into_values().collect::<Vec<_>>()}),
    )
}

// 以最上游任务归并子任务和重试。只累加本次上报的增量；有尝试缺报时整行标为未计全。
pub(super) fn resources(db: &Connection, input: &Value) -> Result<Value> {
    let mut models = weekly::Models::new(db, true)?;
    let from = input["from"].as_i64().unwrap_or_default();
    let until = input["to"].as_i64().unwrap_or_else(now);
    let roots="WITH RECURSIVE roots(id,root) AS (
        SELECT id,id FROM host.tasks WHERE parent_id='' OR parent_id NOT IN (SELECT id FROM host.tasks)
        UNION SELECT t.id,r.root FROM host.tasks t JOIN roots r ON t.parent_id=r.id)";
    let mut tasks=rows(db,&format!("{roots},
      impact AS (SELECT r.root,min(t.created_at) start,
        max(CASE WHEN t.state IN ('queued','running','waiting') THEN ?2 ELSE t.updated_at END) end,
        max(t.state='waiting' AND t.progress NOT IN ('等待委派结果','还在跟进')) waiting
        FROM host.tasks t JOIN roots r ON r.id=t.id GROUP BY r.root),
      samples AS (SELECT r.root,
        count(DISTINCT CASE WHEN e.kind='receipt' AND coalesce(json_extract(e.data,'$.item.type'),'') NOT IN ('reasoning','agentMessage')
          THEN e.attempt_id||':'||coalesce(nullif(e.action_id,''),e.id) END) actions,
        count(*) FILTER(WHERE e.kind='result.correction') corrections
        FROM timeline f JOIN host.events e ON e.id=f.id AND e.seq=f.seq JOIN roots r ON r.id=f.task_id
        WHERE f.at BETWEEN ?1 AND ?2 AND f.kind IN ('receipt','result.correction') GROUP BY r.root),
      decisions AS (SELECT r.root,count(*) FILTER (WHERE d.state='pending') pending,
        count(*) FILTER (WHERE d.answer<>'') answered FROM host.decisions d JOIN roots r ON r.id=d.task_id
        WHERE d.created_at BETWEEN ?1 AND ?2 GROUP BY r.root)
      SELECT t.id,t.title,t.goal_id,t.group_id,min(i.end,?2)-max(i.start,?1) elapsed,i.waiting,
       coalesce(s.actions,0) actions,coalesce(s.corrections,0) corrections,
       coalesce(d.pending,0) pending,coalesce(d.answered,0) answered
       FROM impact i JOIN host.tasks t ON t.id=i.root LEFT JOIN samples s ON s.root=i.root
       LEFT JOIN decisions d ON d.root=i.root WHERE i.start<=?2 AND i.end>=?1 ORDER BY i.end DESC,t.rowid DESC"),
       params![from,until])?;
    let mut buckets = BTreeMap::<String, Bucket>::new();
    let mut q = db.prepare(&format!(
        "{roots}
        SELECT r.root,a.provider,a.model,e.data,a.id,coalesce(u.at,a.created_at) FROM roots r JOIN host.attempts a ON a.task_id=r.id
        LEFT JOIN timeline u ON u.attempt_id=a.id AND u.kind='usage' AND u.at BETWEEN ?1 AND ?2
        LEFT JOIN host.events e ON e.seq=u.seq AND e.id=u.id
        WHERE a.created_at<=?2 AND coalesce(a.ended_at,?2)>=?1"
    ))?;
    let mut rr = q.query(params![from, until])?;
    while let Some(row) = rr.next()? {
        let bucket = buckets.entry(row.get(0)?).or_default();
        let data = row
            .get::<_, Option<String>>(3)?
            .map(|v| parsed(&v))
            .unwrap_or_default();
        let usage = &data["usage"];
        if let Some(n) = usage["delta"]["totalTokens"].as_u64() {
            bucket.tokens = bucket.tokens.saturating_add(n);
        } else {
            bucket.missing_tokens = true;
        }
        let provider = row.get_ref(1)?.as_str()?;
        let model = models.model_id(
            row.get_ref(4)?.as_str()?,
            provider,
            row.get_ref(2)?.as_str()?,
            usage,
        )?;
        bucket
            .cost
            .add(&weekly::Charge::new(provider, model, usage, row.get(5)?));
    }
    for t in &mut tasks {
        if let Some(b) = buckets.get(field(t, "id")) {
            t["tokens"] = json!((!b.missing_tokens).then_some(b.tokens));
            b.cost.attach(t);
        }
    }
    Ok(clean(json!({"resources":tasks})))
}
