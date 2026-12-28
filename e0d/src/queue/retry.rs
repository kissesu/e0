//! 自动接续只带回同一份工作的已确认进度。模型收到新回合之前先判定是否仍有未决工具。
use super::*;
use std::collections::HashSet;

pub(super) fn reset_time(samples: &[Value], at: i64) -> Option<i64> {
    // 周额度采样可能晚于实际触发限制的短窗。每个窗口只看最新值，同时受限时等待全部恢复。
    let mut seen = HashSet::new();
    let mut until = None;
    for limits in samples.iter().rev() {
        let mut specific = false;
        for key in ["primary", "secondary"] {
            let window = &limits[key];
            if !window.is_object()
                || (window["rateLimitType"] == "overage" && limits["overage"] != true)
            {
                continue;
            }
            let rejected = window["status"] == "rejected"
                || window["usedPercent"].as_f64().is_some_and(|v| v >= 100.0);
            specific |= rejected;
            let slot = window["rateLimitType"].as_str().unwrap_or(key);
            if !seen.insert(slot) || !rejected {
                continue;
            }
            if let Some(reset) = future(window, at) {
                until = Some(until.unwrap_or(0).max(reset));
            }
        }
        if !specific
            && (limits["ordinary"] == false
                || limits["spend_control"] == true
                || limits["overage"] == true)
            && until.is_none()
        {
            until = future(&limits["primary"], at);
        }
    }
    until
}

fn future(window: &Value, at: i64) -> Option<i64> {
    let n = window["resetsAt"].as_i64()?;
    let reset = if n < 1_000_000_000_000 {
        n.checked_mul(1000)?
    } else {
        n
    };
    (reset > at).then_some(reset)
}

pub(crate) fn resume_at(db: &Connection, attempt: &str, code: &str) -> Result<i64> {
    let at = now();
    if matches!(code, "quota" | "usageLimitExceeded" | "rateLimitExceeded") {
        let rows = query(
            db,
            "SELECT json_extract(data,'$.limits') AS limits FROM events
           WHERE attempt_id=? AND kind IN ('identity','limits') ORDER BY seq",
            [attempt],
        )?;
        let samples = rows
            .iter()
            .map(|r| parsed(field(r, "limits")))
            .collect::<Vec<_>>();
        if let Some(t) = reset_time(&samples, at) {
            return Ok(t);
        }
    }
    Ok(at + 60_000)
}

// 同一回合的不同子线程可能重复使用动作号。协作操作单独有提交事务，
// 没有收到原生工具的结束帧时也保留其真实登记号和产出的对象号。
pub(crate) fn steps(db: &Connection, task: &str, job: &str) -> Result<Option<Vec<Value>>> {
    let rows=query(db,"SELECT e.id,e.kind,e.attempt_id,e.action_id,
        json_extract(e.data,'$.session') AS session,json_extract(e.data,'$.turn') AS turn,
        json_extract(e.data,'$.stage') AS stage,json_extract(e.data,'$.item.type') AS tool,
        json_extract(e.data,'$.item.status') AS status,json_extract(e.data,'$.item.exitCode') AS exit_code,
        a.provider,json_extract(e.data,'$.item.success') AS success,
        json_extract(e.data,'$.item.returnCodeInterpretation') AS interpretation,
        json_extract(e.data,'$.item.interrupted') AS interrupted,
        json_extract(e.data,'$.item.background') AS background,
        json_extract(e.data,'$.item.backgroundTaskId') AS pending,
        json_extract(e.data,'$.operation') AS operation,json_extract(e.data,'$.reference') AS reference
        FROM events e JOIN attempts a ON a.id=e.attempt_id
        WHERE e.task_id=? AND a.job_id=? AND a.state IN ('accepted','sent','waiting')
        AND e.kind IN ('member.operation','receipt') ORDER BY e.seq",params![task,job])?;
    let mut pending = HashSet::new();
    let mut confirmed = vec![];
    for row in &rows {
        if row["kind"] == "member.operation" {
            confirmed.push(
                json!({"id":row["id"],"operation":row["operation"],"reference":row["reference"]}),
            );
            continue;
        }
        if !matches!(
            field(row, "tool"),
            "commandExecution"
                | "fileChange"
                | "mcpToolCall"
                | "dynamicToolCall"
                | "webSearch"
                | "tool_use"
                | "collabAgentToolCall"
        ) {
            continue;
        }
        let key = (
            field(row, "attempt_id"),
            field(row, "session"),
            field(row, "turn"),
            field(row, "action_id"),
        );
        // 结束帧可能只含最初发出的命令。保留未知退出码，不据此推断实际完成。
        let terminal = matches!(field(row, "status"), "failed" | "declined")
            || if row["tool"] == "commandExecution" {
                row["exit_code"].is_i64()
                    || (row["provider"] == "claude"
                        && row["status"] == "completed"
                        && row["success"] == 1
                        && row["interpretation"].is_null())
            } else {
                matches!(field(row, "status"), "completed" | "success")
                    || row["success"].is_i64()
                    || row["tool"] == "webSearch"
            };
        if row["stage"] != "completed"
            || !terminal
            || matches!(
                field(row, "status"),
                "inProgress" | "interrupted" | "cancelled"
            )
            || row["interrupted"] == 1
            || row["background"] == 1
            || !field(row, "pending").is_empty()
        {
            pending.insert(key);
        } else {
            if !key.3.is_empty() {
                pending.remove(&key);
            }
            confirmed.push(json!({"id":row["id"],"tool":row["tool"],"status":row["status"],"exit_code":row["exit_code"]}));
        }
    }
    Ok(pending.is_empty().then_some(confirmed))
}

// 只统计当前修订、当前尝试仍受登录阻塞的工作。保留旧尝试和失败回执。
const LOGIN_BLOCKED: &str = " FROM jobs j
    JOIN tasks t ON t.id=j.task_id AND t.rev=j.rev
    JOIN attempts a ON a.id=j.attempt_id AND a.state='waiting'
    WHERE t.state IN ('queued','waiting','running') AND j.state='queued'
    AND j.retry_at IS NOT NULL AND EXISTS(SELECT 1 FROM events e WHERE e.attempt_id=j.attempt_id
        AND e.kind='task.waiting' AND json_extract(e.data,'$.code') IN ('not_logged_in','account_changed'))";

pub(crate) fn login_waits(db: &Connection) -> Result<Vec<Value>> {
    query(
        db,
        &format!(
            "SELECT a.provider,count(DISTINCT t.id) AS total {LOGIN_BLOCKED} GROUP BY a.provider ORDER BY total DESC,a.provider"
        ),
        [],
    )
}

pub(crate) fn logged_in(db: &Connection, provider: &str) -> Result<()> {
    let rows = query(
        db,
        &format!("SELECT j.id,j.task_id,j.attempt_id {LOGIN_BLOCKED} AND a.provider=?"),
        [provider],
    )?;
    for row in rows {
        resume(db, &row, "客户端已登录，重新核对原会话身份")?;
    }
    Ok(())
}

// 只有目标或总对话本次新增、且确实传到了该群的超额授权能解除订阅等待。
// 恢复资格并不代表已取得额度，领取前后仍按原流程核对身份、当前授权和实际用量。
pub(crate) fn overage_granted(db: &Connection, goal: &str) -> Result<()> {
    let blocked=query(db,"SELECT j.id,j.task_id,j.attempt_id,t.group_id FROM jobs j
        JOIN tasks t ON t.id=j.task_id AND t.rev=j.rev
        WHERE t.goal_id=? AND t.state IN ('queued','waiting','running') AND j.state='queued'
        AND j.retry_at IS NOT NULL AND EXISTS(SELECT 1 FROM events e WHERE e.attempt_id=j.attempt_id
            AND e.kind='task.waiting' AND json_extract(e.data,'$.code') IN ('quota','usageLimitExceeded','rateLimitExceeded'))",[goal])?;
    for row in blocked {
        if ensemble::effective_grant(db, goal, field(&row, "group_id"))?["overage"] != true {
            continue;
        }
        resume(db, &row, "已获准付费超额，重新核对可用额度")?;
    }
    Ok(())
}

fn resume(db: &Connection, row: &Value, reason: &str) -> Result<()> {
    db.execute(
        "UPDATE jobs SET retry_at=NULL WHERE id=?",
        [field(row, "id")],
    )?;
    let task = field(row, "task_id");
    db.execute("UPDATE tasks SET state='queued',resume_at=NULL,progress='等待接手',updated_at=? WHERE id=? AND state='waiting'",params![now(),task])?;
    event(
        db,
        "job.recovered",
        task,
        "host",
        json!({"job_id":row["id"],"attempt_id":row["attempt_id"],"reason":reason}),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wait_for_rejected_windows_only() {
        let at = 1_800_000_000_000;
        let primary = json!({"primary":{"status":"rejected","rateLimitType":"five_hour","resetsAt":1800000111},
                          "secondary":{"status":"rejected","rateLimitType":"overage","resetsAt":1800000222},"overage":false});
        let weekly =
            json!({"primary":{"rateLimitType":"seven_day","usedPercent":12,"resetsAt":1800000999}});
        assert_eq!(
            reset_time(&[primary.clone(), weekly], at),
            Some(at + 111_000)
        );
        let mut extra = primary;
        extra["overage"] = json!(true);
        assert_eq!(reset_time(&[extra], at), Some(at + 222_000));
        let windows = json!({"primary":{"usedPercent":13,"resetsAt":1800000111},"secondary":{"usedPercent":100,"resetsAt":1800000333000i64}});
        assert_eq!(
            reset_time(std::slice::from_ref(&windows), at),
            Some(at + 333_000)
        );
        assert_eq!(reset_time(&[windows], at + 333_000), None);
        assert_eq!(
            reset_time(
                &[json!({"primary":{"usedPercent":10,"resetsAt":1800000111}})],
                at
            ),
            None
        );
    }
}
