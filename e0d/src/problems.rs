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
    ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE id=? AND task_id=? AND member_id=? AND kind IN ('receipt','failed','usage','turn.unknown','turn.returned','message.delivered'))",
        params![receipt,task,member],|r|r.get::<_,bool>(0))?,"只能引用本人本任务的实际回执");
    let metric = input["metric"].as_i64().unwrap_or_default();
    ensure!((1..=1_000_000_000).contains(&metric), "指标超出范围");
    collect(
        db,
        required(input, "code")?,
        receipt,
        metric,
        required(input, "reproduce")?,
    )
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
    let cluster = format!("{code}/{step}");
    let signal = id("SIG");
    let at = now();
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
    let issue = one(
        db,
        "SELECT id,frequency,priority,state FROM problems WHERE cluster=?",
        [&cluster],
    )?;
    let frequency = issue["frequency"].as_i64().unwrap_or_default();
    // 慢和用量只进观测统计。它们没有可复现的失败，不派修复群。
    let fixable = !matches!(code, "slow_response" | "usage_spike");
    // 修复没能通过验证时，同类信号累计到上次立项时的两倍才重新立项。
    let retry = field(&issue, "state") != "unresolved"
        || frequency
            >= 2 * db.query_row(
                "SELECT coalesce(max(signal_count),0) FROM improvement_runs WHERE issue=?",
                [field(&issue, "id")],
                |r| r.get::<_, i64>(0),
            )?;
    let open = fixable
        && retry
        && (severity >= 3 || frequency >= 2)
        && matches!(
            field(&issue, "state"),
            "collecting" | "unresolved" | "reverted" | "superseded"
        );
    if open {
        ensure_self_goal(db)?;
        db.execute(
            "UPDATE problems SET state='open',goal_id='e0-self' WHERE cluster=?",
            [&cluster],
        )?;
    }
    event(
        db,
        if open {
            "problem.opened"
        } else {
            "problem.clustered"
        },
        "",
        "problems-co",
        json!({"group_id":COLLECTOR,"signal":signal,"issue":issue["id"],"frequency":issue["frequency"],"priority":issue["priority"]}),
    )?;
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
    if code == "receipt_failed" {
        let n:i64=db.query_row("SELECT count(*) FROM problem_signals s JOIN events e ON s.receipt=e.id
            WHERE s.code=? AND s.reproduce=? AND e.task_id=(SELECT task_id FROM events WHERE id=?) AND e.task_id<>''",
            params![code,step,key],|r|r.get(0))?;
        if n >= 2 {
            collect(db, "repeated_failure", key, n, step)?;
        }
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
        "human_correction" => "收到人类纠正",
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
