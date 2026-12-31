use anyhow::Result;
use e0d::{
    control,
    db::{Store, field, id, message, now, one, query},
    ensemble, follow, goals, ingress, queue,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;

fn start(db: &Connection, root: &Path) -> Result<Value> {
    let jobs = query(db, "SELECT id,task_id FROM jobs WHERE state='queued'", [])?;
    assert_eq!(jobs.len(), 1, "应当恰有一个待领取的任务");
    let job = field(&jobs[0], "id");
    ensemble::capture(db, root, field(&jobs[0], "task_id"))?;
    let turn = queue::claim(db, job, false)?;
    queue::begin(db, job, field(&turn, "attempt_id"))?;
    Ok(turn)
}

fn commitment(db: &Connection, root: &Path, turn: &Value, args: Value) -> Result<Value> {
    ensemble::call(
        db,
        root,
        field(turn, "job_id"),
        &id("C"),
        "e0_commitment",
        &args,
    )
}

fn reassign(db: &Connection, root: &Path, turn: &Value) -> Result<Value> {
    ensemble::call(
        db,
        root,
        field(turn, "job_id"),
        "assign",
        "e0_member_add",
        &json!({"role":"co"}),
    )
}

fn finish(db: &Connection, root: &Path, turn: &Value, text: &str) -> Result<()> {
    let job = field(turn, "job_id");
    let attempt = field(turn, "attempt_id");
    assert!(queue::returned(db, job, attempt, text)?);
    assert!(ensemble::finish(db, root, job, text)?);
    message(
        db,
        field(turn, "id"),
        field(turn, "worker"),
        "answer",
        text,
        json!({}),
    )?;
    assert!(queue::delivered(db, job, attempt)?);
    Ok(())
}

#[test]
fn due_commitment_wakes_the_coordinator_once_after_the_original_task_finishes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::create(dir.path())?;
    let root = &store.root;
    let due = now() + 600_000;
    let (goal, open, owner) = store.write(|db| {
        ensemble::init(db, root)?;
        let input = ingress::send(
            db,
            &json!({"text":"稍后核对回执","new_goal":{"name":"核对"}}),
        )?;
        let turn = start(db, root)?;
        let task = field(&input, "task_id");
        control::understand(db, task, "co-1", "到期核对回执")?;
        let register = |text: &str| commitment(db, root, &turn, json!({"text":text,"due_at":due}));
        let open = register("核对回执")?;
        let closed = register("已核对的事项")?;
        commitment(db, root, &turn, json!({"id":closed["id"]}))?;
        let owner = reassign(db, root, &turn)?;
        finish(db, root, &turn, "已登记，届时核对。")?;
        assert_eq!(
            one(db, "SELECT state FROM tasks WHERE id=?", [task])?["state"],
            "done"
        );

        let goal = field(&input, "goal_id");
        assert_eq!(follow::timers(db, due - 1)?, 0);
        control::apply(db, root, &json!({"id":goal,"action":"pause","rev":1}))?;
        assert_eq!(follow::timers(db, due)?, 0);
        follow::control(db, &json!({"action":"follow.pause","id":""}))?;
        control::apply(db, root, &json!({"id":goal,"action":"resume","rev":2}))?;
        assert_eq!(follow::timers(db, due)?, 0);
        follow::control(db, &json!({"action":"follow.resume","id":""}))?;
        assert_eq!(
            follow::timers(db, due)?,
            1,
            "没有普通提醒时也应派发到期承诺"
        );
        Ok((goal.to_owned(), field(&open, "id").to_owned(), owner))
    })?;
    drop(store);

    let reopened = Store::create(dir.path())?;
    let root = &reopened.root;
    reopened.write(|db| {
        assert!(queue::recover(db)?.is_empty());
        assert_eq!(follow::timers(db, due + 1)?, 0);
        follow::control(db, &json!({"action":"follow.pause","id":""}))?;
        let queued = one(db, "SELECT id FROM jobs WHERE state='queued'", [])?;
        assert!(queue::claim(db, field(&queued, "id"), false).is_err());
        follow::control(db, &json!({"action":"follow.resume","id":""}))?;
        let turn = start(db, root)?;
        assert_eq!(turn["goal_id"], goal);
        assert_eq!(turn["worker"], owner["id"]);
        assert_eq!(goals::state(db, &goal)?["commitments"][0]["id"], open);
        assert!(field(&turn, "prompt").contains(&open));
        commitment(db, root, &turn, json!({"id":open}))?;
        finish(db, root, &turn, "回执已核对。")?;
        assert_eq!(goals::state(db, &goal)?["commitments"], json!([]));
        assert_eq!(follow::timers(db, due + 2)?, 0);
        Ok(())
    })
}

#[test]
fn fulfilment_withdraws_an_unclaimed_followup_without_stopping_the_original_turn() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::create(dir.path())?;
    let root = &store.root;
    store.write(|db| {
        ensemble::init(db, root)?;
        ingress::send(db, &json!({"text":"复核进度"}))?;
        let turn = start(db, root)?;
        control::create_goal(db, field(&turn, "id"), "co-1", "进度", "复核进度")?;
        let due = now() + 600_000;
        let open = commitment(db, root, &turn, json!({"text":"核对进度","due_at":due}))?;
        let other = commitment(db, root, &turn, json!({"text":"复查结果","due_at":due}))?;
        assert_eq!(follow::timers(db, due + 1)?, 2);
        commitment(db, root, &turn, json!({"id":open["id"]}))?;
        let owner = reassign(db, root, &turn)?;
        finish(db, root, &turn, "已核对进度。")?;
        assert_eq!(follow::timers(db, due + 2)?, 0);
        let next = start(db, root)?;
        assert_eq!(next["worker"], owner["id"]);
        assert!(field(&next, "prompt").contains(field(&other, "id")));
        commitment(db, root, &next, json!({"id":other["id"]}))?;
        finish(db, root, &next, "已复查结果。")?;
        Ok(())
    })
}
