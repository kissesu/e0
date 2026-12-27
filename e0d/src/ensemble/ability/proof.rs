use super::*;

pub(super) fn stable(root: &Path, item: &Value) -> Result<PathBuf> {
    super::super::verification::archive_file(
        root,
        Path::new(field(item, "path")),
        field(item, "artifact"),
        field(item, "hash"),
    )
}

pub(super) fn verification(db: &Connection, key: &str, task: &str) -> Result<Value> {
    let row=one(db,"SELECT e.data,e.member_id,e.attempt_id,e.seq,e.id,e.group_id,e.task_id,
        t.rev,t.goal_rev FROM events e JOIN tasks t ON e.task_id=t.id
        JOIN members m ON m.id=e.member_id AND m.group_id=t.group_id AND m.role='ve'
        JOIN attempts a ON a.id=e.attempt_id AND a.task_id=t.id AND a.member_id=e.member_id AND a.rev=t.rev
        WHERE e.id=? AND e.task_id=? AND e.kind='verification.submitted'
          AND e.project_id=t.project_id AND e.group_id=t.group_id
          AND json_extract(e.data,'$.stale')=0 AND json_extract(e.data,'$.rev')=t.rev
          AND json_extract(e.data,'$.goal_rev')=t.goal_rev
          AND NOT EXISTS(SELECT 1 FROM events newer WHERE newer.seq>e.seq AND newer.task_id=t.id
            AND newer.kind IN ('repair.submitted','result.correction','verification.submitted')
            AND coalesce(json_extract(newer.data,'$.artifact'),'')=coalesce(json_extract(e.data,'$.artifact'),'')
            AND (newer.kind<>'verification.submitted' OR json_extract(newer.data,'$.verdict')='contradicted'))",
        params![key,task]).context("独立复核不属于该任务或已失效")?;
    let data = parsed(field(&row, "data"));
    let request = one(
        db,
        "SELECT seq,data FROM events WHERE task_id=?1 AND kind='verification.requested'
        AND json_extract(data,'$.request')=?2 AND json_extract(data,'$.verifier')=?3
        AND member_id<>?3 AND seq<?4",
        params![
            task,
            field(&data, "request"),
            field(&row, "member_id"),
            row["seq"].as_i64()
        ],
    )
    .context("复核请求与实际验证者不匹配")?;
    let request_data = parsed(field(&request, "data"));
    let basis = &request_data["basis"];
    ensure!(
        basis["candidate"] == data["candidate"] && basis["archive"] == data["archive"],
        "请求和复核不是同一份成果"
    );
    let mut result = row;
    result["request_seq"] = request["seq"].clone();
    result["data"] = data;
    Ok(result)
}

// 仅解析原生客户端在命令外层添加的 shell 包装，不运行内容，也不归一化命令里的控制符。
pub(super) fn command(raw: &str) -> String {
    let raw = raw.trim();
    for shell in ["/bin/zsh", "/bin/bash", "/bin/sh", "zsh", "bash", "sh"] {
        for flag in ["-lc", "-c"] {
            if let Some(script) = raw.strip_prefix(&format!("{shell} {flag} ")) {
                if let Some(body) = script.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
                    return body.replace("'\\''", "'").replace("'\"'\"'", "'");
                }
                if let Some(body) = script.strip_prefix('"').and_then(|v| v.strip_suffix('"'))
                    && !body.contains(['$', '\u{60}', '\\', '"'])
                {
                    return body.to_owned();
                }
            }
        }
    }
    raw.to_owned()
}

// 只承认原生客户端返回的实际进程。MCP 中的 JS 源码有可能只是字符串、注释或未进入的分支。
fn exercised(item: &Value, runner: &str, entry: &Path) -> Result<bool> {
    if item["type"] != "commandExecution" || !entry.is_absolute() {
        return Ok(false);
    }
    let raw = command(field(item, "command"));
    let pattern = regex::Regex::new(
        r#"^(\S+)[ \t]+(?:--preserve-symlinks(?:-main)?[ \t]+)*('[^']+'|"[^"]+"|[^\s'"\\]+)(?:[ \t]|$)"#,
    )?;
    let Some(input) = pattern.captures(&raw) else {
        return Ok(false);
    };
    let executable = input[1].trim_matches(['\'', '"']);
    if ![
        "",
        "/usr/bin/",
        "/bin/",
        "/usr/local/bin/",
        "/opt/homebrew/bin/",
    ]
    .iter()
    .any(|dir| executable.strip_prefix(dir) == Some(runner))
        || raw.contains([
            ';', '|', '&', '\n', '\r', '<', '>', '$', '\u{60}', '\\', '(', ')',
        ])
    {
        return Ok(false);
    }
    let name = Path::new(input[2].trim_matches(['\'', '"']));
    if name.is_absolute() {
        return Ok(name == entry);
    }
    let cwd = Path::new(field(item, "cwd"));
    Ok(cwd.is_absolute() && cwd.join(name) == entry)
}

// 诊断工具可用非零退出报告检出的反例，不能据此认定正常样本成功。
// 仅在验证者明确提交了原例实测摘录时匹配，原始非零回执仍留在 rejected_receipts。
fn diagnostic(data: &Value) -> bool {
    let item = &data["item"];
    data["stage"] == "completed"
        && data["late"] != true
        && item["type"] == "commandExecution"
        && matches!(field(item, "status"), "completed" | "failed")
        && item["exitCode"]
            .as_i64()
            .is_some_and(|code| (1..=125).contains(&code))
        && item["interrupted"] != true
        && item["background"] != true
        && field(item, "backgroundTaskId").is_empty()
        && item["error"].is_null()
}

pub(super) fn output(item: &Value) -> String {
    if item["type"] == "commandExecution" {
        return field(item, "aggregatedOutput").to_owned();
    }
    item["result"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn cases(db: &Connection, proof: &Value, args: &Value, entry: &Path) -> Result<Value> {
    let data = &proof["data"];
    let failure = field(args, "failure_observed").trim();
    let regression = field(args, "regression_observed").trim();
    ensure!(
        !failure.is_empty() && !regression.is_empty() && failure != regression,
        "原失败条件与正常行为需要不同的实测结果"
    );
    let mut examples = json!({});
    for (case, expected) in [("failure", failure), ("regression", regression)] {
        let declaration = format!("{case}_observed");
        let sources = format!("{case}_receipts");
        if let Some(observed) = data[&declaration].as_str() {
            ensure!(observed.trim() == expected, "实测摘录与独立复核不符");
        }
        let accepted = data["receipts"].as_array().into_iter().flatten();
        let rejected = data["rejected_receipts"].as_array().into_iter().flatten();
        for record in accepted.chain(rejected) {
            let key = field(record, "id");
            if data[&sources]
                .as_array()
                .is_some_and(|items| !items.iter().any(|v| v == key))
            {
                continue;
            }
            let body: String = db.query_row(
                "SELECT data FROM events WHERE id=? AND kind='receipt' AND task_id=?
                AND attempt_id=? AND member_id=? AND seq>? AND seq<?",
                params![
                    key,
                    field(proof, "task_id"),
                    field(proof, "attempt_id"),
                    field(proof, "member_id"),
                    proof["request_seq"].as_i64(),
                    proof["seq"].as_i64()
                ],
                |r| r.get(0),
            )?;
            let raw = parsed(&body);
            let item = &raw["item"];
            let printed = output(item);
            let expected_failure =
                case == "failure" && data[&declaration].is_string() && diagnostic(&raw);
            if (receipt_success(&raw) || expected_failure)
                && (printed.trim() == expected
                    || printed.lines().any(|line| line.trim() == expected))
                && exercised(item, field(args, "runner"), entry)?
            {
                examples[case] = json!(key);
                break;
            }
        }
        ensure!(
            examples[case].is_string(),
            "原例和正常行为都需要实际运行同一候选的独立回执"
        );
    }
    Ok(examples)
}

pub(super) fn certify(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let row=one(db,"SELECT v.id artifact,v.task_id,v.hash,v.path,v.member_id,t.rev,t.goal_rev,t.flow_id
        FROM artifacts v JOIN tasks t ON t.id=v.task_id AND t.project_id=v.project_id
        JOIN members m ON m.id=v.member_id AND m.group_id=t.group_id AND m.role IN ('co','re','en')
        WHERE v.id=? AND t.group_id=? AND t.project_id=? AND v.status='已验证'
          AND NOT EXISTS(SELECT 1 FROM artifacts n WHERE n.supersedes=v.id)
          AND EXISTS(SELECT 1 FROM events e JOIN jobs j ON j.id=json_extract(e.data,'$.job_id')
            WHERE e.task_id=v.task_id AND e.kind='artifact.created' AND e.member_id=v.member_id
              AND j.task_id=v.task_id AND j.member_id=v.member_id AND j.rev=t.rev
              AND json_extract(e.data,'$.artifact_id')=v.id AND json_extract(e.data,'$.sha256')=v.hash)",
        params![field(args,"artifact"),a.group,a.project]).context("缺少本群在当前项目独立验证的稳定成果")?;
    let path = stable(root, &row)?;
    let task = field(&row, "task_id");
    board::check_transfer(db, task, &a.group, &a.group)?;
    let proof = verification(db, field(args, "verification"), task)?;
    let data = &proof["data"];
    ensure!(
        proof["member_id"] != row["member_id"]
            && data["verdict"] == "supported"
            && data["artifact"] == row["artifact"]
            && data["candidate"]["id"] == row["artifact"]
            && data["candidate"]["hash"] == row["hash"],
        "复核没有覆盖这份能力成果"
    );
    // 复核时只读挂载的唯一归档原件，不能用其他工作树、同名草稿或临时副本代替。
    ensure!(
        data["archive"] == json!(path),
        "缺少本次归档入口的直接复测，请针对稳定原件重新请求复核"
    );
    let evidence = cases(db, &proof, args, &path)?;
    Ok(
        json!({"task":task,"hash":row["hash"],"author":row["member_id"],"verifier":proof["member_id"],
        "receipts":evidence,"rev":row["rev"],"goal_rev":row["goal_rev"]}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_exit_is_never_an_ordinary_success_or_an_interrupted_turn() {
        let raw = json!({"stage":"completed","item":{"type":"commandExecution","status":"failed","exitCode":1}});
        assert!(diagnostic(&raw));
        assert!(!receipt_success(&raw));
        for (k, v) in [
            ("exitCode", json!(0)),
            ("exitCode", json!(137)),
            ("exitCode", Value::Null),
            ("interrupted", json!(true)),
            ("background", json!(true)),
            ("status", json!("inProgress")),
        ] {
            let mut changed = raw.clone();
            changed["item"][k] = v;
            assert!(!diagnostic(&changed), "{changed}");
        }
        let mut late = raw;
        late["late"] = json!(true);
        assert!(!diagnostic(&late));
    }

    #[test]
    fn verification_requires_the_real_entry_in_the_execution_position() -> Result<()> {
        let entry = Path::new("/项目 工作/audit.mjs");
        let check = |command: &str| {
            exercised(
                &json!({"type":"commandExecution","command":command}),
                "node",
                entry,
            )
        };
        assert!(check(
            "node --preserve-symlinks-main '/项目 工作/audit.mjs' input"
        )?);
        assert!(!check("node /其他项目/audit.mjs input")?);
        assert!(!check("node other.mjs audit.mjs")?);
        assert!(!check("node audit.mjs && echo 成功")?);
        assert!(!check("node audit.mjs input")?);
        assert!(!check("/草稿/node '/项目 工作/audit.mjs' input")?);
        assert!(!check("node '/项目 工作/audit.mjs' input; echo 成功")?);
        for (cwd, expected) in [("/项目 工作", true), ("/草稿", false), ("", false)] {
            assert_eq!(
                exercised(
                    &json!({"type":"commandExecution","cwd":cwd,"command":"node ./audit.mjs input"}),
                    "node",
                    entry
                )?,
                expected
            );
        }
        let mut item = json!({"type":"mcpToolCall","server":"node_repl","tool":"js",
            "arguments":{"code":"cp.spawnSync('node',['other.mjs','audit.mjs',f])"}});
        assert!(!exercised(&item, "node", entry)?);
        item["arguments"]["code"] = json!(
            "if (false) cp.spawnSync('node',['--preserve-symlinks-main','/项目 工作/audit.mjs',f])"
        );
        assert!(!exercised(&item, "node", entry)?);
        item["server"] = json!("foreign_node_repl");
        assert!(!exercised(&item, "node", entry)?);
        Ok(())
    }
}
