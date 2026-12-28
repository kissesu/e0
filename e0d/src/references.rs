//! 引用只来自业务库，标注留在监控侧。收件时重新核对目标、版本和对象归属。
use crate::db::*;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;

// 只交给核心群定位所需的字段。记录正文仍通过原有的成员可见性核对。
const OBJECT: &str = "
SELECT '任务' kind, json_object('名称',CASE WHEN group_id='core' AND public=0 AND origin NOT IN ('group','board') THEN title END,'修订',rev,'目标版本',goal_rev,'状态',state,'群',group_id,'起点',source) summary
 FROM tasks WHERE id=?1 AND goal_id=?2
UNION ALL SELECT '流程', json_object('任务',id,'群',group_id) FROM tasks WHERE flow_id=?1 AND goal_id=?2
UNION ALL SELECT '成果', json_object('名称',name,'摘要',hash,'任务',task_id,'状态',status)
 FROM artifacts WHERE id=?1 AND goal_id=?2
UNION ALL SELECT '目标', json_object('名称',name,'目标版本',goal_rev) FROM goals WHERE id=?1 AND id=?2
UNION ALL SELECT '消息',json_object('任务',m.task_id,'作者',m.member_id)
 FROM messages m WHERE m.id=?1 AND m.group_id='core' AND (m.goal_id=?2 OR
 (m.goal_id='' AND EXISTS(SELECT 1 FROM tasks t WHERE t.id=m.task_id AND t.goal_id=?2)))
UNION ALL SELECT '决定',json_object('任务',task_id,'消息',message_id,'状态',state)
 FROM decisions WHERE id=?1 AND goal_id=?2
UNION ALL SELECT '提议',json_object('类别',kind,'状态',state) FROM proposals
 WHERE id=?1 AND coalesce(json_extract(change,'$.goal_id'),'')=?2
UNION ALL SELECT '群',json_object('名称',name,'状态',status) FROM groups WHERE id=?1 AND (goal_id=?2 OR id='core')
UNION ALL SELECT '成员',json_object('群',g.id,'成员',m.name) FROM members m JOIN groups g ON g.id=m.group_id
 WHERE m.id=?1 AND (g.goal_id=?2 OR g.id='core')
UNION ALL SELECT '帖子',json_object('类型',type,'发帖群',group_id,'根帖',root_post)
 FROM board_posts WHERE id=?1 AND goal_id=?2
UNION ALL SELECT '群间消息',json_object('发送群',from_group,'接收群',to_group,'帖子',post_id)
 FROM group_messages WHERE id=?1 AND goal_id=?2
UNION ALL SELECT '群间消息',json_object('发送群',json_extract(data,'$.from_group'),'接收群',json_extract(data,'$.to_group'))
 FROM events WHERE kind='group.message' AND json_extract(data,'$.message_id')=?1 AND goal_id=?2
UNION ALL SELECT '尝试',json_object('任务',t.id,'状态',a.state,'成员',a.member_id)
 FROM attempts a JOIN tasks t ON t.id=a.task_id WHERE a.id=?1 AND t.goal_id=?2
UNION ALL SELECT '事件',json_object('任务',e.task_id,'类别',e.kind,'动作',e.action_id,'成员',e.member_id,'序号',e.seq)
 FROM events e WHERE e.id=?1 AND (e.goal_id=?2 OR (e.goal_id='' AND
 EXISTS(SELECT 1 FROM tasks t WHERE t.id=e.task_id AND t.goal_id=?2)))
UNION ALL SELECT '动作',json_object('任务',e.task_id,'事件',e.id,'成员',e.member_id,'类别',e.kind)
 FROM events e WHERE e.action_id<>'' AND e.action_id=?1 AND (e.goal_id=?2 OR (e.goal_id='' AND
 EXISTS(SELECT 1 FROM tasks t WHERE t.id=e.task_id AND t.goal_id=?2)))
LIMIT 1";

fn resolve(db: &Connection, p: &Value) -> Result<Vec<Value>> {
    let Some(refs) = p.get("references") else {
        return Ok(Vec::new());
    };
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for value in refs.as_array().context("引用应为一组对象编号")? {
        let key = value
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .context("引用编号无效")?;
        if !seen.insert(key) {
            continue;
        }
        let row = one(db, OBJECT, params![key, field(p, "goal_id")])
            .context("引用不存在或不属于当前目标")?;
        result.push(
            json!({"id":key,"kind":row["kind"],"details":clean(parsed(field(&row,"summary")))}),
        );
    }
    Ok(result)
}

pub fn discussion(db: &Connection, p: &Value) -> Result<Value> {
    let goal = field(p, "goal_id");
    ensure!(
        goal.is_empty()
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM goals WHERE id=?)",
                [goal],
                |r| r.get::<_, bool>(0)
            )?,
        "找不到讨论目标"
    );
    let refs = resolve(db, p)?;
    let name: Option<String> = db
        .query_row("SELECT name FROM goals WHERE id=?", [goal], |r| r.get(0))
        .optional()?;
    let labels: serde_json::Map<_, _> = refs
        .iter()
        .map(|r| {
            let key = field(r, "id");
            let title = r["details"]["名称"]
                .as_str()
                .or_else(|| r["details"]["成员"].as_str())
                .unwrap_or(key);
            (
                key.to_owned(),
                json!(format!("{} · {}", field(r, "kind"), redact(title))),
            )
        })
        .collect();
    Ok(
        json!({"goal_id":goal,"name":name,"labels":labels,"references":refs.iter().map(|r|field(r,"id")).collect::<Vec<_>>()}),
    )
}

pub fn attach(db: &Connection, message: &str, p: &Value) -> Result<Vec<String>> {
    let rows = resolve(db, p)?;
    let mut ids = Vec::new();
    for (i, row) in rows.into_iter().enumerate() {
        let key = field(&row, "id");
        db.execute("INSERT INTO message_links(message_id,position,object_id,kind,details) VALUES(?,?,?,?,?)",
            params![message,i,key,field(&row,"kind"),row["details"].to_string()])?;
        ids.push(key.to_string());
    }
    Ok(ids)
}

pub fn context(db: &Connection, message: &str) -> Result<Vec<Value>> {
    let mut rows = query(
        db,
        "SELECT object_id AS id,kind,details FROM message_links WHERE message_id=? ORDER BY position",
        [message],
    )?;
    for row in &mut rows {
        row["details"] = parsed(field(row, "details"))
    }
    Ok(rows)
}
