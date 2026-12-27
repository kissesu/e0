//! 只把复核结论关联到请求时的实际内容。候选变化时保留原回执，不把它算作新版本的依据。
use super::*;
use crate::environment;

pub(super) fn lock(db: &Connection, root: &Path, a: &Actor, artifact: &str) -> Result<Value> {
    let mut basis = json!({"rev":a.rev,"tree_hash":environment::tree_digest(db,root,&a.task)?});
    if !artifact.is_empty() {
        let candidate = one(
            db,
            "SELECT id,hash,name,status FROM artifacts WHERE task_id=? AND id=?",
            params![a.task, artifact],
        )
        .context("当前任务没有这份候选成果")?;
        let source=one(db,"SELECT json_extract(data,'$.path') path FROM events
             WHERE task_id=? AND kind='artifact.created' AND json_extract(data,'$.artifact_id')=? ORDER BY seq DESC LIMIT 1",
            params![a.task,artifact])?;
        let task = one(
            db,
            "SELECT id,group_id,worktree FROM tasks WHERE id=?",
            [&a.task],
        )?;
        let workspace = environment::candidate(root, &task).canonicalize()?;
        let file = workspace.join(field(&source, "path"));
        ensure!(
            file.symlink_metadata()?.is_file()
                && file.canonicalize()?.starts_with(&workspace)
                && environment::digest(&file)? == candidate["hash"],
            "提交后工作环境中的候选已变化，请先重新提交"
        );
        basis["candidate"] = candidate;
        basis["path"] = source["path"].clone();
    }
    Ok(basis)
}

pub(super) fn submit(
    db: &Connection,
    root: &Path,
    a: &Actor,
    args: &Value,
    request: &str,
    artifact: &str,
) -> Result<Value> {
    let basis:String=db.query_row("SELECT json_extract(data,'$.basis') FROM events WHERE task_id=? AND kind='verification.requested'
                AND json_extract(data,'$.request')=? AND json_extract(data,'$.verifier')=? ORDER BY seq DESC LIMIT 1",
         params![a.task,request,a.member],|r|r.get(0)).context("缺少复核请求的版本依据")?;
    let mut result: Value = serde_json::from_str(&basis)?;
    ensure!(
        field(&result["candidate"], "id") == artifact,
        "复核对象与请求不一致"
    );
    let current = environment::tree_digest(db, root, &a.task)?;
    let stale = result["tree_hash"] != current || result["rev"] != a.rev;
    let tools=query(db,"SELECT id FROM events WHERE task_id=? AND member_id=? AND attempt_id=? AND attempt_id<>'' AND kind='receipt'
         AND json_extract(data,'$.stage')='completed'
         AND ( (json_extract(data,'$.item.type')='commandExecution' AND json_extract(data,'$.item.exitCode')=0)
               OR (json_extract(data,'$.item.type') IN ('webSearch','mcpToolCall')
                    AND json_extract(data,'$.item.status')='completed' AND json_extract(data,'$.item.error') IS NULL) )
         ORDER BY seq",params![a.task,a.member,a.attempt])?;
    // 自报支持和已经复现分开记录。无独立成功回执时不能给出支持结论。
    let verdict = if stale || (args["verdict"] == "supported" && tools.is_empty()) {
        "unknown"
    } else {
        field(args, "verdict")
    };
    let evidence = format!(
        "方法 {}\n预期 {}\n实测 {}\n范围 {}\n缺口 {}",
        field(args, "method"),
        field(args, "expected"),
        field(args, "observed"),
        field(args, "scope"),
        field(args, "gaps")
    );
    for key in ["method", "expected", "observed", "scope", "gaps"] {
        result[key] = args[key].clone();
    }
    result["request"] = request.into();
    result["current_hash"] = current.into();
    result["stale"] = stale.into();
    result["reported_verdict"] = args["verdict"].clone();
    result["verdict"] = verdict.into();
    result["evidence"] = json!(evidence);
    result["receipts"] = json!(tools);
    let entry = a.record(db, "verification.submitted", result)?;
    if !artifact.is_empty() && !stale {
        let state = match verdict {
            "supported" => "已验证",
            "contradicted" => "需要修正",
            _ => "证据不足",
        };
        db.execute(
            "UPDATE artifacts SET status=?,evidence=? WHERE id=? AND task_id=?",
            params![state, evidence, artifact, a.task],
        )?;
    }
    Ok(json!({"id":entry,"artifact":artifact,"stale":stale,"verdict":verdict,"receipts":tools}))
}
