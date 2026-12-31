//! 只投影工作区画布与右侧卡片需要的事实。原生会话标识、账号、原始调用参数不出库。
use super::*;
use rusqlite::params_from_iter;

// 确认记录沿用提议中本人可见的说明。只取标题所需字段，不返回改动原文和签名材料。
const CHANGE_SOURCE: &str = "events e LEFT JOIN proposals p
    ON e.kind IN ('approval.proposed','approval.applied','approval.rejected')
    AND p.id=json_extract(e.data,'$.proposal_id')";
const CHANGE_FIELDS: &str = "e.id,e.at,e.kind,e.goal_id,e.task_id,e.member_id,e.group_id,
    (SELECT name FROM groups WHERE id=e.group_id) group_name,
    p.reason reason,p.kind proposal_kind";
const CHANGE_KINDS: &str =
    "(e.kind GLOB 'goal.*' OR e.kind GLOB 'group.*' OR e.kind GLOB 'config.*'
    OR e.kind GLOB 'member.*' OR e.kind GLOB 'follow.*' OR e.kind GLOB 'approval.*'
    OR e.kind GLOB 'improvement.*' OR e.kind GLOB 'health.*' OR e.kind GLOB 'model.*'
    OR e.kind GLOB 'grant.*' OR e.kind GLOB 'release.*')";

// 卡片按需查询。范围与查找先于计数和分页，明细与首页预览都只读公开的摘要和定位字段。
pub(super) fn changes(db: &Connection, input: &Value) -> Result<Value> {
    let mut filter = CHANGE_KINDS.to_owned();
    let mut args = Vec::<rusqlite::types::Value>::new();
    for key in ["goal_id", "group_id", "member_id", "task_id"] {
        if let Some(id) = input[key].as_str() {
            filter.push_str(&format!(" AND e.{key}=?"));
            args.push(id.to_owned().into());
        }
    }
    if input["human"] == true {
        filter.push_str(" AND (e.member_id='human' OR e.kind GLOB 'approval.*')");
    }
    let category = field(input, "category");
    if !category.is_empty() {
        filter.push_str(" AND substr(e.kind,1,instr(e.kind,'.')-1)=?");
        args.push(category.to_owned().into());
    }
    let term = field(input, "query").trim();
    if !term.is_empty() {
        // 中文标题和分类来自工作区的同一份字典，字符按原样匹配，百分号和下划线不是通配符。
        filter.push_str(
            " AND (instr(lower(e.id||' '||e.kind||' '||e.member_id||' '||
            coalesce((SELECT name FROM goals WHERE id=e.goal_id),'')||' '||
            coalesce((SELECT name FROM groups WHERE id=e.group_id),'')||' '||coalesce(p.reason,'')||' '||
            strftime('%m-%d %H:%M',e.at/1000,'unixepoch','localtime')),lower(?))>0
            OR e.kind IN (SELECT value FROM json_each(?))
            OR substr(e.kind,1,instr(e.kind,'.')-1) IN (SELECT value FROM json_each(?)))",
        );
        args.push(term.to_owned().into());
        let keys = input["matching_kinds"].to_string();
        args.push(keys.clone().into());
        args.push(keys.into());
    }
    let source = if term.is_empty() {
        "events e"
    } else {
        CHANGE_SOURCE
    };
    let total = db.query_row(
        &format!("SELECT count(*) FROM {source} WHERE {filter}"),
        params_from_iter(&args),
        |row| row.get::<_, i64>(0),
    )?;
    if total == 0 || input["count_only"] == true {
        return Ok(json!({"total":total,"rows":[]}));
    }
    args.push(input["before"].as_i64().unwrap_or(i64::MAX).into());
    args.push(((PAGE + 1) as i64).into());
    let mut rows = query(
        db,
        &format!(
            "SELECT {CHANGE_FIELDS},e.seq FROM {CHANGE_SOURCE} WHERE {filter} AND e.seq<?
            ORDER BY e.seq DESC LIMIT ?"
        ),
        params_from_iter(&args),
    )?;
    let mut result = json!({"total":total});
    if rows.len() > PAGE {
        rows.pop();
        result["before"] = rows[PAGE - 1]["seq"].clone();
    }
    for row in &mut rows {
        if let Some(fields) = row.as_object_mut() {
            fields.remove("seq");
        }
    }
    result["rows"] = Value::Array(rows);
    Ok(result)
}

pub(super) fn read(db: &Connection, goal: &str, detail: &str) -> Result<Value> {
    let (active, feed) = activity::desktop(db)?;
    let cards = activity::cards(db, &active)?;
    let links = activity::links(db, &active)?;
    let groups=query(db, "WITH phases AS (
        SELECT coalesce(json_extract(data,'$.group_id'),group_id) gid,
          max(at) FILTER(WHERE kind='group.delivered') delivered_at,
          max(at) FILTER(WHERE kind='group.retained') retained_at,
          max(at) FILTER(WHERE kind='group.cleanup_started') cleanup_at,
          max(at) FILTER(WHERE kind='group.released') released_at,
          max(at) FILTER(WHERE kind='group.released' AND json_extract(data,'$.verified')=1) verified_at
        FROM events WHERE kind IN ('group.delivered','group.retained','group.cleanup_started','group.released') GROUP BY gid
      ), counts AS (
        SELECT group_id,count(*) total,count(*) FILTER (WHERE state='done') done,
        count(*) FILTER (WHERE state IN ('running','queued')) active,
        count(*) FILTER (WHERE state='waiting') waiting
        FROM tasks GROUP BY group_id)
        SELECT g.id,g.name,g.kind,g.goal_id,g.mission,g.exit_when,g.creator,g.status,g.temporary,g.created_at,g.workspace,
            p.delivered_at,p.retained_at,p.cleanup_at,p.verified_at,
            coalesce(p.released_at,CASE WHEN l.stage='released' THEN l.updated_at END) released_at,
            CASE WHEN g.status='released' THEN l.reason END release_reason,
            coalesce(c.total,0) total,coalesce(c.done,0) done,coalesce(c.active,0) active,coalesce(c.waiting,0) waiting
        FROM groups g LEFT JOIN counts c ON c.group_id=g.id LEFT JOIN phases p ON p.gid=g.id
        LEFT JOIN group_lifecycle l ON l.group_id=g.id WHERE g.kind<>'core' ORDER BY g.created_at,g.workspace,g.rowid",[])?;
    // 其他群的任务仅提供工作目录、状态与执行快照。私有请求和交接原文留在原来的读取边界内。
    let assignments=query(db,"SELECT t.id,t.goal_id,t.group_id,t.member_id,t.rev,t.public,t.goal_rev,
        t.created_at,t.updated_at,t.resume_at,t.provider,t.model,t.effort,
        CASE WHEN t.public=1 THEN '消息板上的待接手工作' ELSE t.title END title,
        CASE t.state WHEN 'queued' THEN '待接手'
            WHEN 'running' THEN '执行中' WHEN 'waiting' THEN '等待资源' WHEN 'stopped' THEN '已取消'
            WHEN 'done' THEN '已完成' WHEN 'failed' THEN '确认失败' ELSE '结果未知' END status
        FROM tasks t WHERE t.goal_id IN (?,?) AND (t.group_id<>'core' OR t.public=1 OR t.origin IN ('group','board'))
        ORDER BY t.updated_at DESC,t.rowid DESC",[goal,detail])?;
    let roster = query(
        db,
        "SELECT id,role,name,group_id,checks target,status FROM members WHERE group_id<>'core' ORDER BY rowid",
        [],
    )?;
    let sessions=query(db,"WITH latest AS (
        SELECT member_id,provider,session_id,session_goal,max(rowid) last FROM attempts
        WHERE ephemeral=0 AND session_id<>'' GROUP BY member_id,provider,session_id,session_goal)
        SELECT s.member_id,s.goal_id,s.provider,s.compact,s.updated_at,
            CASE WHEN length(s.session_id)>12 THEN substr(s.session_id,1,6)||'…'||substr(s.session_id,-4) END short_id,
            json_extract(a.usage,'$.last.totalTokens') tokens,json_extract(a.usage,'$.modelContextWindow') capacity
        FROM sessions s JOIN members m ON s.member_id=m.id
        LEFT JOIN latest l ON l.member_id=s.member_id AND l.provider=s.provider AND l.session_id=s.session_id AND l.session_goal=s.goal_id
        LEFT JOIN attempts a ON a.rowid=l.last WHERE m.group_id='core' ORDER BY s.updated_at DESC",[])?;
    let mut runs=query(db,"SELECT a.member_id,a.session_goal goal_id,a.provider,a.identity,
             json_extract(r.data,'$.model') model,json_extract(r.data,'$.effort') effort,a.created_at,a.state,
             a.ended_at,a.task_id,t.title,t.progress,a.provider requested_provider,a.model requested_model,a.effort requested_effort,
             a.ephemeral
        FROM attempts a JOIN members m ON a.member_id=m.id JOIN tasks t ON t.id=a.task_id
        LEFT JOIN events r ON r.seq=(SELECT e.seq FROM events e WHERE e.attempt_id=a.id
            AND e.kind=CASE WHEN a.provider='claude' THEN 'accepted' ELSE 'session' END
            AND json_extract(e.data,'$.late') IS NOT 1 ORDER BY e.seq DESC LIMIT 1)
        WHERE m.group_id='core' ORDER BY a.rowid DESC LIMIT 100",[])?;
    for run in &mut runs {
        if let Some(identity) = run.as_object_mut().and_then(|row| row.remove("identity"))
            && let Some(id) = identity.as_str().filter(|id| !id.is_empty())
        {
            run["account_tag"] = json!(&crate::db::sha(id)[..8]);
        }
    }
    let health=query(db,"WITH sample AS (SELECT * FROM health_checks ORDER BY at DESC LIMIT 100)
        SELECT h.message_id,h.goal_id,h.at,h.response_ms,h.review,j.member_id checker,
          (SELECT e.kind FROM events e WHERE e.task_id=j.task_id AND e.kind IN ('health.reviewed','health.inconclusive')
            AND json_extract(e.data,'$.job_id')=h.review ORDER BY e.seq DESC LIMIT 1) result,
          (SELECT group_concat(p.code) FROM problem_signals p WHERE p.receipt=h.receipt) anomalies
        FROM sample h LEFT JOIN jobs j ON j.id=h.review ORDER BY h.at DESC",[])?;
    let changes = query(
        db,
        &format!(
            "SELECT {CHANGE_FIELDS} FROM {CHANGE_SOURCE} WHERE {CHANGE_KINDS} ORDER BY e.seq DESC LIMIT 100"
        ),
        [],
    )?;
    let counts=one(db,"SELECT (SELECT count(*) FROM problem_signals) received,
        (SELECT count(*) FROM problems) clusters,
        (SELECT count(*) FROM problems WHERE goal_id='e0-self') opened,
        (SELECT count(*) FROM problem_signals WHERE created_at>=strftime('%s','now','localtime','start of day','utc')*1000) today",[])?;
    Ok(
        json!({"now":active,"feed":feed,"cards":cards,"links":links,"groups":groups,"assignments":assignments,"roster":roster,"sessions":sessions,"runs":runs,"health":health,"changes":changes,"signals":counts}),
    )
}

// 只在打开任务时查回执。以动作号去重，同一动作的开始、更新和完成只计一次。
pub(super) fn attempts(db: &Connection, task: &str, goal: &str) -> Result<Value> {
    let tries=query(db,"SELECT a.id,a.member_id,a.created_at,a.ended_at,a.state,a.rev,a.provider,a.model,a.effort,
        (SELECT count(DISTINCT e.action_id) FROM events e WHERE e.attempt_id=a.id AND e.kind='receipt'
            AND e.action_id<>'' AND json_extract(e.data,'$.item.type') NOT IN ('reasoning','thinking','agentMessage')) actions,
        (SELECT count(*) FROM events e WHERE e.attempt_id=a.id AND e.kind='accepted') turns
        FROM attempts a JOIN tasks t ON a.task_id=t.id WHERE t.id=? AND t.goal_id=? ORDER BY a.rowid DESC",params![task,goal])?;
    Ok(json!(tries))
}
