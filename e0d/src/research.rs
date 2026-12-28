//! 研究区只读取已经结束盲评的公开投影。原题库、评价器和分组映射留在实验区。
use crate::db::{clean, event, field, now, query, required, sha};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::HashSet;

// 回执中的大段输出按字节只存首尾和摘要。研究窗口的检索、表格和原始记录都接收文本。
fn display_text(v: &mut Value) {
    match v {
        Value::Object(o)
            if o.get("truncated") == Some(&Value::Bool(true))
                && o.get("bytes").is_some_and(Value::is_u64)
                && ["head", "tail", "sha256"]
                    .iter()
                    .all(|k| o.get(*k).is_some_and(Value::is_string)) =>
        {
            *v = Value::String(format!(
                "{}\n… SHA-256 {} …\n{}",
                field(v, "head"),
                field(v, "sha256"),
                field(v, "tail")
            ));
        }
        Value::Object(o) => o.values_mut().for_each(display_text),
        Value::Array(a) => a.iter_mut().for_each(display_text),
        _ => {}
    }
}

fn validate_task<'a>(task: &'a Value, hidden: bool, domain: &str, round: u64) -> Result<&'a str> {
    let id = required(task, "id")?;
    ensure!(
        task["domain"] == domain && task["round"] == round,
        "任务和轮次、领域不符"
    );
    for key in ["criteria", "events", "records"] {
        let rows = task[key].as_array().context("缺少任务的判据、过程或回执")?;
        ensure!(!hidden || rows.is_empty(), "未公开的任务不能附带题目或判据");
    }
    Ok(id)
}

fn validate_group<'a>(
    group: &'a Value,
    hidden: bool,
    domain: &str,
    round: u64,
) -> Result<HashSet<&'a str>> {
    required(group, "version")?;
    let tasks = group["tasks"].as_array().context("缺少原始任务分配")?;
    ensure!(
        !tasks.is_empty() && group["assigned"] == tasks.len(),
        "原始任务分母与明细不符"
    );
    let mut ids = HashSet::new();
    for t in tasks {
        let private = hidden || t["attempts"].as_u64().unwrap_or(0) == 0;
        ensure!(
            ids.insert(validate_task(t, private, domain, round)?),
            "同组重复统计原始任务"
        );
    }
    Ok(ids)
}

pub(crate) fn lock(db: &Connection, p: &Value) -> Result<Value> {
    let study = required(p, "study_id")?;
    let digest = required(p, "lock_hash")?;
    let dataset: String = db.query_row("SELECT dataset FROM settings", [], |r| r.get(0))?;
    ensure!(
        dataset == required(p, "dataset")?
            && digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "资料库或实验摘要无效"
    );
    ensure!(
        !db.prepare("SELECT 1 FROM events WHERE kind='research.locked' AND flow_id=?")?
            .exists([study])?,
        "实验已锁定"
    );
    let receipt = event(
        db,
        "research.locked",
        "",
        "host",
        json!({"study_id":study,"flow_id":study,"action_id":p["request_id"],"lock_hash":digest}),
    )?;
    Ok(json!({"study_id":study,"event_id":receipt,"lock_hash":digest}))
}

pub(crate) fn publish(db: &Connection, p: &Value) -> Result<Value> {
    let dataset: String = db.query_row("SELECT dataset FROM settings", [], |row| row.get(0))?;
    ensure!(
        required(p, "dataset")? == dataset,
        "研究来源与接收资料库不符"
    );
    let mut report = clean(p["report"].clone());
    display_text(&mut report);
    let study = required(&report, "id")?;
    let name = required(&report, "name")?;
    let lock = required(&report, "lock_hash")?;
    ensure!(
        lock.len() == 64 && lock.bytes().all(|b| b.is_ascii_hexdigit()),
        "实验锁定摘要无效"
    );
    ensure!(db.prepare("SELECT 1 FROM events WHERE kind='research.locked' AND flow_id=? AND json_extract(data,'$.lock_hash')=?")?.exists([study,lock])?, "实验未锁定或锁定摘要已改变");
    let experiments = report["experiments"].as_array().context("缺少对照记录")?;
    ensure!(
        !experiments.is_empty() && report["domains"].is_array(),
        "缺少实验与领域"
    );
    let mut ids = HashSet::new();
    let mut domains = HashSet::new();
    let mut withheld = HashSet::new();
    for d in report["domains"].as_array().context("缺少领域")? {
        let name = required(d, "name")?;
        ensure!(
            d["held_out"].is_boolean() && domains.insert(name),
            "领域重复或未明确是否留出"
        );
        if d["held_out"] == true {
            withheld.insert(name);
        }
    }
    for experiment in experiments {
        let id = required(experiment, "id")?;
        ensure!(ids.insert(id), "实验编号重复");
        ensure!(
            experiment["published"] == true
                && matches!(field(experiment, "page"), "compare" | "rounds"),
            "只接收已经公布的结果"
        );
        required(experiment, "title")?;
        let conditions = &experiment["conditions"];
        ensure!(
            conditions["criteria"].is_array()
                && conditions["items"].is_array()
                && experiment["checks"].is_array()
                && experiment["claims"].is_array()
                && experiment["records"].is_array(),
            "实验条件或回执不完整"
        );
        if experiment["page"] == "rounds" {
            let rounds = experiment["rounds"].as_array().context("缺少轮次")?;
            ensure!(
                !rounds.is_empty() && rounds.iter().all(|r| r["published"] == true),
                "含未公布的轮次"
            );
            let mut seen = HashSet::new();
            for entry in rounds {
                let number = entry["round"].as_u64().context("缺少轮次编号")?;
                let domain = required(entry, "domain")?;
                ensure!(
                    number > 0 && domains.contains(domain) && seen.insert((number, domain)),
                    "轮次或领域有误"
                );
                let hidden = withheld.contains(domain);
                let fixed = validate_group(&entry["fixed"], hidden, domain, number)?;
                let continuous = validate_group(&entry["continuous"], hidden, domain, number)?;
                ensure!(fixed == continuous, "两组未使用同一批原始任务");
            }
        } else {
            let arms = experiment["arms"].as_array().context("缺少三版结果")?;
            ensure!(
                arms.len() == 3
                    && ["A", "B", "C"]
                        .iter()
                        .all(|key| arms.iter().any(|a| field(a, "arm") == *key)),
                "三版分配不完整"
            );
            let domain = required(experiment, "domain")?;
            let number = arms[0]["round"].as_u64().context("缺少三版轮次")?;
            ensure!(number > 0 && domains.contains(domain), "三版轮次或领域有误");
            let hidden = withheld.contains(domain)
                || arms
                    .iter()
                    .any(|a| a["attempts"].as_u64().unwrap_or(0) == 0);
            if hidden {
                ensure!(
                    conditions["prompt"].is_null() && conditions["criteria"] == json!([]),
                    "未公开的任务不能显示原文或判据"
                );
            }
            for arm in arms {
                required(arm, "version")?;
                ensure!(
                    validate_task(arm, hidden, domain, number)? == field(&arms[0], "id"),
                    "三版对照原题不同"
                );
            }
        }
    }
    let raw = report.to_string();
    let hash = sha(&raw);
    let receipt = event(
        db,
        "research.published",
        "",
        "host",
        json!({
            "flow_id":study,"action_id":p["request_id"],"study_id":study,"lock_hash":lock,"hash":hash,
            "experiments":experiments.len()
        }),
    )?;
    db.execute(
        "INSERT INTO research_reports(study_id,name,report,hash,event_id,at) VALUES(?,?,?,?,?,?)",
        params![study, name, raw, hash, receipt, now()],
    )?;
    Ok(json!({"study_id":study,"hash":hash,"event_id":receipt}))
}

fn verified(db: &Connection, id: &str) -> Result<Value> {
    let (raw, hash): (String, String) = db.query_row(
        "SELECT r.report,r.hash FROM research_reports r JOIN events e ON e.id=r.event_id
         WHERE r.study_id=? AND e.kind='research.published' AND json_extract(e.data,'$.hash')=r.hash",
        [id], |row|Ok((row.get(0)?,row.get(1)?))).context("找不到已公布的研究")?;
    ensure!(sha(&raw) == hash, "研究结果与发表时的摘要不符");
    Ok(serde_json::from_str(&raw)?)
}

// 只从实际绑定该已发布版本的来源任务定位，旧报告未给出任务摘要时不猜测。
fn sources(db: &Connection, report: &Value) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    for source in report["sources"].as_array().into_iter().flatten() {
        let Some(digest) = source["task_hash"].as_str() else {
            continue;
        };
        let release = field(source, "release_id");
        let candidates = query(
            db,
            "SELECT t.id AS task_id,t.goal_id FROM task_releases b JOIN tasks t ON b.task_id=t.id WHERE b.release_id=?",
            [release],
        )?;
        if let Some(task) = candidates
            .into_iter()
            .find(|t| sha(field(t, "task_id")) == digest)
            && !rows.contains(&task)
        {
            rows.push(task);
        }
    }
    Ok(rows)
}

pub(crate) fn read(db: &Connection, p: &Value) -> Result<Value> {
    let studies = query(
        db,
        "SELECT study_id AS id,name,hash FROM research_reports ORDER BY at DESC,rowid DESC",
        [],
    )?;
    if p["links"] == true {
        let mut links = vec![];
        for s in &studies {
            let report = verified(db, field(s, "id"))?;
            for exp in report["experiments"].as_array().into_iter().flatten() {
                let mut versions = Vec::new();
                let mut add = |v: &Value| {
                    if let Some(name) = v.as_str().filter(|v| !v.is_empty())
                        && !versions.iter().any(|s| s == name)
                    {
                        versions.push(name.to_owned());
                    }
                };
                for arm in exp["arms"].as_array().into_iter().flatten() {
                    add(&arm["version"])
                }
                for r in exp["rounds"].as_array().into_iter().flatten() {
                    add(&r["continuous"]["version"]);
                    add(&r["fixed"]["version"]);
                }
                if let Some(claim) = exp["claims"].as_array().and_then(|c| c.first()) {
                    links.push(
                        json!({"study_id":s["id"],"experiment_id":exp["id"],"page":exp["page"],
                        "title":claim["title"],"status":claim["status"],"text":claim["text"],
                        "ability_id":exp["ability_id"],"versions":versions,"at":exp["ended_at"]}),
                    );
                }
            }
        }
        return Ok(json!(links));
    }
    let mut id = field(p, "study_id");
    if id.is_empty()
        && let Some(first) = studies.first()
    {
        id = field(first, "id");
    }
    let report = if id.is_empty() {
        json!({"experiments":[],"domains":[]})
    } else {
        verified(db, id)?
    };
    Ok(
        json!({"studies":studies,"study_id":id,"experiments":report["experiments"],
        "domains":report["domains"],"sources":sources(db,&report)?,"notices":crate::view::notices(db)?}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_items_and_assigned_totals_remain_consistent() -> Result<()> {
        let row = json!({"id":"编号","round":2,"domain":"迁移","criteria":[],"events":[],"records":[],"attempts":1});
        let mut group = json!({"tasks":[row],"assigned":1,"version":"修订"});
        assert_eq!(validate_group(&group, true, "迁移", 2)?.len(), 1);
        assert!(validate_group(&group, true, "迁移", 1).is_err());
        group["tasks"][0]["records"] = json!([{"text":"原始题目"}]);
        assert!(validate_group(&group, true, "迁移", 2).is_err());
        assert!(validate_group(&group, false, "迁移", 2).is_ok());
        group["tasks"][0]["attempts"] = json!(0);
        assert!(validate_group(&group, false, "迁移", 2).is_err());
        group["tasks"][0]["records"] = json!([]);
        group["assigned"] = json!(2);
        assert!(validate_group(&group, true, "迁移", 2).is_err());
        group["tasks"] = json!([row, row]);
        assert!(validate_group(&group, true, "迁移", 2).is_err());
        Ok(())
    }

    #[test]
    fn large_multibyte_record_is_searchable_as_text() {
        let original = format!("首{}尾", "原文".repeat(25000));
        let mut report = clean(json!({"records":[{"text":original}]}));
        display_text(&mut report);
        let text = field(&report["records"][0], "text");
        assert!(text.starts_with("首") && text.ends_with("尾") && text.contains(&sha(&original)));
        assert!(text.len() < original.len());
    }
}
