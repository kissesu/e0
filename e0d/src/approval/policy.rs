use super::*;
use std::collections::HashSet;

pub(crate) fn body(db: &Connection, kind: &str) -> Result<Value> {
    let raw: String = db.query_row(
        "SELECT body FROM approval_policy WHERE kind=?",
        [kind],
        |r| r.get(0),
    )?;
    Ok(serde_json::from_str(&raw)?)
}

fn exact(next: &Value, names: &[&str]) -> Result<()> {
    ensure!(
        next.as_object()
            .is_some_and(|o| o.len() == names.len() && names.iter().all(|n| o.contains_key(*n))),
        "变更字段不符"
    );
    Ok(())
}

fn cases(v: &Value) -> Result<HashSet<&str>> {
    let list = v["cases"].as_array().context("缺少评测用例")?;
    let mut set = HashSet::new();
    for entry in list {
        let name = entry.as_str().context("用例名无效")?;
        ensure!(
            matches!(
                name,
                "original" | "normal" | "history" | "rust" | "desktop" | "lint"
            ) && set.insert(name),
            "用例未登记或重复"
        );
    }
    Ok(set)
}

fn prepare(
    db: &Connection,
    root: &Path,
    kind: &str,
    rev: i64,
    next: &Value,
) -> Result<(Value, bool)> {
    let current = one(
        db,
        "SELECT rev,body FROM approval_policy WHERE kind=?",
        [kind],
    )?;
    ensure!(current["rev"] == rev, "依据修订已变，请重新提议");
    let old = parsed(field(&current, "body"));
    let mut after = next.clone();
    let sensitive = match kind {
        "monitor" => {
            let names = ["record_checks", "details"];
            exact(next, &names)?;
            ensure!(
                names.iter().all(|n| next[n].is_boolean()),
                "监控选项必须是开关"
            );
            names.iter().any(|n| old[n] == true && next[n] == false)
        }
        "evaluation" => {
            exact(next, &["cases", "repetitions"])?;
            let n = next["repetitions"].as_u64().context("复跑次数无效")?;
            ensure!((1..=10).contains(&n), "复跑次数无效");
            let enabled = cases(next)?;
            !enabled.is_superset(&cases(&old)?) || n < old["repetitions"].as_u64().unwrap_or(1)
        }
        "source" => {
            exact(next, &["directory"])?;
            let directory = next["directory"].as_str().context("需要目录")?;
            if !directory.is_empty() {
                let grant =
                    control::check_scope(root, &json!({"roots":[directory],"network":false}))?;
                let work = Path::new(grant["roots"][0].as_str().context("未找到工作副本")?);
                ensure!(
                    work.join("e0d/Cargo.toml").is_file()
                        && work.join("desktop/package.json").is_file()
                        && work.join(".git").exists(),
                    "请选择含后台、桌面和 Git 版本的 e0 源码目录"
                );
                after["directory"] = json!(work);
            }
            !directory.is_empty() && after != old
        }
        _ => bail!("变更类别无效"),
    };
    Ok((json!({"before":old,"after":after,"rev":rev}), sensitive))
}

pub(super) fn request(db: &Connection, root: &Path, p: &Value, author: &str) -> Result<Value> {
    let kind = required(p, "kind")?;
    let reason = required(p, "reason")?;
    if kind == "kernel" {
        let app = Path::new(required(p, "candidate")?).canonicalize()?;
        let manifest = crate::supervise::inspect_candidate(&app)?;
        return kernel(db, &manifest, required(p, "diff")?, author, reason);
    }
    let (change, sensitive) = prepare(
        db,
        root,
        kind,
        p["rev"].as_i64().context("缺少依据修订")?,
        &p["value"],
    )?;
    if sensitive {
        propose(db, kind, author, reason, change)
    } else {
        apply(db, root, kind, &change, "")
    }
}

pub(crate) fn kernel(
    db: &Connection,
    manifest: &Value,
    diff: &str,
    author: &str,
    reason: &str,
) -> Result<Value> {
    ensure!(
        !diff.is_empty() && diff.len() <= 2 * 1024 * 1024,
        "需要候选的完整差异"
    );
    propose(
        db,
        "kernel",
        author,
        reason,
        json!({"before":build(),"after":manifest,"diff":diff}),
    )
}

pub(super) fn apply(
    db: &Connection,
    root: &Path,
    kind: &str,
    change: &Value,
    proposal: &str,
) -> Result<Value> {
    if kind == "kernel" {
        ensure!(
            change["before"] == build() && !proposal.is_empty(),
            "当前内核已变更"
        );
        permit(db, &change["after"], proposal)?;
        return Ok(json!({"authorized":true,"build":change["after"]["build"]}));
    }
    let rev = change["rev"].as_i64().context("缺少修订")?;
    let (computed, sensitive) = prepare(db, root, kind, rev, &change["after"])?;
    ensure!(
        computed == *change && (!sensitive || !proposal.is_empty()),
        "变更依据不一致"
    );
    if change["before"] == change["after"] {
        return Ok(json!({"rev":rev,"applied":true}));
    }
    ensure!(
        db.execute(
            "UPDATE approval_policy SET body=?,rev=rev+1 WHERE kind=? AND rev=?",
            params![change["after"].to_string(), kind, rev]
        )? == 1,
        "依据修订已改变"
    );
    if matches!(kind, "source" | "evaluation") {
        crate::improve::revoke(db)?;
    }
    event(
        db,
        "approval.policy_changed",
        "",
        "human",
        json!({"kind":kind,"rev":rev+1,"proposal_id":proposal,"change":change}),
    )?;
    Ok(json!({"rev":rev+1,"applied":true}))
}

pub(crate) fn permit(db: &Connection, manifest: &Value, proposal: &str) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO release_permits SELECT ?,?,?,generation FROM approval_key",
        params![sha(serde_json::to_vec(manifest)?), build(), proposal],
    )?;
    Ok(())
}

pub(crate) fn check_release(db: &Connection, previous: &Value, next: &Value) -> Result<()> {
    if ["build", "desktop_hash", "bridge_hash"]
        .iter()
        .all(|k| previous[k] == next[k])
    {
        return Ok(());
    }
    ensure!(
        has_permit(db, previous, next)?,
        "运行内容发生变化，缺少对应的内核签名或独立复跑通过记录"
    );
    Ok(())
}

pub(crate) fn has_permit(db: &Connection, previous: &Value, next: &Value) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM release_permits r JOIN approval_key k ON r.generation=k.generation
        LEFT JOIN improvement_runs i ON i.id=r.proposal OR i.proposal=r.proposal
        WHERE r.digest=? AND r.previous=? AND (i.id IS NULL OR (
           i.stage IN ('awaiting','ready','rollback','installing','restoring')
           AND i.goal_rev=(SELECT goal_rev FROM goals WHERE id='e0-self' AND state='active')
           AND i.source_rev=(SELECT rev FROM approval_policy WHERE kind='source')
           AND i.evaluation_rev=(SELECT rev FROM approval_policy WHERE kind='evaluation'))))",params![sha(serde_json::to_vec(next)?),required(previous,"build")?],|r|r.get::<_,bool>(0))?)
}
