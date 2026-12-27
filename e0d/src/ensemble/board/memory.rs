use super::*;
use crate::environment;

// 成果索引允许更新状态，认定原件时只信创建回执中的编号、摘要和实际提交修订。
pub(super) fn current_artifact(
    db: &Connection,
    project: &str,
    group: &str,
    key: &str,
) -> Result<Option<Value>> {
    Ok(query(db,"SELECT v.id,v.task_id,v.hash,v.path,v.name,v.status,json_extract(e.data,'$.sha256') expected
        FROM artifacts v JOIN tasks t ON t.id=v.task_id AND t.project_id=v.project_id
        JOIN projects p ON p.id=t.project_id AND p.goal_rev=t.goal_rev
        JOIN events e ON e.task_id=t.id AND e.group_id=t.group_id AND e.project_id=p.id
          AND e.kind='artifact.created' AND e.member_id=v.member_id AND json_extract(e.data,'$.artifact_id')=v.id
        JOIN jobs j ON j.id=json_extract(e.data,'$.job_id') AND j.task_id=t.id AND j.member_id=e.member_id AND j.rev=t.rev
        WHERE v.id=? AND p.id=? AND t.group_id=?
          AND NOT EXISTS(SELECT 1 FROM artifacts newer WHERE newer.supersedes=v.id)",
        params![key,project,group])?.pop())
}

fn artifact(db: &Connection, root: &Path, a: &Actor, key: &str) -> Result<Value> {
    let item = current_artifact(db, &a.project, &a.group, key)?
        .context("成果缺失、已有新版本或超出本群范围")?;
    ensure!(item["hash"] == item["expected"], "成果内容与提交的版本不符");
    verification::archive_file(
        root,
        Path::new(field(&item, "path")),
        key,
        field(&item, "hash"),
    )?;
    Ok(item)
}

// 只共享复核可追溯的结论和证据位置。其他群不能借项目记忆读取原生会话或草稿。
fn proof(db: &Connection, root: &Path, a: &Actor, key: &str) -> Result<Value> {
    let row=one(db,"SELECT e.data,e.task_id,e.member_id,e.at FROM events e
        JOIN tasks t ON t.id=e.task_id JOIN projects p ON p.id=t.project_id
        JOIN members m ON m.id=e.member_id AND m.group_id=e.group_id
        WHERE e.id=? AND e.kind='verification.submitted' AND m.role='ve' AND e.group_id=? AND e.project_id=?
          AND p.goal_rev=t.goal_rev AND json_extract(e.data,'$.goal_rev')=t.goal_rev
          AND json_extract(e.data,'$.rev')=t.rev AND json_extract(e.data,'$.stale')=0
          AND json_extract(e.data,'$.verdict') IN ('supported','contradicted')
          AND NOT EXISTS(SELECT 1 FROM events c WHERE c.task_id=t.id AND c.seq>e.seq AND c.kind IN ('result.correction','repair.submitted')
              AND coalesce(json_extract(c.data,'$.artifact'),'')=coalesce(json_extract(e.data,'$.artifact'),''))",
        params![key,a.group,a.project]).context("缺少本群同一版本的有效独立复核")?;
    let data = parsed(field(&row, "data"));
    let task = field(&row, "task_id");
    let candidate = field(&data["candidate"], "id");
    if candidate.is_empty() {
        ensure!(
            data["tree_hash"] == environment::tree_digest(db, root, task)?,
            "复核后候选已更改"
        );
    } else {
        let item = artifact(db, root, a, candidate)?;
        ensure!(
            item["task_id"] == task
                && data["candidate"]["hash"] == item["hash"]
                && (data["verdict"] != "supported" || item["status"] == "已验证"),
            "复核未覆盖这份成果"
        );
    }
    let mut receipts = Vec::new();
    for list in ["receipts", "rejected_receipts"] {
        for r in data[list].as_array().into_iter().flatten() {
            let receipt = field(r, "id");
            let raw:String=db.query_row("SELECT data FROM events WHERE id=? AND kind='receipt' AND task_id=? AND member_id=?",
                params![receipt,task,field(&row,"member_id")],|r|r.get(0))?;
            let entry = parsed(&raw);
            if receipt_success(&entry)
                || (list == "rejected_receipts"
                    && data["verdict"] == "contradicted"
                    && entry["stage"] == "completed"
                    && entry["late"] != true)
            {
                receipts.push(receipt)
            }
        }
    }
    ensure!(!receipts.is_empty(), "复核缺少同一任务的实际工具回执");
    Ok(
        json!({"id":key,"task_id":task,"member_id":row["member_id"],"at":row["at"],"rev":data["rev"],
        "goal_rev":data["goal_rev"],"candidate":data["candidate"],"tree_hash":data["tree_hash"],
        "verdict":data["verdict"],"evidence":data["evidence"],"receipts":receipts}),
    )
}

pub(super) fn result(
    db: &Connection,
    root: &Path,
    a: &Actor,
    public: &str,
    key: &str,
    verification: &str,
    groups: &Value,
) -> Result<bool> {
    let mut task = String::new();
    let mut verified = false;
    if !key.is_empty() {
        task = field(&artifact(db, root, a, key)?, "task_id").to_owned();
    }
    if !verification.is_empty() {
        let check = proof(db, root, a, verification)?;
        ensure!(
            key.is_empty() || (check["candidate"]["id"] == key && check["task_id"] == task),
            "复核与回复的成果不匹配"
        );
        task = field(&check, "task_id").to_owned();
        verified = check["verdict"] == "supported";
    }
    if let Some(source) = task_scope(db, a, &task)? {
        subset(&source, groups)?;
    }
    if !public.is_empty() {
        claims::public(db, a, public)?;
        ensure!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM board_claims
            WHERE public_task=? AND task_id=? AND group_id=? AND active=1)",
                params![public, task, a.group],
                |r| r.get::<_, bool>(0)
            )?,
            "需用本群接手该公开任务后产生的结果"
        );
    }
    Ok(verified)
}

pub(super) fn write(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let previous = field(args, "supersedes");
    let topic = field(args, "topic");
    let text = field(args, "text");
    let scope = field(args, "scope");
    let verification = field(args, "verification");
    let old = if previous.is_empty() {
        None
    } else {
        Some(entity(db, a, false, previous)?)
    };
    let checked = proof(db, root, a, verification)?;
    let source = task_scope(db, a, field(&checked, "task_id"))?;
    let task = task_scope(db, a, &a.task)?;
    let limit = intersection(a, old.iter().chain(source.iter()).chain(task.iter()))?;
    let groups = audience(db, a, args, limit.as_ref(), false)?;
    let key = id("MEM");
    db.execute("INSERT INTO project_memory(id,project_id,group_id,member_id,task_id,topic,text,scope,groups,verification,verdict,evidence,supersedes,created_at)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)",params![key,a.project,a.group,a.member,a.task,topic,text,scope,groups.to_string(),
        verification,field(&checked,"verdict"),checked.to_string(),previous,now()])?;
    let entry = a.record(
        db,
        "memory.written",
        json!({"id":key,"topic":topic,"scope":scope,"groups":groups,"verification":verification,
        "verdict":checked["verdict"],"supersedes":previous,"sha256":hash(text)}),
    )?;
    Ok(json!({"id":key,"event":entry,"verdict":checked["verdict"]}))
}

pub(super) fn read(db: &Connection, a: &Actor, key: &str) -> Result<Value> {
    let mut memory = entity(db, a, false, key)?;
    let related=query(db,"SELECT id,topic,group_id,verification,supersedes,verdict,scope,created_at FROM project_memory
        WHERE project_id=?1 AND (group_id=?2 OR json_array_length(groups)=0 OR ?2 IN (SELECT value FROM json_each(groups)))
            AND id<>?3 AND (topic=?4 OR supersedes=?3 OR id=?5) ORDER BY rowid DESC",
        params![a.project,a.group,key,field(&memory,"topic"),field(&memory,"supersedes")])?;
    memory["related"] = json!(related);
    a.record(
        db,
        "memory.read",
        json!({"read_of":key,"verification":memory["verification"]}),
    )?;
    Ok(memory)
}
