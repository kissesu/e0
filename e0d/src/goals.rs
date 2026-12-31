//! 任务可以从总对话转为目标。尝试按领取时的会话归属保留，不能随任务改写。
use crate::db::*;
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn coordinator(db: &Connection, goal: &str) -> Result<String> {
    Ok(db.query_row(
        "SELECT coalesce((SELECT coordinator FROM goals WHERE id=?),'co-1')",
        [goal],
        |r| r.get(0),
    )?)
}
pub fn owner(db: &Connection, task: &str) -> Result<String> {
    let goal: String =
        db.query_row("SELECT goal_id FROM tasks WHERE id=?", [task], |r| r.get(0))?;
    coordinator(db, &goal)
}
pub(crate) fn assign(db: &Connection, goal: &str, member: &str, by: &str) -> Result<()> {
    ensure!(
        db.execute(
            "UPDATE goals SET coordinator=?1 WHERE id=?2 AND state NOT IN ('terminated','done') AND EXISTS(
        SELECT 1 FROM members WHERE id=?1 AND group_id='core' AND status='active' AND role='co')",
            params![member, goal]
        )? == 1,
        "分管需要有效目标和核心群协调者"
    );
    db.execute("UPDATE jobs SET member_id=? WHERE state='queued' AND kind IN ('human','commitment') AND attempt_id='' AND task_id IN
        (SELECT id FROM tasks WHERE group_id='core' AND goal_id=?)",params![member,goal])?;
    db.execute("UPDATE tasks SET member_id=? WHERE goal_id=? AND group_id='core' AND state='queued' AND EXISTS(
        SELECT 1 FROM jobs j WHERE j.task_id=tasks.id AND j.kind IN ('human','commitment') AND j.state='queued' AND j.attempt_id='')",params![member,goal])?;
    db.execute("UPDATE handoffs SET recipient=? WHERE goal_id=? AND kind='result' AND read_by='' AND target_job='' AND recipient IN (SELECT id FROM members WHERE group_id='core' AND role='co')",params![member,goal])?;
    event(
        db,
        "goal.assigned",
        "",
        by,
        json!({"goal_id":goal,"coordinator":member}),
    )?;
    Ok(())
}

pub fn state(db: &Connection, goal: &str) -> Result<Value> {
    let progress = query(
        db,
        "SELECT id,rev,state,progress,updated_at FROM tasks WHERE goal_id=? AND group_id='core'
      AND state NOT IN ('done','stopped') ORDER BY updated_at DESC",
        [goal],
    )?;
    let commitments = query(
        db,
        "SELECT id,task_id,text,due_at FROM commitments WHERE goal_id=? AND state='open' ORDER BY due_at",
        [goal],
    )?;
    let follows = query(
        db,
        "SELECT id,kind,text,due_at FROM follows WHERE goal_id=? AND state='active' AND kind<>'preference'",
        [goal],
    )?;
    let pending = query(
        db,
        "SELECT id,kind,message_id,created_at,json_extract(card,'$.title') title FROM decisions WHERE goal_id=? AND state='pending'",
        [goal],
    )?;
    let decisions = query(
        db,
        "SELECT id,kind,state,answer,message_id FROM decisions WHERE goal_id=? AND state IN ('approved','answered','rejected') ORDER BY created_at DESC LIMIT 16",
        [goal],
    )?;
    let preferences = query(
        db,
        "SELECT id,goal_id,text FROM follows WHERE kind='preference' AND state='active' AND goal_id IN ('',?)",
        [goal],
    )?;
    let overview=query(db,"SELECT g.id,g.name,g.coordinator,g.state,g.goal_rev,
        (SELECT count(*) FROM tasks t WHERE t.goal_id=g.id AND t.state IN ('running','queued','waiting')) active,
        (SELECT count(*) FROM decisions d WHERE d.goal_id=g.id AND d.state='pending') pending,
        (SELECT min(due_at) FROM commitments c WHERE c.goal_id=g.id AND c.state='open') next_due
        FROM goals g WHERE g.state NOT IN ('terminated','done') ORDER BY g.updated_at DESC",[])?;
    Ok(
        json!({"goal_id":goal,"coordinator":coordinator(db,goal)?,"progress":progress,"commitments":commitments,
        "follows":follows,"pending":pending,"decisions":decisions,"preferences":preferences,"overview":overview}),
    )
}

pub fn session_goal(job: &Value) -> &str {
    if job["group_id"] == "core" {
        field(job, "goal_id")
    } else {
        ""
    }
}
pub fn home(root: &Path, provider: &str, group: &str, member: &str, goal: &str) -> PathBuf {
    let dir = root.join("native").join(provider).join(group);
    if goal.is_empty() {
        dir.join(member)
    } else {
        dir.join(format!("{member}.{}", sha(goal)))
    }
}
