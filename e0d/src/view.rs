//! 工作区的只读投影。调用方持有一个读事务，游标和页面看到的是同一版数据。
use crate::checklist::{ANSWER_CORRECTION, ORDINARY_QUESTION};
use crate::db::{field, one, parsed, query, redact};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub(crate) mod activity;
mod canvas;
mod collaboration;

const PAGE: usize = 60;

// 保留人类原话的长度。动作输出有独立的截断策略，不把消息改写为回执结构。
fn scrub(value: &mut Value) {
    match value {
        Value::String(text) => *text = redact(text),
        Value::Array(items) => items.iter_mut().for_each(scrub),
        Value::Object(fields) => fields.values_mut().for_each(scrub),
        _ => (),
    }
}

fn grant(data: &Value) -> Result<Value> {
    let roots = data["roots"].as_array().context("授权缺少可写目录")?;
    ensure!(roots.iter().all(Value::is_string), "授权目录无效");
    let mut result = json!({"roots":roots});
    if data.get("runtimes").is_some() {
        result["runtimes"] = json!(crate::native::Runtimes::read(data)?);
    }
    Ok(result)
}

fn goals(db: &Connection) -> Result<Vec<Value>> {
    let mut rows = query(
        db,
        "WITH work AS (
            SELECT goal_id, max(updated_at) AS updated_at,
                   min(updated_at) FILTER (WHERE state='waiting' AND public=0 AND progress NOT IN ('等待委派结果','还在跟进')) AS waiting_since,
                   min(resume_at) FILTER (WHERE state='waiting' AND public=0 AND progress NOT IN ('等待委派结果','还在跟进')) AS resume_at,
                   count(*) FILTER (WHERE state IN ('queued','running')) AS live,
                   count(*) FILTER (WHERE progress='复核中' AND state='running') AS reviewing
            FROM tasks WHERE goal_id<>'' GROUP BY goal_id
        )
        SELECT p.id,p.name,p.coordinator,p.rev,p.goal,p.goal_rev,p.grant_json,p.origin_id,m.text AS origin,m.at AS origin_at,m.goal_id AS origin_conversation_id,
               (SELECT group_concat(name,'、' ORDER BY position) FROM media b
                 WHERE b.message_id=m.id) AS origin_media,
               nullif(p.intent,'') AS intent,p.created_at,
               max(p.updated_at,coalesce(w.updated_at,0)) AS updated_at,
               CASE p.state WHEN 'terminated' THEN '已终止' WHEN 'paused' THEN '人工暂停'
                 WHEN 'done' THEN '已完成' WHEN 'active' THEN
                   CASE WHEN w.live=0 AND w.waiting_since IS NOT NULL THEN '等待资源'
                     WHEN w.live=w.reviewing AND w.live>0 THEN '核对成果' ELSE '推进中' END
                 ELSE '未知' END AS status,
               w.waiting_since,w.resume_at,
               coalesce((SELECT substr(progress,1,180) FROM tasks
                 WHERE goal_id=p.id AND public=0 AND progress<>'' AND updated_at>=p.updated_at
                 ORDER BY updated_at DESC,rowid DESC LIMIT 1),substr(p.progress,1,180)) AS progress,
               (SELECT count(*) FROM groups g
                 WHERE g.kind='work' AND g.goal_id=p.id AND g.status<>'released') AS group_count,
               (SELECT count(*) FROM members a JOIN groups g ON g.id=a.group_id
                 WHERE (g.id='core' OR g.goal_id=p.id) AND g.status<>'released'
                   AND a.status<>'disabled') AS member_count,
               (SELECT coalesce(v.release_id,a.build) FROM attempts a JOIN tasks t ON t.id=a.task_id
                 LEFT JOIN task_releases v ON v.task_id=t.id
                 JOIN events e ON e.attempt_id=a.id AND e.task_id=a.task_id AND e.kind='accepted'
                 WHERE t.goal_id=p.id AND a.build<>''
                 ORDER BY e.seq DESC LIMIT 1) AS build
        FROM goals p LEFT JOIN messages m ON m.id=p.origin_id AND m.role='human'
          LEFT JOIN work w ON w.goal_id=p.id ORDER BY p.id='e0-self',updated_at DESC,p.rowid DESC",
        [],
    )?;
    for row in &mut rows {
        row["grant"] = grant(&parsed(field(row, "grant_json")))?;
        row.as_object_mut().unwrap().remove("grant_json");
    }
    Ok(rows)
}

fn tasks(db: &Connection, goal: Option<&str>) -> Result<Vec<Value>> {
    query(db,
        &format!("SELECT t.id,t.goal_id,t.group_id,coalesce(h.id,'') AS message_id,h.goal_id AS conversation_id,
            CASE WHEN t.state='queued' THEN '' ELSE t.member_id END AS member_id,
            l.mode AS work_mode,
            CASE WHEN l.task_id IS NOT NULL THEN
              (SELECT count(*) FROM work_items WHERE list_id=t.id AND completed_at IS NULL)
            END AS work_remaining,
            ({ORDINARY_QUESTION} AND t.state='done' AND coalesce(l.mode,'question')='question') AS can_require_work,
            t.rev,t.title,substr(t.progress,1,480) AS progress,t.created_at,t.updated_at,t.resume_at,
            CASE t.state
              WHEN 'queued' THEN CASE WHEN t.origin='human' THEN '已收件' ELSE '待接手' END
              WHEN 'running' THEN CASE
                WHEN t.progress='已接手' THEN '已接手'
                WHEN a.role IN ('ch','ve') THEN '复核中' ELSE '执行中' END
              WHEN 'waiting' THEN CASE WHEN t.progress LIKE '环境阻塞%' THEN '环境阻塞' WHEN t.progress IN ('排队合并','等待换版') THEN t.progress WHEN t.progress IN ('等待委派结果','还在跟进') THEN '执行中' ELSE '等待资源' END WHEN 'stopped' THEN '已取消'
              WHEN 'done' THEN '已完成' WHEN 'failed' THEN '确认失败'
              ELSE '结果未知' END AS status
         FROM tasks t LEFT JOIN messages h ON h.id=t.source AND h.group_id='core'
           LEFT JOIN work_lists l ON l.task_id=t.id
           LEFT JOIN members a ON a.id=t.member_id
         WHERE t.group_id='core' AND t.public=0 AND t.origin NOT IN ('group','board')
            AND (?1 IS NULL OR h.goal_id=?1 OR t.goal_id=?1)
         ORDER BY t.updated_at DESC,t.rowid DESC"), [goal])
}

fn members(db: &Connection) -> Result<Vec<Value>> {
    query(
        db,
        "SELECT m.id,m.role,m.name,nullif(m.checks,'') AS target,
             CASE m.status WHEN 'disabled' THEN '已停用' WHEN 'paused' THEN '已暂停'
             ELSE CASE WHEN EXISTS (
               SELECT 1 FROM jobs j JOIN tasks t ON t.id=j.task_id
               WHERE j.member_id=m.id AND t.rev=j.rev AND t.state='running'
                 AND j.state IN ('running','claimed')) THEN '工作中'
               ELSE '可接手' END END AS status
         FROM members m WHERE m.group_id='core' ORDER BY m.rowid",
        [],
    )
}

fn decisions(db: &Connection, goal: Option<&str>) -> Result<Vec<Value>> {
    let mut rows = query(
        db,
        "SELECT d.id,d.goal_id,d.message_id,m.goal_id AS conversation_id,m.member_id,
             d.kind,d.rev,d.created_at,d.card,nullif(d.answer,'') AS answer,
             g.text AS approved_goal,a.text AS approved_grant,
             CASE WHEN d.kind='idea' THEN '新想法'
               WHEN d.state='pending' THEN '待决定' WHEN d.state='approved' THEN '已批准'
               WHEN d.state='invalidated' THEN '已失效' WHEN d.state='rejected' THEN '已拒绝' WHEN d.state='answered' THEN '已完成'
               WHEN d.state='withdrawn' THEN '已撤回'
               ELSE '未知' END AS status
         FROM decisions d JOIN messages m ON m.id=d.message_id AND m.group_id='core'
         LEFT JOIN revisions g ON d.state='approved' AND g.kind='goal'
            AND g.message_id=d.message_id AND g.goal_id=d.goal_id
         LEFT JOIN revisions a ON d.state='approved' AND a.kind='grant'
            AND a.message_id=d.message_id AND a.goal_id=d.goal_id
         WHERE (?1 IS NULL OR m.goal_id=?1)
         ORDER BY d.created_at DESC,d.rowid DESC",
        [goal],
    )?;
    for row in &mut rows {
        // 卡片正文来自模型，不能用它覆盖宿主登记的决定号、状态、归属或修订。
        let card = parsed(field(row, "card"));
        row.as_object_mut().unwrap().remove("card");
        for key in ["title", "text"] {
            row[key] = json!(field(&card, key));
        }
        for key in ["basis", "goal"] {
            if card[key].is_string() {
                row[key] = card[key].clone();
            }
        }
        if let Some(options) = card["options"].as_array() {
            row["options"] = json!(options.iter().filter_map(Value::as_str).collect::<Vec<_>>());
        }
        if let Some(changes) = card["changes"].as_array() {
            row["changes"] = Value::Array(changes.iter().filter(|r|r["label"].is_string()).map(|r| {
                json!({"label":field(r,"label"),"before":field(r,"before"),"after":field(r,"after")})
            }).collect());
        }
        if let Ok(scope) = grant(&card["grant"]) {
            row["grant"] = scope;
        }
        // 修改范围后批准时，原提议来自卡片，实际通过的范围来自对应修订。
        if row["approved_grant"].is_string() {
            row["approved_grant"] = grant(&parsed(field(row, "approved_grant")))?;
        }
    }
    Ok(rows)
}

fn follows(db: &Connection) -> Result<Vec<Value>> {
    query(
        db,
        "SELECT id,goal_id,kind,text,rev,due_at,nullif(path,'') AS path,
          checked_at,nullif(error,'') AS error,
          CASE state WHEN 'paused' THEN '已暂停' WHEN 'active' THEN '有效'
            WHEN 'failed' THEN '确认失败' ELSE '未知' END AS status,
          CASE WHEN clock<>'' THEN '每天 '||clock
               WHEN period>0 AND period%86400000=0 THEN '每 '||(period/86400000)||' 天'
               WHEN period>0 AND period%3600000=0 THEN '每 '||(period/3600000)||'h'
               WHEN period>0 AND period%60000=0 THEN '每 '||(period/60000)||'m'
               WHEN period>0 THEN '每 '||(period/1000)||'s' END AS repeat
         FROM follows WHERE state NOT IN ('revoked','done')
         ORDER BY due_at ASC,created_at DESC,rowid DESC",
        [],
    )
}

pub(crate) fn notices(db: &Connection) -> Result<Vec<Value>> {
    query(
        db,
        "SELECT m.id AS message_id,m.goal_id,m.at AS created_at,m.kind,
            substr(m.text,1,180) AS text
         FROM messages m WHERE m.group_id='core' AND m.role IN ('host','core') AND (
            m.kind IN ('failure','reminder') OR (m.kind='decision' AND EXISTS (
              SELECT 1 FROM decisions d WHERE d.message_id=m.id AND d.state='pending'
                AND d.kind IN ('proposal','question'))))
         ORDER BY m.seq DESC",
        [],
    )
}

// 搜索与消息下方的回执必须遵循相同归属条件，排除其他成员、迟到回执和推理摘要。
const ANSWER_ATTEMPT: &str = "(SELECT r.attempt_id FROM events r
    WHERE r.task_id=d.task_id AND r.member_id=d.member_id
      AND r.kind='turn.returned' AND r.seq<d.seq AND r.attempt_id<>''
    ORDER BY r.seq DESC LIMIT 1)";
const COMPLETED_RECEIPT: &str = "e.kind='receipt' AND json_extract(e.data,'$.stage')='completed'
    AND json_extract(e.data,'$.late') IS NOT 1
    AND json_extract(e.data,'$.item.type') IN ('commandExecution','fileChange','mcpToolCall',
       'webSearch','dynamicToolCall','tool_result')";

fn messages(
    db: &Connection,
    input: &Value,
    after: Option<i64>,
) -> Result<(Vec<Value>, bool, Option<u64>)> {
    let goal = field(input, "goal_id");
    let needle = field(input, "query").trim();
    let global = !needle.is_empty() && input["goal_id"].is_null();
    let target = field(input, "message_id");
    let mut before = input["before"].as_i64().unwrap_or(i64::MAX);
    ensure!(before > 0, "消息位置无效");
    if !target.is_empty() && input["before"].is_null() && needle.is_empty() {
        before = db
            .query_row(
                "SELECT seq+1 FROM messages WHERE id=? AND goal_id=? AND group_id='core'
             AND role IN ('human','core','host') AND kind NOT IN ('reasoning','thinking')",
                params![target, goal],
                |r| r.get(0),
            )
            .context("找不到这条对话消息")?;
    }
    // 搜索关键词按字面匹配。没有 query 时由目标和 seq 索引直取单页。
    let direction = if after.is_some() { "ASC" } else { "DESC" };
    let scope = if global { "1" } else { "m.goal_id=?1" };
    const DISPLAY: &str = "CASE WHEN m.role='human' THEN m.text
    WHEN m.kind IN ('update','progress','status') THEN '更新进展'
    WHEN m.kind IN ('receipt','tool') THEN '调用工具'
    WHEN m.kind='task.claimed' THEN '接手任务'
    WHEN m.kind='delegate' THEN '委派工作'
    WHEN m.kind='handoff' THEN '移交任务'
    WHEN m.kind='plan' THEN '提交计划'
    WHEN m.kind='check' THEN '提交检查'
    ELSE m.text END";
    let filter = if needle.is_empty() {
        "1".to_owned()
    } else {
        format!(
            "(instr(lower({DISPLAY}),lower(?3))>0 OR instr(lower(m.id),lower(?3))>0
         OR instr(lower(m.reference),lower(?3))>0 OR EXISTS (
           SELECT 1 FROM message_links l WHERE l.message_id=m.id AND instr(lower(l.object_id),lower(?3))>0)
         OR EXISTS (
           SELECT 1 FROM media b WHERE b.message_id=m.id AND instr(lower(b.name),lower(?3))>0)
         OR (m.kind='answer' AND m.role='core' AND EXISTS (
           SELECT 1 FROM events d JOIN events e ON e.task_id=d.task_id
             AND e.member_id=d.member_id AND e.seq<d.seq AND e.attempt_id={ANSWER_ATTEMPT}
           WHERE d.task_id=m.task_id AND d.member_id=m.member_id
             AND d.kind='message.delivered' AND json_extract(d.data,'$.message_id')=m.id
             AND instr(lower(e.id),lower(?3))>0 AND {COMPLETED_RECEIPT})))"
        )
    };
    // 仅在搜索第一页统计匹配总数。普通对话和后续翻页仍从索引读取一页。
    let count = !needle.is_empty() && input["before"].is_null();
    let total = if count {
        "count(*) OVER () AS matched,"
    } else {
        ""
    };
    let sql = format!(
        "SELECT {total} m.id,m.seq,m.goal_id,m.role AS author,m.kind,
                {DISPLAY} AS text,m.at AS created_at,
                nullif(m.member_id,'') AS member_id,nullif(m.task_id,'') AS task_id,
                (SELECT original.id FROM messages original WHERE original.id=m.reply_to
                  AND original.goal_id=m.goal_id AND original.group_id='core') AS reply_to,
                nullif(m.reference,'') AS reference,
                CASE WHEN m.role='human' AND m.intent='team_error' THEN m.intent END intent,
                CASE WHEN m.role='core' THEN (
                  SELECT h.id FROM messages h WHERE h.reply_to=m.id AND h.goal_id=m.goal_id
                  AND h.role='human' AND h.group_id='core' AND h.intent='team_error' AND h.seq>m.seq
                  ORDER BY h.seq DESC LIMIT 1
                ) END overturned_by,
                CASE WHEN m.role='core' AND m.task_id<>'' THEN (
                  {ANSWER_CORRECTION}
                ) END correction_event,
                (SELECT id FROM artifacts a WHERE a.message_id=m.id ORDER BY a.rowid DESC LIMIT 1) AS artifact_id
         FROM messages m WHERE {scope} AND m.seq<?2 AND m.seq>?5 AND m.group_id='core'
            AND m.role IN ('core','human','host') AND m.kind NOT IN ('reasoning','thinking') AND {filter}
         ORDER BY m.seq {direction} LIMIT ?4"
    );
    let mut rows = query(
        db,
        &sql,
        params![goal, before, needle, PAGE + 1, after.unwrap_or(0)],
    )?;
    let matched = count.then(|| {
        rows.first()
            .and_then(|row| row["matched"].as_u64())
            .unwrap_or(0)
    });
    if count {
        for row in &mut rows {
            if let Some(fields) = row.as_object_mut() {
                fields.remove("matched");
            }
        }
    }
    let more = rows.len() > PAGE;
    // 不同对话共用消息序号。页间缺口要依据同一对话的真实上一条判断。
    if more {
        let previous = rows.pop().unwrap();
        if after.is_none() {
            rows.last_mut().unwrap()["previous_seq"] = previous["seq"].clone();
        }
    }
    if after.is_none() {
        rows.reverse();
    }

    if !rows.is_empty() {
        // 页外原话只作归轮依据，不算入分页条数。先和本页一起读附件，再收回到对应回复里。
        let size = rows.len();
        let mut anchors = Vec::new();
        if needle.is_empty() {
            let ids = json!(rows.iter().map(|r| field(r, "id")).collect::<Vec<_>>()).to_string();
            for mut question in query(db,
                "SELECT min(i.key) pos,h.id,h.seq,h.goal_id,h.role author,h.kind,h.text,h.at created_at,
                        nullif(h.task_id,'') task_id,CASE WHEN h.intent='team_error' THEN h.intent END intent
                 FROM json_each(?1) i JOIN messages m ON m.id=i.value
                 JOIN messages h ON h.id=CASE WHEN m.reply_to<>'' THEN m.reply_to ELSE (
                    SELECT p.id FROM messages p WHERE p.task_id=m.task_id AND p.goal_id=m.goal_id
                      AND p.group_id='core' AND p.role='human' AND p.seq<m.seq ORDER BY p.seq DESC LIMIT 1
                 ) END
                 WHERE m.role<>'human' AND (m.reply_to<>'' OR m.task_id<>'')
                   AND h.role='human' AND h.group_id='core' AND h.goal_id=m.goal_id AND h.seq<?2
                 GROUP BY h.id ORDER BY h.seq", params![ids,rows[0]["seq"].as_i64()])? {
                anchors.push(question["pos"].as_u64().context("找不到原话所属回复")? as usize);
                question.as_object_mut().unwrap().remove("pos");
                rows.push(question);
            }
        }
        let ids = json!(rows.iter().map(|r| field(r, "id")).collect::<Vec<_>>()).to_string();
        for link in query(
            db,
            "SELECT i.key AS pos,l.object_id FROM json_each(?) i JOIN message_links l ON l.message_id=i.value ORDER BY i.key,l.position",
            [&ids],
        )? {
            let pos = link["pos"].as_u64().context("找不到引用所属消息")? as usize;
            let row = &mut rows[pos];
            if !row["references"].is_array() {
                row["references"] = json!([])
            }
            row["references"]
                .as_array_mut()
                .unwrap()
                .push(link["object_id"].clone());
        }
        // 媒体只交付元数据。原件另经具名操作按需读取。
        for mut file in query(
            db,
            "SELECT i.key AS pos,b.id,b.name,b.type,b.size,b.hash,
                    CASE WHEN r.receipt IS NULL THEN b.status ELSE '已有分析结果' END status,
                    r.member_id AS analysis_by,r.created_at AS analysis_at,r.receipt AS analysis_receipt
             FROM json_each(?) i JOIN media b ON b.message_id=i.value
             LEFT JOIN media_results r ON r.rowid=(SELECT rowid FROM media_results WHERE media_id=b.id ORDER BY rowid DESC LIMIT 1)
             ORDER BY i.key,b.position,b.rowid",
            [&ids],
        )? {
            let pos = file["pos"].as_u64().context("找不到媒体所属消息")? as usize;
            file.as_object_mut().unwrap().remove("pos");
            let row = &mut rows[pos];
            if !row["media"].is_array() {
                row["media"] = json!([]);
            }
            row["media"].as_array_mut().unwrap().push(file);
        }
        // 同任务可能有多次尝试、多人复核。回执只和实际答复同一成员的本次尝试关联。
        // 先算出本页回复再按尝试号取回执，否则规划器会把大任务的全部事件逐条和投递比对。
        let sql = format!(
            "WITH replies AS MATERIALIZED (
               SELECT i.key AS pos,m.task_id,m.member_id,d.seq AS delivered,{ANSWER_ATTEMPT} AS attempt
               FROM json_each(?) i JOIN messages m ON m.id=i.value
                 JOIN events d ON d.task_id=m.task_id AND d.member_id=m.member_id
                  AND d.kind='message.delivered' AND json_extract(d.data,'$.message_id')=m.id
               WHERE m.kind='answer' AND m.role='core'
             ), numbered AS (
               SELECT r.pos,e.id,row_number() OVER (PARTITION BY r.pos
                 ORDER BY (instr(lower(e.id),lower(?2))>0) DESC,e.seq) AS idx,
                      count(*) OVER (PARTITION BY r.pos) AS count
               FROM replies r JOIN events e ON e.attempt_id=r.attempt AND e.task_id=r.task_id
                 AND e.member_id=r.member_id AND e.seq<r.delivered
               WHERE {COMPLETED_RECEIPT}
             )
             SELECT pos,id,count FROM numbered WHERE idx<=3 ORDER BY pos,idx");
        let receipts = query(db, &sql, params![ids, needle])?;
        for receipt in receipts {
            let pos = receipt["pos"].as_u64().context("找不到回执所属消息")? as usize;
            let row = &mut rows[pos];
            row["receipt_count"] = receipt["count"].clone();
            if !row["receipts"].is_array() {
                row["receipts"] = json!([]);
            }
            row["receipts"]
                .as_array_mut()
                .unwrap()
                .push(receipt["id"].clone());
        }
        for (pos, question) in anchors.into_iter().zip(rows.split_off(size)) {
            rows[pos]["question"] = question;
        }
    }
    Ok((rows, more, matched))
}

fn evidence_text(value: &Value) -> String {
    if value["truncated"] == true {
        return format!(
            "{}\n[已截断，原文 {} 字节，SHA-256 {}]\n{}",
            field(value, "head"),
            value["bytes"],
            field(value, "sha256"),
            field(value, "tail")
        );
    }
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        _ => value.to_string(),
    }
}

// 只读与本次尝试相关、在提交前已写入的原生动作。协作工具和推理不会成为复测回执。
fn action_evidence(db: &Connection, task: &str, entry: &Value) -> Result<Vec<Value>> {
    let rows = query(db,
        "SELECT e.id,nullif(e.action_id,'') AS action_id,e.data,
                e.id IN (SELECT value FROM json_each(s.data,'$.failure_receipts')) AS failure_case,
                e.id IN (SELECT value FROM json_each(s.data,'$.regression_receipts')) AS regression_case,
                e.id IN (SELECT json_extract(value,'$.id') FROM json_each(s.data,'$.rejected_receipts')
                         WHERE type='object') AS rejected
         FROM events s JOIN events e ON e.task_id=s.task_id AND e.member_id=s.member_id
              AND e.attempt_id=s.attempt_id AND e.attempt_id<>'' AND e.seq<s.seq
         WHERE s.id=? AND s.task_id=? AND e.kind='receipt'
           AND json_extract(e.data,'$.stage')='completed' AND json_extract(e.data,'$.late') IS NOT 1
           AND json_extract(e.data,'$.item.type') IN ('commandExecution','webSearch','fileChange','mcpToolCall')
           AND ((s.kind='result.submitted' AND json_type(s.data,'$.receipts') IS NULL
                 AND NOT EXISTS(SELECT 1 FROM events prior WHERE prior.task_id=s.task_id
                    AND prior.attempt_id=s.attempt_id AND prior.kind='result.submitted'
                    AND prior.seq>e.seq AND prior.seq<s.seq)) OR e.id IN (
               SELECT json_extract(value,'$.id') FROM json_each(s.data,'$.receipts') WHERE type='object'
               UNION ALL
               SELECT json_extract(value,'$.id') FROM json_each(s.data,'$.rejected_receipts') WHERE type='object'
           ))
         ORDER BY e.seq", params![field(entry,"id"),task])?;
    let mut receipts = Vec::new();
    for mut row in rows {
        let data = parsed(field(&row, "data"));
        row.as_object_mut().unwrap().remove("data");
        for key in ["failure_case", "regression_case", "rejected"] {
            row[key] = json!(row[key] == 1);
        }
        let item = &data["item"];
        row["kind"] = item["type"].clone();
        let result = ["result", "results", "error"]
            .iter()
            .map(|k| &item[*k])
            .find(|v| !v.is_null())
            .unwrap_or(&Value::Null);
        let (input, output) = match field(item, "type") {
            "commandExecution" => {
                if let Some(code) = item["exitCode"].as_i64() {
                    row["exit_code"] = json!(code);
                }
                if item["cwd"].is_string() {
                    row["directory"] = item["cwd"].clone();
                }
                (
                    evidence_text(&item["command"]),
                    evidence_text(&item["aggregatedOutput"]),
                )
            }
            "webSearch" => (evidence_text(&item["query"]), evidence_text(result)),
            "fileChange" => (String::new(), evidence_text(&item["changes"])),
            "mcpToolCall" => {
                let server = field(item, "server");
                let tool = field(item, "tool");
                if [server, tool].iter().any(|s| {
                    let name = s.to_lowercase();
                    name.starts_with("e0") || name.starts_with("mcp__e0")
                }) {
                    continue;
                }
                let call = [server, tool]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                (
                    format!("{call}\n{}", evidence_text(&item["arguments"])),
                    evidence_text(result),
                )
            }
            _ => continue,
        };
        if !input.is_empty() {
            row["input"] = json!(input);
        }
        if !output.is_empty() {
            row["output"] = json!(output);
        }
        receipts.push(row);
    }
    Ok(receipts)
}

// 列表只取摘要。点开某份成果时再沿该版本及其明确引用的更正取证据。
pub(crate) fn artifact_trace(db: &Connection, task: &str, artifact: &str) -> Result<Vec<Value>> {
    let mut rows = query(db,
        "WITH direct AS (
            SELECT id,json_extract(data,'$.correction') AS correction
            FROM events WHERE task_id=?1 AND kind IN
              ('result.submitted','result.correction','repair.submitted','verification.submitted','verification.unavailable')
              AND (kind<>'result.submitted' OR json_type(data,'$.repair') IS NOT 'object')
              AND coalesce(nullif(json_extract(data,'$.artifact'),''),json_extract(data,'$.candidate.id'))=?2
         )
         SELECT e.id,e.kind,e.at AS created_at,e.member_id,nullif(e.attempt_id,'') AS attempt_id,
                e.data,m.id AS trigger,m.goal_id AS trigger_goal_id
         FROM events e LEFT JOIN messages m ON m.id=json_extract(e.data,'$.trigger')
             AND m.group_id='core' AND m.role='human'
         WHERE e.task_id=?1 AND (e.id IN (SELECT id FROM direct)
            OR (e.kind='result.correction' AND e.id IN (SELECT correction FROM direct)))
         ORDER BY e.seq", params![task,artifact])?;
    for row in &mut rows {
        let data = parsed(field(row, "data"));
        row.as_object_mut().unwrap().remove("data");
        let fields: &[&str] = match field(row, "kind") {
            "result.submitted" => &["text", "evidence"],
            "result.correction" => &["category", "text", "evidence", "corrects"],
            "repair.submitted" => &[
                "correction",
                "text",
                "evidence",
                "previous_artifact",
                "result",
                "cause_type",
                "diagnosis",
                "failure_case",
                "regression_case",
            ],
            "verification.unavailable" => &["reason"],
            "verification.submitted" => &[
                "correction",
                "method",
                "expected",
                "observed",
                "scope",
                "gaps",
                "failure_observed",
                "regression_observed",
                "verdict",
            ],
            _ => &[],
        };
        for key in fields {
            if data[*key].is_string() || data[*key]["truncated"] == true {
                row[*key] = json!(evidence_text(&data[*key]));
            }
        }
        for key in ["rev", "goal_rev", "stale"] {
            if data[key].is_boolean() || data[key].is_u64() {
                row[key] = data[key].clone();
            }
        }
        row["receipts"] = json!(action_evidence(db, task, row)?);
    }
    Ok(rows)
}

// 沿用核心群的可见性约束。先筛选与排序轻量行号，再取一页完整的结构化交接。
fn handoffs(db: &Connection, input: &Value) -> Result<Value> {
    let before = input["before"].as_i64();
    let mut page=query(db,
        "WITH visible AS (
          SELECT h.rowid pos,h.created_at FROM handoffs h JOIN tasks t ON t.id=h.task_id
          JOIN members s ON s.id=h.sender AND s.group_id='core'
          JOIN members r ON r.id=h.recipient AND r.group_id='core'
          WHERE t.group_id='core' AND t.origin NOT IN ('group','board')
            AND (?1 IS NULL OR h.goal_id=?1) AND (?2 IS NULL OR h.sender=?2 OR h.recipient=?2)
            AND (?3='' OR instr(lower(h.text),lower(?3))>0)
        )
        SELECT h.id,h.task_id,h.goal_id,h.sender,h.recipient,h.text,h.created_at,v.pos,
               (SELECT count(*) FROM visible) total
        FROM visible v JOIN handoffs h ON h.rowid=v.pos
        WHERE ?4 IS NULL OR (v.created_at,v.pos)<(SELECT created_at,rowid FROM handoffs WHERE rowid=?4)
        ORDER BY v.created_at DESC,v.pos DESC LIMIT ?5",
        params![input["goal_id"].as_str(),input["member_id"].as_str(),field(input,"query").trim(),before,PAGE+1])?;
    let total = page
        .first()
        .and_then(|v| v["total"].as_i64())
        .unwrap_or_default();
    let next = if page.len() > PAGE {
        page.pop();
        page.last().and_then(|v| v["pos"].as_i64())
    } else {
        None
    };
    for row in &mut page {
        if let Some(obj) = row.as_object_mut() {
            obj.remove("pos");
            obj.remove("total");
        }
    }
    let mut result = json!({"rows":page,"total":total});
    if let Some(n) = next {
        result["before"] = json!(n);
    }
    Ok(result)
}

// 手机只投影当前页面。决定和审批按对话归属过滤，其他目标只交付页签上的数量。
fn phone_decisions(db: &Connection, goal: &str, data: &mut Value) -> Result<()> {
    let mut marks = json!({});
    for row in query(db,"WITH pending AS (
        SELECT d.id,m.goal_id FROM decisions d JOIN messages m ON d.message_id=m.id
        WHERE d.state='pending' AND d.kind<>'idea' AND m.group_id='core'
    ), items AS (
        SELECT goal_id FROM pending UNION ALL
        SELECT coalesce(json_extract(change,'$.goal_id'),'') FROM proposals p WHERE p.state='pending'
        AND NOT EXISTS(SELECT 1 FROM pending d WHERE d.id=json_extract(p.change,'$.decision.id'))
    ) SELECT goal_id,count(*) n FROM items GROUP BY goal_id",[])?{
        marks[field(&row,"goal_id")]=row["n"].clone();
    }
    data["marks"] = marks;
    let rows = decisions(db, Some(goal))?;
    let mut approval = crate::approval::summary(db)?;
    for field_name in ["pending", "history"] {
        approval[field_name].as_array_mut().unwrap().retain(|p| {
            field(p, "goal_id") == goal
                || p["decision_id"].is_string() && rows.iter().any(|d| d["id"] == p["decision_id"])
        });
    }
    data["decisions"] = json!(rows);
    data["approval"] = json!({"pending":approval["pending"],"history":approval["history"]});
    Ok(())
}

pub(crate) fn phone(db: &Connection, p: &Value) -> Result<Value> {
    if p["before"].is_number() {
        let (page, more, _) = messages(
            db,
            &json!({"goal_id":field(p,"goal_id"),"before":p["before"]}),
            None,
        )?;
        let mut data = json!({"messages":page,"has_more":more});
        scrub(&mut data);
        return Ok(data);
    }
    phone_delta(db, p, None)
}

// 首屏、切换页签和断线恢复时比对当前可见各类。平时只查涉及本页的类别，
// 同一读事务内直接带回差量，客户端无需再跑一次来回。摘要在脱敏之后计算。
pub(crate) fn phone_delta(db: &Connection, p: &Value, from: Option<i64>) -> Result<Value> {
    let goal = field(p, "goal_id");
    let live = p["live"] == true;
    let filter = field(p, "filter");
    let details = p["details"] == true;
    let cursor: i64 = db.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?;
    let first = from.is_none();
    let mut status = first;
    let (mut activity, mut work, mut choices, mut list) = (first, first, first, first);
    if let Some(prev) = from {
        let mut stmt =
            db.prepare("SELECT DISTINCT kind,goal_id,group_id FROM events WHERE seq>? AND seq<=?")?;
        let mut events = stmt.query(params![prev, cursor])?;
        while let Some(event) = events.next()? {
            let kind: String = event.get(0)?;
            let target: String = event.get(1)?;
            let group: String = event.get(2)?;
            let visible = if live {
                filter.is_empty() || filter == target
            } else {
                goal.is_empty() || goal == target
            };
            let family = kind.split('.').next().unwrap();
            if kind == "model.egress" {
                status = true;
                continue;
            }
            if family == "phone" {
                continue;
            }
            if matches!(
                family,
                "approval"
                    | "decision"
                    | "goal"
                    | "grant"
                    | "message"
                    | "basis"
                    | "correction"
                    | "control"
                    | "result"
                    | "task"
            ) {
                choices = true;
            }
            if family == "goal" || details || live && visible {
                list = true
            }
            if group == "core" && (!matches!(family, "receipt" | "command" | "usage" | "memory")) {
                work = true
            }
            if visible || matches!(family, "goal" | "member" | "group") && target.is_empty() {
                activity |= live
                    || !matches!(
                        family,
                        "command" | "usage" | "memory" | "worktree" | "version" | "config"
                    );
            }
        }
    }
    let mut data = json!({"human_name":crate::db::person(db)?});
    if status {
        data["model_warning"] = json!(crate::kernel::egress::warning(db)?);
    }
    let mut changed = Vec::<String>::new();
    let mut hashes = json!({});
    let after = p["after"].as_i64();
    if !live {
        let (page, more, _) = messages(db, &json!({"goal_id":goal}), after)?;
        if after.is_none() || !page.is_empty() {
            data["messages"] = json!(page);
            if after.is_some() {
                data["more_new"] = json!(more)
            } else {
                data["has_more"] = json!(more)
            }
            changed.push("messages".into());
        }
        if work {
            let mut rows = tasks(db, Some(goal))?;
            for task in &mut rows {
                task.as_object_mut().unwrap().retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "id" | "goal_id"
                            | "message_id"
                            | "member_id"
                            | "status"
                            | "updated_at"
                            | "work_mode"
                            | "work_remaining"
                            | "can_require_work"
                    )
                });
            }
            data["tasks"] = json!(rows);
        }
    }
    if choices {
        phone_decisions(db, goal, &mut data)?
    }
    if list {
        if live || details {
            let mut rows = goals(db)?;
            for row in &mut rows {
                row.as_object_mut().unwrap().retain(|k, _| {
                    matches!(k.as_str(), "id" | "name" | "rev" | "status")
                        || details && k == "progress"
                });
            }
            data["goals"] = json!(rows);
        } else {
            data["goals"] = json!(query(
                db,
                "SELECT id,name FROM goals ORDER BY id='e0-self',updated_at DESC,rowid DESC",
                []
            )?);
        }
    }
    if activity {
        if live {
            let mut cards = activity::cards(db, &activity::live(db, false, None)?)?;
            if !filter.is_empty() {
                cards.retain(|c| c["kind"] == "work" && c["goal_id"] == filter)
            }
            data["cards"] = json!(cards);
        } else {
            let mut active = activity::live(db, false, (!goal.is_empty()).then_some(goal))?;
            for row in &mut active {
                row.as_object_mut().unwrap().remove("output");
            }
            data["now"] = json!(active);
            let mut roles = json!({});
            for member in query(
                db,
                "SELECT id,role FROM members WHERE group_id='core' OR id IN (SELECT json_extract(value,'$.member_id') FROM json_each(?))",
                [data["now"].to_string()],
            )? {
                roles[field(&member, "id")] = member["role"].clone();
            }
            data["roles"] = roles;
        }
    }
    scrub(&mut data);
    for key in [
        "human_name",
        "model_warning",
        "tasks",
        "decisions",
        "approval",
        "marks",
        "goals",
        "cards",
        "now",
        "roles",
    ] {
        if data[key].is_null() {
            continue;
        }
        let hash = crate::db::sha(serde_json::to_vec(&data[key])?);
        if p["known"][key] == hash {
            data.as_object_mut().unwrap().remove(key);
        } else {
            hashes[key] = json!(hash);
            changed.push(key.to_owned());
        }
    }
    data["changed"] = json!(changed);
    data["known"] = hashes;
    data["cursor"] = json!(cursor);
    data["goal_id"] = json!(goal);
    Ok(data)
}

pub fn read(db: &Connection, input: &Value) -> Result<Value> {
    if input["kind"] == "flow" {
        let mut result = canvas::detail(db, crate::db::required(input, "task_id")?)?;
        scrub(&mut result);
        return Ok(result);
    }
    if input["kind"] == "checklist" {
        return crate::checklist::view(db, crate::db::required(input, "task_id")?);
    }
    if input["kind"] == "changes" {
        let mut result = collaboration::changes(db, input)?;
        scrub(&mut result);
        return Ok(result);
    }
    if input["kind"] == "handoffs" {
        let mut result = handoffs(db, input)?;
        scrub(&mut result);
        return Ok(result);
    }
    if input["kind"] == "activity" {
        return activity::page(db, input);
    }
    if input["kind"] == "attempts" {
        return collaboration::attempts(
            db,
            crate::db::required(input, "task_id")?,
            field(input, "goal_id"),
        );
    }
    if input["kind"] == "meter" {
        return crate::observer::meter(
            db,
            false,
            db.path().and_then(|p| std::path::Path::new(p).parent()),
        );
    }
    let goal = field(input, "goal_id");
    // 卡片可以查看另一个目标的修订和分工，消息仍按当前对话分页。
    let detail = match input.get("detail_goal_id") {
        Some(v) => v.as_str().context("详情目标编号应为字符串")?,
        None => goal,
    };
    let goals = goals(db)?;
    for id in [goal, detail] {
        ensure!(
            id.is_empty() || goals.iter().any(|g| g["id"] == id),
            "找不到目标"
        );
    }
    let s = one(
        db,
        "SELECT dataset,provider,model,effort,model_rev,default_grant,default_rev,follows_paused,
                coalesce((SELECT name FROM human_profile WHERE id=1),'') human_name,
                (SELECT coalesce(max(seq),0) FROM events) AS cursor
         FROM settings WHERE id=1",
        [],
    )?;
    let (messages, more, message_count) = messages(db, input, None)?;
    let mut revisions = query(
        db,
        "SELECT r.seq,r.goal_id,r.kind,r.rev,r.text,r.created_at,m.id AS message_id,
                m.goal_id AS conversation_id,nullif(r.member_id,'') AS member_id,r.withdrawn
         FROM revisions r LEFT JOIN messages m ON m.id=r.message_id AND m.group_id='core'
         WHERE r.goal_id=? ORDER BY r.seq DESC",
        [detail],
    )?;
    for r in &mut revisions {
        r["withdrawn"] = json!(r["withdrawn"] == 1);
        if r["kind"] == "grant" {
            r["grant"] = grant(&parsed(field(r, "text")))?;
            r["text"] = json!("");
        }
    }
    let mut artifacts = query(
        db,
        "SELECT a.id,a.goal_id,a.task_id,a.name,a.status,a.created_at,a.hash,a.member_id,
                nullif(a.supersedes,'') AS supersedes,
                nullif(a.evidence,'') AS evidence,nullif(a.message_id,'') AS message_id,
                m.goal_id AS conversation_id,(a.path<>'') AS file
         FROM artifacts a LEFT JOIN messages m ON m.id=a.message_id
         ORDER BY a.created_at DESC,a.rowid DESC",
        [],
    )?;
    for a in &mut artifacts {
        a["file"] = json!(a["file"] == 1);
    }
    let artifact = field(input, "artifact_id");
    if !artifact.is_empty() {
        let row = artifacts
            .iter_mut()
            .find(|a| a["id"] == artifact && a["goal_id"] == goal)
            .context("这份成果不在当前对话中")?;
        row["trace"] = json!(artifact_trace(db, field(row, "task_id"), artifact)?);
    }
    let handoffs = handoffs(db, &Value::Null)?;
    // 每家取最后一次保存的选择。切回任一页签时都用当前全局修订号保存。
    let mut model_choices = json!({});
    for choice in query(
        db,
        "SELECT json_extract(data,'$.provider') provider, json_extract(data,'$.model') model,
                json_extract(data,'$.effort') effort, ? rev
         FROM events WHERE seq IN (
             SELECT max(seq) FROM events WHERE task_id='' AND kind='model.selected'
             GROUP BY json_extract(data,'$.provider'))",
        [s["model_rev"].as_i64()],
    )? {
        let provider = field(&choice, "provider").to_owned();
        model_choices[provider] = choice;
    }
    // 成果详情只取关联证据，不能混入画布上其他任务的命令和输出。
    let collaboration = if artifact.is_empty() {
        Some(collaboration::read(db, goal, detail)?)
    } else {
        None
    };
    let mut view = json!({
      "model_warning":crate::kernel::egress::warning(db)?,
      "human_name":s["human_name"],"dataset":s["dataset"],"cursor":s["cursor"],"goal_id":goal,"version":crate::versions::summary(db)?,
      "default_grant":grant(&parsed(field(&s,"default_grant")))?,"default_rev":s["default_rev"],
      "model":{"provider":s["provider"],"model":s["model"],"effort":s["effort"],"rev":s["model_rev"]},
      "model_choices":model_choices,
      "messages":messages,"has_more":more,"message_count":message_count,"goals":goals,"goal_state":crate::goals::state(db,detail)?,"approval":crate::approval::summary(db)?,
      "problems":crate::problems::list(db)?,"problem_signals":crate::problems::signals(db)?,"collaboration":collaboration,"members":members(db)?,
      "login_waits":crate::queue::retry::login_waits(db)?, "tasks":tasks(db,None)?,"decisions":decisions(db,None)?,"notices":notices(db)?,"artifacts":artifacts,
      "revisions":revisions,"handoffs":handoffs["rows"],"handoff_count":handoffs["total"],"follows":follows(db)?,"follows_paused":s["follows_paused"]==1,
    });
    if input["scope"] == "workspace" && artifact.is_empty() {
        view["canvas"] = canvas::read(db)?;
    }
    scrub(&mut view);
    Ok(view)
}
