use super::*;
use crate::environment;
use std::{fs, os::unix::fs::MetadataExt};

// 目录会整体只读挂载。拒绝旁带的第二份文件、越界路径、链接和变更后的字节。
pub(super) fn stable(root: &Path, item: &Value) -> Result<PathBuf> {
    let file = Path::new(field(item, "path"));
    let folder = root.join("artifacts").join(field(item, "artifact"));
    environment::managed(root, file)?;
    ensure!(
        file.parent() == Some(folder.as_path())
            && fs::read_dir(&folder)?.count() == 1
            && file.symlink_metadata()?.nlink() == 1
            && environment::digest(file)? == item["hash"],
        "能力成果或所附材料已发生变化"
    );
    Ok(file.to_owned())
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
    ensure!(
        parsed(field(&request, "data"))["basis"]["candidate"] == data["candidate"],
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

fn exercised(item: &Value, runner: &str, entries: &[PathBuf]) -> Result<bool> {
    let matches = |candidate: &str| {
        let path = Path::new(candidate);
        if path.is_absolute() {
            return entries.iter().any(|v| v == path);
        }
        let cwd = field(item, "cwd");
        let path = path.strip_prefix(".").unwrap_or(path);
        if cwd.is_empty() {
            entries.iter().any(|v| v == path)
        } else {
            entries.contains(&Path::new(cwd).join(path))
        }
    };
    match field(item, "type") {
        "commandExecution" => {
            let raw = command(field(item, "command"));
            let pattern = regex::Regex::new(
                r#"^(\S+)\s+(?:--preserve-symlinks(?:-main)?\s+)*('[^']+'|"[^"]+"|\S+)(?:\s|$)"#,
            )?;
            let Some(input) = pattern.captures(&raw) else {
                return Ok(false);
            };
            let exe = input[1].trim_matches(['\'', '"']);
            if Path::new(exe).file_name().and_then(|s| s.to_str()) != Some(runner)
                || raw.contains([';', '|', '&', '\n', '<', '>', '$', '\u{60}'])
            {
                return Ok(false);
            }
            Ok(matches(input[2].trim_matches(['\'', '"'])))
        }
        "mcpToolCall" if field(item, "server") == "node_repl" && field(item, "tool") == "js" => {
            let args = &item["arguments"];
            let code = if args.is_string() {
                args.as_str().unwrap_or_default().to_owned()
            } else {
                field(args, "code").to_owned()
            };
            let pattern = format!(
                r#"(?s)\b(?:spawn|execFile)(?:Sync)?\s*\(\s*['"]{}['"]\s*,\s*\[\s*(?:['"]--preserve-symlinks(?:-main)?['"]\s*,\s*)*['"]([^'"]+)['"]\s*[,\]]"#,
                regex::escape(runner)
            );
            Ok(regex::Regex::new(&pattern)?
                .captures_iter(&code)
                .any(|v| matches(&v[1])))
        }
        _ => Ok(false),
    }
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

fn cases(db: &Connection, proof: &Value, args: &Value, entries: &[PathBuf]) -> Result<Value> {
    let data = &proof["data"];
    let failure = field(args, "failure_observed").trim();
    let regression = field(args, "regression_observed").trim();
    ensure!(
        failure != regression,
        "原失败条件与正常行为需要不同的实测结果"
    );
    let mut examples = json!({});
    for (case, expected) in [("failure", failure), ("regression", regression)] {
        let declaration = format!("{case}_observed");
        let sources = format!("{case}_receipts");
        if let Some(observed) = data[&declaration].as_str() {
            ensure!(observed.trim() == expected, "实测摘录与独立复核不符");
        }
        for record in data["receipts"].as_array().into_iter().flatten() {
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
            if receipt_success(&raw)
                && (printed.trim() == expected
                    || printed.lines().any(|line| line.trim() == expected))
                && exercised(item, field(args, "runner"), entries)?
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
    // 仅同名不够。原工作目录、独立复核草稿和归档文件都能由这次请求确定。
    let relative = Path::new(field(data, "path"));
    ensure!(
        !relative.is_absolute() && relative.file_name() == path.file_name(),
        "原始入口与成果不一致"
    );
    let entries = [
        relative.to_owned(),
        environment::work(root, &a.group).join(relative),
        root.join("trees").join(task).join(relative),
        environment::scratch(root, task, field(&proof, "member_id")).join(relative),
        path,
    ];
    let evidence = cases(db, &proof, args, &entries)?;
    Ok(
        json!({"task":task,"hash":row["hash"],"author":row["member_id"],"verifier":proof["member_id"],
        "receipts":evidence,"rev":row["rev"],"goal_rev":row["goal_rev"]}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verification_requires_the_real_entry_in_the_execution_position() -> Result<()> {
        let paths = [
            PathBuf::from("audit.mjs"),
            PathBuf::from("/项目 工作/audit.mjs"),
        ];
        let check = |command: &str| {
            exercised(
                &json!({"type":"commandExecution","command":command}),
                "node",
                &paths,
            )
        };
        assert!(check(
            "node --preserve-symlinks-main '/项目 工作/audit.mjs' input"
        )?);
        assert!(!check("node /其他项目/audit.mjs input")?);
        assert!(!check("node other.mjs audit.mjs")?);
        assert!(!check("node audit.mjs && echo 成功")?);
        let mut item = json!({"type":"mcpToolCall","server":"node_repl","tool":"js",
            "arguments":{"code":"cp.spawnSync('node',['other.mjs','audit.mjs',f])"}});
        assert!(!exercised(&item, "node", &paths)?);
        item["arguments"]["code"] =
            json!("cp.spawnSync('node',['--preserve-symlinks-main','audit.mjs',f])");
        assert!(exercised(&item, "node", &paths)?);
        item["server"] = json!("foreign_node_repl");
        assert!(!exercised(&item, "node", &paths)?);
        Ok(())
    }
}
