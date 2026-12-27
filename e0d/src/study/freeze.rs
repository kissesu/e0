use super::*;
use rusqlite::OpenFlags;
use std::{collections::BTreeSet, time::Duration};

fn source(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path.join("e0.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    Ok(db)
}

fn knowledge(db: &Connection, task: &str, project: &str, ids: &[String]) -> Result<Vec<Value>> {
    let mut result = vec![];
    for id in ids {
        let item = one(
            db,
            "SELECT m.id,m.topic,m.text,m.verdict,m.group_id,m.groups,m.scope,
                json_extract(e.data,'$.sha256') AS text_hash
            FROM project_memory m JOIN events e ON e.kind='memory.written' AND e.project_id=m.project_id
                AND e.group_id=m.group_id AND e.task_id=m.task_id AND json_extract(e.data,'$.id')=m.id
                AND json_extract(e.data,'$.topic')=m.topic AND json_extract(e.data,'$.scope')=m.scope
                AND json_extract(e.data,'$.groups')=m.groups AND json_extract(e.data,'$.verdict')=m.verdict
                AND json_extract(e.data,'$.verification')=m.verification
            JOIN events v ON v.id=m.verification AND v.kind='verification.submitted' AND v.seq<e.seq
                AND v.project_id=m.project_id AND v.group_id=m.group_id AND json_extract(v.data,'$.verdict')=m.verdict
            WHERE m.id=? AND m.project_id=? AND m.project_id<>''
            AND e.seq<(SELECT min(seq) FROM events WHERE task_id=? AND kind='task.claimed')
            AND NOT EXISTS(SELECT 1 FROM project_memory n WHERE n.supersedes=m.id)",
            params![id, project, task],
        )
        .context("指定的记忆不属于该版本领取前可核对的项目知识")?;
        ensure!(
            item["text_hash"] == sha(required(&item, "text")?),
            "项目记忆与原始写入不符"
        );
        let audience: Vec<String> = serde_json::from_str(required(&item, "groups")?)?;
        ensure!(
            item["group_id"] == "core"
                || audience.is_empty()
                || audience.iter().any(|g| g == "core"),
            "核心群无权读取该记忆"
        );
        // 不复制 evidence。里面包含旧回执、原题、候选目录等只供设计者核对的材料。
        let entry = json!({"id":item["id"],"topic":item["topic"],"text":item["text"],
            "verdict":item["verdict"],"scope":item["scope"]});
        let text = entry.to_string();
        ensure!(redact(&text) == text, "记忆含有需要保护的资料");
        result.push(entry);
    }
    Ok(result)
}

fn create(db: &Connection, root: &Path, task: &str, ids: &[String]) -> Result<Value> {
    let row = one(
        db,
        "SELECT t.project_id,t.model,t.effort,b.release_id,b.snapshot,
        r.manifest,r.fingerprint,r.abilities FROM task_releases b
        JOIN tasks t ON b.task_id=t.id JOIN releases r ON r.id=b.release_id
        JOIN release_choices c ON c.seq=b.choice AND c.release_id=b.release_id
        WHERE t.id=? AND t.group_id='core'",
        [task],
    )
    .context("指定工作没有核心群的首次领取快照")?;
    let project = field(&row, "project_id");
    let manifest: Value = serde_json::from_str(required(&row, "manifest")?)?;
    let defaults: Vec<String> = serde_json::from_str(required(&row, "abilities")?)?;
    let fingerprint = sha(serde_json::to_vec(&(&manifest, &defaults))?);
    ensure!(
        row["fingerprint"] == fingerprint
            && row["release_id"]
                == format!(
                    "v{}+{}",
                    required(&manifest, "version")?,
                    &fingerprint[..12]
                ),
        "来源版本的内容摘要不符"
    );
    let mut configs = query(
        db,
        "SELECT s.member_id,s.rev,r.text,s.error,m.name,m.role,m.checks
        FROM config_snapshots s LEFT JOIN config_revisions r ON r.rev=s.rev
        LEFT JOIN members m ON m.id=s.member_id AND m.group_id=s.group_id
        WHERE s.snapshot=? AND s.group_id='core' ORDER BY s.member_id",
        [required(&row, "snapshot")?],
    )?;
    ensure!(
        configs.iter().any(|c| c["member_id"] == "")
            && configs
                .iter()
                .any(|c| c["member_id"] == "co-1" && c["role"] == "co"),
        "来源快照缺少群或协调者配置"
    );
    for config in &mut configs {
        let text = required(config, "text")?;
        ensure!(
            config["error"] == ""
                && config["rev"] == sha(text)
                && redact(text) == text
                && (config["member_id"] == "" || config["role"].is_string()),
            "配置快照缺失、含有秘密或修订不符"
        );
        config.as_object_mut().unwrap().remove("error");
    }
    let abilities = ensemble::freeze_abilities(db, root, task, project, &defaults)?;
    let knowledge = knowledge(db, task, project, ids)?;
    let mut result = json!({
        "format":1,"source_root_hash":sha(root.as_os_str().as_encoded_bytes()),"source_task_hash":sha(task),
        "release_id":row["release_id"],"build":manifest["build"],"manifest":manifest,
        "model":row["model"],"effort":row["effort"],"project_id":project,
        "configs":configs,"abilities":abilities,"knowledge":knowledge
    });
    result["config_hash"] = digest(&result["configs"])?.into();
    result["knowledge_hash"] = digest(&result["knowledge"])?.into();
    result["digest"] = digest(&result)?.into();
    Ok(result)
}

pub(super) fn read(path: &Path, input: &Value) -> Result<Value> {
    let root = path.canonicalize()?;
    let task = required(input, "task_id")?;
    let ids: BTreeSet<String> =
        serde_json::from_value(input.get("memory_ids").cloned().unwrap_or(json!([])))?;
    let mut db = source(&root)?;
    let tx = db.transaction()?;
    create(&tx, &root, task, &ids.into_iter().collect::<Vec<_>>())
}

/// 仅凭来件上自报的摘要不足以约束来源。装载之前重新核对权限、内容和任务的实际绑定。
pub(super) fn verify(frozen: &Value, protected: &[PathBuf]) -> Result<()> {
    ensure!(frozen["format"] == 1, "不支持该冻结格式");
    let root = protected
        .iter()
        .find(|p| frozen["source_root_hash"] == sha(p.as_os_str().as_encoded_bytes()))
        .context("须在隔离目录中包含这份冻结材料的来源库")?;
    let mut db = source(root)?;
    let tx = db.transaction()?;
    let mut stmt = tx.prepare("SELECT task_id FROM task_releases")?;
    let mut rows = stmt.query([])?;
    let task = loop {
        let row = rows.next()?.context("找不到已冻结的领取记录")?;
        let key: String = row.get(0)?;
        if frozen["source_task_hash"] == sha(&key) {
            break key;
        }
    };
    let ids = frozen["knowledge"]
        .as_array()
        .context("缺少知识清单")?
        .iter()
        .map(|k| Ok(required(k, "id")?.to_owned()))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        create(&tx, root, &task, &ids)? == *frozen,
        "冻结后原能力、知识、授权或配置发生变化"
    );
    Ok(())
}
