//! 领取、发出、收到原生结果、业务交付分别提交。进程退出不等于外部操作未发生。
pub(crate) mod retry;
use crate::{db::*, ensemble};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

// 调度和实验完成判断使用同一套领取条件，避免将失联回合的排队检查误判为在途。
pub(crate) fn runnable(db: &Connection, at: i64) -> Result<Vec<Value>> {
    query(db,"SELECT j.id FROM jobs j JOIN tasks t ON j.task_id=t.id JOIN members m ON m.id=j.member_id
            JOIN groups g ON m.group_id=g.id LEFT JOIN goals p ON p.id=t.goal_id
            WHERE j.state='queued' AND t.state IN ('queued','waiting','running') AND j.rev=t.rev AND t.group_id=g.id AND g.status='active' AND g.kind<>'service' AND m.status='active'
            AND (coalesce(p.state,'active')='active' OR (p.state='paused' AND j.kind='human'))
            AND (j.kind<>'commitment' OR NOT (SELECT follows_paused FROM settings))
            AND NOT EXISTS(SELECT 1 FROM work_blocks b JOIN work_lists l ON l.task_id=b.list_id WHERE l.flow_id=t.flow_id)
            AND NOT EXISTS(SELECT 1 FROM work_due d WHERE d.flow_id=t.flow_id)
            AND (t.origin<>'improvement' OR NOT EXISTS(SELECT 1 FROM foreground_waiting))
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
        AND NOT EXISTS(SELECT 1 FROM work_blocks b JOIN work_lists l ON l.task_id=b.list_id WHERE l.flow_id=t.flow_id)
        AND NOT EXISTS(SELECT 1 FROM work_due d WHERE d.flow_id=t.flow_id)
        AND (t.origin<>'improvement' OR NOT EXISTS(SELECT 1 FROM foreground_waiting))
        AND NOT EXISTS(SELECT 1 FROM jobs u WHERE u.task_id=t.id AND u.rev=t.rev AND u.state='unknown')
        AND (coalesce(p.state,'active')='active' OR (p.state='paused' AND j.kind='human'))
        AND (j.kind<>'commitment' OR NOT (SELECT follows_paused FROM settings))",[job])?;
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
    one(db,"SELECT j.id job_id,t.*,j.kind AS job_kind,j.prompt,j.member_id worker,j.attempt_id,j.grants,a.ephemeral,a.prior,
        (SELECT i.id FROM work_turns w JOIN work_items i ON i.id=w.item_id
         WHERE w.job_id=j.id AND i.target_task=t.id AND i.completed_at IS NULL
           AND (i.owner=j.member_id OR i.owner=t.group_id)) work_item,
        (SELECT l.mode FROM work_lists l WHERE l.flow_id=t.flow_id) work_mode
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

// 交付可能在暂停或重启后继续。原生答复进入可恢复状态前，先固定当时的工作树。
pub fn return_native(store: &Store, claim: &Value, text: &str) -> Result<bool> {
    if claim["work_item"].is_string() {
        crate::checklist::candidate(store, claim)?;
    }
    store.receipt(|db| returned(db, field(claim, "job_id"), field(claim, "attempt_id"), text))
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

// 仅结算使用这些状态。已领取是工作的状态，任务在领取时已经进入运行中。
const OPEN_TASKS: &str = "('queued','running','waiting')";
const ACTIVE_JOBS: &str = "('claimed','running')";
const PENDING_JOBS: &str = "('queued','waiting')";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum TaskState {
    Done,
    Failed,
    Stopped,
    Unknown,
}
impl TaskState {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::Unknown => "unknown",
        }
    }
}

enum JobState {
    Queued,
    Waiting,
    Done,
    Failed,
    Stopped,
    Unknown,
}
impl JobState {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::Unknown => "unknown",
        }
    }
}

enum AttemptState {
    Waiting,
    Delivered,
    Failed,
    Unknown,
}
impl AttemptState {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Delivered => "delivered",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
        }
    }
}

pub fn delivered(db: &Connection, job: &str, attempt: &str) -> Result<bool> {
    if !current(db, job, attempt)? {
        return Ok(false);
    }
    let task: String = db.query_row("SELECT task_id FROM jobs WHERE id=?", [job], |r| r.get(0))?;
    let n = db.execute(
        "UPDATE attempts SET state=? WHERE id=? AND state='answered'",
        [AttemptState::Delivered.as_str(), attempt],
    )?;
    ensure!(n == 1, "没有待交付的结果");
    db.execute(
        "UPDATE jobs SET state=?,result=(SELECT output FROM attempts WHERE id=?) WHERE id=?",
        [JobState::Done.as_str(), attempt, job],
    )?;
    crate::checklist::member_returned(db, job, attempt)?;
    crate::checklist::review::settle(db, job)?;
    crate::kernel::merge::admit(db, &task)?;
    settle(db, &task, attempt)?;
    Ok(true)
}

pub(crate) fn fail_job(db: &Connection, job: &str, code: &str, reason: &str) -> Result<()> {
    let row = one(
        db,
        "SELECT id,task_id,member_id,attempt_id,rev FROM jobs WHERE id=?",
        [job],
    )?;
    let attempt = field(&row, "attempt_id");
    db.execute(
        "UPDATE attempts SET ended_at=?,state=? WHERE id=?",
        params![now(), AttemptState::Failed.as_str(), attempt],
    )?;
    record_failure(db, &row, code, reason)?;
    settle(db, field(&row, "task_id"), attempt)
}

fn record_failure(db: &Connection, row: &Value, code: &str, reason: &str) -> Result<()> {
    db.execute(
        "UPDATE jobs SET state=?,result=?,retry_at=NULL WHERE id=?",
        [JobState::Failed.as_str(), reason, field(row, "id")],
    )?;
    event(
        db,
        "job.failed",
        field(row, "task_id"),
        field(row, "member_id"),
        json!({"job_id":row["id"],"attempt_id":row["attempt_id"],"rev":row["rev"],"reason":reason,"code":code}),
    )?;
    Ok(())
}

// 保留 attempt_id 供下一次领取写入 prior。waiting 尝试会参与 retry::steps 对账。
pub(crate) fn requeue(
    db: &Connection,
    job: &str,
    attempt: &str,
    task: &str,
    reason: &str,
    retry_at: Option<i64>,
) -> Result<()> {
    db.execute(
        "UPDATE attempts SET ended_at=?,state=? WHERE id=?",
        params![now(), AttemptState::Waiting.as_str(), attempt],
    )?;
    db.execute(
        "UPDATE jobs SET state=?,retry_at=?,result=? WHERE id=?",
        params![JobState::Queued.as_str(), retry_at, reason, job],
    )?;
    settle(db, task, attempt)
}

// 成员永久停用后不再有领取机会。已发出的尝试等原生回执或恢复对账，已收到的答复只归档。
pub(crate) fn retire_member(db: &Connection, member: &str) -> Result<()> {
    let pending = query(
        db,
        &format!("SELECT j.id,j.task_id,j.member_id,j.rev,j.attempt_id,a.state AS attempt_state FROM jobs j JOIN members m ON m.id=j.member_id
         JOIN tasks t ON t.id=j.task_id AND t.rev=j.rev AND t.state IN {OPEN_TASKS}
         LEFT JOIN attempts a ON a.id=j.attempt_id
         WHERE m.status='disabled' AND m.id=? AND (j.state IN {PENDING_JOBS}
            OR (j.state IN {ACTIVE_JOBS} AND a.state='answered'))"),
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
        record_failure(db, row, "member_disabled", reason)?;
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
        tasks.insert(task);
    }
    for task in tasks {
        settle(db, task, "")?;
    }
    Ok(())
}

fn stop_pending_after_loss(db: &Connection, task: &str) -> Result<()> {
    let count = db.execute(
        &format!(
            "UPDATE jobs SET state=?2,retry_at=NULL WHERE task_id=?1
          AND rev=(SELECT rev FROM tasks WHERE id=?1) AND state IN {PENDING_JOBS}"
        ),
        [task, JobState::Stopped.as_str()],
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

#[derive(Default)]
struct JobCounts {
    active: i64,
    lost: Option<String>,
    runnable: i64,
    paused: i64,
    retry_at: Option<i64>,
    held_reply: i64,
    awaiting_group: i64,
    error: Option<String>,
}

#[derive(Debug, PartialEq)]
enum Wait {
    Retry(i64),
    Paused,
    Reply,
    Group,
}

#[derive(Debug, PartialEq)]
enum Decision<'a> {
    Continue,
    Wait(Wait),
    Complete,
    Failed(&'a str),
    Unknown(&'a str),
}

// 在途的回合各自落盘。失联优先撤回未派发工作，普通失败则要等其余工作交付。
fn decide(jobs: &JobCounts) -> Decision<'_> {
    if jobs.active > 0 {
        Decision::Continue
    } else if let Some(reason) = &jobs.lost {
        Decision::Unknown(reason)
    } else if jobs.runnable > 0 {
        Decision::Continue
    } else if let Some(at) = jobs.retry_at {
        Decision::Wait(Wait::Retry(at))
    } else if jobs.paused > 0 {
        Decision::Wait(Wait::Paused)
    } else if jobs.held_reply > 0 {
        Decision::Wait(Wait::Reply)
    } else if jobs.awaiting_group > 0 {
        Decision::Wait(Wait::Group)
    } else if let Some(reason) = &jobs.error {
        Decision::Failed(reason)
    } else {
        Decision::Complete
    }
}

pub fn settle(db: &Connection, task: &str, attempt: &str) -> Result<()> {
    let jobs = db.query_row(
        &format!(
            "SELECT
            count(*) FILTER (WHERE j.state IN {ACTIVE_JOBS}),
            max(j.result) FILTER (WHERE j.state='unknown'),
            count(*) FILTER (WHERE j.state='queued' AND j.retry_at IS NULL AND m.status<>'paused'),
            count(*) FILTER (WHERE j.state='queued' AND j.retry_at IS NULL AND m.status='paused'),
            min(j.retry_at) FILTER (WHERE j.state='queued'),
            count(*) FILTER (WHERE j.state='waiting' AND a.state='answered'),
            count(*) FILTER (WHERE j.state='waiting' AND j.kind='group_result'),
            max(j.result) FILTER (WHERE j.state='failed')
         FROM jobs j JOIN members m ON m.id=j.member_id LEFT JOIN attempts a ON a.id=j.attempt_id
         WHERE j.task_id=?1 AND j.rev=(SELECT rev FROM tasks WHERE id=?1)"
        ),
        [task],
        |r| {
            Ok(JobCounts {
                active: r.get(0)?,
                lost: r.get(1)?,
                runnable: r.get(2)?,
                paused: r.get(3)?,
                retry_at: r.get(4)?,
                held_reply: r.get(5)?,
                awaiting_group: r.get(6)?,
                error: r.get(7)?,
            })
        },
    )?;
    if jobs.active == 0 && jobs.lost.is_none() && crate::checklist::preflight::waiting(db, task)? {
        return Ok(());
    }
    match decide(&jobs) {
        Decision::Continue => Ok(()),
        Decision::Wait(wait) => {
            let (progress, at) = match wait {
                Wait::Retry(at) => (db.query_row(
                    "SELECT result FROM jobs WHERE task_id=?1 AND rev=(SELECT rev FROM tasks WHERE id=?1)
                     AND state='queued' AND retry_at=?2 ORDER BY rowid LIMIT 1",
                    params![task,at], |r| r.get::<_,String>(0))?, Some(at)),
                Wait::Paused => ("成员已暂停，等待恢复".into(), None),
                Wait::Reply => ("成员已暂停，答复待交付".into(), None),
                Wait::Group => ("等待委派结果".into(), None),
            };
            db.execute(
                &format!(
                    "UPDATE tasks SET state='waiting',progress=?,resume_at=?,updated_at=?
                WHERE id=? AND state IN {OPEN_TASKS}"
                ),
                params![progress, at, now(), task],
            )?;
            Ok(())
        }
        Decision::Complete if crate::checklist::pending(db, task)? => {
            db.execute("UPDATE tasks SET state='waiting',progress=coalesce((SELECT CASE WHEN stage='merged' THEN '等待换版' ELSE '排队合并' END FROM work_merges WHERE list_id=tasks.id AND stage IN ('queued','sending','merged')),'还在跟进'),updated_at=? WHERE id=? AND state IN ('queued','running','waiting')",params![now(),task])?;
            Ok(())
        }
        Decision::Complete => finish_task(
            db,
            task,
            TaskState::Done,
            "已完成",
            "host",
            json!({"attempt_id":attempt}),
        ),
        Decision::Failed(reason) => {
            finish_task(db, task, TaskState::Failed, reason, "host", json!({}))
        }
        Decision::Unknown(reason) => {
            stop_pending_after_loss(db, task)?;
            finish_task(db, task, TaskState::Unknown, reason, "host", json!({}))
        }
    }
}

// 任务终态与事件使用同一次更新返回的修订号。显式停止同时使旧领取失效。
pub(crate) fn finish_task(
    db: &Connection,
    task: &str,
    state: TaskState,
    progress: &str,
    actor: &str,
    mut data: Value,
) -> Result<()> {
    if matches!(state, TaskState::Stopped | TaskState::Failed) {
        crate::checklist::preflight::clear(db, task)?;
        crate::kernel::merge::withdraw(db, task)?;
    }
    let rev = db
        .query_row(
            &format!(
                "UPDATE tasks SET state=?,progress=?,updated_at=?,resume_at=NULL,rev=rev+?
        WHERE id=? AND (state IN {OPEN_TASKS} OR (?1='stopped' AND state='unknown' AND worktree LIKE 'W-%')) RETURNING rev,origin,source,group_id"
            ),
            params![
                state.as_str(),
                progress,
                now(),
                state == TaskState::Stopped,
                task
            ],
            |r| Ok((r.get::<_, i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)),
        )
        .optional()?;
    let Some((rev, origin, source, group)) = rev else {
        return Ok(());
    };
    if origin == "improvement" && !source.is_empty() && state != TaskState::Unknown {
        crate::improve::finish(db, &source, &group, progress)?;
    }
    let kind = match state {
        TaskState::Done => "task.completed",
        TaskState::Failed => "task.failed",
        TaskState::Stopped => "task.stopped",
        TaskState::Unknown => "task.unknown",
    };
    data["rev"] = json!(rev);
    if state != TaskState::Done {
        data["reason"] = json!(progress);
    }
    event(db, kind, task, actor, data)?;
    if matches!(state, TaskState::Failed | TaskState::Unknown) {
        crate::follow::fail(db, task, progress)?;
        message(db, task, "", "failure", progress, json!({}))?;
    }
    Ok(())
}

pub fn unknown(db: &Connection, job: &str, reason: &str) -> Result<()> {
    let j = one(db, "SELECT * FROM jobs WHERE id=?", [job])?;
    let task = field(&j, "task_id");
    let attempt = field(&j, "attempt_id");
    if !current(db, job, attempt)? {
        return Ok(());
    }
    ensemble::reconcile(db, attempt)?;
    let steps = retry::steps(db, task, job)?;
    event(
        db,
        "turn.reconciled",
        task,
        "host",
        json!({"job_id":job,"attempt_id":attempt,"confirmed":steps,
        "unresolved":steps.is_none()}),
    )?;
    db.execute(
        "UPDATE attempts SET state=?,ended_at=? WHERE id=?",
        params![AttemptState::Unknown.as_str(), now(), attempt],
    )?;
    db.execute(
        "UPDATE jobs SET state=?,result=? WHERE id=?",
        [JobState::Unknown.as_str(), reason, job],
    )?;
    event(
        db,
        "turn.unknown",
        task,
        field(&j, "member_id"),
        json!({"attempt_id":attempt,"reason":reason}),
    )?;
    settle(db, task, attempt)?;
    Ok(())
}

pub fn recover(db: &Connection) -> Result<Vec<Value>> {
    for row in query(
        db,
        "SELECT DISTINCT i.attempt_id FROM effect_intents i JOIN attempts a ON a.id=i.attempt_id
        WHERE i.state='unknown' AND a.state='unknown'",
        [],
    )? {
        ensemble::reconcile(db, field(&row, "attempt_id"))?;
    }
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
                settle(db, field(&j, "task_id"), attempt)?;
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
        settle(db, field(&task, "id"), "")?;
    }
    for member in query(
        db,
        "SELECT DISTINCT m.id FROM members m JOIN jobs j ON j.member_id=m.id
         WHERE m.status='disabled' AND j.state IN ('queued','waiting','claimed','running')",
        [],
    )? {
        retire_member(db, field(&member, "id"))?;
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
        "UPDATE jobs SET state=? WHERE id=? AND attempt_id=?
        AND EXISTS(SELECT 1 FROM members m WHERE m.id=jobs.member_id AND m.status='paused')
        AND EXISTS(SELECT 1 FROM attempts a WHERE a.id=jobs.attempt_id AND a.state='answered')",
        [JobState::Waiting.as_str(), job, attempt],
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
    settle(db, task, attempt)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settlement_waits_for_active_turns_then_withdraws_unissued_work_on_loss() {
        let mut jobs = JobCounts {
            active: 1,
            lost: Some("回合失联".into()),
            runnable: 1,
            error: Some("工作失败".into()),
            ..Default::default()
        };
        assert_eq!(decide(&jobs), Decision::Continue);
        jobs.active = 0;
        assert_eq!(decide(&jobs), Decision::Unknown("回合失联"));
        jobs.lost = None;
        assert_eq!(decide(&jobs), Decision::Continue);
        jobs.runnable = 0;
        assert_eq!(decide(&jobs), Decision::Failed("工作失败"));
        jobs.error = None;
        assert_eq!(decide(&jobs), Decision::Complete);
    }

    #[test]
    fn settlement_distinguishes_wait_reasons() {
        let mut jobs = JobCounts {
            retry_at: Some(1234),
            ..Default::default()
        };
        assert_eq!(decide(&jobs), Decision::Wait(Wait::Retry(1234)));
        jobs.retry_at = None;
        jobs.paused = 1;
        assert_eq!(decide(&jobs), Decision::Wait(Wait::Paused));
        jobs.paused = 0;
        jobs.held_reply = 1;
        assert_eq!(decide(&jobs), Decision::Wait(Wait::Reply));
        jobs.held_reply = 0;
        jobs.awaiting_group = 1;
        assert_eq!(decide(&jobs), Decision::Wait(Wait::Group));
    }
}
