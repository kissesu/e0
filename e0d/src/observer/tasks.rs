//! 任务状态以宿主当前快照为准。历史归属只沿实际尝试和事件取，不按同群推测成员参与。
use super::*;
use rusqlite::{params_from_iter, types::Value as Arg};
use std::collections::HashMap;

pub(super) fn members(
    db: &Connection,
    group: &str,
    task: Option<&str>,
    to: Option<i64>,
) -> Result<Vec<Value>> {
    rows(db,"SELECT m.id,m.name,m.role,nullif(m.checks,'') checks,nullif(m.checks,'') target,
       CASE WHEN ?3 IS NOT NULL THEN '未知' ELSE CASE m.status WHEN 'paused' THEN '已暂停' WHEN 'disabled' THEN '已停用'
       ELSE CASE WHEN EXISTS(SELECT 1 FROM host.jobs j JOIN host.tasks t ON t.id=j.task_id
             WHERE j.member_id=m.id AND j.state IN ('claimed','running') AND t.rev=j.rev AND t.state='running')
                THEN '工作中' ELSE '可接手' END END END status
       FROM host.members m WHERE m.group_id=?1 AND (?3 IS NULL OR m.created_at<=?3) AND (?2 IS NULL OR
           m.id IN (SELECT member_id FROM host.attempts WHERE task_id=?2
                 UNION SELECT member_id FROM timeline WHERE task_id=?2 AND kind IN ('task.claimed','receipt','personal.run','personal.message','message.delivered','member.operation')))
       ORDER BY m.rowid",params![group,task,to])
}

const TASKS:&str="SELECT t.rowid position,t.id,t.goal_id,
   CASE WHEN t.origin='group' THEN coalesce((SELECT CASE j.kind
         WHEN 'group_message' THEN '处理来自'||g.name||'的直接消息'
         WHEN 'board' THEN '查看'||g.name||'的消息板通知'
         WHEN 'board_claim' THEN '接手'||g.name||'发布的工作' END
       FROM host.jobs j JOIN host.tasks orig ON orig.id=t.parent_id JOIN host.groups g ON g.id=orig.group_id
       WHERE j.task_id=t.id ORDER BY j.rowid LIMIT 1),t.title) ELSE t.title END title,
   t.group_id,t.member_id,t.parent_id,t.flow_id,
   t.created_at,t.updated_at,t.rev,t.goal_rev,t.source,t.origin,t.cleaned,nullif(t.build,'') build,
   CASE WHEN t.public=1 AND t.state<>'stopped' THEN
     CASE bp.state WHEN 'pending' THEN '待接手' WHEN 'claimed' THEN '已接手' WHEN 'result' THEN '有结果'
         WHEN 'verified' THEN '已验证' ELSE '结果未知' END
     WHEN t.state='waiting' AND t.progress='等待委派结果' THEN '执行中'
     ELSE CASE t.state WHEN 'queued' THEN '待接手' WHEN 'claimed' THEN '已接手'
     WHEN 'running' THEN CASE WHEN t.progress='已接手' THEN '已接手' WHEN m.role IN ('ve','ch') THEN '复核中' ELSE '执行中' END
     WHEN 'waiting' THEN '等待资源' WHEN 'stopped' THEN '已取消' WHEN 'done' THEN '已完成'
     WHEN 'failed' THEN '确认失败' ELSE '结果未知' END END status
    FROM host.tasks t LEFT JOIN host.members m ON m.id=t.member_id
    LEFT JOIN host.board_public bp ON bp.public_task=t.id";

fn counts(db: &Connection, tasks: &mut [Value]) -> Result<()> {
    let ids = tasks.iter().map(|t| field(t, "id")).collect::<Vec<_>>();
    let by_task=rows(db,"WITH actions AS (
         SELECT t.task_id,t.attempt_id,coalesce(nullif(t.action_id,''),t.id) action,
                max(t.phase='completed' AND e.id IS NOT NULL) seen,
                max(t.phase='completed' AND json_extract(e.data,'$.late') IS NOT 1 AND
                  (json_extract(e.data,'$.item.status') IN ('failed','declined','denied')
                   OR json_extract(e.data,'$.item.exitCode') IS NOT NULL
                   OR (json_extract(e.data,'$.item.status')='completed' AND
                     (json_extract(e.data,'$.item.type')<>'commandExecution' OR (
                         json_extract(e.data,'$.provider')='claude' AND json_extract(e.data,'$.item.tool_use_id')<>''
                         AND json_extract(e.data,'$.item.success')=1 AND json_extract(e.data,'$.item.isError')=0))))) resolved
         FROM timeline t LEFT JOIN host.events e ON t.seq=e.seq AND t.id=e.id
         WHERE t.kind='receipt' AND t.task_id<>'' AND t.task_id IN (SELECT value FROM json_each(?))
           AND coalesce(json_extract(e.data,'$.item.type'),'')<>'reasoning'
         GROUP BY 1,2,3)
       SELECT task_id,count(*) action_count,sum(coalesce(seen,0)) receipt_count,
          count(*) FILTER (WHERE coalesce(resolved,0)=0) unknown_count FROM actions GROUP BY task_id",
       [json!(ids).to_string()])?.into_iter().map(|v|(field(&v,"task_id").to_owned(),v)).collect::<HashMap<_,_>>();
    for task in tasks {
        let counts = by_task.get(field(task, "id"));
        for k in ["action_count", "receipt_count", "unknown_count"] {
            task[k] = counts.map(|c| c[k].clone()).unwrap_or(json!(0));
        }
        task["title"] = redact(field(task, "title")).into();
    }
    Ok(())
}

fn evidence(db: &Connection, task: &Value, out: &mut Value) -> Result<()> {
    let id = field(task, "id");
    let group = field(task, "group_id");
    let source = field(task, "source");
    if group == "core" {
        if let Some(m) = timeline::message(db, source)? {
            out["source_message"] = m;
        }
        let original:String=db.query_row("SELECT id FROM host.messages WHERE task_id=? AND group_id='core' AND role='human' ORDER BY seq LIMIT 1",
             [id],|r|r.get(0)).optional()?.unwrap_or_else(||source.to_owned());
        if let Some(m) = timeline::message(db, &original)? {
            out["original_message"] = m;
        }
    }
    let mut children = rows(
        db,
        &format!("{TASKS} WHERE t.parent_id=? ORDER BY t.rowid"),
        [id],
    )?;
    counts(db, &mut children)?;
    out["children"] = children.into();
    out["participants"] = members(db, group, Some(id), None)?.into();
    out["artifacts"] = rows(
        db,
        "SELECT id,name,hash,status,member_id,nullif(message_id,'') message_id,
              nullif(supersedes,'') supersedes FROM host.artifacts WHERE task_id=? ORDER BY rowid",
        [id],
    )?
    .into();
    let mut attempts=rows(db,"SELECT id,member_id,created_at,ended_at completed_at,state,build,provider,model,effort,rev,usage
        FROM host.attempts WHERE task_id=? ORDER BY rowid",[id])?;
    // Codex 同一尝试可上报多次增量，attempts.usage 仅为最后一帧，不能叠加线程累计值。
    let mut frames = HashMap::<String, Vec<Value>>::new();
    for r in rows(
        db,
        "SELECT e.attempt_id,e.data FROM timeline t JOIN host.events e ON e.seq=t.seq AND e.id=t.id
        WHERE t.task_id=? AND t.kind='usage' AND t.attempt_id<>'' ORDER BY t.seq",
        [id],
    )? {
        let data = parsed(field(&r, "data"));
        if data["usage"].is_object() {
            frames
                .entry(field(&r, "attempt_id").to_owned())
                .or_default()
                .push(data["usage"].clone());
        }
    }
    let mut usage = json!({});
    for attempt in &mut attempts {
        let mut observed = json!({});
        let reports = frames
            .remove(field(attempt, "id"))
            .unwrap_or_else(|| vec![parsed(field(attempt, "usage"))]);
        for payload in reports {
            let delta = payload.get("delta").unwrap_or(&payload);
            for (key, alias) in [
                ("input_tokens", "inputTokens"),
                ("output_tokens", "outputTokens"),
                ("total_tokens", "totalTokens"),
            ] {
                if let Some(n) = delta[key].as_u64().or_else(|| delta[alias].as_u64()) {
                    observed[key] = observed[key]
                        .as_u64()
                        .unwrap_or_default()
                        .saturating_add(n)
                        .into();
                    usage[key] = usage[key]
                        .as_u64()
                        .unwrap_or_default()
                        .saturating_add(n)
                        .into();
                }
            }
        }
        attempt["usage"] = observed;
    }
    if usage != json!({}) {
        usage["reported_attempts"] =
            json!(attempts.iter().filter(|a| a["usage"] != json!({})).count());
        usage["attempts"] = json!(attempts.len());
        out["usage"] = usage;
    }
    out["attempts"] = attempts.into();
    out["turns"] = db
        .query_row(
            "SELECT count(*) FROM timeline WHERE task_id=? AND kind='accepted'",
            [id],
            |r| r.get::<_, i64>(0),
        )?
        .into();
    out["actions"] = db.query_row("SELECT count(*) FROM (SELECT DISTINCT t.attempt_id,coalesce(nullif(t.action_id,''),t.id)
      FROM timeline t JOIN host.events e ON t.id=e.id AND t.seq=e.seq WHERE t.task_id=? AND t.kind='receipt'
      AND coalesce(json_extract(e.data,'$.item.type'),'') NOT IN ('reasoning','agentMessage'))",[id],|r|r.get::<_,i64>(0))?.into();
    out["recurrences"]=db.query_row("SELECT count(*) FROM timeline t JOIN host.events c ON t.seq=c.seq WHERE t.kind='result.correction'
        AND json_extract(c.data,'$.previous') IN (SELECT id FROM timeline WHERE task_id=? AND kind='result.correction')",
        [id],|r|r.get::<_,i64>(0))?.into();
    Ok(())
}

pub(super) fn read(db: &Connection, input: &Value) -> Result<Value> {
    let mut predicates = vec!["1"];
    let mut bind = Vec::new();
    for (k, column) in [
        ("goal_id", "t.goal_id=?"),
        ("group_id", "t.group_id=?"),
        ("task_id", "t.id=?"),
        ("member_id", "t.member_id=?"),
    ] {
        if let Some(s) = input[k].as_str() {
            predicates.push(column);
            bind.push(Arg::Text(s.to_owned()));
        }
    }
    for (k, column) in [("from", "t.updated_at>=?"), ("to", "t.created_at<=?")] {
        if let Some(v) = input[k].as_i64() {
            predicates.push(column);
            bind.push(Arg::Integer(v));
        }
    }
    if let Some(term) = optional(input, "query") {
        predicates.push("instr(lower(t.title||' '||t.id||' '||t.member_id||' '||t.group_id||' '||t.flow_id),lower(?))>0");
        bind.push(Arg::Text(term.to_owned()));
    }
    let total: i64 = db.query_row(
        &format!(
            "SELECT count(*) FROM host.tasks t WHERE {}",
            predicates.join(" AND ")
        ),
        params_from_iter(&bind),
        |r| r.get(0),
    )?;
    let mut order = "DESC";
    for (key, column) in [("after", "t.rowid>?"), ("before", "t.rowid<?")] {
        if let Some(v) = input[key].as_i64() {
            predicates.push(column);
            bind.push(Arg::Integer(v));
            if key == "after" {
                order = "ASC";
            }
        }
    }
    let size = page_size(input)? as usize;
    let mut list = rows(
        db,
        &format!(
            "{TASKS} WHERE {} ORDER BY t.rowid {order} LIMIT {}",
            predicates.join(" AND "),
            size + 1
        ),
        params_from_iter(&bind),
    )?;
    let mut out = json!({"total":total,"has_more":list.len()>size});
    list.truncate(size);
    counts(db, &mut list)?;
    if let Some(item) = list.last() {
        out["next"] = item["position"].clone();
    }
    if input.get("task_id").is_some()
        && let Some(t) = list.first()
    {
        evidence(db, t, &mut out)?;
        if db.query_row(
            "SELECT json_extract(body,'$.details') FROM host.approval_policy WHERE kind='monitor'",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            let extra = one(
                db,
                "SELECT worktree,progress FROM host.tasks WHERE id=?",
                [field(t, "id")],
            )?;
            for k in ["worktree", "progress"] {
                list[0][k] = extra[k].clone();
            }
        }
    }
    out["tasks"] = list.into();
    Ok(clean(out))
}
