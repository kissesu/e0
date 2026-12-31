//! 运行中的程序、版本选择和任务首次采用分别留证。启动失败不改默认版本。
use crate::{db::*, ensemble, supervise};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

fn latest(db: &Connection) -> Result<Option<(String, i64)>> {
    Ok(db
        .query_row(
            "SELECT release_id,seq FROM release_choices ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

fn has_catalog(db: &Connection) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='ability_selections')",[],|r|r.get(0))?)
}

fn active(db: &Connection) -> Result<Vec<String>> {
    // 内核单独运行（尚未启动群运行时）时没有能力目录。
    if !has_catalog(db)? {
        return Ok(vec![]);
    }
    ensemble::active_abilities(db)
}

fn configuration(db: &Connection) -> Result<Value> {
    let current = one(
        db,
        "SELECT provider,model,model_rev,effort,default_rev FROM settings",
        [],
    )?;
    // 出厂配置及由人类直接编辑的文件可能都没有 config.saved 事件。
    let revisions = if has_catalog(db)? {
        ensemble::release_revisions(db)?
    } else {
        vec![]
    };
    Ok(json!({"model":current,"revisions":revisions}))
}

fn adopt(
    db: &Connection,
    manifest: &Value,
    task: &str,
    member: &str,
    cause: &str,
    reason: &str,
) -> Result<String> {
    ensure!(manifest["build"] == build(), "默认版本只能来自已加载的程序");
    let mut abilities = active(db)?;
    abilities.sort();
    abilities.dedup();
    let fingerprint = sha(serde_json::to_vec(&(manifest, &abilities))?);
    let version = format!("v{}+{}", required(manifest, "version")?, &fingerprint[..12]);
    if latest(db)?.is_some_and(|(key, _)| key == version) {
        let existing: String = db.query_row(
            "SELECT fingerprint FROM releases WHERE id=?",
            [&version],
            |r| r.get(0),
        )?;
        ensure!(existing == fingerprint, "版本号与内容不符");
        return Ok(version);
    }
    let at = now();
    db.execute(
        "INSERT INTO releases(id,fingerprint,manifest,abilities,created_at) VALUES(?,?,?,?,?)
        ON CONFLICT(fingerprint) DO NOTHING",
        params![
            version,
            fingerprint,
            manifest.to_string(),
            json!(abilities).to_string(),
            at
        ],
    )?;
    let config = configuration(db)?;
    let change = event(
        db,
        "version.adopted",
        task,
        member,
        json!({"version":version,"fingerprint":fingerprint,
        "action_id":version,"manifest":manifest,"abilities":abilities,"config_hash":sha(config.to_string()),
        "reason":reason,"cause":cause}),
    )?;
    db.execute(
        "INSERT INTO release_choices(event_id,release_id,cause,reason,task_id,member_id,config,at)
        VALUES(?,?,?,?,?,?,?,?)",
        params![
            change,
            version,
            cause,
            redact(reason),
            task,
            member,
            config.to_string(),
            at
        ],
    )?;
    Ok(version)
}

pub fn changed(
    db: &Connection,
    task: &str,
    member: &str,
    cause: &str,
    reason: &str,
) -> Result<String> {
    ensure!(
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE id=? AND task_id=?)",
            params![cause, task],
            |r| r.get::<_, bool>(0)
        )?,
        "没有本次能力变更的记录"
    );
    adopt(db, &supervise::manifest()?, task, member, cause, reason)
}

pub fn bound(db: &Connection, task: &str) -> Result<Vec<String>> {
    let data:String=db.query_row("SELECT r.abilities FROM releases r JOIN task_releases b ON r.id=b.release_id WHERE b.task_id=?",
        [task],|r|r.get(0)).context("工作未绑定版本")?;
    Ok(serde_json::from_str(&data)?)
}

/// 仅由领取事务调用。沿任务链找最近的已绑定上游，跨群后仍要重新核对材料的可见范围。
pub(crate) fn bind(db: &Connection, task: &str) -> Result<String> {
    let origin:Option<(String,i64)>=db.query_row(
        "WITH RECURSIVE path(id,parent_id,depth) AS (
          SELECT id,parent_id,0 FROM tasks WHERE id=?1 UNION ALL
          SELECT p.id,p.parent_id,c.depth+1 FROM tasks p JOIN path c ON p.id=c.parent_id
        ) SELECT release_id,choice FROM task_releases JOIN path ON task_id=path.id ORDER BY depth LIMIT 1",
        [task],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let (version, choice) = match origin.or(latest(db)?) {
        Some(pair) => pair,
        None => {
            // 命令行离线内核的第一项工作没有桌面进程，不声称已经过桌面握手。
            adopt(db, &supervise::manifest()?, "", "host", "", "本机执行环境")?;
            latest(db)?.context("无法定位本机执行版本")?
        }
    };
    let first = db.execute(
        "INSERT INTO task_releases(task_id,release_id,choice,snapshot,at)
        SELECT id,?,?,snapshot,? FROM tasks WHERE id=? ON CONFLICT(task_id) DO NOTHING",
        params![version, choice, now(), task],
    )?;
    if first == 1 && has_catalog(db)? {
        ensemble::bind_abilities(db, task)?;
    }
    Ok(version)
}

pub fn summary(db: &Connection) -> Result<Value> {
    let Some((current, _)) = latest(db)? else {
        return Ok(Value::Null);
    };
    let mut stmt = db.prepare(
        "SELECT release_id FROM release_choices WHERE release_id<>?
        GROUP BY release_id ORDER BY max(seq) DESC",
    )?;
    let retained = stmt
        .query_map([&current], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"current":current,"retained":retained}))
}

pub fn confirm(store: &Store, manifest: &Value, evidence: &Value) -> Result<()> {
    store.write(|db| confirm_in(db, store, manifest, evidence))
}

pub(crate) fn confirm_in(
    db: &Connection,
    store: &Store,
    manifest: &Value,
    evidence: &Value,
) -> Result<()> {
    let phase = required(evidence, "phase")?;
    ensure!(
        matches!(phase, "started" | "confirmed" | "reverted" | "desktop"),
        "换版状态无效"
    );
    ensure!(
        evidence["dataset"] == store.dataset
            && evidence["build"] == build()
            && manifest["build"] == build(),
        "宿主实例、运行程序与交接数据不一致"
    );
    ensure!(
        *manifest == supervise::manifest()?,
        "实际运行的程序与版本登记不符"
    );
    let instance = required(evidence, "instance")?;
    let operation = field(evidence, "operation");
    let live: Value = serde_json::from_slice(&std::fs::read(store.root.join("instance.json"))?)?;
    ensure!(
        live["instance"] == instance
            && live["build"] == build()
            && live["dataset"] == store.dataset
            && live["directory"] == json!(store.root)
            && live["pid"] == std::process::id()
            && live["version"] == manifest["protocol"],
        "当前进程不是已握手的宿主实例"
    );
    let cursor = evidence["cursor"]
        .as_i64()
        .filter(|n| *n >= 0)
        .context("缺少有效的交接位置")?;
    let hash = if cursor == 0 {
        String::new()
    } else {
        db.query_row("SELECT hash FROM events WHERE seq=?", [cursor], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .context("运行记录未到交接位置")?
    };
    ensure!(evidence["hash"] == hash, "交接位置的记录摘要不符");
    if seen(db, operation, instance, phase)? {
        return Ok(());
    }
    if phase == "reverted" {
        // 恢复原版与拒绝候选同进同退，崩溃重试仍可按原来的位置接手。
        ensure!(
            !operation.is_empty() && evidence["failed_manifest"].is_object(),
            "缺少回退对应的候选程序"
        );
        let mut rejected = evidence.clone();
        let failed_manifest = rejected
            .as_object_mut()
            .unwrap()
            .remove("failed_manifest")
            .unwrap();
        rejected["phase"] = json!("failed");
        failed_in(db, &failed_manifest, &rejected)?;
    }
    if phase == "confirmed" {
        db.execute("DELETE FROM release_permits", [])?;
    }
    let kind = if phase == "desktop" {
        "version.desktop"
    } else {
        "version.loaded"
    };
    let receipt = event(
        db,
        kind,
        "",
        "host",
        json!({"action_id":instance,"manifest":manifest,"evidence":evidence}),
    )?;
    let reason = match phase {
        "reverted" => "恢复已核对的程序",
        "confirmed" => "程序更新并完成交接",
        _ => "本机运行版本",
    };
    let id = if phase == "desktop" {
        let (id, _) = latest(db)?.context("宿主尚未确认当前运行版本")?;
        ensure!(evidence["desktop_loaded"]==true && db.query_row(
                "SELECT EXISTS(SELECT 1 FROM releases WHERE id=? AND json_extract(manifest,'$.build')=?)",
                params![id,build()],|r|r.get::<_,bool>(0))?,"桌面程序与当前宿主不匹配");
        id
    } else {
        adopt(db, manifest, "", "host", &receipt, reason)?
    };
    db.execute(
        "INSERT INTO release_loads VALUES(?,?,?,?,?,?,?)",
        params![
            receipt,
            operation,
            instance,
            phase,
            id,
            clean(evidence.clone()).to_string(),
            now()
        ],
    )?;
    if matches!(phase, "confirmed" | "reverted") {
        crate::improve::loaded(db, manifest, phase, &receipt)?;
        crate::kernel::merge::loaded(db, manifest, phase, &receipt)?;
    }
    Ok(())
}

fn seen(db: &Connection, operation: &str, instance: &str, phase: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM release_loads WHERE operation=? AND instance=? AND phase=?)",
        params![operation, instance, phase],
        |r| r.get(0),
    )?)
}

pub fn failed(store: &Store, manifest: &Value, evidence: &Value) -> Result<()> {
    store.write(|db| failed_in(db, manifest, evidence))
}

fn failed_in(db: &Connection, manifest: &Value, evidence: &Value) -> Result<()> {
    let instance = field(evidence, "instance");
    let operation = field(evidence, "operation");
    if !operation.is_empty() && seen(db, operation, instance, "failed")? {
        return Ok(());
    }
    let receipt = event(
        db,
        "version.failed",
        "",
        "host",
        json!({"action_id":operation,"manifest":manifest,"evidence":evidence}),
    )?;
    let operation = if operation.is_empty() {
        &receipt
    } else {
        operation
    };
    db.execute(
        "INSERT INTO release_loads VALUES(?,?,?,'failed','',?,?)",
        params![
            receipt,
            operation,
            instance,
            clean(evidence.clone()).to_string(),
            now()
        ],
    )?;
    Ok(())
}
