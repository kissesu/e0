//! 只把实际通信画成边。核心群的目标归属单列，创建和委派不会凭空增加消息数。
use super::*;
use std::collections::HashSet;

pub(super) fn read(db: &Connection, input: &Value) -> Result<Value> {
    let goal = input["goal_id"].as_str();
    let group = optional(input, "group_id");
    let from = input["from"].as_i64();
    let to = input["to"].as_i64();
    let after = input["after"].as_i64().unwrap_or_default();
    let visible = input["visible_goals"].as_array();
    let visibility = visible.map(|list| {
        list.iter()
            .filter_map(Value::as_str)
            .collect::<HashSet<_>>()
    });
    let filtered = from.is_some() || to.is_some();
    let info="WITH counters AS (
      SELECT group_id,count(*) members,json_group_array(DISTINCT role) roles FROM host.members WHERE (?3 IS NOT NULL OR status<>'disabled') AND (?3 IS NULL OR created_at<=?3) GROUP BY group_id
    ), activity AS (
      SELECT group_id,count(*) total,count(*) FILTER (WHERE state='done') done,count(*) FILTER (WHERE updated_at>?3) changed_later,count(*) FILTER (WHERE state='running') active
      FROM host.tasks WHERE (?1 IS NULL OR goal_id=?1) AND (?2 IS NULL OR updated_at>=?2)
         AND (?3 IS NULL OR created_at<=?3) GROUP BY group_id
    ), groups_view AS (
      SELECT g.id,g.name,g.goal_id,g.kind,g.temporary,g.creator,CASE WHEN a.changed_later>0 THEN NULL ELSE coalesce(a.done,0) END done,coalesce(c.members,0) member_count,coalesce(a.total,0) task_count,c.roles,
         CASE WHEN g.status='released' AND (?3 IS NULL OR EXISTS (
              SELECT 1 FROM host.group_lifecycle l WHERE l.group_id=g.id AND l.stage='released' AND l.updated_at<=?3
            )) THEN '已解散'
           WHEN ?3 IS NOT NULL THEN '未知'
           WHEN g.status<>'active' OR p.state IN ('paused','terminated') THEN '暂时空闲'
           WHEN a.active>0 THEN '协作中' ELSE '暂时空闲' END status
      FROM host.groups g LEFT JOIN activity a ON a.group_id=g.id LEFT JOIN counters c ON c.group_id=g.id
      LEFT JOIN host.goals p ON p.id=g.goal_id
      WHERE (g.id='core' OR ?1 IS NULL OR g.goal_id=?1) AND (?3 IS NULL OR g.created_at<=?3)
    ) ";
    let goals=rows(db,&format!("{info}, work AS (
         SELECT goal_id,count(*) FILTER(WHERE state IN ('queued','running')) live,
            count(*) FILTER(WHERE state='running' AND progress='复核中') reviewing,
            count(*) FILTER(WHERE state='waiting' AND public=0 AND progress NOT IN ('等待委派结果','还在跟进')) waiting
         FROM host.tasks WHERE ?3 IS NULL AND goal_id<>'' AND (?1 IS NULL OR goal_id=?1)
            AND state IN ('queued','running','waiting') GROUP BY goal_id
       ), pending AS (
         SELECT d.goal_id FROM host.decisions d JOIN host.messages m ON m.id=d.message_id
            WHERE d.state='pending' AND d.kind<>'idea' AND m.group_id='core'
         UNION ALL SELECT json_extract(change,'$.goal_id') FROM host.proposals WHERE state='pending'
       )
       SELECT p.id,p.name,p.goal_rev,p.coordinator,count(g.id) FILTER(WHERE g.status<>'已解散') group_count,
          count(g.id) FILTER(WHERE g.status='已解散') released_count,
          coalesce(sum(g.member_count) FILTER (WHERE g.status<>'已解散'),0) member_count,
          count(g.id) FILTER (WHERE g.status='协作中') active_count,
          CASE WHEN ?3 IS NOT NULL THEN '未知' WHEN p.state='paused' THEN '已暂停'
           WHEN p.state='terminated' THEN '已终止' WHEN p.state='done' THEN '已完成'
           WHEN p.id='e0-self' AND NOT EXISTS (SELECT 1 FROM host.approval_policy
              WHERE kind='source' AND json_extract(body,'$.directory')<>'') THEN '未指定目录'
           WHEN p.id IN (SELECT goal_id FROM pending) THEN '待决定'
           WHEN w.live=0 AND w.waiting>0 THEN '等待资源'
           WHEN w.live>0 AND w.live=w.reviewing THEN '核对成果'
           ELSE '推进中' END status
       FROM host.goals p LEFT JOIN groups_view g ON g.goal_id=p.id AND g.kind='work'
       LEFT JOIN work w ON w.goal_id=p.id
       WHERE (?1 IS NULL OR p.id=?1) AND (?3 IS NULL OR p.created_at<=?3)
       GROUP BY p.id ORDER BY p.created_at,p.id"),params![goal,from,to])?;
    let groups = rows(
        db,
        &format!(
            "{info} SELECT id,name,goal_id,kind,status,member_count,task_count,roles,temporary,creator,done,
          CASE WHEN status='已解散' THEN (SELECT d.to_group FROM host.group_delegations d
            WHERE d.from_group=groups_view.id AND d.mode='merge' AND d.returned_at IS NOT NULL AND (?3 IS NULL OR d.returned_at<=?3)
            ORDER BY d.updated_at DESC LIMIT 1) END merged_into FROM groups_view
        ORDER BY id<>'core',id"
        ),
        params![goal, from, to],
    )?;
    let boards = rows(
        db,
        "SELECT p.goal_id,count(*) FILTER (WHERE p.id=p.root_post) posts,
        count(*) FILTER (WHERE p.id<>p.root_post) replies,
        count(*) FILTER (WHERE b.state='pending') pending,
        count(*) FILTER (WHERE b.state='claimed') claimed,
        count(*) FILTER (WHERE b.state='result') result,
        count(*) FILTER (WHERE b.state='verified') verified
        FROM host.board_posts p LEFT JOIN host.board_public b ON p.id=b.post_id
        WHERE (?1 IS NULL OR p.goal_id=?1) AND (?2 IS NULL OR p.created_at>=?2)
        AND (?3 IS NULL OR p.created_at<=?3) GROUP BY p.goal_id",
        params![goal, from, to],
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
                .is_some_and(|v| !v.contains(field(&g, "goal_id")))
                || group.is_some_and(|current| current != id))
        {
            continue;
        }
        ids.push(id.to_owned());
        if after > 0 && !changed.contains(id) {
            continue;
        }
        if (goal.is_some() && visibility.is_none()) || group.is_some() {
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
            let goals=rows(db,"SELECT DISTINCT goal_id FROM host.tasks WHERE group_id='core' AND goal_id<>''
               AND (?1 IS NULL OR goal_id=?1) AND (?2 IS NULL OR updated_at>=?2) AND (?3 IS NULL OR created_at<=?3)
               ORDER BY goal_id",params![goal,from,to])?;
            g["goal_ids"] = json!(
                goals
                    .iter()
                    .map(|p| field(p, "goal_id"))
                    .collect::<Vec<_>>()
            );
        }
        if group.is_some_and(|current| current == field(&g, "id"))
            || g["id"] == "core"
            || input["roster"] == true && g["status"] != "已解散"
        {
            g["members"] = tasks::members(db, field(&g, "id"), None, to)?.into();
        }
        selected.push(g);
    }
    let source = if filtered {
        "SELECT goal_id,min(sender,recipient) source,max(sender,recipient) target,count(*) n,max(seq) last_seq
          FROM timeline WHERE sender<>'' AND recipient<>'' AND sender<>recipient
          AND (?4 IS NULL OR at>=?4) AND (?5 IS NULL OR at<=?5) GROUP BY 1,2,3"
    } else {
        "SELECT goal_id,source,target,count n,last_seq FROM links"
    };
    let sql=format!("WITH visible(id) AS (SELECT value FROM json_each(?1)), edges AS ({source})
        SELECT source,target,sum(n) count,max(last_seq) last_seq FROM edges WHERE source IN visible AND target IN visible
        AND (?2 IS NULL OR goal_id=?2) GROUP BY source,target HAVING max(last_seq)>?3 ORDER BY source,target");
    let mut edges = if ids.len() > 1 {
        let visible = json!(ids).to_string();
        if filtered {
            rows(db, &sql, params![visible, goal, after, from, to])?
        } else {
            rows(db, &sql, params![visible, goal, after])?
        }
    } else {
        Vec::new()
    };
    if ids.iter().any(|id| id == "core") && (after == 0 || changed.contains("core")) {
        let last: Option<(i64, String)> = db
            .query_row(
                "SELECT count(*) OVER (),role FROM host.messages WHERE group_id='core'
                 AND role IN ('human','core') AND (?1 IS NULL OR goal_id=?1)
                 AND (?2 IS NULL OR at>=?2) AND (?3 IS NULL OR at<=?3)
                 ORDER BY seq DESC LIMIT 1",
                params![goal, from, to],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((n, sender)) = last {
            let mut edge = json!({"source":"human","target":"core","count":n});
            if input["boards"] == true {
                edge["last_target"] = json!(if sender == "human" { "core" } else { "human" });
            }
            edges.push(edge);
        }
    }
    let mut current = Vec::new();
    if input["boards"] == true {
        if to.is_none() {
            current = crate::view::activity::live(db, true, goal)?;
            current.retain(|r| ids.iter().any(|id| id == field(r, "group_id")));
        }
        crate::view::activity::decorate(db, &mut edges, &current, true)?;
    }
    if input["boards"] != true {
        for edge in &mut edges {
            edge.as_object_mut().unwrap().remove("last_seq");
        }
    }
    let mut activities = Vec::new();
    if input["boards"] == true {
        activities=rows(db,"WITH interactions AS (
            SELECT p.goal_id,p.group_id,p.created_at FROM host.board_posts p
            UNION ALL SELECT p.goal_id,c.group_id,c.created_at FROM host.board_claims c
              JOIN host.board_public b ON b.public_task=c.public_task JOIN host.board_posts p ON p.id=b.post_id)
            SELECT goal_id,group_id,count(*) count FROM interactions
            WHERE group_id IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR created_at>=?2)
             AND (?3 IS NULL OR created_at<=?3) GROUP BY goal_id,group_id",params![json!(ids).to_string(),from,to])?;
    }
    Ok(
        json!({"now":current,"goals":goals,"groups":selected,"edges":edges,"task_count":task_count,"boards":boards,"activities":activities}),
    )
}
