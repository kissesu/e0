//! 新目标的首次理解由真实收件、成员工具和交付机制共同验证。所有写入仅限临时目录。
use anyhow::Result;
use e0d::{
    control,
    db::{Store, field, message, one, required},
    ensemble, ingress, queue,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;

fn isolated(check: impl FnOnce(&Connection, &Path) -> Result<()>) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::create(dir.path())?;
    store.write(|db| {
        ensemble::init(db, &store.root)?;
        check(db, &store.root)
    })
}

fn start(db: &Connection, root: &Path, receipt: &Value) -> Result<Value> {
    let task = required(receipt, "task_id")?;
    ensemble::capture(db, root, task)?;
    let job: String = db.query_row(
        "SELECT id FROM jobs WHERE task_id=? AND state='queued'",
        [task],
        |r| r.get(0),
    )?;
    let turn = queue::claim(db, &job, false)?;
    queue::begin(db, &job, required(&turn, "attempt_id")?)?;
    Ok(turn)
}

fn finish(db: &Connection, root: &Path, turn: &Value, visible: bool) -> Result<()> {
    let job = required(turn, "job_id")?;
    let attempt = required(turn, "attempt_id")?;
    assert!(queue::returned(db, job, attempt, "普通回复")?);
    // 回执重放不得再次派发补交或重复报告失败。
    for _ in 0..2 {
        assert_eq!(ensemble::finish(db, root, job, "普通回复")?, visible);
    }
    if visible {
        message(
            db,
            required(turn, "id")?,
            required(turn, "worker")?,
            "answer",
            "普通回复",
            json!({}),
        )?;
    }
    queue::delivered(db, job, attempt)?;
    Ok(())
}

#[test]
fn provisional_names_and_task_titles_use_whole_structured_input() -> Result<()> {
    isolated(|db, _| {
        let expected = "请核对所有门店的月度催款清单";
        let entry = json!({"conclusion":expected,"next":"找出日期缺失的行".repeat(22)});
        for (text, given, expected) in [
            (entry.to_string(), "", expected),
            (serde_json::to_string_pretty(&entry)?, "", expected),
            (format!("```json\n{entry}\n```"), "", expected),
            (json!([entry]).to_string(), "人类指定名称", expected),
            (
                json!({"title":" ","摘要":expected}).to_string(),
                "",
                expected,
            ),
            (json!({"id":"ID-287","count":12}).to_string(), "", "新目标"),
        ] {
            let receipt = ingress::send(db, &json!({"text":text,"new_goal":{"name":given}}))?;
            let row = one(
                db,
                "SELECT g.name,g.goal,t.title,m.text,j.prompt
                FROM goals g JOIN messages m ON m.id=g.origin_id JOIN tasks t ON t.id=m.task_id
                JOIN jobs j ON j.task_id=t.id WHERE g.id=?",
                [required(&receipt, "goal_id")?],
            )?;
            assert_eq!(row["name"], if given.is_empty() { expected } else { given });
            assert_eq!(row["title"], expected);
            for key in ["goal", "text", "prompt"] {
                assert_eq!(row[key], text);
            }
        }
        Ok(())
    })
}

#[test]
fn direct_goal_requires_separate_fields_and_name_before_writing() -> Result<()> {
    isolated(|db, root| {
        let receipt = ingress::send(db, &json!({"text":"复核资料","new_goal":{}}))?;
        let goal = required(&receipt, "goal_id")?;
        let turn = start(db, root, &receipt)?;
        let call = |args: &Value| {
            ensemble::call(
                db,
                root,
                field(&turn, "job_id"),
                "understand",
                "e0_goal_understanding",
                args,
            )
        };
        let mut details = json!({"text":"检查资料","facts":"有三份","hypotheses":"暂无","questions":"暂无","name":"资料检查"});
        assert!(call(&json!({"text":"检查资料"})).is_err());
        for key in ["facts", "hypotheses", "questions", "name"] {
            let mut partial = details.clone();
            partial.as_object_mut().unwrap().remove(key);
            assert!(call(&partial).is_err(), "漏检 {key}");
            partial[key] = json!("  ");
            assert!(call(&partial).is_err(), "漏检空白 {key}");
        }
        assert_eq!(
            one(
                db,
                "SELECT name,(SELECT count(*) FROM revisions WHERE goal_id=?1 AND kind='understanding') n FROM goals WHERE id=?1",
                [goal]
            )?,
            json!({"name":"复核资料","n":0})
        );
        control::apply(
            db,
            root,
            &json!({"action":"rename","id":goal,"rev":1,"text":"我的名称"}),
        )?;
        details.as_object_mut().unwrap().remove("name");
        assert_eq!(call(&details)?, call(&details)?);
        finish(db, root, &turn, true)?;
        assert_eq!(
            one(
                db,
                "SELECT name,text FROM goals JOIN revisions ON goal_id=id WHERE id=? AND kind='understanding'",
                [goal]
            )?,
            json!({"name":"我的名称","text":"检查资料\n\n已知事实\n有三份\n\n假设\n暂无\n\n待确认问题\n暂无"})
        );
        Ok(())
    })
}

#[test]
fn direct_goal_late_name_during_pause_does_not_commit_half_a_submission() -> Result<()> {
    isolated(|db, root| {
        let receipt = ingress::send(db, &json!({"text":"核对资料","new_goal":{}}))?;
        let goal = required(&receipt, "goal_id")?;
        let turn = start(db, root, &receipt)?;
        control::apply(db, root, &json!({"action":"pause","id":goal,"rev":1}))?;
        let details = json!({"text":"逐份核对","facts":"收到材料","hypotheses":"暂无","questions":"暂无","name":"核对原件"});
        let late = ensemble::call(
            db,
            root,
            field(&turn, "job_id"),
            "pause",
            "e0_goal_understanding",
            &details,
        );
        assert!(late.is_err());
        assert_eq!(
            one(
                db,
                "SELECT name,(SELECT count(*) FROM revisions WHERE goal_id=?1 AND kind='understanding') n FROM goals WHERE id=?1",
                [goal]
            )?,
            json!({"name":"核对资料","n":0})
        );
        finish(db, root, &turn, false)?;
        assert!(start(db, root, &receipt).is_err(), "暂停时不可派发补交");
        control::apply(db, root, &json!({"action":"resume","id":goal,"rev":2}))?;
        let repair = start(db, root, &receipt)?;
        ensemble::call(
            db,
            root,
            field(&repair, "job_id"),
            "resume",
            "e0_goal_understanding",
            &details,
        )?;
        finish(db, root, &repair, true)?;
        assert_eq!(
            one(db, "SELECT name FROM goals WHERE id=?", [goal])?["name"],
            "核对原件"
        );
        Ok(())
    })
}

#[test]
fn direct_goal_missing_submission_gets_one_repair_then_stops() -> Result<()> {
    isolated(|db, root| {
        let receipt = ingress::send(db, &json!({"text":"复核资料","new_goal":{"name":"已命名"}}))?;
        let task = required(&receipt, "task_id")?;
        let first = start(db, root, &receipt)?;
        finish(db, root, &first, false)?;
        assert_ne!(
            one(db, "SELECT state FROM tasks WHERE id=?", [task])?["state"],
            "done"
        );
        let repair = start(db, root, &receipt)?;
        assert!(
            ensemble::call(
                db,
                root,
                field(&repair, "job_id"),
                "extra",
                "e0_preference_save",
                &json!({"text":"不应再执行其他操作"})
            )
            .is_err()
        );
        finish(db, root, &repair, false)?;
        assert_eq!(one(db, "SELECT count(*) FILTER (WHERE kind='job.failed' AND json_extract(data,'$.code')='missing_understanding') jobs,
             count(*) FILTER (WHERE kind='task.failed') tasks FROM events WHERE task_id=?", [task])?,
            json!({"jobs":1,"tasks":1}));
        assert_eq!(one(db, "SELECT state,(SELECT count(*) FROM jobs WHERE task_id=?1) jobs,
            (SELECT count(*) FROM messages WHERE task_id=?1 AND kind='failure') failures,
            (SELECT count(*) FROM revisions WHERE goal_id=t.goal_id AND kind='understanding') records
            FROM tasks t WHERE id=?1", [task])?, json!({"state":"failed","jobs":2,"failures":1,"records":0}));
        Ok(())
    })
}

#[test]
fn direct_goal_accepts_existing_understanding_and_preserves_ordinary_turns() -> Result<()> {
    isolated(|db, root| {
        let receipt = ingress::send(db, &json!({"text":"复核资料","new_goal":{"name":"已命名"}}))?;
        let turn = start(db, root, &receipt)?;
        control::understand(
            db,
            field(&turn, "id"),
            field(&turn, "worker"),
            "先前已记录的理解",
        )?;
        finish(db, root, &turn, true)?;
        let followup = ingress::send(db, &json!({"text":"继续谈谈","goal_id":receipt["goal_id"]}))?;
        let next = start(db, root, &followup)?;
        finish(db, root, &next, true)?;
        let ordinary = ingress::send(db, &json!({"text":"建立长期事项"}))?;
        let coordinator = start(db, root, &ordinary)?;
        let job = required(&coordinator, "job_id")?;
        ensemble::call(
            db,
            root,
            job,
            "create",
            "e0_goal_create",
            &json!({"name":"核对","goal":"明确范围"}),
        )?;
        ensemble::call(
            db,
            root,
            job,
            "simple",
            "e0_goal_understanding",
            &json!({"text":"按原范围核对"}),
        )?;
        finish(db, root, &coordinator, true)?;
        assert_eq!(one(db, "SELECT count(*) n FROM jobs", [])?["n"], 3);
        Ok(())
    })
}

#[test]
fn direct_goal_keeps_first_submission_on_human_correction() -> Result<()> {
    for submitted in [false, true] {
        isolated(|db, root| {
            let receipt = ingress::send(db, &json!({"text":"复核目录","new_goal":{}}))?;
            let goal = required(&receipt, "goal_id")?;
            let task = required(&receipt, "task_id")?;
            let first = start(db, root, &receipt)?;
            let submit = |turn: &Value| {
                ensemble::call(
                    db,
                    root,
                    field(turn, "job_id"),
                    "complete",
                    "e0_goal_understanding",
                    &json!({"text":"核对目录","facts":"收到目录","hypotheses":"暂无","questions":"暂无","name":"目录验收"}),
                )
            };
            if submitted {
                submit(&first)?;
            }
            let second = ingress::send(
                db,
                &json!({"text":"补充一份清单","goal_id":goal,"task_id":task}),
            )?;
            assert_eq!(second["task_id"], task);
            let turn = start(db, root, &second)?;
            assert_eq!(turn["job_kind"], "reconsider");
            assert_ne!(turn["source"], first["source"]);
            finish(db, root, &turn, submitted)?;
            if !submitted {
                let repair = start(db, root, &second)?;
                assert_eq!(repair["job_kind"], "goal_understanding");
                submit(&repair)?;
                finish(db, root, &repair, true)?;
            }
            assert_eq!(
                one(
                    db,
                    "SELECT name,(SELECT count(*) FROM revisions WHERE goal_id=?1 AND kind='understanding') n FROM goals WHERE id=?1",
                    [goal]
                )?,
                json!({"name":"目录验收","n":1})
            );
            assert_eq!(
                one(db, "SELECT state FROM tasks WHERE id=?", [task])?["state"],
                "done"
            );
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn direct_goal_can_resume_a_repair_interrupted_by_pause() -> Result<()> {
    for resumed in [false, true] {
        isolated(|db, root| {
            let receipt = ingress::send(db, &json!({"text":"核对目录","new_goal":{}}))?;
            let goal = required(&receipt, "goal_id")?;
            let first = start(db, root, &receipt)?;
            finish(db, root, &first, false)?;
            let repair = start(db, root, &receipt)?;
            control::apply(db, root, &json!({"action":"pause","id":goal,"rev":1}))?;
            let submit = |turn: &Value| {
                ensemble::call(
                    db,
                    root,
                    field(turn, "job_id"),
                    "complete",
                    "e0_goal_understanding",
                    &json!({"text":"核对目录","facts":"收到目录","hypotheses":"暂无","questions":"暂无","name":"目录验收"}),
                )
            };
            assert!(submit(&repair).is_err());
            let resume = || control::apply(db, root, &json!({"action":"resume","id":goal,"rev":2}));
            if resumed {
                resume()?;
            }
            finish(db, root, &repair, false)?;
            if !resumed {
                assert!(start(db, root, &receipt).is_err(), "暂停时不可补交");
                resume()?;
            }
            let retry = start(db, root, &receipt)?;
            assert_eq!(retry["job_kind"], "goal_understanding");
            submit(&retry)?;
            finish(db, root, &retry, true)?;
            assert_eq!(
                one(
                    db,
                    "SELECT name,(SELECT count(*) FROM revisions WHERE goal_id=?1 AND kind='understanding') n FROM goals WHERE id=?1",
                    [goal]
                )?,
                json!({"name":"目录验收","n":1})
            );
            Ok(())
        })?;
    }
    Ok(())
}
