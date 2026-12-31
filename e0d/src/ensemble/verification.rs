//! 只把复核结论关联到请求时的实际内容。候选变化时保留原回执，不把它算作新版本的依据。
use super::*;
use crate::environment;
use std::{fs, os::unix::fs::MetadataExt, path::PathBuf};

/// 与工作树采用共用同一判断。只看原生工具回执，不把成员自报、协作请求或写文件当作复测成功。
pub fn receipt_success(data: &Value) -> bool {
    let item = &data["item"];
    if data["stage"] != "completed"
        || data["late"] == true
        || item["success"] == false
        || !item["error"].is_null()
        || item["isError"] == true
        || item["result"]["isError"] == true
        || item["result"]["is_error"] == true
        || item["interrupted"] == true
        || item["background"] == true
        || !field(item, "backgroundTaskId").is_empty()
        || !field(item, "returnCodeInterpretation").is_empty()
        || (!item["status"].is_null() && item["status"] != "completed")
    {
        return false;
    }
    let native_tool = |name: &str| {
        let name = name.to_lowercase();
        !name.starts_with("e0") && !name.starts_with("mcp__e0")
    };
    match field(item, "type") {
        "hostCheck" => {
            data["host_tool"] == "e0_check"
                && item["success"] == true
                && item["status"] == "completed"
        }
        "fileRead" => {
            data["host_tool"] == "e0_read"
                && item["status"] == "completed"
                && item["hash"].is_string()
        }
        "commandExecution" => {
            if !item["exitCode"].is_null() {
                return item["exitCode"].as_i64() == Some(0);
            }
            // Claude 的 BashOutput 可以不带退出码，只认同一工具返回的显式成功结果。
            (data["provider"] == "claude" || item["provider"] == "claude")
                && !field(item, "tool_use_id").is_empty()
                && item["status"] == "completed"
                && item["success"] == true
                && item["isError"] == false
        }
        "mcpToolCall" | "webSearch" => {
            native_tool(field(item, "server"))
                && native_tool(field(item, "tool"))
                && item["status"] == "completed"
                && (!item["result"].is_null()
                    || !item["results"].is_null()
                    || item["success"] == true)
        }
        _ => false,
    }
}

// 原生客户端以目录为单位授予只读权限。不得让旁带文件或链接随成果一同进入沙箱。
pub(super) fn archive_file(root: &Path, file: &Path, id: &str, hash: &str) -> Result<PathBuf> {
    let folder = root.join("artifacts").join(id);
    environment::managed(root, file)?;
    ensure!(
        !id.is_empty()
            && folder.parent() == Some(root.join("artifacts").as_path())
            && file.parent() == Some(folder.as_path())
            && fs::read_dir(&folder)?.count() == 1
            && file.symlink_metadata()?.nlink() == 1
            && environment::digest(file)? == hash,
        "成果原件或所附材料已发生变化"
    );
    Ok(file.to_owned())
}

fn candidate_path(
    db: &Connection,
    root: &Path,
    task: &str,
    candidate: &Value,
) -> Result<Option<PathBuf>> {
    let id = field(candidate, "id");
    let Some(path) = db
        .query_row(
            "SELECT path FROM artifacts a WHERE a.task_id=? AND a.id=? AND a.hash=?
       AND NOT EXISTS(SELECT 1 FROM artifacts b WHERE b.supersedes=a.id)",
            params![task, id, field(candidate, "hash")],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    Ok(archive_file(root, Path::new(&path), id, field(candidate, "hash")).ok())
}

// 每次派发前从该成员本轮收到的复核请求定位原件，不能由提示词或工具参数指定目录。
pub(crate) fn archive_for_job(db: &Connection, root: &Path, job: &str) -> Result<Option<PathBuf>> {
    let a = Actor::resolve(db, job)?;
    ensure!(
        a.kind == "verify" && a.role == "ve",
        "仅验证者可挂载本次复核原件"
    );
    let text: String = db
        .query_row(
            "SELECT json_extract(e.data,'$.basis') FROM handoffs h JOIN events e
         ON e.task_id=h.task_id AND e.kind='verification.requested' AND e.member_id=h.sender
         AND json_extract(e.data,'$.request')=h.id AND json_extract(e.data,'$.verifier')=h.recipient
         AND json_extract(e.data,'$.basis.artifact')=h.artifact
         WHERE h.target_job=? AND h.kind='verify' AND h.task_id=? AND h.recipient=?
           AND json_extract(e.data,'$.basis.rev')=?",
            params![a.job, a.task, a.member, a.rev],
            |r| r.get(0),
        )
        .context("未找到本次复核的原始请求")?;
    let basis: Value = serde_json::from_str(&text)?;
    if field(&basis, "artifact").is_empty() {
        return Ok(None);
    }
    let path = candidate_path(db, root, &a.task, &basis["candidate"])?.context("复核原件已变化")?;
    ensure!(
        basis["candidate"]["id"] == basis["artifact"] && basis["archive"] == json!(path),
        "复核原件与请求记录不符"
    );
    Ok(Some(path.parent().context("原件没有归档目录")?.to_owned()))
}

pub(super) fn lock(db: &Connection, root: &Path, a: &Actor, artifact: &str) -> Result<Value> {
    let task = one(
        db,
        "SELECT id,group_id,worktree,goal_rev,source FROM tasks WHERE id=?",
        [&a.task],
    )?;
    let mut basis = json!({"rev":a.rev,"goal_rev":task["goal_rev"],"source":task["source"],
        "artifact":artifact,"tree_hash":a.tree_hash(&a.task)?});
    if !artifact.is_empty() {
        let candidate = one(
            db,
            "SELECT id,hash,name,status FROM artifacts WHERE task_id=? AND id=?",
            params![a.task, artifact],
        )
        .context("当前任务没有这份候选成果")?;
        let archive =
            candidate_path(db, root, &a.task, &candidate)?.context("原候选已损坏或已有后续版本")?;
        let source=one(db,"SELECT json_extract(e.data,'$.path') path FROM events e JOIN jobs j ON j.id=json_extract(e.data,'$.job_id')
             WHERE e.task_id=? AND e.kind='artifact.created' AND json_extract(e.data,'$.artifact_id')=? AND j.rev=? ORDER BY seq DESC LIMIT 1",
            params![a.task,artifact,a.rev]).context("任务依据已改变，请重新提交候选")?;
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
        basis["archive"] = json!(archive);
        basis["instruction"] = json!(
            "输入和输出放在草稿区。复测可复用工具时，用原生命令分别直接运行 archive 中的只读原件，记录原例和正常样本的实际输出。Node 可用 node --preserve-symlinks-main。"
        );
    }
    if let Some((id,data))=db.query_row("SELECT id,data FROM events WHERE task_id=? AND kind='repair.submitted'
              AND json_extract(data,'$.artifact')=? AND json_extract(data,'$.rev')=? ORDER BY seq DESC LIMIT 1",
        params![a.task,artifact,a.rev],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?{
        let data=parsed(&data);
        basis["repair"]=id.into();
        for k in ["correction","source","failure_case","regression_case","diagnosis","cause_type","result"]{
            basis[k]=data[k].clone();
        }
    }
    // 可以在修复前邀请独立复现。尚未关联本次修复的争议，不能通过一次普通复核消失。
    let pending=query(db,"WITH RECURSIVE versions(id) AS (
              SELECT ?1 UNION SELECT a.supersedes FROM versions v JOIN artifacts a ON v.id=a.id
                    WHERE a.task_id=?2 AND a.supersedes<>'')
        SELECT id FROM events e WHERE e.task_id=?2 AND e.kind='result.correction' AND e.id<>?3
          AND json_extract(e.data,'$.category')='team_error' AND json_extract(e.data,'$.artifact') IN versions
          AND NOT EXISTS(SELECT 1 FROM events r WHERE r.task_id=e.task_id AND
               ((r.kind='correction.verified' AND json_extract(r.data,'$.correction')=e.id)
                 OR (r.kind='result.correction' AND r.corrects=e.id)))",
        params![artifact,a.task,field(&basis,"correction")])?;
    if !pending.is_empty() {
        basis["pending"] = pending.into();
    }
    Ok(basis)
}

// 只匹配工具实际返回的文本，参数、命令和成员声明中出现的预期内容不算命中。
fn contains_output(value: &Value, excerpt: &str) -> bool {
    match value {
        Value::String(text) => text.contains(excerpt),
        Value::Array(values) => values.iter().any(|v| contains_output(v, excerpt)),
        Value::Object(values) if value["truncated"] == true => {
            ["head", "tail"].iter().any(|name| {
                values
                    .get(*name)
                    .is_some_and(|part| contains_output(part, excerpt))
            })
        }
        Value::Object(values) => values.values().any(|v| contains_output(v, excerpt)),
        _ => false,
    }
}
fn output_matches(item: &Value, excerpt: &str) -> bool {
    !excerpt.is_empty()
        && [
            "aggregatedOutput",
            "stdout",
            "stderr",
            "result",
            "results",
            "output",
        ]
        .iter()
        .any(|key| contains_output(&item[*key], excerpt))
}

pub(super) fn submit(
    db: &Connection,
    root: &Path,
    a: &Actor,
    args: &Value,
    request: &str,
    artifact: &str,
) -> Result<Value> {
    let (seq,basis,goal_rev):(i64,String,i64)=db.query_row("SELECT e.seq,json_extract(e.data,'$.basis'),t.goal_rev FROM events e JOIN tasks t ON t.id=e.task_id
          WHERE e.task_id=? AND kind='verification.requested' AND e.member_id<>? AND json_extract(data,'$.request')=?
          AND json_extract(data,'$.verifier')=? ORDER BY e.seq DESC LIMIT 1",
         params![a.task,a.member,request,a.member],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).context("缺少独立复核请求的版本依据")?;
    let mut result: Value = serde_json::from_str(&basis)?;
    ensure!(
        field(&result["candidate"], "id") == artifact,
        "复核对象与请求不一致"
    );
    let current = a.tree_hash(&a.task)?;
    let changed=db.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE task_id=?1 AND seq>?2 AND
            ((kind='result.correction' AND json_extract(data,'$.category')='team_error' AND json_extract(data,'$.artifact')=?3)
             OR (kind='repair.submitted' AND json_extract(data,'$.artifact')=?3)))",params![a.task,seq,artifact],|r|r.get::<_,bool>(0))?;
    let intact = if artifact.is_empty() {
        true
    } else {
        candidate_path(db, root, &a.task, &result["candidate"])?
            .is_some_and(|path| result["archive"] == json!(path))
    };
    let stale = changed
        || result["tree_hash"] != current
        || result["rev"] != a.rev
        || result["goal_rev"] != goal_rev
        || !intact;
    let failure = field(args, "failure_observed").trim();
    let regression = field(args, "regression_observed").trim();
    let repair = !field(&result, "repair").is_empty();
    let mut tools = Vec::new();
    let mut failures = Vec::new();
    let mut regressions = Vec::new();
    let mut rejected = Vec::new();
    let mut checks = Vec::new();
    let required=query(db,"SELECT i.id,i.title,i.created_at FROM work_reviews r JOIN work_items i ON i.list_id=r.list_id
         WHERE r.request=? AND r.summary='' AND i.kind='custom' AND i.completed_at IS NULL",[request])?;
    let mut records=db.prepare("SELECT id,data,at FROM events WHERE task_id=? AND member_id=? AND attempt_id=? AND attempt_id<>''
         AND kind='receipt' AND seq>? AND json_extract(data,'$.stage')='completed' ORDER BY seq")?;
    let mut rows = records.query(params![a.task, a.member, a.attempt, seq])?;
    while let Some(row) = rows.next()? {
        let data = parsed(&row.get::<_, String>(1)?);
        let item = &data["item"];
        if item["type"]=="hostCheck" && (item["tree_hash"]!=current || !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM work_checks WHERE receipt=? AND tree_hash=? AND json_extract(result,'$.passed')=1)",
            params![field(item,"receipt"),current],|r|r.get::<_,bool>(0))?){continue}
        if !receipt_success(&data) {
            if data["late"] != true
                && matches!(
                    field(item, "type"),
                    "commandExecution" | "webSearch" | "mcpToolCall"
                )
                && (item["exitCode"].as_i64().is_some_and(|n| n != 0)
                    || item["status"] == "failed"
                    || item["success"] == false
                    || item["isError"] == true
                    || item["result"]["isError"] == true)
            {
                rejected.push(json!({"id":row.get::<_,String>(0)?}));
            }
            continue;
        }
        let id: String = row.get(0)?;
        if output_matches(item, failure) {
            failures.push(id.clone());
        }
        if output_matches(item, regression) {
            regressions.push(id.clone());
        }
        let at: i64 = row.get(2)?;
        for check in args["checks"].as_array().into_iter().flatten() {
            let excerpt = field(check, "observed").trim();
            if output_matches(item, excerpt)
                && required
                    .iter()
                    .any(|i| i["id"] == check["item_id"] && i["created_at"].as_i64().unwrap() <= at)
            {
                checks.push(json!({"item_id":check["item_id"],"observed":excerpt,"receipt":id}));
            }
        }
        tools.push(json!({"id":id}));
    }
    // 保留自报结论。缺少同版成功回执，或者修复没有两项可核对的独立实测时，不能认可已修复。
    let covered =
        !repair || (!failures.is_empty() && !regressions.is_empty() && failure != regression);
    let verdict = match field(args, "verdict") {
        "supported"
            if !stale
                && !tools.is_empty()
                && covered
                && (repair || result.get("pending").is_none()) =>
        {
            "supported"
        }
        "contradicted" if !stale && (!tools.is_empty() || !rejected.is_empty()) => "contradicted",
        _ => "unknown",
    };
    if verdict == "supported" {
        for i in required {
            ensure!(
                checks.iter().any(|entry| entry["item_id"] == i["id"]),
                "请在 checks 中为 {}「{}」提供本次成功工具输出的实测摘录 observed",
                field(&i, "id"),
                field(&i, "title")
            );
        }
    }
    result["checks"] = json!(checks);
    let mut evidence = format!(
        "方法 {}\n预期 {}\n实测 {}\n范围 {}\n缺口 {}",
        field(args, "method"),
        field(args, "expected"),
        field(args, "observed"),
        field(args, "scope"),
        field(args, "gaps")
    );
    if result.get("pending").is_some() {
        evidence.push_str("\n存在尚未关联复测的纠正，原失败条件和反向用例仍待核对");
    }
    if repair {
        result["failure_receipts"] = json!(failures);
        result["regression_receipts"] = json!(regressions);
        if covered {
            evidence.push_str(&format!("\n原条件重验 {failure}\n反向用例 {regression}"));
        } else {
            evidence.push_str("\n缺少可核对的原条件重验或反向用例输出");
        }
    }
    for key in [
        "method",
        "expected",
        "observed",
        "scope",
        "gaps",
        "failure_observed",
        "regression_observed",
    ] {
        if let Some(value) = args.get(key) {
            result[key] = value.clone();
        }
    }
    result["request"] = request.into();
    result["current_hash"] = current.into();
    result["stale"] = stale.into();
    result["reported_verdict"] = args["verdict"].clone();
    result["verdict"] = verdict.into();
    result["evidence"] = json!(evidence);
    result["receipts"] = json!(tools);
    result["rejected_receipts"] = json!(rejected);
    let entry = a.record(db, "verification.submitted", result.clone())?;
    if !artifact.is_empty() && !stale {
        let state = match verdict {
            _ if result.get("pending").is_some() => "需要修正",
            "supported" => "已验证",
            "contradicted" => "需要修正",
            _ => "证据不足",
        };
        db.execute(
            "UPDATE artifacts SET status=?,evidence=? WHERE id=? AND task_id=?",
            params![state, evidence, artifact, a.task],
        )?;
    }
    if repair && verdict == "supported" {
        repair::verified(db, a, &result, &entry)?;
    }
    Ok(
        json!({"id":entry,"artifact":artifact,"stale":stale,"verdict":verdict,"receipts":tools,"evidence":evidence}),
    )
}
