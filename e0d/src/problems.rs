//! 问题收集群只消费固定字段。回执号用于去重，服务群没有反查原件的工具。
use crate::db::*;
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub const COLLECTOR: &str = "problems";
const CODES: &[&str] = &[
    "receipt_failed",
    "timeout",
    "repeated_failure",
    "human_correction",
    "usage_spike",
    "wrong_goal",
    "missing_followup",
    "decision_conflict",
    "slow_response",
    "regression",
];
const STEPS: &[&str] = &[
    "command", "file", "tool", "turn", "reply", "usage", "follow", "upgrade", "delivery",
];

pub(crate) fn schema() -> Value {
    json!({"code":{"type":"string","enum":CODES},"receipt":{"type":"string","minLength":1},
        "metric":{"type":"integer","minimum":1},"reproduce":{"type":"string","enum":STEPS}})
}

// 仅给监控一项固定分类，不把字段名、输入值或底层校验错误转交给问题收集群。
pub(crate) fn rejection(input: &Value) -> &'static str {
    let Some(fields) = input.as_object() else {
        return "invalid_format";
    };
    if fields
        .keys()
        .any(|key| !matches!(key.as_str(), "code" | "receipt" | "metric" | "reproduce"))
    {
        return "raw_material";
    }
    if !CODES.contains(&field(input, "code"))
        || !STEPS.contains(&field(input, "reproduce"))
        || !(1..=1_000_000_000).contains(&input["metric"].as_i64().unwrap_or_default())
        || field(input, "receipt").is_empty()
    {
        return "invalid_format";
    }
    "unverified"
}

pub(crate) fn report(db: &Connection, task: &str, member: &str, input: &Value) -> Result<Value> {
    let receipt = required(input, "receipt")?;
    let metric = input["metric"].as_i64().unwrap_or_default();
    ensure!((1..=1_000_000_000).contains(&metric), "指标超出范围");
    // e0_check 返回的是宿主的检查编号。核对本成员实际收到的回执，再复用原信号，不因转报而重复累计。
    if let Some(signal)=query(db,"SELECT s.id FROM events e JOIN problem_signals s
        ON s.receipt=json_extract(e.data,'$.item.receipt') AND s.code='receipt_failed'
        WHERE e.kind='receipt' AND e.task_id=?1 AND e.member_id=?2 AND json_extract(e.data,'$.host_tool')='e0_check'
        AND (s.receipt=?3 OR e.id=?3) LIMIT 1",params![task,member,receipt])?.pop(){
        ensure!(input["code"]=="receipt_failed" && input["reproduce"]=="command","请按具名检查的实际失败类型上报");
        return Ok(signal);
    }
    ensure!(
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE id=? AND task_id=? AND member_id=?
        AND kind IN ('receipt','failed','usage','turn.unknown','turn.returned','message.delivered')
        AND coalesce(json_extract(data,'$.host_tool'),'')<>'e0_check')",
            params![receipt, task, member],
            |r| r.get::<_, bool>(0)
        )?,
        "只能引用本人本任务的实际回执"
    );
    collect(
        db,
        required(input, "code")?,
        receipt,
        metric,
        required(input, "reproduce")?,
    )
}

// 只在宿主内归一化。群和立项记录都拿不到命令输出、参数、任务号或人类原话。
fn detail(data: &Value) -> &str {
    let item = &data["item"];
    let fields = [
        &data["reason"],
        &data["error"]["message"],
        &data["error"],
        &item["error"]["message"],
        &item["error"],
        &item["contentItems"][0]["text"],
        &item["result"]["content"][0]["text"],
        &item["aggregatedOutput"],
        &item["output"],
        &data["message"],
    ];
    fields
        .into_iter()
        .filter_map(Value::as_str)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn ignored(data: &Value, message: &str) -> bool {
    let item = &data["item"];
    let interrupted = |s: &str| {
        matches!(
            s,
            "stopped"
                | "interrupted"
                | "cancelled"
                | "canceled"
                | "restarting"
                | "upgrading"
                | "environment_blocked"
                | "invalid_arguments"
                | "invalid_params"
        )
    };
    if data["late"] == true
        || data["interrupted"] == true
        || item["interrupted"] == true
        || interrupted(field(data, "code"))
        || interrupted(field(item, "status"))
        || interrupted(field(&item["error"], "code"))
    {
        return true;
    }
    let text = message.to_lowercase();
    if [
        "手动停止",
        "回合已中断",
        "回合被中断",
        "环境阻塞",
        "上次回合发出后失联",
        "turn interrupted",
        "turn was interrupted",
    ]
    .iter()
    .any(|s| text.contains(s))
        || (text.contains("换版") || text.contains("重启"))
            && (text.contains("中断") || text.contains("停止"))
    {
        return true;
    }
    // 参数错误只按工具校验的固定诊断过滤，不能把正常命令的失败输出当成参数错误。
    if item["type"] == "commandExecution" || item["type"] == "fileChange" {
        return false;
    }
    item["arguments"]["query"]
        .as_str()
        .is_some_and(|q| q.trim().is_empty())
        || [
            "空查询",
            "查询不能为空",
            "不能为空或含有空字符",
            "缺少参数 ",
            "不接受参数 ",
            "不在可选范围内",
            "应为对象",
            "应为列表",
            "应为文字",
            "应为正整数",
            "应为布尔值",
            "参数错误",
            "invalid arguments",
            "invalid params",
            "query must not be empty",
            "query cannot be empty",
            "empty query",
        ]
        .iter()
        .any(|s| text.contains(s))
}

// 短命令只识别一个已实际失败的具名 Rust 测试。重新构造固定参数，从不重放原始 shell。
fn named_failure(data: &Value) -> Option<Value> {
    if data["result"]["matched"] == true
        && data["passed"] == false
        && matches!(field(&data["spec"], "kind"), "rust" | "desktop")
    {
        return Some(data["spec"].clone());
    }
    if data["host_tool"] != "e0_command" || data["item"]["exitCode"] != 101 {
        return None;
    }
    let command = field(&data["item"], "command").trim();
    let command = command.strip_prefix("cd e0d && ").unwrap_or(command);
    let command = command.strip_suffix(" -- --exact").unwrap_or(command);
    let args = command.split_ascii_whitespace().collect::<Vec<_>>();
    let (target, case) = match args.as_slice() {
        ["cargo", "test", "--test", target, case] if *target != "lib" => (*target, *case),
        ["cargo", "test", "--lib", case] => ("lib", *case),
        _ => return None,
    };
    let spec = json!({"kind":"rust","target":target,"case":case});
    if !case
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ':' | '_'))
        || !crate::checklist::check::valid_name(target)
    {
        return None;
    }
    let failed = format!("test {case} ... FAILED");
    detail(data).lines().any(|s| s == failed).then_some(spec)
}

// 具名测试只比较报错，去掉测试框架的计时、编译进度和本轮私有目录。
fn test_error(out: &str) -> String {
    let mut error = out
        .lines()
        .skip_while(|s| {
            !s.contains("panicked at") && !s.contains("error:") && !s.contains("failureType:")
        })
        .take_while(|s| {
            !s.starts_with("note:")
                && !s.starts_with("stack:")
                && !s.starts_with("failures:")
                && !s.starts_with("test result:")
        })
        .take(12)
        .collect::<Vec<_>>()
        .join(" ");
    if error.is_empty() {
        error = out
            .lines()
            .take_while(|s| !s.starts_with("test result:"))
            .collect::<Vec<_>>()
            .join(" ");
    }
    error
}

fn fingerprint(code: &str, step: &str, data: &Value) -> String {
    static NUMBERS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)[a-z]+-[0-9a-f]{16}|[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}|0x[0-9a-f]+|\d+",
        )
        .unwrap()
    });
    let error = detail(data);
    let kind = field(data, "code");
    let message = if let Some(spec) = named_failure(data) {
        let output = if data["host_tool"] == "e0_command" {
            error
        } else {
            field(&data["result"], "stdout")
        };
        format!("{} {}", spec["kind"], test_error(output))
    } else if error.is_empty() {
        format!(
            "{step} {} {}",
            field(&data["item"], "type"),
            data["item"]["exitCode"]
        )
    } else {
        error.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    format!(
        "{code}/{}",
        sha(format!(
            "{step}/{kind}/{}",
            NUMBERS.replace_all(&message, "#")
        ))
    )
}

fn collecting(issue: &Value) -> bool {
    matches!(
        field(issue, "state"),
        "collecting" | "unresolved" | "reverted" | "superseded"
    )
}

fn promote(db: &Connection, issue: &Value, signal: &str, reproduced: bool) -> Result<bool> {
    if !collecting(issue) || matches!(field(issue, "code"), "slow_response" | "usage_spike") {
        return Ok(false);
    }
    // 上次修复没有解决的，只用此后收到的新证据。一个委托派出的多个小组仍算一件事。
    let enough = reproduced
        || db.query_row(
            "SELECT count(DISTINCT coalesce(nullif(t.flow_id,''),t.id))>=2
        FROM problem_signals s JOIN events e ON e.id=s.receipt JOIN tasks t ON t.id=e.task_id
        WHERE s.cluster=? AND s.created_at>=? AND t.origin<>'improvement' AND t.state<>'stopped'
        AND s.rowid>coalesce((SELECT max(p.rowid) FROM events a
            JOIN problem_signals p ON p.id=json_extract(a.data,'$.signal')
            WHERE a.kind='improvement.assigned' AND json_extract(a.data,'$.issue')=?),0)",
            params![
                field(issue, "cluster"),
                now() - 86_400_000,
                field(issue, "id")
            ],
            |r| r.get::<_, bool>(0),
        )?;
    if !enough {
        return Ok(false);
    }
    ensure_self_goal(db)?;
    db.execute(
        "UPDATE problems SET state='open',goal_id='e0-self',updated_at=? WHERE id=?",
        params![now(), field(issue, "id")],
    )?;
    event(
        db,
        "problem.opened",
        "",
        "problems-co",
        json!({"group_id":COLLECTOR,"signal":signal,"issue":issue["id"],
        "frequency":issue["frequency"],"priority":issue["priority"],"reproduced":reproduced}),
    )?;
    Ok(true)
}

pub(crate) fn collect(
    db: &Connection,
    code: &str,
    receipt: &str,
    metric: i64,
    step: &str,
) -> Result<Value> {
    ensure!(
        CODES.contains(&code) && STEPS.contains(&step),
        "问题类别或最小复现未登记"
    );
    let row=one(db,"SELECT e.at,e.data,t.state,t.origin,
        EXISTS(SELECT 1 FROM work_lists l JOIN work_blocks b ON b.list_id=l.task_id WHERE l.flow_id=t.flow_id) blocked
        FROM events e LEFT JOIN tasks t ON e.task_id=t.id WHERE e.id=?",[receipt])?;
    let data = parsed(field(&row, "data"));
    if row["state"] == "stopped"
        || row["origin"] == "improvement"
        || row["blocked"] == 1
        || ignored(&data, detail(&data))
    {
        return Ok(json!({"ignored":true}));
    }
    let cluster = fingerprint(code, step, &data);
    let signal = id("SIG");
    let at = row["at"].as_i64();
    if db.execute(
        "INSERT OR IGNORE INTO problem_signals VALUES(?,?,?,?,?,?,?)",
        params![signal, code, receipt, metric, step, cluster, at],
    )? == 0
    {
        return one(
            db,
            "SELECT id FROM problem_signals WHERE receipt=? AND code=?",
            params![receipt, code],
        );
    }
    event(
        db,
        "problem.report",
        "",
        "host",
        json!({"group_id":COLLECTOR,"id":signal,"code":code,"receipt":receipt,"metric":metric,"reproduce":step}),
    )?;
    if db.table_exists(None, "groups")? {
        for row in query(
            db,
            "SELECT id FROM groups WHERE kind='service' AND status='active' AND json_extract(scope,'$.signal')=?",
            [code],
        )? {
            event(
                db,
                "problem.received",
                "",
                &format!("{}-re", field(&row, "id")),
                json!({"group_id":row["id"],"signal":signal,"code":code,"receipt":receipt,"metric":metric,"reproduce":step}),
            )?;
        }
    }
    let severity = match code {
        "wrong_goal" | "human_correction" | "decision_conflict" | "regression" => 4,
        "repeated_failure" | "missing_followup" | "timeout" => 3,
        _ => 1,
    };
    db.execute("INSERT INTO problems VALUES(?,?,?,?,?,?,1,?,'collecting','',?,?)
        ON CONFLICT(cluster) DO UPDATE SET frequency=frequency+1,priority=priority+excluded.priority,
        updated_at=excluded.updated_at,last_signal=excluded.last_signal",
        params![id("ISS"),cluster,code,step,signal,signal,severity,at,at])?;
    let issue = one(db, "SELECT * FROM problems WHERE cluster=?", [&cluster])?;
    if !promote(db, &issue, &signal, false)? {
        if code == "receipt_failed"
            && step == "command"
            && collecting(&issue)
            && let Some(spec) = named_failure(&data)
        {
            db.execute("INSERT INTO problem_replays(signal,source_rev,spec)
                SELECT ?1,json_extract(e.data,'$.source_rev'),?2 FROM events e JOIN work_lists l ON l.task_id=e.task_id
                JOIN tasks t ON t.flow_id=l.flow_id WHERE t.id=(SELECT task_id FROM events WHERE id=?3)
                AND l.project='e0-self' AND e.kind='work.started' ORDER BY e.seq DESC LIMIT 1",params![signal,spec.to_string(),receipt])?;
        }
        event(
            db,
            "problem.clustered",
            "",
            "problems-co",
            json!({"group_id":COLLECTOR,"signal":signal,
            "issue":issue["id"],"frequency":issue["frequency"],"priority":issue["priority"]}),
        )?;
    }
    Ok(json!({"id":signal}))
}

// 只有宿主能从原始回执提取受限信号，原文不跨越服务群边界。
pub(crate) fn observe(db: &Connection, kind: &str, key: &str, data: &Value) -> Result<()> {
    let item = &data["item"];
    let (code, step, metric) = match kind {
        "failed" | "turn.unknown" | "group.io_failed" | "turn.failed" => {
            let message = field(data, "reason").to_lowercase();
            let timeout = field(data, "code").contains("timeout")
                || message.contains("超时")
                || message.contains("timed out");
            (
                if timeout { "timeout" } else { "receipt_failed" },
                "turn",
                1,
            )
        }
        "work.checked"
            if data["passed"] == false
                && data["result"]["matched"] == true
                && matches!(field(&data["spec"], "kind"), "rust" | "desktop") =>
        {
            ("receipt_failed", "command", 1)
        }
        // e0_check 的具名结果已有宿主原件。成员再次读取同一次检查不算新失败。
        "receipt" if data["host_tool"] == "e0_check" => return Ok(()),
        "receipt"
            if data["stage"] == "completed"
                && (item["success"] == false
                    || item["isError"] == true
                    || item["status"] == "failed"
                    || item["exitCode"].as_i64().is_some_and(|n| n != 0)
                    || !item["error"].is_null()) =>
        {
            let step = match field(item, "type") {
                "commandExecution" => "command",
                "fileChange" => "file",
                _ => "tool",
            };
            (
                if item["timedOut"] == true || item["exitCode"] == 124 {
                    "timeout"
                } else {
                    "receipt_failed"
                },
                step,
                1,
            )
        }
        // 总对话的首条答复可能归属已建立的目标。明确纠正该答复时，不能跨会话改派工作。
        "message.received"
            if data["intent"] == "team_error"
                && !field(data, "reply_to").is_empty()
                && field(data, "task_ref").is_empty() =>
        {
            ("human_correction", "reply", 1)
        }
        "human.linked" if data["category"] == "team_error" => ("human_correction", "reply", 1),
        "usage" => {
            let tokens = data["usage"]["delta"]["totalTokens"]
                .as_i64()
                .unwrap_or_default();
            if tokens < 100_000 {
                return Ok(());
            }
            ("usage_spike", "usage", tokens)
        }
        _ => return Ok(()),
    };
    collect(db, code, key, metric, step)?;
    Ok(())
}

pub(crate) fn replayed(db: &Connection, row: &Value, result: &Value) -> Result<()> {
    let signal = field(row, "signal");
    let spec = parsed(field(row, "spec"));
    let reproduced = result["passed"] == false
        && result["matched"] == true
        && fingerprint(
            "receipt_failed",
            "command",
            &json!({"spec":spec,"result":result,"passed":false}),
        ) == row["cluster"];
    let proof = event(
        db,
        "problem.replayed",
        field(row, "task_id"),
        "host",
        json!({"signal":signal,"reproduced":reproduced,
        "commit":result["commit"],"exit_code":result["exit_code"],"digest":result["digest"]}),
    )?;
    db.execute(
        "UPDATE problem_replays SET receipt=? WHERE signal=?",
        params![proof, signal],
    )?;
    if reproduced {
        let issue = one(
            db,
            "SELECT * FROM problems WHERE cluster=?",
            [field(row, "cluster")],
        )?;
        promote(db, &issue, signal, true)?;
    }
    Ok(())
}

// 服务群只有经核对的信号分类和复现步骤，不从原始回执、客户文本或文件名推测问题。
pub(crate) fn issue_title(problem: &Value) -> String {
    let step = match field(problem, "reproduce") {
        "command" => "命令",
        "file" => "文件操作",
        "tool" => "工具调用",
        "turn" => "对话",
        "reply" => "答复",
        "usage" => "用量统计",
        "follow" => "跟进",
        "upgrade" => "换版",
        "delivery" => "交付",
        _ => "工作",
    };
    let problem = match field(problem, "code") {
        "receipt_failed" => "执行失败",
        "timeout" | "slow_response" => "超时",
        "repeated_failure" => "重复失败",
        "human_correction" => "收到纠正",
        "usage_spike" => "用量异常",
        "wrong_goal" => "目标归属错误",
        "missing_followup" => "遗漏后续工作",
        "decision_conflict" => "与已确认决定冲突",
        "regression" => "功能回归",
        _ => "待核对",
    };
    format!("{step}{problem}")
}

pub(crate) fn ensure_self_goal(db: &Connection) -> Result<()> {
    let at = now();
    let description = "复现并修复有证据的问题，独立验证后核对复发";
    let grant = json!({"roots":[]}).to_string();
    if db.execute("INSERT OR IGNORE INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at) VALUES('e0-self','改进 e0',?,?,'',?,?)",
        params![description,grant,at,at])?==1 {
        for (kind,text) in [("goal",description),("grant",grant.as_str())] {
            db.execute("INSERT INTO revisions(goal_id,kind,rev,text,created_at,message_id,member_id) VALUES('e0-self',?,1,?,?,'','host')",params![kind,text,at])?;
        }
        event(db,"goal.created","","host",json!({"goal_id":"e0-self","goal_rev":1,"name":"改进 e0"}))?;
    } else {
        // 只更新固定的产品显示名和可追溯至原问题的自动群名，保留事件链、修订和人类原话。
        db.execute("UPDATE goals SET name='改进 e0' WHERE id='e0-self' AND name<>'改进 e0'", [])?;
        let generated = query(db, "SELECT g.id,p.code,p.reproduce,g.id=i.check_group AS rerun
            FROM groups g JOIN improvement_runs i ON g.id IN (i.fix_group,i.check_group)
            JOIN problems p ON p.id=i.issue
            WHERE g.goal_id='e0-self' AND g.name IN ('修复 · ' || i.issue,'独立验证 · ' || i.issue)", [])?;
        for row in generated {
            let prefix = if row["rerun"] == 1 { "复跑" } else { "修复" };
            let name = format!("{prefix}：{}", issue_title(&row));
            db.execute("UPDATE groups SET name=? WHERE id=?", params![name,field(&row,"id")])?;
        }
        for row in query(db, "SELECT t.id,p.code,p.reproduce FROM tasks t
            JOIN improvement_runs i ON t.id=i.check_task JOIN problems p ON p.id=i.issue
            WHERE t.goal_id='e0-self' AND t.origin='improvement' AND t.title='独立复跑 ' || i.issue", [])? {
            let title = format!("独立复跑：{}", issue_title(&row));
            db.execute("UPDATE tasks SET title=? WHERE id=?", params![title,field(&row,"id")])?;
        }
    }
    db.execute("UPDATE groups SET mission='按固定信号去重、聚类和排序，证据足够时在「改进 e0」立项'
        WHERE id='problems' AND kind='service' AND mission LIKE '按固定信号去重、聚类和排序，证据足够时向 %立项'", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ensemble, ingress, queue};

    #[test]
    fn replay_requires_one_named_case_with_actual_failure_output() {
        let failure = |cmd: &str| {
            json!({"host_tool":"e0_command","item":{"type":"commandExecution",
            "command":cmd,"exitCode":101,"aggregatedOutput":"running 1 test\ntest flow::fixed ... FAILED\n"}})
        };
        let integration = failure("cd e0d && cargo test --test regression flow::fixed -- --exact");
        assert_eq!(
            named_failure(&integration),
            Some(json!({"kind":"rust","target":"regression","case":"flow::fixed"}))
        );
        assert_eq!(
            named_failure(&failure("cargo test --lib flow::fixed")).unwrap()["target"],
            "lib"
        );
        for cmd in [
            "cargo test --test regression another",
            "cargo test --test ../other flow::fixed",
            "cargo test --lib flow::fixed && echo extra",
            "cargo test --lib flow::fixed other",
            "cargo test --lib",
        ] {
            assert_eq!(named_failure(&failure(cmd)), None, "{cmd}");
        }
        let mut build = integration;
        build["item"]["aggregatedOutput"] = json!("error: 编译失败");
        assert_eq!(named_failure(&build), None);
        let msg = json!({"reason":"未能读取 T-0123456789abcdef的内容"});
        let same = json!({"reason":"未能读取 T-abcdef1234567890的内容"});
        assert_eq!(
            fingerprint("receipt_failed", "command", &msg),
            fingerprint("receipt_failed", "command", &same)
        );
        assert_ne!(
            fingerprint("receipt_failed", "command", &msg),
            fingerprint("receipt_failed", "tool", &msg)
        );
    }

    #[test]
    fn stops_interruptions_and_invalid_arguments_never_become_issues() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(dir.path())?;
        store.write(|db|{
            ensemble::init(db,&store.root)?;
            for _ in 0..10 {
                let task=new_task(db,"","human","","测试噪声")?;
                for (kind,data) in [
                    ("receipt",json!({"stage":"completed","item":{"type":"dynamicToolCall","tool":"e0_board_search","arguments":{"query":""},"success":false,"contentItems":[{"text":"query不能为空或含有空字符"}]}})),
                    ("receipt",json!({"stage":"completed","item":{"type":"mcpToolCall","error":{"message":"空查询"}}})),
                    ("receipt",json!({"stage":"completed","item":{"type":"commandExecution","exitCode":130,"interrupted":true}})),
                    ("failed",json!({"code":"interrupted","reason":"回合已中断"})),
                    ("turn.unknown",json!({"reason":"上次回合发出后失联，结果未知。保留原回执，待核对实际效果。"})),
                    ("turn.failed",json!({"reason":"环境阻塞。临时目录无法写入"})),
                    ("failed",json!({"reason":"换版中断"})),
                    ("failed",json!({"reason":"手动停止"})),
                ] {
                    event(db,kind,&task,"co-1",data)?;
                }
                db.execute("UPDATE tasks SET state='stopped' WHERE id=?",[&task])?;
                let receipt=event(db,"failed",&task,"co-1",json!({"code":"timeout","reason":"停止后的迟到回执"}))?;
                collect(db,"timeout",&receipt,1,"turn")?;
            }
            assert_eq!(one(db,"SELECT count(*) n FROM problem_signals",[])?["n"],0);
            assert_eq!(one(db,"SELECT count(*) n FROM problems",[])?["n"],0);
            Ok(())
        })
    }

    #[test]
    fn only_two_distinct_flows_with_the_same_error_in_a_day_open_an_issue() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(dir.path())?;
        store.write(|db|{
            ensemble::init(db,&store.root)?;
            let a=new_task(db,"","human","","甲")?;
            let child=new_task(db,"","group","","甲的委派")?;
            db.execute("UPDATE tasks SET flow_id=(SELECT flow_id FROM tasks WHERE id=?) WHERE id=?",params![a,child])?;
            let b=new_task(db,"","human","","乙")?;
            let old=new_task(db,"","human","","昨天")?;
            let fail=|task:&str,reason:&str|event(db,"failed",task,"co-1",json!({"reason":reason,"code":"timeout"}));
            let opened=||one(db,"SELECT count(*) n FROM events WHERE kind='problem.opened'",[]);
            fail(&old,"材料 10 等待超时")?;
            db.execute("UPDATE problem_signals SET created_at=?",[now()-86_400_001])?;
            for n in 1..=10 {fail(&a,&format!("材料 {n} 等待超时"))?;}
            fail(&child,"材料 202 等待超时")?;
            fail(&b,"同步 77 等待超时")?;
            assert_eq!(opened()?["n"],0);
            fail(&b,"材料 333 等待超时")?;
            fail(&b,"材料 334 等待超时")?;
            assert_eq!(opened()?["n"],1);
            let issues=query(db,"SELECT state,code,frequency,cluster FROM problems ORDER BY frequency DESC",[])?;
            assert_eq!(issues.len(),2);
            assert_eq!(issues[0]["state"],"open");
            assert_eq!(issues[1]["state"],"collecting");
            assert!(!json!(issues).to_string().contains("材料"));
            assert_eq!(one(db,"SELECT count(*) n FROM events WHERE kind LIKE 'problem.%' AND data LIKE '%材料%'",[])?["n"],0);
            Ok(())
        })
    }

    #[test]
    fn improvement_jobs_wait_for_the_foreground_answer_even_when_already_queued() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(dir.path())?;
        store.write(|db| {
            ensemble::init(db, &store.root)?;
            ensure_self_goal(db)?;
            let task = new_task(db, "e0-self", "improvement", "", "后台修复")?;
            let job = enqueue(db, &task, "co-1", "delegate", "处理背景问题")?;
            ensemble::capture(db, &store.root, &task)?;
            let ready = || {
                Ok::<_, anyhow::Error>(queue::runnable(db, now())?.iter().any(|r| r["id"] == job))
            };
            assert!(ready()?);
            let request = ingress::send(db, &json!({"text":"前台问题"}))?;
            assert!(!ready()?);
            assert!(queue::claim(db, &job, false).is_err());
            message(
                db,
                field(&request, "task_id"),
                "co-1",
                "answer",
                "正式回复",
                json!({}),
            )?;
            assert!(ready()?);
            queue::claim(db, &job, false)?;
            Ok(())
        })
    }
}
