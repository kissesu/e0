//! 只把实际通信画成边。核心群的项目归属单列，创建和委派不会凭空增加消息数。
use super::*;
use std::collections::HashSet;

pub(super) fn read(db: &Connection, input: &Value) -> Result<Value> {
    let project = input["project_id"].as_str();
    let group = optional(input, "group_id");
    let from = input["from"].as_i64();
    let to = input["to"].as_i64();
    let after = input["after"].as_i64().unwrap_or_default();
    let visible = input["visible_projects"].as_array();
    let visibility = visible.map(|list| {
        list.iter()
            .filter_map(Value::as_str)
            .collect::<HashSet<_>>()
    });
    let filtered = from.is_some() || to.is_some();
    let info="WITH counters AS (
      SELECT group_id,count(*) members,json_group_array(DISTINCT role) roles FROM host.members WHERE status<>'disabled' AND (?3 IS NULL OR created_at<=?3) GROUP BY group_id
    ), activity AS (
      SELECT group_id,count(*) total,count(*) FILTER (WHERE state IN ('running','claimed')) active,
         count(*) FILTER (WHERE state='waiting' AND public=0 AND progress<>'等待委派结果') waiting
      FROM host.tasks WHERE (?1 IS NULL OR project_id=?1) AND (?2 IS NULL OR updated_at>=?2)
         AND (?3 IS NULL OR created_at<=?3) GROUP BY group_id
    ), groups_view AS (
      SELECT g.id,g.name,g.project_id,coalesce(c.members,0) member_count,coalesce(a.total,0) task_count,c.roles,
         coalesce(a.waiting,0) waiting,
         CASE WHEN g.status='released' THEN '已解散'
           WHEN g.status<>'active' OR p.state IN ('paused','terminated') THEN '暂时空闲'
           WHEN ?3 IS NOT NULL THEN '未知'
           WHEN a.active>0 THEN '协作中' ELSE '暂时空闲' END status
      FROM host.groups g LEFT JOIN activity a ON a.group_id=g.id LEFT JOIN counters c ON c.group_id=g.id
      LEFT JOIN host.projects p ON p.id=g.project_id
      WHERE (g.id='core' OR ?1 IS NULL OR g.project_id=?1) AND (?3 IS NULL OR g.created_at<=?3)
    ) ";
    let projects=rows(db,&format!("{info}
       SELECT p.id,p.name,count(g.id) group_count,coalesce(sum(g.member_count),0) member_count,
          count(g.id) FILTER (WHERE g.status='协作中') active_count,
          CASE WHEN ?3 IS NOT NULL THEN '未知' WHEN p.state='paused' THEN '人工暂停'
           WHEN p.state='terminated' THEN '已终止' WHEN p.state='done' THEN '已完成'
           WHEN sum(g.waiting)>0 AND count(g.id) FILTER (WHERE g.status='协作中')=0 THEN '等待资源'
           ELSE '推进中' END status
       FROM host.projects p LEFT JOIN groups_view g ON g.project_id=p.id AND g.id<>'core' AND g.status<>'已解散'
       WHERE (?1 IS NULL OR p.id=?1) AND (?3 IS NULL OR p.created_at<=?3)
       GROUP BY p.id ORDER BY p.created_at,p.id"),params![project,from,to])?;
    let groups = rows(
        db,
        &format!(
            "{info} SELECT id,name,project_id,status,member_count,task_count,roles,
          CASE WHEN status='已解散' THEN (SELECT d.to_group FROM host.group_delegations d
            WHERE d.from_group=groups_view.id AND d.mode='merge' AND d.returned_at IS NOT NULL
            ORDER BY d.updated_at DESC LIMIT 1) END merged_into FROM groups_view
        ORDER BY id<>'core',id"
        ),
        params![project, from, to],
    )?;
    let mut selected = Vec::new();
    let mut ids = Vec::new();
    let mut changed = HashSet::new();
    if after > 0 {
        for r in rows(
            db,
            "SELECT group_id,sender,recipient FROM timeline WHERE seq>? GROUP BY 1,2,3",
            [after],
        )? {
            for key in ["group_id", "sender", "recipient"] {
                if let Some(id) = r[key].as_str() {
                    changed.insert(id.to_owned());
                }
            }
        }
    }
    let mut task_count = 0;
    for mut g in groups {
        task_count += g["task_count"].as_i64().unwrap_or_default();
        let id = field(&g, "id");
        if id != "core"
            && (visibility
                .as_ref()
                .is_some_and(|v| !v.contains(field(&g, "project_id")))
                || group.is_some_and(|current| current != id))
        {
            continue;
        }
        ids.push(id.to_owned());
        if after > 0 && !changed.contains(id) {
            continue;
        }
        if (project.is_some() && visibility.is_none()) || group.is_some() {
            g["roles"] = match g["roles"].as_str() {
                Some(text) => parsed(text),
                None => json!([]),
            };
        } else {
            g.as_object_mut().unwrap().remove("roles");
        }
        if g["merged_into"].is_null() {
            g.as_object_mut().unwrap().remove("merged_into");
        }
        if g["id"] == "core" {
            let projects=rows(db,"SELECT DISTINCT project_id FROM host.tasks WHERE group_id='core' AND project_id<>''
               AND (?1 IS NULL OR project_id=?1) AND (?2 IS NULL OR updated_at>=?2) AND (?3 IS NULL OR created_at<=?3)
               ORDER BY project_id",params![project,from,to])?;
            g["project_ids"] = json!(
                projects
                    .iter()
                    .map(|p| field(p, "project_id"))
                    .collect::<Vec<_>>()
            );
        }
        if group.is_some_and(|current| current == field(&g, "id")) {
            g["members"] = tasks::members(db, field(&g, "id"), None)?.into();
        }
        selected.push(g);
    }
    let source = if filtered {
        "SELECT project_id,min(sender,recipient) source,max(sender,recipient) target,count(*) n,max(seq) last_seq
          FROM timeline WHERE sender<>'' AND recipient<>'' AND sender<>recipient
          AND (?4 IS NULL OR at>=?4) AND (?5 IS NULL OR at<=?5) GROUP BY 1,2,3"
    } else {
        "SELECT project_id,source,target,count n,last_seq FROM links"
    };
    let sql=format!("WITH visible(id) AS (SELECT value FROM json_each(?1)), edges AS ({source})
        SELECT source,target,sum(n) count FROM edges WHERE source IN visible AND target IN visible
        AND (?2 IS NULL OR project_id=?2) GROUP BY source,target HAVING max(last_seq)>?3 ORDER BY source,target");
    let mut edges = if ids.len() > 1 {
        let visible = json!(ids).to_string();
        if filtered {
            rows(db, &sql, params![visible, project, after, from, to])?
        } else {
            rows(db, &sql, params![visible, project, after])?
        }
    } else {
        Vec::new()
    };
    if ids.iter().any(|id| id == "core") && (after == 0 || changed.contains("core")) {
        let n: i64 = db.query_row(
            "SELECT count(*) FROM host.messages WHERE group_id='core' AND role IN ('human','core')
         AND (?1 IS NULL OR project_id=?1) AND (?2 IS NULL OR at>=?2) AND (?3 IS NULL OR at<=?3)",
            params![project, from, to],
            |r| r.get(0),
        )?;
        if n > 0 {
            edges.push(json!({"source":"human","target":"core","count":n}));
        }
    }
    Ok(json!({"projects":projects,"groups":selected,"edges":edges,"task_count":task_count}))
}
