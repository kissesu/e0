use super::*;

fn exact(next: &Value, names: &[&str]) -> Result<()> {
    ensure!(
        next.as_object()
            .is_some_and(|o| o.len() == names.len() && names.iter().all(|n| o.contains_key(*n))),
        "变更字段不符"
    );
    Ok(())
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
                    "请选择含宿主、桌面和 Git 版本的 e0 源码目录"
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
    if kind == "source" {
        crate::improve::revoke(db)?;
        crate::kernel::merge::revoke(db)?;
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
        LEFT JOIN work_releases w ON w.proposal=r.proposal
        WHERE r.digest=? AND r.previous=? AND (w.commit_id IS NULL OR
           (w.stage IN ('awaiting','ready','installing') AND w.source_rev=(SELECT rev FROM approval_policy WHERE kind='source')
           AND EXISTS(SELECT 1 FROM work_merges m JOIN tasks t ON t.id=m.list_id AND t.rev=m.rev
               JOIN goals g ON g.id=t.goal_id AND g.goal_rev=t.goal_rev AND g.state='active'
               WHERE m.merged=w.commit_id AND m.stage='merged' AND t.state='waiting')))
           AND (i.id IS NULL OR (
           i.stage IN ('awaiting','ready','rollback','installing','restoring')
           AND i.goal_rev=(SELECT goal_rev FROM goals WHERE id='e0-self' AND state='active')
           AND i.source_rev=(SELECT rev FROM approval_policy WHERE kind='source'))))",params![sha(serde_json::to_vec(next)?),required(previous,"build")?],|r|r.get::<_,bool>(0))?)
}
