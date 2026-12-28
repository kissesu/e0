//! 版本、能力与效果按各自的原始凭据归集。观察不产生领取、调用或已读。
use super::*;

pub(super) fn versions(db: &Connection, input: &Value) -> Result<Value> {
    let goal = input["goal_id"].as_str();
    let version = crate::versions::summary(db)?;
    let versions = builds(db)?;
    let mut calls=rows(db,"SELECT r.release_id id,'version' kind,count(*) count,
            count(DISTINCT t.group_id) groups,count(DISTINCT nullif(t.goal_id,'')) goals,
            min(e.id) event_id
        FROM host.task_releases r JOIN host.tasks t ON t.id=r.task_id
        JOIN host.attempts a ON a.task_id=t.id
        JOIN timeline e ON e.seq=(SELECT min(z.seq) FROM timeline z WHERE z.attempt_id=a.id AND z.kind='accepted')
        WHERE (?1 IS NULL OR t.goal_id=?1) GROUP BY r.release_id", [goal])?;
    let sql=format!("{} SELECT ability_id id,'ability' kind,count(*) count,
        count(DISTINCT group_id) groups,count(DISTINCT nullif(goal_id,'')) goals,min(event_id) event_id,
        CASE WHEN count(*)=count(*) FILTER (WHERE choice='human') THEN count(*) END human_calls
        FROM confirmed WHERE (?1 IS NULL OR goal_id=?1) GROUP BY ability_id",abilities::CONFIRMED);
    let mut used = rows(db, &sql, [goal])?;
    used.append(&mut calls);
    let gains=rows(db,"SELECT t.id task_id,t.goal_id,t.title,'未知' contribution
        FROM host.tasks t WHERE t.state='done' AND (?1 IS NULL OR t.goal_id=?1)
          AND EXISTS(SELECT 1 FROM host.events e JOIN host.artifacts a ON a.id=json_extract(e.data,'$.artifact')
            AND a.task_id=e.task_id AND a.status='已验证' AND a.hash=json_extract(e.data,'$.candidate.hash')
            WHERE e.task_id=t.id AND e.kind='verification.submitted' AND json_extract(e.data,'$.verdict')='supported'
                AND json_extract(e.data,'$.stale')=0 AND NOT EXISTS(SELECT 1 FROM host.artifacts b WHERE b.supersedes=a.id))
        ORDER BY t.updated_at DESC",[goal])?;
    let mut deliveries = rows(
        db,
        "SELECT '成果' kind,a.id,a.name,a.status text,e.id event_id FROM host.artifacts a
        JOIN host.events e ON e.task_id=a.task_id AND e.kind='artifact.created'
            AND json_extract(e.data,'$.artifact_id')=a.id
        WHERE (?1 IS NULL OR a.goal_id=?1) AND a.status='已验证'
          AND NOT EXISTS(SELECT 1 FROM host.artifacts b WHERE b.supersedes=a.id)
        ORDER BY a.created_at DESC",
        [goal],
    )?;
    for row in rows(db,"SELECT '能力' kind,a.id,a.id ability_id,a.name,'已接入' text,s.id event_id FROM host.abilities a
           JOIN host.ability_selections s ON s.ability_id=a.id AND s.state='active'
             AND s.seq=(SELECT max(seq) FROM host.ability_selections WHERE family=a.family)
           WHERE (?1 IS NULL OR a.goal_id=?1) ORDER BY s.seq DESC",[goal])? {
        deliveries.push(row)
    }
    let usage = rows(
        db,
        "WITH usage AS (
            SELECT e.at, CASE WHEN json_type(e.data,'$.usage.delta.totalTokens')='integer'
              AND json_extract(e.data,'$.usage.delta.totalTokens')>=0
              THEN json_extract(e.data,'$.usage.delta.totalTokens') END tokens
            FROM host.events e WHERE e.kind='usage' AND (?1 IS NULL OR e.goal_id=?1)
            UNION ALL
            SELECT e.at, NULL FROM host.events e WHERE e.kind='accepted' AND (?1 IS NULL OR e.goal_id=?1)
              AND NOT EXISTS(SELECT 1 FROM host.events x WHERE x.attempt_id=e.attempt_id AND x.kind='usage')
        ) SELECT unixepoch(at/1000,'unixepoch','localtime','start of day','utc')*1000 at,
            CASE WHEN count(tokens)=count(*) THEN sum(tokens) END tokens,
            CASE WHEN count(tokens)<count(*) THEN sum(tokens) END reported,
            count(*)-count(tokens) missing
        FROM usage GROUP BY 1 ORDER BY 1",
        [goal],
    )?;
    let waits=db.query_row("SELECT count(*) FROM host.events WHERE kind='task.waiting'
        AND json_extract(data,'$.code') IN ('quota','usageLimitExceeded','rateLimitExceeded','server_overloaded')
        AND (?1 IS NULL OR goal_id=?1)",[goal],|r|r.get::<_,i64>(0))?;
    Ok(clean(
        json!({"version":version,"versions":versions,"calls":used,"gains":gains,"deliveries":deliveries,
        "usage":usage,"waits":waits,"comparisons":[]}),
    ))
}

fn builds(db: &Connection) -> Result<Vec<Value>> {
    let mut out=rows(db,"WITH changes AS (
        SELECT c.*,lead(c.at) OVER(ORDER BY seq) until
        FROM host.release_choices c
      ) SELECT r.id,CASE WHEN a.name IS NULL THEN c.reason ELSE
           (CASE WHEN s.state='disabled' THEN '暂停' WHEN s.state='deprecated' THEN '弃用'
              WHEN EXISTS(SELECT 1 FROM host.ability_selections old WHERE old.ability_id=s.ability_id AND old.seq<s.seq)
                THEN '恢复' ELSE '接入' END) || '「' || a.name || '」 · ' || c.reason END text,
        c.event_id,c.at AS 'from',c.until AS 'to',
        CASE WHEN c.until IS NULL THEN '后续默认使用' ELSE '保留对照' END status,
        json_extract(r.manifest,'$.build') build,
        CASE WHEN c.task_id<>'' THEN t.group_id END group_id,
        CASE WHEN c.task_id='' THEN '本机程序' ELSE c.member_id END source,
        CASE WHEN c.task_id<>'' THEN '已核对能力修订'
             WHEN EXISTS(SELECT 1 FROM host.release_loads l WHERE l.event_id=c.cause) THEN '程序握手通过'
             ELSE '本机执行' END verification
      FROM changes c JOIN host.releases r ON r.id=c.release_id LEFT JOIN host.tasks t ON t.id=c.task_id
      LEFT JOIN host.ability_selections s ON s.id=c.cause
      LEFT JOIN host.abilities a ON a.id=s.ability_id
      ORDER BY c.seq DESC",[])?;
    let failed=rows(db,"SELECT e.id event_id,coalesce(nullif(substr(json_extract(e.data,'$.manifest.build'),1,16),''),e.id) id,
        coalesce(nullif(json_extract(e.data,'$.evidence.reason'),''),'未能完成版本核对') text,
        '验证失败' status,'未启用' verification,json_extract(e.data,'$.manifest.build') build
        FROM host.events e WHERE e.kind='version.failed' ORDER BY e.seq DESC",[])?;
    out.extend(failed);
    Ok(out)
}

// 候选、被替代、被推翻的版本同样保留。复用交付端的证据筛选，不把推测的签收写成实际使用。
pub(super) fn outputs(db: &Connection, input: &Value) -> Result<Value> {
    let goal = input["goal_id"].as_str();
    let selected = optional(input, "artifact_id");
    let mut list=rows(db,"SELECT a.id,a.goal_id,a.task_id,a.name,a.status,a.created_at,a.hash,a.member_id,
        nullif(a.supersedes,'') supersedes,nullif(a.message_id,'') message_id,m.goal_id conversation_id
        FROM host.artifacts a LEFT JOIN host.messages m ON m.id=a.message_id
        WHERE (?1 IS NULL OR a.goal_id=?1) AND (?2 IS NULL OR a.task_id=?2)
        ORDER BY a.created_at DESC,a.rowid DESC",params![goal,optional(input,"task_id")])?;
    let mut uses = Vec::new();
    if let Some(id) = selected
        && db.query_row(
            "SELECT json_extract(body,'$.details') FROM host.approval_policy WHERE kind='monitor'",
            [],
            |r| r.get::<_, bool>(0),
        )?
        && let Some(a) = list.iter_mut().find(|a| a["id"] == id)
    {
        a["trace"] = crate::view::artifact_trace(db, field(a, "task_id"), id)?.into();
        uses=rows(db,"SELECT e.id,e.at,e.member_id,e.task_id,e.kind FROM timeline t JOIN host.events e ON e.id=t.id AND e.seq=t.seq
          WHERE e.goal_id=?2 AND ((e.kind='message.received' AND t.message_id IN (SELECT l.message_id FROM host.message_links l WHERE l.object_id=?1))
            OR (e.kind IN ('capability.called','group.retained','board.result','record.read')
             AND (json_extract(e.data,'$.artifact')=?1 OR json_extract(e.data,'$.artifact_id')=?1 OR e.read_of=?1))) ORDER BY e.seq DESC",
          params![id,field(a,"goal_id")])?;
    }
    Ok(clean(json!({"artifacts":list,"uses":uses})))
}
