//! 领取、发出、收到原生结果、业务交付分别提交。进程退出不等于外部操作未发生。
pub(crate) mod retry;
use crate::{db::*, ensemble};
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

// 调度和实验完成判断使用同一套领取条件，避免将失联回合的排队检查误判为在途。
pub(crate) fn runnable(db: &Connection, at: i64) -> Result<Vec<Value>> {
    query(db,"SELECT j.id FROM jobs j JOIN tasks t ON j.task_id=t.id JOIN members m ON m.id=j.member_id
            JOIN groups g ON m.group_id=g.id LEFT JOIN goals p ON p.id=t.goal_id
            WHERE j.state='queued' AND t.state IN ('queued','waiting','running') AND j.rev=t.rev AND t.group_id=g.id AND g.status='active' AND g.kind<>'service' AND m.status='active'
            AND (coalesce(p.state,'active')='active' OR (p.state='paused' AND j.kind='human'))
            AND NOT EXISTS(SELECT 1 FROM jobs u WHERE u.task_id=t.id AND u.rev=t.rev AND u.state='unknown')
            AND (j.retry_at IS NULL OR j.retry_at<=?) AND NOT EXISTS(SELECT 1 FROM json_each(t.dependencies) d JOIN tasks dep ON dep.id=d.value WHERE dep.state<>'done')
            ORDER BY (t.group_id='core' AND j.kind IN ('human','reconsider','delegate')) DESC,j.rowid",[at])
}

pub(crate) fn progress(db: &Connection) -> Result<Value> {
    let busy: i64 = db.query_row(
        "SELECT count(*) FROM jobs WHERE state IN ('claimed','running')",
        [],
        |r| r.get(0),
    )?;
    let ready = runnable(db, now())?.len();
    let deferred = runnable(db, i64::MAX)?.len().saturating_sub(ready);
    Ok(json!({"busy":busy,"ready":ready,"deferred":deferred}))
}

pub fn claim(db: &Connection, job: &str, ephemeral: bool) -> Result<Value> {
    let row=one(db,"SELECT j.*,t.goal_id,t.group_id,t.snapshot,t.provider,t.title,t.source,t.origin,t.worktree,t.flow_id,t.rev task_rev
        FROM jobs j JOIN tasks t ON t.id=j.task_id LEFT JOIN goals p ON p.id=t.goal_id
        WHERE j.id=? AND j.state='queued' AND t.rev=j.rev AND t.state IN('queued','running','waiting')
        AND NOT EXISTS(SELECT 1 FROM jobs u WHERE u.task_id=t.id AND u.rev=t.rev AND u.state='unknown')
        AND (coalesce(p.state,'active')='active' OR (p.state='paused' AND j.kind='human'))",[job])?;
    let task = field(&row, "task_id");
    let member = field(&row, "member_id");
    let prior = field(&row, "attempt_id");
    let attempt = id("AT");
    let at = now();
    let mut grant = ensemble::effective_grant(db, field(&row, "goal_id"), field(&row, "group_id"))?;
    grant["runtimes"] = json!(crate::native::Runtimes::read(&grant)?);
    db.execute("UPDATE tasks SET provider=(SELECT provider FROM settings),model=(SELECT model FROM settings),effort=(SELECT effort FROM settings),
        model_rev=(SELECT model_rev FROM settings),build=? WHERE id=? AND provider=''",params![build(),task])?;
    let version = crate::versions::bind(db, task)?;
    let affected=db.execute("UPDATE jobs SET state='claimed',attempt_id=?,grants=?,retry_at=NULL WHERE id=? AND state='queued'",params![attempt,grant.to_string(),job])?;
    ensure!(affected == 1, "工作已被领取");
    db.execute("UPDATE tasks SET state='running',member_id=?,updated_at=?,progress='已接手',resume_at=NULL WHERE id=?",params![member,at,task])?;
    db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,state,provider,model,effort,build,prior,ephemeral,session_goal)
        SELECT ?,?,id,?,rev,?,'prepared',provider,model,effort,?,?,?,CASE WHEN group_id='core' THEN goal_id ELSE '' END FROM tasks WHERE id=?",
        params![attempt,job,member,at,build(),prior,ephemeral,task])?;
    event(
        db,
        "task.claimed",
        task,
        member,
        json!({"job_id":job,"attempt_id":attempt,"action_id":attempt,"prior":prior,"rev":row["rev"],"origin":row["origin"],"ephemeral":ephemeral,"version":version,"snapshot":row["snapshot"],"running_build":build()}),
    )?;
    one(db,"SELECT j.id job_id,t.*,j.kind AS job_kind,j.prompt,j.member_id worker,j.attempt_id,j.grants,a.ephemeral,a.prior
        FROM jobs j JOIN tasks t ON j.task_id=t.id JOIN attempts a ON j.attempt_id=a.id WHERE j.id=?",[job])
}

pub fn current(db: &Connection, job: &str, attempt: &str) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM jobs j JOIN tasks t ON j.task_id=t.id WHERE j.id=? AND j.attempt_id=? AND j.rev=t.rev
        AND j.state IN ('claimed','running') AND t.state='running')",params![job,attempt],|r|r.get(0))?)
}
pub fn begin(db: &Connection, job: &str, attempt: &str) -> Result<()> {
    ensure!(current(db, job, attempt)?, "工作已停止或依据已变更");
    let j = one(db, "SELECT * FROM jobs WHERE id=?", [job])?;
    let done = db.execute(
        "UPDATE attempts SET state='sent' WHERE id=? AND state='prepared'",
        [attempt],
    )?;
    ensure!(done == 1, "不重复发送同一次尝试");
    db.execute("UPDATE jobs SET state='running' WHERE id=?", [job])?;
    event(
        db,
        "turn.intent",
        field(&j, "task_id"),
        field(&j, "member_id"),
        json!({"job_id":job,"attempt_id":attempt,"action_id":attempt,"grant":parsed(field(&j,"grants"))}),
    )?;
    Ok(())
}

pub fn returned(db: &Connection, job: &str, attempt: &str, text: &str) -> Result<bool> {
    let a = one(
        db,
        "SELECT task_id,member_id,state FROM attempts WHERE id=? AND job_id=?",
        params![attempt, job],
    )?;
    let task = field(&a, "task_id");
    if !current(db, job, attempt)? {
        event(
            db,
            "turn.late",
            task,
            field(&a, "member_id"),
            json!({"attempt_id":attempt,"text":text}),
        )?;
        return Ok(false);
    }
    let n=db.execute("UPDATE attempts SET state='answered',output=?,ended_at=? WHERE id=? AND state IN ('sent','accepted','prepared')",params![redact(text),now(),attempt])?;
    if n != 1 {
        return Ok(false);
    }
    event(
        db,
        "turn.returned",
        task,
        field(&a, "member_id"),
        json!({"attempt_id":attempt,"sha256":sha(text)}),
    )?;
    Ok(true)
}
pub fn delivered(db: &Connection, job: &str, attempt: &str) -> Result<bool> {
    if !current(db, job, attempt)? {
        return Ok(false);
    }
    let task: String = db.query_row("SELECT task_id FROM jobs WHERE id=?", [job], |r| r.get(0))?;
    let n = db.execute(
        "UPDATE attempts SET state='delivered' WHERE id=? AND state='answered'",
        [attempt],
    )?;
    ensure!(n == 1, "没有待交付的结果");
    db.execute(
        "UPDATE jobs SET state='done',result=(SELECT output FROM attempts WHERE id=?) WHERE id=?",
        params![attempt, job],
    )?;
    if settle_blocked(db, &task)? {
        return Ok(true);
    }
    let final_state=db.execute("UPDATE tasks SET state='done',updated_at=?,progress='已完成' WHERE id=? AND state='running'
        AND NOT EXISTS(SELECT 1 FROM jobs WHERE task_id=tasks.id AND state IN('running','queued','claimed','waiting'))",
        params![now(),task])?;
    if final_state == 1 {
        event(
            db,
            "task.completed",
            &task,
            "host",
            json!({"attempt_id":attempt}),
        )?;
    }
    Ok(true)
}

// 成员永久停用后不再有领取机会。已发出的尝试等原生回执或恢复对账，已收到的答复只归档。
pub(crate) fn retire_member(db: &Connection, member: &str) -> Result<()> {
    let pending = query(
        db,
        "SELECT j.id,j.task_id,j.rev,j.attempt_id,a.state AS attempt_state FROM jobs j JOIN members m ON m.id=j.member_id
         LEFT JOIN attempts a ON a.id=j.attempt_id
         WHERE m.status='disabled' AND m.id=? AND (j.state IN ('queued','waiting')
            OR (j.state IN ('running','claimed') AND a.state='answered'))",
        [member],
    )?;
    let mut tasks = std::collections::BTreeSet::new();
    for row in &pending {
        let task = field(row, "task_id");
        let received = row["attempt_state"] == "answered";
        let reason = if received {
            "成员已停用，收到的答复只保留为记录。"
        } else {
            "接手成员已停用，未派发这项工作。"
        };
        db.execute(
            "UPDATE jobs SET state='failed',result=?,retry_at=NULL WHERE id=?",
            params![reason, field(row, "id")],
        )?;
        event(
            db,
            if received {
                "turn.late"
            } else {
                "job.unassigned"
            },
            task,
            member,
            json!({"job_id":row["id"],"attempt_id":row["attempt_id"],"rev":row["rev"],"reason":reason}),
        )?;
        if tasks.insert(task) && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1 AND rev=?2 AND state IN ('running','waiting','queued')
              AND NOT EXISTS(SELECT 1 FROM messages WHERE task_id=?1 AND kind='failure' AND text=?3))",
            params![task,row["rev"].as_i64(),reason], |r|r.get::<_,bool>(0))? {
            message(db,task,"","failure",reason,json!({}))?;
        }
    }
    for task in tasks {
        settle_blocked(db, task)?;
    }
    Ok(())
}

fn stop_pending_after_loss(db: &Connection, task: &str) -> Result<()> {
    let count = db.execute(
        "UPDATE jobs SET state='stopped',retry_at=NULL WHERE task_id=?1
          AND rev=(SELECT rev FROM tasks WHERE id=?1) AND state IN ('queued','waiting')",
        [task],
    )?;
    if count > 0 {
        event(
            db,
            "job.withdrawn",
            task,
            "host",
            json!({"count":count,"reason":"同一修订有已发出的回合失联，未派发的工作不再运行"}),
        )?;
    }
    Ok(())
}

// 每个发出的回合各自对账。等同一修订的最后一个在途回合落盘，再决定任务的整体状态。
pub fn settle_blocked(db: &Connection, task: &str) -> Result<bool> {
    let status = one(
        db,
        "SELECT
        count(*) FILTER (WHERE state IN ('claimed','running')) active,
        max(CASE WHEN state='unknown' THEN result END) lost,
        min(CASE WHEN state='queued' THEN retry_at END) retry_at,
        count(*) FILTER(WHERE state='queued' AND retry_at IS NULL) runnable,
        count(*) FILTER(WHERE state='waiting' AND kind='group_result') awaiting_group,
        count(*) FILTER(WHERE state='waiting' AND EXISTS(SELECT 1 FROM attempts a WHERE a.id=jobs.attempt_id AND a.state='answered')) held_reply,
        max(CASE WHEN state='failed' THEN result END) error
        FROM jobs WHERE task_id=?1 AND rev=(SELECT rev FROM tasks WHERE id=?1)",
        [task],
    )?;
    if status["active"] != 0 {
        return Ok(true);
    }
    if let Some(reason) = status["lost"].as_str() {
        stop_pending_after_loss(db, task)?;
        if db.execute("UPDATE tasks SET state='unknown',progress=?,updated_at=? WHERE id=? AND state='running'",params![reason,now(),task])?==1{
            crate::follow::fail(db,task,reason)?;
            message(db,task,"","failure",reason,json!({}))?;
        }
        return Ok(true);
    }
    if status["runnable"] != 0 {
        return Ok(true);
    }
    if let Some(retry_at) = status["retry_at"].as_i64() {
        db.execute("UPDATE tasks SET state='waiting',progress=(SELECT result FROM jobs WHERE task_id=?1 AND state='queued' AND retry_at=?2 ORDER BY rowid LIMIT 1),resume_at=?2,updated_at=?3 WHERE id=?1 AND state='running'",params![task,retry_at,now()])?;
        return Ok(true);
    }
    if status["held_reply"] != 0 {
        db.execute("UPDATE tasks SET state='waiting',progress='成员已暂停，答复待交付',resume_at=NULL,updated_at=? WHERE id=? AND state='running'",params![now(),task])?;
        return Ok(true);
    }
    if status["awaiting_group"] != 0 {
        db.execute("UPDATE tasks SET state='waiting',progress='等待委派结果',updated_at=? WHERE id=? AND state='running'",params![now(),task])?;
        return Ok(true);
    }
    if let Some(reason) = status["error"].as_str() {
        db.execute("UPDATE tasks SET state='failed',progress=?,updated_at=?,resume_at=NULL WHERE id=? AND state IN ('running','waiting','queued')",params![reason,now(),task])?;
        return Ok(true);
    }
    Ok(false)
}

pub fn unknown(db: &Connection, job: &str, reason: &str) -> Result<()> {
    let j = one(db, "SELECT * FROM jobs WHERE id=?", [job])?;
    let task = field(&j, "task_id");
    let attempt = field(&j, "attempt_id");
    if !current(db, job, attempt)? {
        return Ok(());
    }
    db.execute(
        "UPDATE attempts SET state='unknown',ended_at=? WHERE id=?",
        params![now(), attempt],
    )?;
    db.execute(
        "UPDATE jobs SET state='unknown',result=? WHERE id=?",
        params![reason, job],
    )?;
    event(
        db,
        "turn.unknown",
        task,
        field(&j, "member_id"),
        json!({"attempt_id":attempt,"reason":reason}),
    )?;
    settle_blocked(db, task)?;
    Ok(())
}

pub fn recover(db: &Connection) -> Result<Vec<Value>> {
    let rows=query(db,"SELECT j.id,j.task_id,j.member_id,a.id attempt_id,a.state,a.output,a.session_id,a.turn_id
        FROM jobs j JOIN attempts a ON a.id=j.attempt_id WHERE j.state IN ('claimed','running') ORDER BY j.rowid",[])?;
    let mut replies = vec![];
    for j in rows {
        let job = field(&j, "id");
        let attempt = field(&j, "attempt_id");
        if !current(db, job, attempt)? {
            db.execute("UPDATE jobs SET state='stopped' WHERE id=?", [job])?;
            continue;
        }
        match field(&j, "state") {
            "answered" => replies.push(j),
            "prepared" => {
                db.execute("UPDATE jobs SET state='queued' WHERE id=?", [job])?;
                db.execute(
                    "UPDATE attempts SET state='unissued',ended_at=? WHERE id=?",
                    params![now(), attempt],
                )?;
                event(
                    db,
                    "job.recovered",
                    field(&j, "task_id"),
                    field(&j, "member_id"),
                    json!({"attempt_id":attempt,"job_id":job,"reason":"尚未发出"}),
                )?;
            }
            _ => unknown(
                db,
                job,
                "上次回合发出后失联，结果未知。保留原回执，待核对实际效果。",
            )?,
        }
    }
    for task in query(
        db,
        "SELECT DISTINCT t.id FROM tasks t JOIN jobs j ON t.id=j.task_id AND j.rev=t.rev WHERE j.state='unknown' AND t.state='running'",
        [],
    )? {
        settle_blocked(db, field(&task, "id"))?;
    }
    // 回收已经在旧版本中停在终态的残留队列，包括已开始释放的临时群。
    for task in query(
        db,
        "SELECT DISTINCT t.id FROM tasks t JOIN jobs j ON j.task_id=t.id AND j.rev=t.rev
         WHERE t.state='unknown' AND j.state IN ('queued','waiting')",
        [],
    )? {
        stop_pending_after_loss(db, field(&task, "id"))?;
    }
    if db
        .prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='members'")?
        .exists([])?
    {
        for member in query(
            db,
            "SELECT DISTINCT m.id FROM members m JOIN jobs j ON j.member_id=m.id
             WHERE m.status='disabled' AND j.state IN ('queued','waiting','claimed','running')",
            [],
        )? {
            retire_member(db, field(&member, "id"))?;
        }
    }
    Ok(replies)
}

pub(crate) fn hold_reply(
    db: &Connection,
    job: &str,
    task: &str,
    member: &str,
    attempt: &str,
) -> Result<bool> {
    let held = db.execute(
        "UPDATE jobs SET state='waiting' WHERE id=? AND attempt_id=?
        AND EXISTS(SELECT 1 FROM members m WHERE m.id=jobs.member_id AND m.status='paused')
        AND EXISTS(SELECT 1 FROM attempts a WHERE a.id=jobs.attempt_id AND a.state='answered')",
        params![job, attempt],
    )?;
    if held == 0 {
        return Ok(false);
    }
    event(
        db,
        "turn.held",
        task,
        member,
        json!({"attempt_id":attempt,"job_id":job,"reason":"成员已暂停"}),
    )?;
    settle_blocked(db, task)?;
    Ok(true)
}

pub(crate) fn resume_reply(db: &Connection, job: &str, attempt: &str) -> Result<bool> {
    let resumed=db.execute("UPDATE jobs SET state='running' WHERE id=? AND attempt_id=? AND state='waiting'
        AND EXISTS(SELECT 1 FROM attempts a WHERE a.id=jobs.attempt_id AND a.state='answered')
        AND EXISTS(SELECT 1 FROM tasks t JOIN members m ON m.group_id=t.group_id
          JOIN groups g ON g.id=t.group_id WHERE t.id=jobs.task_id AND t.rev=jobs.rev
          AND t.state IN ('running','waiting','queued') AND m.id=jobs.member_id AND m.status='active' AND g.status='active')",
        params![job,attempt])?;
    if resumed == 0 {
        return Ok(false);
    }
    db.execute("UPDATE tasks SET state='running',resume_at=NULL WHERE id=(SELECT task_id FROM jobs WHERE id=?)",[job])?;
    Ok(true)
}
