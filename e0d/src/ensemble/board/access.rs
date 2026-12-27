use super::*;
use std::collections::BTreeSet;

// 群范围是宿主签发的交集。每次读取重新核对，旧的帖子号不能成为永久读权限。
pub(super) fn permitted(
    db: &Connection,
    project: &str,
    group: &str,
    operation: &str,
) -> Result<bool> {
    let scope = db
        .query_row(
            "SELECT scope FROM groups WHERE id=?1 AND (project_id=?2 OR id='core')
        AND (status='active' OR (status='paused' AND EXISTS(SELECT 1 FROM group_lifecycle
            WHERE group_id=?1 AND stage='preparing'))) AND NOT EXISTS (SELECT 1 FROM group_lifecycle
            WHERE group_id=?1 AND (close_requested=1 OR stage IN ('closing','releasing','released')))
        AND EXISTS (SELECT 1 FROM members WHERE group_id=?1 AND role='co' AND status='active')",
            params![group, project],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let Some(scope) = scope else { return Ok(false) };
    let scope: Value = serde_json::from_str(&scope)?;
    Ok(scope.is_object()
        && (operation.is_empty()
            || (scope.get(operation).is_none_or(|v| v == true)
                && organization::scope(db, project, group)?[operation] == true)))
}

pub(super) fn require(db: &Connection, a: &Actor, operation: &str) -> Result<()> {
    // Actor 已核对在途回合、成员和项目。停止接收新工作后，仍须允许交回结果、留存证据与对账。
    ensure!(
        !a.project.is_empty()
            && (operation.is_empty()
                || organization::scope(db, &a.project, &a.group)?[operation] == true),
        "本群未获准在当前项目执行该操作"
    );
    Ok(())
}

pub(super) fn visible(row: &Value, group: &str) -> bool {
    row["group_id"] == group
        || row["groups"]
            .as_array()
            .is_some_and(|v| v.is_empty() || v.iter().any(|g| g == group))
}

pub(super) fn subset(origin: &Value, groups: &Value) -> Result<()> {
    let audience = groups.as_array().context("范围应为群编号列表")?;
    ensure!(
        origin["groups"].as_array().is_some_and(|v| v.is_empty())
            || (!audience.is_empty()
                && audience
                    .iter()
                    .all(|g| g.as_str().is_some_and(|group| visible(origin, group)))),
        "转发、引用或修订不能扩大原来的可见范围"
    );
    Ok(())
}

pub(super) fn audience(
    db: &Connection,
    a: &Actor,
    args: &Value,
    origin: Option<&Value>,
    board: bool,
) -> Result<Value> {
    let mut groups = BTreeSet::new();
    if let Some(list) = args.get("groups") {
        for g in list.as_array().context("范围应为群编号列表")? {
            let group = g.as_str().context("无效的群编号")?;
            ensure!(
                permitted(db, &a.project, group, if board { "board_read" } else { "" })?,
                "接收群不在允许范围内"
            );
            groups.insert(group);
        }
    } else if let Some(old) = origin {
        return Ok(old["groups"].clone());
    }
    if !groups.is_empty() {
        groups.insert(&a.group);
    }
    let v = json!(groups);
    if let Some(old) = origin {
        subset(old, &v)?
    }
    Ok(v)
}

pub(super) fn entity(db: &Connection, a: &Actor, post: bool, key: &str) -> Result<Value> {
    let sql = if post {
        "SELECT p.*,b.state,b.rev FROM board_posts p LEFT JOIN board_public b ON p.public_task=b.public_task
            WHERE p.id=? AND p.project_id=?"
    } else {
        "SELECT * FROM project_memory WHERE id=? AND project_id=?"
    };
    let mut row = one(db, sql, params![key, a.project]).context("记录不存在或超出可见范围")?;
    row["groups"] = parsed(field(&row, "groups"));
    ensure!(visible(&row, &a.group), "记录不存在或超出可见范围");
    if post {
        row["refs"] = parsed(field(&row, "refs"));
    } else {
        row["evidence"] = parsed(field(&row, "evidence"));
    }
    Ok(row)
}

// 委派跨群时只继承 parent_id。交接还会改写当前委派的接收任务，故材料按原投递查，
// 旧任务生成的成果也不会因换人、旧群解散而失去来源。只沿输入向上追，不纳入兄弟任务。
pub(super) fn origins(db: &Connection, task: &str, project: &str) -> Result<Vec<Value>> {
    let mut rows = query(db, "WITH RECURSIVE lineage(id) AS (
        SELECT id FROM tasks WHERE id=?1 AND project_id=?2
        UNION SELECT t.parent_id FROM lineage l JOIN tasks t ON t.id=l.id
            WHERE t.project_id=?2 AND t.parent_id<>''
        UNION SELECT d.value FROM lineage l JOIN tasks t ON t.id=l.id
            JOIN json_each(t.dependencies) d WHERE t.project_id=?2
        UNION SELECT v.task_id FROM lineage l JOIN jobs j ON j.task_id=l.id
            JOIN handoffs h ON h.target_job=j.id AND h.target_job<>'' AND h.kind='request'
            JOIN json_each(h.text,'$.materials') m JOIN artifacts v ON v.id=json_extract(m.value,'$.id')
            WHERE h.project_id=?2 AND v.project_id=?2)
        SELECT DISTINCT p.id,p.group_id,p.groups FROM lineage l JOIN tasks t ON t.id=l.id
        JOIN board_posts p ON p.id=t.post_id AND p.project_id=t.project_id WHERE t.project_id=?2
        UNION SELECT p.id,p.group_id,p.groups FROM lineage l JOIN jobs j ON j.task_id=l.id
        JOIN group_messages m ON m.target_job=j.id AND m.kind='reply'
        JOIN board_posts p ON p.id=m.post_id AND p.project_id=m.project_id WHERE p.project_id=?2",
        params![task,project])?;
    for row in &mut rows {
        row["groups"] = serde_json::from_str(field(row, "groups"))?;
    }
    Ok(rows)
}

// 空列表代表全项目，不能将多个受限来源的空交集误作公开。
pub(super) fn intersection<'a>(
    a: &Actor,
    origins: impl IntoIterator<Item = &'a Value>,
) -> Result<Option<Value>> {
    let mut allowed: Option<BTreeSet<&str>> = None;
    for source in origins {
        ensure!(visible(source, &a.group), "来源超出本群的可见范围");
        let groups = source["groups"].as_array().context("来源缺少可见范围")?;
        if groups.is_empty() {
            continue;
        }
        let mut members: BTreeSet<_> = groups.iter().filter_map(Value::as_str).collect();
        members.insert(field(source, "group_id"));
        if let Some(current) = &mut allowed {
            current.retain(|group| members.contains(group));
        } else {
            allowed = Some(members);
        }
    }
    Ok(allowed.map(|groups| json!({"group_id":a.group,"groups":groups})))
}

pub(super) fn task_scope(db: &Connection, a: &Actor, task: &str) -> Result<Option<Value>> {
    let rows = origins(db, task, &a.project)?;
    if !rows.is_empty() {
        check_read(db, a)?;
    }
    intersection(a, &rows)
}

pub(super) fn references(
    db: &Connection,
    a: &Actor,
    args: &Value,
    groups: &Value,
) -> Result<Value> {
    let Some(refs) = args["refs"].as_array() else {
        return Ok(json!([]));
    };
    for r in refs {
        let key = field(r, "id");
        let sql = match field(r, "kind") {
            "task" => {
                "SELECT id task_id,post_id FROM tasks WHERE id=? AND project_id=? AND group_id=?"
            }
            "artifact" => {
                "SELECT t.id task_id,t.post_id FROM artifacts v JOIN tasks t ON t.id=v.task_id
                WHERE v.id=? AND t.project_id=? AND t.group_id=?"
            }
            "event" => {
                "SELECT task_id,post_id FROM events WHERE id=? AND project_id=? AND group_id=?"
            }
            "capability" => {
                ability::reference(db, a, key, groups)?;
                continue;
            }
            "memory" => {
                subset(&entity(db, a, false, key)?, groups)?;
                continue;
            }
            _ => bail!("未知的引用类型"),
        };
        let source = one(db, sql, params![key, a.project, a.group])
            .context("引用不存在或不属于当前群的项目材料")?;
        let post = field(&source, "post_id");
        if !post.is_empty() {
            check_read(db, a)?;
            subset(&entity(db, a, true, post)?, groups)?;
        }
        if let Some(old) = task_scope(db, a, field(&source, "task_id"))? {
            subset(&old, groups)?;
        }
    }
    Ok(json!(refs))
}

pub(super) fn search(db: &Connection, a: &Actor, args: &Value, post: bool) -> Result<Value> {
    // 检索只读摘要。过滤在分页之前执行，不能通过总条数推知不可见帖子。
    let (name, sql) = if post {
        ("posts",
        "SELECT p.rowid AS cursor,p.id,p.group_id,p.member_id,p.type,p.created_at,p.root_post,p.reply_to,
         p.public_task,b.rev,b.state,substr(p.text,1,180) snippet FROM board_posts p
         LEFT JOIN board_public b ON b.public_task=p.public_task
         WHERE p.project_id=?1 AND (p.group_id=?2 OR json_array_length(p.groups)=0 OR ?2 IN (SELECT value FROM json_each(p.groups)))
             AND (?3=0 OR p.rowid<?3) AND instr(lower(p.text),lower(?4))>0 AND (?5='' OR p.type=?5)
             AND (?6='' OR EXISTS(SELECT 1 FROM json_each(p.refs) r WHERE json_extract(r.value,'$.kind')=?6
                   AND json_extract(r.value,'$.id')=?7))
         ORDER BY p.rowid DESC LIMIT 26"
    )
    } else {
        ("memories",
        "SELECT rowid AS cursor,id,group_id,member_id,topic,scope,verdict,verification,supersedes,created_at,
          substr(text,1,180) snippet FROM project_memory WHERE project_id=?1
            AND (group_id=?2 OR json_array_length(groups)=0 OR ?2 IN (SELECT value FROM json_each(groups)))
            AND (?3=0 OR rowid<?3) AND instr(lower(topic||' '||text||' '||scope),lower(?4))>0
         ORDER BY rowid DESC LIMIT 26"
    )
    };
    let before = args["before"].as_i64().unwrap_or(0);
    let term = field(args, "query");
    let mut records = if post {
        query(
            db,
            sql,
            params![
                a.project,
                a.group,
                before,
                term,
                field(args, "type"),
                field(&args["ref"], "kind"),
                field(&args["ref"], "id")
            ],
        )?
    } else {
        query(db, sql, params![a.project, a.group, before, term])?
    };
    let mut value = json!({});
    if records.len() > 25 {
        records.truncate(25);
        value["before"] = records[24]["cursor"].clone();
    }
    value[name] = records.into();
    Ok(value)
}
