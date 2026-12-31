//! 人类的工作区按需读取协作过程。摘要只选用已经落库的公开字段，不访问会话或草稿。
use super::*;
use std::collections::HashSet;

fn message_text(text: &str) -> String {
    // 群间委派外层包含交接信息，正文可能再次序列化。取出可读字段后才截取第一行。
    let mut content = text.trim().to_owned();
    while content.starts_with(['{', '[']) {
        let Ok(body) = serde_json::from_str::<Value>(&content) else {
            break;
        };
        let Some(next) = [
            "text",
            "summary",
            "conclusion",
            "result",
            "title",
            "message",
        ]
        .iter()
        .find_map(|k| body[*k].as_str().filter(|s| !s.trim().is_empty()))
        .or_else(|| body[0].as_str()) else {
            return "结构化交接".into();
        };
        content = next.trim().to_owned();
    }
    redact(&content)
}

fn phrase(text: &str) -> String {
    let content = message_text(text);
    let plain = content
        .lines()
        .next()
        .unwrap_or_default()
        .trim_start_matches(['#', '>', ' ', '-', '*'])
        .replace("**", "")
        .replace('`', "");
    let mut summary: String = plain.chars().take(140).collect();
    if plain.chars().count() > 140 {
        summary.push('…');
    }
    summary
}

fn member(id: &str) -> &str {
    let mut pieces = id.rsplitn(3, '-');
    match (pieces.next(), pieces.next(), pieces.next()) {
        (Some(n), Some(role), Some(_)) if matches!(role, "co" | "re" | "en" | "ve" | "ch") => {
            &id[id.len() - n.len() - role.len() - 1..]
        }
        _ => id,
    }
}

fn failed(item: &Value) -> bool {
    item["status"] == "failed"
        || item["isError"] == true
        || item["exitCode"].as_i64().is_some_and(|c| c != 0)
}

// Claude 的 Completed 表示回执已经返回，后台命令可能仍在运行。
fn running(item: &Value, stage: &str) -> bool {
    !failed(item) && (stage != "completed" || item["status"] == "inProgress")
}

fn action(item: &Value, stage: &str) -> String {
    let verb = if failed(item) {
        "未能完成"
    } else if running(item, stage) {
        "正在"
    } else {
        "刚完成"
    };
    let operation = match field(item, "type") {
        "commandExecution" => {
            let command = field(item, "command");
            let title = command
                .split_once(" -lc ")
                .filter(|(shell, _)| shell.ends_with("sh"))
                .map_or(command, |(_, s)| s.trim_matches(['\'', '"']));
            if title.is_empty() {
                "运行命令".to_owned()
            } else {
                format!("运行 {}", phrase(title))
            }
        }
        "fileChange" => {
            let path = field(&item["changes"][0], "path");
            let parts = path.rsplit('/').take(3).collect::<Vec<_>>();
            if path.is_empty() {
                "修改文件".into()
            } else {
                format!(
                    "修改 {}",
                    phrase(&parts.into_iter().rev().collect::<Vec<_>>().join("/"))
                )
            }
        }
        "webSearch" => "检索资料".into(),
        "mcpToolCall" | "dynamicToolCall" => match field(item, "tool") {
            "e0_task_delegate" | "e0_group_delegate" | "e0_delegate" => "委派工作",
            "e0_task_progress" | "e0_progress" => "同步进展",
            "e0_plan_submit" | "e0_plan" => "提交计划",
            "e0_review" => "提交检查意见",
            "e0_result_submit" | "e0_result" => "提交结果",
            "e0_check_request" => "请求检查",
            "e0_verify_request" => "请求复核",
            "e0_verification_submit" | "e0_verify" => "提交复核结果",
            "e0_member_message" | "e0_group_message" | "e0_message" => "传递消息",
            "e0_goal_understanding" => "记录对目标的理解",
            _ if item["type"] == "dynamicToolCall" => "交接工作",
            _ => "调用工具",
        }
        .into(),
        "reasoning" => "分析材料".into(),
        "imageView" => "查看图片".into(),
        _ => "处理任务".into(),
    };
    format!("{verb}{operation}")
}

// 同一位成员有多项等待工作时，正在执行的回合优先。限定当前修订和尝试，避免迟到回执串到下一次工作。
fn live_rows(db: &Connection, observer: bool, goal: Option<&str>) -> Result<Vec<Value>> {
    let schema = if observer { "host." } else { "" };
    let sql=format!("WITH active AS (
        SELECT t.id,t.goal_id,t.group_id,t.state,t.progress,t.updated_at,coalesce(j.member_id,t.member_id) member_id,
            coalesce(j.state,t.state) phase,j.kind,j.attempt_id,coalesce(a.created_at,j.created_at,t.created_at) since
        FROM {schema}tasks t LEFT JOIN {schema}jobs j ON j.task_id=t.id AND j.rev=t.rev AND j.state IN ('running','claimed')
        LEFT JOIN {schema}attempts a ON a.id=j.attempt_id
        WHERE t.state IN ('running','waiting') AND (?1 IS NULL OR t.goal_id=?1)
    ), ranked AS (
        SELECT a.*,row_number() OVER (PARTITION BY a.member_id ORDER BY a.phase='waiting',a.updated_at DESC,a.since DESC) rn
        FROM active a JOIN {schema}members m ON m.id=a.member_id JOIN {schema}groups g ON g.id=a.group_id
        WHERE g.status='active' AND m.status='active'
    )
    SELECT t.goal_id,t.group_id,t.member_id,t.phase,t.kind,t.since,t.progress,t.updated_at,
        e.at,e.kind event_kind,e.data,
        CASE WHEN e.kind='receipt' AND json_extract(e.data,'$.item.type')='commandExecution' THEN (
          SELECT json_extract(o.data,'$.line') FROM {schema}events o
          WHERE o.kind='command.output' AND o.attempt_id=e.attempt_id AND o.action_id=e.action_id
            AND o.seq>e.seq AND json_extract(o.data,'$.late') IS NOT 1 ORDER BY o.seq DESC LIMIT 1
        ) END line,
        (SELECT d.recipient FROM {schema}group_delegations d WHERE d.source_task=t.id AND d.returned_at IS NULL ORDER BY d.rowid DESC LIMIT 1) waiting_for
    FROM ranked t LEFT JOIN {schema}events e ON e.seq=(
        SELECT r.seq FROM {schema}events r WHERE r.task_id=t.id AND r.member_id=t.member_id
          AND (coalesce(t.attempt_id,'')='' OR r.attempt_id=t.attempt_id)
          AND r.kind IN ('receipt','member.handoff','review.returned','plan.submitted','result.submitted','verification.submitted')
          AND json_extract(r.data,'$.late') IS NOT 1 ORDER BY r.seq DESC LIMIT 1)
    WHERE t.rn=1 ORDER BY t.since,t.member_id");
    query(db, &sql, [goal])
}

fn describe(row: &Value, observer: bool) -> Value {
    let body = parsed(field(row, "data"));
    let waiting = row["phase"] == "waiting";
    let progress = field(row, "progress");
    let target = member(field(row, "waiting_for"));
    let message = if waiting {
        if !target.is_empty() {
            format!("在等 {target} 的结果")
        } else if progress.is_empty() {
            "在等工作条件就绪".to_owned()
        } else {
            phrase(progress)
        }
    } else {
        match field(row, "event_kind") {
            "receipt" => action(&body["item"], field(&body, "stage")),
            "member.handoff" if !field(&body, "recipient").is_empty() => {
                let recipient = member(field(&body, "recipient"));
                match field(&body, "kind") {
                    "check" => format!("刚把候选交给 {recipient} 检查"),
                    "delegate" => format!("刚把任务交给 {recipient}"),
                    "result" => format!("刚把结果交给 {recipient}"),
                    _ => format!("刚向 {recipient} 同步进展"),
                }
            }
            "review.returned" => "刚交回检查意见".into(),
            "plan.submitted" => "刚提交计划".into(),
            "result.submitted" => "刚提交工作结果".into(),
            "verification.submitted" => "刚交回复核结果".into(),
            _ if matches!(field(row, "kind"), "check" | "verify") => "正在复核候选".into(),
            _ if !progress.is_empty() => phrase(progress),
            _ => "刚接手任务".into(),
        }
    };
    let since = if waiting {
        &row["updated_at"]
    } else if row["at"].is_number() {
        &row["at"]
    } else {
        &row["since"]
    };
    let mut result = json!({"goal_id":row["goal_id"],"group_id":row["group_id"],"member_id":row["member_id"],
    "action":message,"since":since,"state":if waiting {"waiting"}else{"working"}});
    if !observer && !waiting && body["item"]["type"] == "commandExecution" {
        let value = &body["item"]["aggregatedOutput"];
        if let Some(text) = row["line"]
            .as_str()
            .or(value.as_str())
            .or(value["tail"].as_str())
        {
            let line = text.trim_end().rsplit(['\r', '\n']).next().unwrap_or("");
            result["output"] = json!(redact(line).chars().take(280).collect::<String>());
        }
    }
    result
}

pub(crate) fn live(db: &Connection, observer: bool, goal: Option<&str>) -> Result<Vec<Value>> {
    Ok(live_rows(db, observer, goal)?
        .iter()
        .map(|r| describe(r, observer))
        .collect())
}

// 手机和 Mac 共用同一群卡投影。不传原始工具参数、凭据、执行目录或会话标识。
pub(super) fn cards(db: &Connection, active: &[Value]) -> Result<Vec<Value>> {
    let mut cards=query(db,"WITH counts AS (
        SELECT group_id,count(*) total,count(*) FILTER(WHERE state='done') done,
        count(*) FILTER(WHERE state IN ('running','queued')) working
        FROM tasks GROUP BY group_id
    ), tools AS (
        SELECT group_id,count(DISTINCT CASE WHEN action_id='' THEN id ELSE attempt_id||':'||action_id END) calls
        FROM events WHERE kind='receipt' AND at>=strftime('%s','now','localtime','start of day','utc')*1000
        AND json_extract(data,'$.item.type') IN ('commandExecution','fileChange','webSearch','mcpToolCall','dynamicToolCall','imageView')
        AND json_extract(data,'$.late') IS NOT 1 GROUP BY group_id
    ) SELECT g.id,g.kind,g.goal_id,g.name,g.mission,coalesce(c.total,0) total,coalesce(c.done,0) done,
        coalesce(c.working,0) working,coalesce(tools.calls,0) tools,
        CASE WHEN p.state='paused' THEN 'paused' ELSE g.status END status
        FROM groups g LEFT JOIN goals p ON p.id=g.goal_id LEFT JOIN counts c ON c.group_id=g.id
        LEFT JOIN tools ON tools.group_id=g.id WHERE g.status<>'released'
        ORDER BY g.kind='core' DESC,g.kind='service',g.goal_id,g.created_at,g.rowid",[])?;
    let roster=query(db,"SELECT m.id,m.group_id,m.role,m.name,m.status FROM members m
        JOIN groups g ON g.id=m.group_id WHERE g.status<>'released' AND m.status<>'disabled' ORDER BY m.rowid",[])?;
    let quota=query(db,"SELECT t.group_id,t.title,t.resume_at FROM tasks t
        JOIN events e ON e.seq=(SELECT max(seq) FROM events WHERE task_id=t.id AND kind='task.waiting')
        WHERE t.state='waiting' AND t.resume_at IS NOT NULL
        AND json_extract(e.data,'$.code') IN ('quota','usageLimitExceeded','rateLimitExceeded') ORDER BY t.resume_at",[])?;
    let mut last=query(db,"WITH exchanges AS (
        SELECT e.at,e.seq,e.member_id sender,json_extract(e.data,'$.from_group') source,
          json_extract(e.data,'$.to_group') target,coalesce(nullif(m.text,''),p.text,h.text,json_extract(e.data,'$.text'),'') text
        FROM events e LEFT JOIN group_messages m ON m.id=json_extract(e.data,'$.message_id')
        LEFT JOIN board_posts p ON p.id=m.post_id LEFT JOIN handoffs h ON h.id=json_extract(e.data,'$.message_id')
        WHERE e.kind='group.message'
    ), notes AS (
        SELECT source group_id,at,seq,sender,source,target,target recipient,text FROM exchanges UNION ALL
        SELECT target,at,seq,sender,source,target,target,text FROM exchanges UNION ALL
        SELECT t.group_id,h.created_at,0,h.sender,t.group_id,t.group_id,h.recipient,h.text
        FROM handoffs h JOIN tasks t ON h.task_id=t.id WHERE h.kind<>'group_retention'
    ), ranked AS (SELECT *,row_number() OVER (PARTITION BY group_id ORDER BY at DESC,seq DESC) rn FROM notes WHERE text<>'')
    SELECT n.group_id,n.at,n.seq,n.sender,n.source,n.target,coalesce(g.name,n.recipient) recipient,n.text
        FROM ranked n LEFT JOIN groups g ON g.id=n.recipient WHERE rn=1",[])?;
    for row in &mut last {
        row["text"] = json!(phrase(field(row, "text")));
        row["sender"] = json!(member(field(row, "sender")));
        if row["source"] == row["target"] {
            row["recipient"] = json!(member(field(row, "recipient")))
        }
    }
    let usage = crate::observer::group_usage(db)?;
    for card in &mut cards {
        let group = field(card, "id").to_owned();
        let (tokens, usd) = usage.get(&group).copied().unwrap_or((0, Some(0.0)));
        let mut members = Vec::new();
        for m in roster.iter().filter(|m| m["group_id"] == group) {
            let mut member = m.clone();
            if let Some(current) = active
                .iter()
                .find(|a| a["member_id"] == m["id"] && a["group_id"] == group)
            {
                member["activity"] = current.clone();
                let steps=query(db,"SELECT data FROM events WHERE member_id=? AND group_id=? AND kind='receipt'
                    AND json_extract(data,'$.stage')='completed' AND json_extract(data,'$.late') IS NOT 1
                    AND json_extract(data,'$.item.type') NOT IN ('reasoning','thinking','agentMessage','plan')
                    ORDER BY seq DESC LIMIT 6",params![field(m,"id"),group])?;
                member["steps"] = json!(
                    steps
                        .iter()
                        .map(|step| {
                            let data = parsed(field(step, "data"));
                            action(&data["item"], "completed")
                                .trim_start_matches("刚完成")
                                .to_string()
                        })
                        .collect::<Vec<_>>()
                );
            }
            members.push(member);
        }
        card["members"] = json!(members);
        card["tokens"] = json!(tokens);
        card["usd"] = json!(usd);
        card["latest"] = json!(last.iter().find(|r| r["group_id"] == group));
        if card["working"] == 0
            && group != "core"
            && let Some(row) = quota.iter().find(|r| r["group_id"] == group)
        {
            card["quota"] = json!({"step":phrase(field(row,"title")),"resume_at":row["resume_at"]});
        }
    }
    Ok(cards)
}

// 桌面一次读回刷新间隔内的每一步。长命令即使早于展示窗口，也沿当前任务和尝试取回。
// 开始、输出、结束按尝试和动作配对，只把第一次回执的公开事件号交给画布。
pub(super) fn desktop(db: &Connection) -> Result<(Vec<Value>, Vec<Value>)> {
    let since = crate::db::now() - 21_000;
    let rows = query(db, "WITH running AS (
        SELECT j.attempt_id FROM jobs j JOIN tasks t ON t.id=j.task_id AND t.rev=j.rev
        WHERE j.state IN ('claimed','running') AND t.state='running' AND j.attempt_id<>''
    ), candidates AS (
        SELECT seq FROM events WHERE seq>coalesce((SELECT seq FROM events WHERE at<?1 ORDER BY seq DESC LIMIT 1),0)
          AND kind IN ('receipt','group.message','member.handoff','progress','plan.submitted','result.submitted',
            'result.correction','review.returned','verification.submitted','verification.unavailable')
        UNION SELECT e.seq FROM running r JOIN events e ON e.attempt_id=r.attempt_id
          WHERE e.kind='receipt' AND e.at<?1 AND (json_extract(e.data,'$.stage')='started'
            OR json_extract(e.data,'$.item.status')='inProgress')
    )
    SELECT e.id,e.seq,e.at,e.kind,e.member_id,e.group_id,e.data,
        first.id first_id,first.at started,
        e.attempt_id IN (SELECT attempt_id FROM running) live,
        CASE WHEN e.kind='receipt' AND json_extract(e.data,'$.item.type')='commandExecution' THEN (
            SELECT coalesce(json_extract(o.data,'$.tail'),json_extract(o.data,'$.line')) FROM events o
            WHERE o.attempt_id=e.attempt_id AND o.action_id=e.action_id AND o.kind='command.output'
              AND o.seq>coalesce(first.seq,e.seq) AND json_extract(o.data,'$.late') IS NOT 1
            ORDER BY o.seq DESC LIMIT 1) END output,
        coalesce(nullif(m.text,''),p.text,h.text) message
    FROM candidates c JOIN events e ON e.seq=c.seq
    LEFT JOIN events first ON first.seq=CASE WHEN e.kind='receipt' AND e.action_id<>'' THEN (
        SELECT f.seq FROM events f WHERE f.attempt_id=e.attempt_id AND f.action_id=e.action_id
          AND f.task_id=e.task_id AND f.kind='receipt' AND json_extract(f.data,'$.late') IS NOT 1
        ORDER BY f.seq LIMIT 1) END
    LEFT JOIN group_messages m ON e.kind='group.message' AND m.id=json_extract(e.data,'$.message_id') AND m.goal_id=e.goal_id
    LEFT JOIN board_posts p ON p.id=m.post_id AND p.goal_id=e.goal_id
    LEFT JOIN handoffs h ON e.kind='group.message' AND h.id=json_extract(e.data,'$.message_id') AND h.goal_id=e.goal_id
    WHERE json_extract(e.data,'$.late') IS NOT 1 AND (first.seq IS NULL OR NOT EXISTS (
        SELECT 1 FROM events f WHERE f.attempt_id=e.attempt_id AND f.action_id=e.action_id
          AND f.task_id=e.task_id AND f.kind='receipt' AND f.seq>e.seq AND json_extract(f.data,'$.late') IS NOT 1))
    ORDER BY e.seq DESC", [since])?;
    let mut steps = Vec::new();
    for mut row in rows {
        let body = parsed(field(&row, "data"));
        let mut step = json!({"id":row["id"],"at":row["at"],"finished_at":row["at"],
            "group_id":row["group_id"],"member_id":row["member_id"]});
        match field(&row, "kind") {
            "receipt" => {
                let item = &body["item"];
                let tone = match field(item, "type") {
                    "commandExecution" => "run",
                    "fileChange" => "edit",
                    "webSearch" | "imageView" => "look",
                    "mcpToolCall" | "dynamicToolCall" => match field(item, "tool") {
                        "e0_check_request"
                        | "e0_verify_request"
                        | "e0_review"
                        | "e0_verify"
                        | "e0_verification_submit" => "check",
                        "e0_task_progress" | "e0_plan_submit" | "e0_result_submit" => "edit",
                        _ => "look",
                    },
                    _ => continue,
                };
                let text = action(item, field(&body, "stage"));
                if running(item, field(&body, "stage")) {
                    if row["live"] != 1 {
                        continue;
                    }
                    step.as_object_mut().unwrap().remove("finished_at");
                }
                if !row["first_id"].is_null() {
                    step["id"] = row["first_id"].clone();
                    step["at"] = row["started"].clone();
                }
                step["tone"] = json!(tone);
                step["text"] = json!(text);
                if tone == "run" {
                    step["command"] = json!(redact(field(item, "command")));
                    if step["finished_at"].is_number() {
                        step["result"] = json!(match item["exitCode"].as_i64() {
                            Some(code) if code != 0 => format!("失败 · 退出码 {code}"),
                            _ if failed(item) => "失败".into(),
                            _ => "已完成".into(),
                        });
                    }
                    let output = &item["aggregatedOutput"];
                    let lines = output
                        .as_str()
                        .or(output["tail"].as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(field(&row, "output"));
                    if !lines.is_empty() {
                        step["output"] = json!(crate::db::command_tail(lines));
                    }
                }
            }
            "member.handoff" | "group.message" => {
                if row["kind"] == "group.message" {
                    step["group_id"] = body["from_group"].clone();
                    step["target"] = body["to_group"].clone();
                }
                step["recipient"] = body["recipient"].clone();
                step["tone"] = json!("say");
                let text = row["message"].as_str().unwrap_or(field(&body, "text"));
                step["text"] = json!(message_text(text));
            }
            _ => {
                row["payload"] = row["data"].take();
                format_event(&mut row, false);
                step["tone"] = json!(if row["kind"] == "check" {
                    "check"
                } else {
                    "look"
                });
                step["text"] = row["text"].take();
            }
        }
        if !field(&step, "text").trim().is_empty() {
            steps.push(step);
        }
    }
    // 没有回执的工作和资源等待也有真实的起点。已结束的回执不能在 20 秒后又变成进行中。
    let mut active = Vec::new();
    for row in live_rows(db, false, None)? {
        let member = describe(&row, false);
        let waiting = member["state"] == "waiting";
        if waiting || row["event_kind"].is_null() {
            steps.push(
                json!({"id":format!("{}:{}",field(&member,"member_id"),member["since"]),
                "member_id":member["member_id"],"group_id":member["group_id"],"at":member["since"],
                "text":member["action"],"tone":if waiting {"wait"}else{"look"}}),
            );
        }
        active.push(member);
    }
    Ok((active, steps))
}

// 图层只读取最近消息的摘要。点击时另外按此消息对的两个端点核对原文。
pub(crate) fn decorate(
    db: &Connection,
    edges: &mut [Value],
    active: &[Value],
    observer: bool,
) -> Result<()> {
    let working = active
        .iter()
        .filter(|r| r["state"] == "working")
        .map(|r| field(r, "group_id"))
        .collect::<HashSet<_>>();
    let waiting = active
        .iter()
        .filter(|r| r["state"] == "waiting")
        .map(|r| field(r, "group_id"))
        .collect::<HashSet<_>>();
    let points = edges
        .iter()
        .filter_map(|e| e["last_seq"].as_i64())
        .collect::<Vec<_>>();
    if points.is_empty() {
        return Ok(());
    }
    let schema = if observer { "host." } else { "" };
    let sql=format!("SELECT e.seq,e.at,coalesce(nullif(m.text,''),p.text,h.text,json_extract(e.data,'$.text'),'') text,
        json_extract(e.data,'$.kind') kind,json_extract(e.data,'$.to_group') last_target
        FROM json_each(?) l JOIN {schema}events e ON e.seq=l.value
        LEFT JOIN {schema}group_messages m ON m.id=json_extract(e.data,'$.message_id') AND m.goal_id=e.goal_id
        LEFT JOIN {schema}board_posts p ON p.id=m.post_id AND p.goal_id=e.goal_id
        LEFT JOIN {schema}handoffs h ON h.id=json_extract(e.data,'$.message_id') AND h.goal_id=e.goal_id
        WHERE e.kind='group.message'");
    let latest = query(db, &sql, [json!(points).to_string()])?
        .into_iter()
        .map(|row| (row["seq"].as_i64(), row))
        .collect::<std::collections::HashMap<_, _>>();
    for e in edges {
        let Some(row) = latest.get(&e["last_seq"].as_i64()) else {
            continue;
        };
        let endpoints = [field(e, "source"), field(e, "target")];
        let busy = endpoints.iter().any(|id| working.contains(id));
        let blocked =
            row["kind"] == "blocked" || (!busy && endpoints.iter().any(|id| waiting.contains(id)));
        e["latest"] = json!(phrase(field(row, "text")));
        e["at"] = row["at"].clone();
        e["last_target"] = row["last_target"].clone();
        if observer {
            e["blocked_message"] = json!(row["kind"] == "blocked");
        }
        e["busy"] = json!(busy);
        e["blocked"] = json!(blocked);
    }
    Ok(())
}

pub(super) fn links(db: &Connection, active: &[Value]) -> Result<Vec<Value>> {
    let mut edges = query(
        db,
        "WITH pairs AS (
        SELECT seq,json_extract(data,'$.from_group') a,json_extract(data,'$.to_group') b
        FROM events WHERE kind='group.message')
        SELECT min(a,b) source,max(a,b) target,count(*) count,max(seq) last_seq FROM pairs
        WHERE a<>b AND a<>'' AND b<>'' GROUP BY 1,2",
        [],
    )?;
    decorate(db, &mut edges, active, false)?;
    Ok(edges)
}
const EXCHANGES: &str="SELECT e.id,e.at,e.seq position,coalesce(m.kind,json_extract(e.data,'$.kind'),'message') kind,
    e.member_id sender,'' recipient,json_extract(e.data,'$.from_group') source,json_extract(e.data,'$.to_group') target,
    coalesce(nullif(m.text,''),p.text,h.text,json_extract(e.data,'$.text'),'') text,'' payload,e.task_id
    FROM events e
    LEFT JOIN group_messages m ON m.id=json_extract(e.data,'$.message_id') AND m.goal_id=e.goal_id
    LEFT JOIN board_posts p ON p.id=m.post_id AND p.goal_id=e.goal_id
    LEFT JOIN handoffs h ON h.id=json_extract(e.data,'$.message_id') AND h.goal_id=e.goal_id
    WHERE e.kind='group.message' AND e.goal_id=?1 AND ((source=?2 AND target=?3) OR (source=?3 AND target=?2))";

const NOTES:&str="SELECT h.id,h.created_at at,h.rowid position,h.kind,h.sender,h.recipient,s.group_id source,r.group_id target,h.text,'' payload,h.task_id
    FROM handoffs h JOIN tasks t ON t.id=h.task_id
    LEFT JOIN members s ON s.id=h.sender LEFT JOIN members r ON r.id=h.recipient
    WHERE t.group_id=?2 AND (?3='' OR h.task_id=?3) AND (h.goal_id=?1 OR (?2='core' AND ?3='')) AND h.kind<>'group_retention'
    UNION ALL
    SELECT e.id,e.at,e.seq,e.kind,e.member_id,'','','','',e.data,e.task_id
    FROM events e JOIN tasks t ON t.id=e.task_id WHERE t.group_id=?2 AND (?3='' OR e.task_id=?3)
      AND (t.goal_id=?1 OR (?2='core' AND ?3=''))
      AND e.kind IN ('receipt','plan.submitted','result.submitted','verification.submitted','verification.unavailable','result.correction',
        'task.delegated','task.returned','task.handoff','review.returned','progress','task.claimed')
      AND json_extract(e.data,'$.late') IS NOT 1
      AND (e.kind<>'receipt' OR (json_extract(e.data,'$.item.type') NOT IN ('agentMessage','dynamicToolCall','reasoning','thinking')
        AND (json_extract(e.data,'$.stage') IS NOT 'started' OR e.action_id='' OR NOT EXISTS (
          SELECT 1 FROM events f WHERE f.attempt_id=e.attempt_id AND f.action_id=e.action_id
           AND f.task_id=e.task_id AND f.kind='receipt' AND f.seq>e.seq AND json_extract(f.data,'$.late') IS NOT 1))))";

fn format_event(row: &mut Value, steps: bool) {
    let body = parsed(field(row, "payload"));
    row.as_object_mut().unwrap().remove("payload");
    if steps {
        let item = &body["item"];
        let text = match field(row, "kind") {
            "receipt" => match field(item, "type") {
                "commandExecution"
                    if item["commandActions"]
                        .as_array()
                        .is_some_and(|actions| actions.iter().any(|v| v["type"] == "read")) =>
                {
                    "查看文件"
                }
                "commandExecution" => "运行命令",
                "fileChange" => "修改文件",
                "webSearch" => "检索资料",
                "imageView" => "查看图片",
                _ => "调用工具",
            },
            "task.claimed" | "claimed" => "接手任务",
            "task.delegated" | "delegate" | "request" => "委派工作",
            "task.handoff" | "handoff" => "移交任务",
            "task.returned" | "result" => "交回结果",
            "plan.submitted" => "提交计划",
            "verification.submitted" | "review.returned" | "check" => "提交检查",
            "verification.unavailable" => "独立验证暂不可用",
            "result.submitted" => "提交成果",
            "result.correction" | "correction" => "提交修正",
            "verify" => "请求独立验证",
            "progress" => "更新进展",
            _ => "传递消息",
        };
        row["text"] = if text == "委派工作" && !field(row, "target_name").is_empty() {
            json!(format!("委派给{}", field(row, "target_name")))
        } else {
            json!(text)
        };
        row["kind"] = json!("tool");
        return;
    }
    if body.is_null() {
        return;
    }
    let item = &body["item"];
    let (kind, text) = match field(row, "kind") {
        "receipt" => ("tool", action(item, field(&body, "stage"))),
        "task.claimed" => ("update", "已接手任务".into()),
        "progress" => ("update", "更新进展".into()),
        "task.delegated" | "task.handoff" => (
            "delegate",
            ["text", "title"]
                .iter()
                .find_map(|k| body[*k].as_str())
                .unwrap_or("已发起委派")
                .into(),
        ),
        "task.returned" => ("result", "委派结果已交回".into()),
        "review.returned" => (
            "check",
            if body["correction"] == true {
                "已提出修正意见".into()
            } else {
                "已交回检查意见".into()
            },
        ),
        "verification.submitted" => (
            "check",
            [
                ("method", "方法"),
                ("expected", "预期"),
                ("observed", "观察"),
                ("scope", "范围"),
                ("gaps", "待核对"),
            ]
            .iter()
            .filter_map(|(k, label)| {
                body[*k]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("{label}　{s}"))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        ),
        "verification.unavailable" => ("check", field(&body, "reason").into()),
        "plan.submitted" => ("plan", field(&body, "text").into()),
        "result.submitted" | "result.correction" => ("result", field(&body, "text").into()),
        _ => ("update", field(&body, "text").into()),
    };
    row["kind"] = json!(kind);
    row["text"] = json!(text);
    if let Some(recipient) = body["recipient"].as_str() {
        row["recipient"] = json!(recipient)
    }
}

pub(super) fn page(db: &Connection, input: &Value) -> Result<Value> {
    let goal = field(input, "goal_id");
    let task = field(input, "task_id");
    let group = field(input, "group_id");
    let (sql, a, b) = if let Some(pair) = input["pair"].as_array() {
        ensure!(
            pair.len() == 2 && task.is_empty() && group.is_empty(),
            "请选择一组往来"
        );
        let a = pair[0].as_str().unwrap_or("");
        let b = pair[1].as_str().unwrap_or("");
        ensure!(!a.is_empty() && !b.is_empty() && a != b, "无效的群间往来");
        (EXCHANGES, a, b)
    } else {
        ensure!(input.get("pair").is_none(), "无效的群间往来");
        ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM groups g WHERE g.id=? AND (g.goal_id=? OR g.id='core'))",
            params![group,goal],|r| r.get::<_,bool>(0))?, "此群不属于当前目标");
        if !task.is_empty() {
            ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM tasks t WHERE t.id=? AND t.group_id=? AND t.goal_id=?)",
                params![task,group,goal],|r|r.get::<_,bool>(0))?,"此任务不属于当前群和目标");
        }
        (NOTES, group, task)
    };
    let before = input["before"]["at"].as_i64().unwrap_or(i64::MAX);
    // 事件和交接在一毫秒内可成批写入。用实际追加顺序翻页，编号只解决跨表同序。
    let previous = field(&input["before"], "id");
    // 仅有时间的轮次上界不含该毫秒。正常翻页仍按返回的完整游标定位。
    let position = input["before"]["position"]
        .as_i64()
        .unwrap_or(if previous.is_empty() { 0 } else { i64::MAX });
    let mut entries = query(
        db,
        &format!(
            "SELECT n.*,(SELECT g.name FROM groups g WHERE g.id=CASE
                WHEN n.kind='task.delegated' THEN json_extract(n.payload,'$.to_group')
                WHEN n.kind IN ('delegate','request') AND n.target<>n.source THEN n.target END) target_name
             FROM ({sql}) n WHERE (at,position,id)<(?4,?5,?6) ORDER BY at DESC,position DESC,id DESC LIMIT ?7"
        ),
        params![goal, a, b, before, position, previous, PAGE + 1],
    )?;
    let more = entries.len() > PAGE;
    entries.truncate(PAGE);
    entries.reverse();
    let next = entries
        .first()
        .filter(|_| more)
        .map(|r| json!({"at":r["at"],"position":r["position"],"id":r["id"]}));
    for row in &mut entries {
        row.as_object_mut().unwrap().remove("position");
        format_event(row, !task.is_empty());
        row.as_object_mut().unwrap().remove("target_name");
    }
    entries.retain(|r| !field(r, "text").trim().is_empty());
    let mut page = json!({"entries":entries,"before":next});
    scrub(&mut page);
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_exchange_summary_extracts_the_message_before_shortening() {
        let content = json!({"text":json!({"conclusion":"## **已经核对**\n下一条"}).to_string(),"attachments":["不进入摘要"]});
        assert_eq!(phrase(&content.to_string()), "已经核对");
        assert_eq!(
            phrase(&json!({"text":"**已完成**","from_group":"组一"}).to_string()),
            "已完成"
        );
    }

    #[test]
    fn real_tool_receipts_distinguish_background_work_from_completion() {
        let mut command =
            json!({"type":"commandExecution","command":"cargo test","status":"inProgress"});
        assert_eq!(action(&command, "completed"), "正在运行 cargo test");
        command["status"] = json!("completed");
        assert_eq!(action(&command, "completed"), "刚完成运行 cargo test");
        command["exitCode"] = json!(1);
        assert_eq!(action(&command, "completed"), "未能完成运行 cargo test");
        for (name, label) in [
            ("e0_task_delegate", "委派工作"),
            ("e0_task_progress", "同步进展"),
            ("e0_member_message", "传递消息"),
            ("e0_plan_submit", "提交计划"),
            ("e0_check_request", "请求检查"),
            ("e0_verify_request", "请求复核"),
            ("e0_verification_submit", "提交复核结果"),
            ("e0_result_submit", "提交结果"),
        ] {
            assert_eq!(
                action(&json!({"type":"dynamicToolCall","tool":name}), "completed"),
                format!("刚完成{label}")
            );
        }
    }
}
