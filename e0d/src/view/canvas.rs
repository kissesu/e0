//! 画布只列在办和今天结束的清单。问题卡按需读取历次修复和回退的详情。
use super::*;
use std::collections::HashMap;

pub(super) fn detail(db: &Connection, task: &str) -> Result<Value> {
    let mut row = crate::checklist::ledger::entry(db, task)?;
    ensure!(row["origin"] == "improvement", "未找到改进清单");
    populate(db, std::slice::from_mut(&mut row), true)?;
    Ok(row)
}

fn populate(db: &Connection, rows: &mut [Value], detail: bool) -> Result<()> {
    let mut ids = Vec::new();
    let mut index = HashMap::new();
    for (i, row) in rows.iter_mut().enumerate() {
        let key = field(row, "task_id").to_owned();
        index.insert(key.clone(), i);
        ids.push(key);
        row["group_ids"] = json!([]);
        row["people"] = json!([]);
        row["items"] = json!([]);
    }
    let selected = json!(ids).to_string();
    // 只投影用于展示的凭证编号，成员的工具参数和输出仍只在对应详情里读取。
    for facts in query(db,"SELECT l.task_id,coalesce(m.text,t.title) title,t.rev,g.name goal,g.state goal_state,
        b.code blocked,b.reason reason,q.stage AS 'merge',q.queued_at,
        CASE WHEN r.stage='awaiting' AND EXISTS(SELECT 1 FROM release_permits WHERE proposal=r.proposal)
             THEN 'ready' ELSE r.stage END AS rollout,
        CASE WHEN t.origin='improvement' AND q.stage IN ('merged','released') THEN
          (SELECT at FROM events e WHERE e.task_id=l.task_id AND e.kind='merge.pushed' ORDER BY seq DESC LIMIT 1) END pushed_at,
        CASE WHEN t.state IN ('failed','stopped','unknown') THEN t.progress END progress,
        (SELECT min(a.created_at) FROM attempts a WHERE a.task_id=l.task_id) AS taken_at,
        (SELECT min(j.created_at) FROM work_items i JOIN jobs j ON j.id=i.job_id WHERE i.list_id=l.task_id AND i.section='do') AS assigned_at,
        (SELECT max(at) FROM events e WHERE e.task_id=l.task_id AND e.kind='work.blocked' AND b.code IS NOT NULL) AS blocked_at,
        (SELECT max(at) FROM events e WHERE e.task_id=l.task_id AND e.kind='work.candidate' AND json_extract(e.data,'$.space')=l.space
            AND json_extract(e.data,'$.commit')=l.candidate) AS candidate_at,
        (SELECT min(d.created_at) FROM decisions d WHERE d.task_id=t.id AND d.state='pending') AS decision_at
        FROM json_each(?) sel JOIN work_lists l ON l.task_id=sel.value JOIN tasks t ON t.id=l.task_id
        LEFT JOIN messages m ON m.seq=(SELECT min(seq) FROM messages WHERE task_id=t.id AND role='human' AND group_id='core')
        LEFT JOIN goals g ON g.id=t.goal_id LEFT JOIN work_blocks b ON b.list_id=l.task_id
        LEFT JOIN work_merges q ON q.list_id=l.task_id LEFT JOIN work_releases r ON r.commit_id=q.merged",[&selected])?{
        let row=&mut rows[index[field(&facts,"task_id")]];
        row.as_object_mut().unwrap().extend(facts.as_object().unwrap().clone());
    }
    for link in query(db,"WITH family AS (SELECT l.task_id root,t.id,t.group_id FROM json_each(?) sel
        JOIN work_lists l ON l.task_id=sel.value JOIN tasks t ON t.flow_id=l.flow_id),
        participants AS (SELECT root,group_id FROM family UNION SELECT f.root,h.group_id FROM family f JOIN group_lifecycle h ON h.task_id=f.id)
        SELECT p.root,g.id FROM participants p JOIN groups g ON g.id=p.group_id WHERE g.id<>'core' AND g.kind='work' ORDER BY g.created_at,g.rowid",[&selected])?{
        rows[index[field(&link,"root")]]["group_ids"].as_array_mut().unwrap().push(link["id"].clone());
    }
    let open = json!(
        rows.iter()
            .filter(|r| detail || r["state"] != "done")
            .map(|r| &r["task_id"])
            .collect::<Vec<_>>()
    )
    .to_string();
    for mut person in query(db,"SELECT l.task_id root,j.member_id id,t.group_id,j.kind,j.state,coalesce(a.created_at,j.created_at) since
        FROM json_each(?) sel JOIN work_lists l ON l.task_id=sel.value JOIN tasks t ON t.flow_id=l.flow_id
        JOIN jobs j ON j.task_id=t.id AND j.rev=t.rev LEFT JOIN attempts a ON a.id=j.attempt_id
        WHERE j.state IN ('queued','claimed','running','waiting') OR j.state='done' AND
            (j.kind IN ('verify','check') OR t.group_id<>'core' OR EXISTS(SELECT 1 FROM work_turns w WHERE w.job_id=j.id))
        ORDER BY j.state='done',j.state='queued',j.created_at DESC",[&open])?{
        let row=&mut rows[index[field(&person,"root")]];
        person.as_object_mut().unwrap().remove("root");
        let people=row["people"].as_array_mut().unwrap();
        if !people.iter().any(|p|p["id"]==person["id"]){people.push(person);}
    }
    let name = crate::db::person(db)?;
    for mut item in query(db,"SELECT i.list_id,i.id,i.title,i.section,i.kind,i.reason,i.owner,i.created_at,i.completed_at,
        CASE WHEN i.kind<>'checks' THEN i.proof END proof,
        CASE WHEN i.kind='work' THEN json_extract(e.data,'$.candidate') END commit_id,
        CASE WHEN i.kind='review' THEN j.created_at END review_at,
        EXISTS(SELECT 1 FROM work_rules r WHERE i.kind='custom' AND r.id=i.resource AND r.origin=i.list_id) new_rule
        FROM json_each(?) sel JOIN work_items i ON i.list_id=sel.value LEFT JOIN events e ON e.id=i.proof
        LEFT JOIN jobs j ON j.id=i.job_id ORDER BY i.rowid",[&open])?{
        let row=&mut rows[index[field(&item,"list_id")]];
        item.as_object_mut().unwrap().remove("list_id");
        if item["kind"]=="reply"{item["title"]=format!("回复 {name}").into();}
        row["items"].as_array_mut().unwrap().push(item);
    }
    Ok(())
}

pub(super) fn read(db: &Connection) -> Result<Value> {
    let today = db.query_row(
        "SELECT 1000*unixepoch('now','localtime','start of day','utc')",
        [],
        |r| r.get::<_, i64>(0),
    )?;
    let mut rows = crate::checklist::ledger::canvas(db, today)?;
    populate(db, &mut rows, false)?;
    let mut active = Vec::new();
    let mut finished = Vec::new();
    for mut row in rows {
        if row["state"] == "done" {
            if let Some(duration) = row["completed_ms"].as_i64() {
                let ended = row["started_at"].as_i64().unwrap() + duration;
                if ended >= today {
                    row["finished_at"] = ended.into();
                    finished.push(row);
                }
            }
        } else {
            active.push(row);
        }
    }
    finished.sort_by_key(|r| std::cmp::Reverse(r["finished_at"].as_i64()));
    let mut batch = Value::Null;
    if active
        .iter()
        .any(|r| matches!(field(r, "merge"), "queued" | "sending"))
    {
        batch=query(db,"SELECT b.at,(SELECT count(*) FROM events WHERE kind='merge.batch') number,
            coalesce(json_extract(p.data,'$.lists'),json_extract(b.data,'$.lists')) lists,
            json_extract(p.data,'$.step') step,json_extract(p.data,'$.total') total,json_extract(p.data,'$.phase') phase
            FROM events b LEFT JOIN events p ON p.seq=(SELECT max(seq) FROM events WHERE kind='merge.progress' AND seq>b.seq)
            WHERE b.seq=(SELECT max(seq) FROM events WHERE kind='merge.batch')",[])?.pop().unwrap_or_default();
        if batch.is_object() {
            batch["lists"] = parsed(field(&batch, "lists"));
        }
    }
    // 回退立项后观察记录已移除。问题与历次清单的关联始终保留在任务来源里。
    let issue_lists = query(
        db,
        "SELECT t.source issue_id,l.task_id,t.title,t.state,l.created_at
        FROM tasks t JOIN work_lists l ON l.task_id=t.id
        WHERE t.goal_id='e0-self' AND t.origin='improvement' ORDER BY l.rowid DESC",
        [],
    )?;
    Ok(json!({"active":active,"finished":finished,"batch":batch,"issue_lists":issue_lists}))
}
