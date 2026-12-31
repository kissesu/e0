//! 同一条原始消息只有一本账。观测端读附加的宿主快照，清单直接读本库。
use super::*;
use std::collections::HashMap;

const WEEK: i64 = 7 * 24 * 60 * 60 * 1000;

enum Scope<'a> {
    List(&'a str),
    Week(i64, i64),
    Canvas(i64),
}

fn entries(db: &Connection, scope: Scope, at: i64) -> Result<(Vec<Value>, Value)> {
    let (schema, filter, task, from, until) = match scope {
        Scope::List(task) => ("", "l.task_id=?1", Some(task), 0, 0),
        Scope::Week(from, until) => (
            "host.",
            "coalesce(m.at,l.created_at)>=?2 AND coalesce(m.at,l.created_at)<?3",
            None,
            from,
            until,
        ),
        Scope::Canvas(from) => (
            "",
            "(t.state IN ('running','queued','waiting') OR (t.state='done' AND t.updated_at>=?2))",
            None,
            from,
            0,
        ),
    };
    let stats = !matches!(scope, Scope::Canvas(_));
    // 回传任务在接手方交回时才进入队列。重领从上一次结束算，不能重复计算首次排队。
    let sql=format!("WITH roots AS MATERIALIZED (
        SELECT l.task_id,l.flow_id,t.title,t.goal_id,t.origin,l.mode,t.state,coalesce(m.at,l.created_at) started_at,m.id message_id
        FROM {schema}work_lists l JOIN {schema}tasks t ON t.id=l.task_id
        LEFT JOIN {schema}messages m ON m.seq=(SELECT min(seq) FROM {schema}messages
            WHERE task_id=l.task_id AND role='human' AND group_id='core')
        WHERE (t.origin='human' AND m.id IS NOT NULL OR t.origin='improvement') AND {filter}
    ), family AS MATERIALIZED (
        SELECT r.task_id root,t.id FROM roots r JOIN {schema}tasks t ON t.flow_id=r.flow_id
    ), jobs_in_flow AS (
        SELECT f.root,j.id,j.state,j.attempt_id,coalesce(d.returned_at,j.created_at) ready
        FROM family f JOIN {schema}jobs j ON j.task_id=f.id
        LEFT JOIN {schema}group_delegations d ON d.source_task=f.id AND d.return_job=j.id
    ), durations AS (
        SELECT j.root,sum(max(0,coalesce(a.ended_at,?4)-a.created_at)) member_ms,
            sum(max(0,a.created_at-coalesce(p.ended_at,j.ready))) waited
        FROM jobs_in_flow j JOIN {schema}attempts a ON a.job_id=j.id
        LEFT JOIN {schema}attempts p ON p.id=a.prior AND p.job_id=j.id GROUP BY j.root
    ), queued AS (
        SELECT j.root,sum(max(0,?4-coalesce(a.ended_at,j.ready))) waiting
        FROM jobs_in_flow j LEFT JOIN {schema}attempts a ON a.id=j.attempt_id
        WHERE j.state='queued' GROUP BY j.root
    ), activity AS (
        SELECT f.root,
          count(DISTINCT CASE WHEN e.kind='turn.unknown' THEN coalesce(nullif(e.attempt_id,''),e.id) END) unknown,
          count(*) FILTER (WHERE e.kind='work.reviewed') review_rounds,
          count(*) FILTER (WHERE e.kind IN ('work.checked','work.check_failed') OR
             e.kind='work.candidate' AND NOT coalesce(json_extract(e.data,'$.diff_reused'),0))
             + count(*) FILTER (WHERE e.kind='work.checked' AND json_extract(e.data,'$.result.reproduced')=1) checks_run,
          count(*) FILTER (WHERE e.kind='work.reused' OR e.kind='work.candidate' AND json_extract(e.data,'$.diff_reused')=1
             OR e.kind='receipt' AND json_extract(e.data,'$.host_tool')='e0_check' AND json_extract(e.data,'$.item.reused')=1) checks_reused
        FROM family f JOIN {schema}events e ON e.task_id=f.id
        WHERE {stats} AND e.kind IN ('turn.unknown','work.reviewed','work.checked','work.check_failed','work.reused','work.candidate','receipt')
        GROUP BY f.root
    )
    SELECT r.*,
        (SELECT max(0,m.at-r.started_at) FROM {schema}messages m
            WHERE m.task_id=r.task_id AND m.kind='answer' AND m.role='core' AND m.group_id='core' ORDER BY m.seq LIMIT 1) first_reply_ms,
        (SELECT max(0,max(i.completed_at)-r.started_at) FROM {schema}work_items i
            WHERE i.list_id=r.task_id AND r.state NOT IN ('failed','stopped','unknown')
            HAVING count(*)>0 AND count(*)=count(i.completed_at)) completed_ms,
        coalesce(d.member_ms,0) member_ms, coalesce(d.waited,0)+coalesce(q.waiting,0) queue_ms,
        coalesce(a.checks_run,0) checks_run,coalesce(a.checks_reused,0) checks_reused,0 packages,
        coalesce(a.unknown,0) unknown,coalesce(a.review_rounds,0) review_rounds
    FROM roots r LEFT JOIN durations d ON d.root=r.task_id LEFT JOIN queued q ON q.root=r.task_id
    LEFT JOIN activity a ON a.root=r.task_id ORDER BY r.started_at DESC,r.task_id");
    let mut rows = query(db, &sql, params![task, from, until, at])?;
    let mut totals = json!({"member_ms":0,"queue_ms":0,"checks_run":0,"checks_reused":0,"packages":0,"unknown":0,"review_rounds":0});
    if !stats {
        return Ok((rows, totals));
    }
    for row in &rows {
        for (key, value) in totals.as_object_mut().unwrap() {
            *value = json!(value.as_i64().unwrap() + row[key].as_i64().unwrap());
        }
    }
    // 同一批的每份候选都经过了检查，周报只计一次实际运行。候选归档不算安装包。
    if let Some(first) = rows.last() {
        let lookup: HashMap<_, _> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| (field(r, "task_id").to_owned(), i))
            .collect();
        for batch in query(
            db,
            &format!(
                "SELECT kind,json_extract(data,'$.lists') lists FROM {schema}events
            WHERE kind IN ('merge.suite','merge.suite_reused','merge.packaged') AND at>=?"
            ),
            [first["started_at"].as_i64()],
        )? {
            let key = match field(&batch, "kind") {
                "merge.suite" => "checks_run",
                "merge.suite_reused" => "checks_reused",
                _ => "packages",
            };
            let mut counted = false;
            for list in parsed(field(&batch, "lists"))
                .as_array()
                .into_iter()
                .flatten()
            {
                if let Some(&i) = list.as_str().and_then(|id| lookup.get(id)) {
                    rows[i][key] = json!(rows[i][key].as_i64().unwrap() + 1);
                    counted = true;
                }
            }
            if counted {
                totals[key] = json!(totals[key].as_i64().unwrap() + 1);
            }
        }
    }
    Ok((rows, totals))
}

pub(crate) fn entry(db: &Connection, task: &str) -> Result<Value> {
    let (mut rows, _) = entries(db, Scope::List(task), now())?;
    Ok(rows.pop().unwrap_or_default())
}

pub(crate) fn canvas(db: &Connection, from: i64) -> Result<Vec<Value>> {
    Ok(entries(db, Scope::Canvas(from), now())?.0)
}

pub(crate) fn weekly(db: &Connection, input: &Value) -> Result<Value> {
    let at = now();
    let until = input["to"].as_i64().unwrap_or(at + 1).min(at + 1);
    let from = until.saturating_sub(WEEK);
    let (mut rows, mut totals) = entries(db, Scope::Week(from, until), at)?;
    let mut classes = HashMap::<String, (i64, i64)>::new();
    for row in &rows {
        if row["completed_ms"].is_i64() {
            let (sum, n) = classes.entry(field(row, "mode").to_owned()).or_default();
            *sum += row["member_ms"].as_i64().unwrap();
            *n += 1;
        }
    }
    for row in &mut rows {
        let (sum, n) = classes.get(field(row, "mode")).copied().unwrap_or_default();
        let own = row["member_ms"].as_i64().unwrap();
        let included = i64::from(row["completed_ms"].is_i64());
        let others = n - included;
        let peer_sum = sum - own * included;
        row["peer_ms"] = json!((others > 0).then(|| peer_sum / others));
        row["over_twice"] = json!(others > 0 && peer_sum > 0 && own * others > 2 * peer_sum);
    }
    for (key, count) in [
        ("first_reply_ms", "answered"),
        ("completed_ms", "completed"),
    ] {
        let (sum, n) = rows
            .iter()
            .filter_map(|r| r[key].as_i64())
            .fold((0, 0), |(s, n), v| (s + v, n + 1));
        totals[count] = json!(n);
        totals[key] = json!((n > 0).then(|| sum / n));
    }
    Ok(clean(
        json!({"from":from,"to":until,"as_of":at,"items":rows,"totals":totals}),
    ))
}
