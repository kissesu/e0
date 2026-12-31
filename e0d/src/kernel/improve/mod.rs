//! 自我改进入口。收集群没有访问源码和原始回执的能力。只有获准的目标才能启动修复。
use crate::{checklist, control, db::*, ensemble, environment, ingress};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) mod check;
mod observe;
pub(crate) mod source;
pub(crate) use observe::{adopted, end_observation};

const GOAL: &str = "e0-self";

// 在准备工作树前和登记事务里用同一条件选题。
fn issue(db: &Connection) -> Result<Option<Value>> {
    Ok(query(db, "SELECT p.*,s.rev source_rev,json_extract(s.body,'$.directory') directory,g.goal_rev,
        o.list_id repair,m.base batch_base,m.candidate,m.merged,m.remote
        FROM problems p JOIN goals g ON g.id=p.goal_id AND g.state='active'
        JOIN approval_policy s ON s.kind='source' AND json_extract(s.body,'$.directory')<>''
        LEFT JOIN work_observations o ON o.issue=p.id
        LEFT JOIN work_merges m ON m.list_id=o.list_id
        WHERE p.state='open' AND p.goal_id='e0-self'
        AND NOT EXISTS(SELECT 1 FROM foreground_waiting)
        AND NOT EXISTS(SELECT 1 FROM tasks t JOIN work_lists l ON l.task_id=t.id
            WHERE t.goal_id='e0-self' AND t.origin='improvement' AND t.state IN ('queued','running','waiting','unknown'))
        AND NOT EXISTS (SELECT 1 FROM problem_signals ps JOIN events ev ON ps.receipt=ev.id JOIN tasks src ON src.id=ev.task_id
          WHERE ps.id=p.last_signal AND src.origin='improvement')
        ORDER BY o.list_id IS NULL,p.priority DESC,p.created_at,p.rowid LIMIT 1", [])?.pop())
}

fn start(
    store: &Store,
    stop: &AtomicBool,
    backend: &mut dyn crate::kernel::merge::Backend,
) -> Result<bool> {
    let Some(problem) = store.read(issue)? else {
        return Ok(false);
    };
    if problem["repair"].is_string() {
        return observe::rollback(store, stop, backend, &problem);
    }
    let work = checklist::Start::prepare(
        store,
        required(&problem, "directory")?.to_owned(),
        problem["source_rev"].as_i64().unwrap(),
    )?;
    let registered = store.write(|db| {
        if stop.load(Ordering::Acquire) || issue(db)?.as_ref() != Some(&problem) {
            return Ok(false);
        }
        let key = field(&problem, "id");
        let title = format!("修复：{}", crate::problems::issue_title(&problem));
        let task = ingress::new_task(db, GOAL, "improvement", key, &title)?;
        let list = work.register(db, &task, "host", &json!({"project":GOAL,"fix":true,"items":[title]}))?;
        let (group, member) = ensemble::improvement_group(db, &store.root, &task, key, ensemble::Improvement::Fix)?;
        if list["blocked"].is_string() {
            checklist::preflight::waiting(db, &task)?;
        }
        let item = field(&list["items"][0], "item_id");
        let prompt = format!(
            "问题 {key}，错误码 {}，复现步骤 {}，同类信号 {} 次。只在清单工作树写复现用例和最小修复，用 e0_check 的 reproduce 提交目标和完整用例名。交回后宿主自动安排独立验证。不要提交 Git、联网或访问原仓库。",
            field(&problem,"code"),field(&problem,"reproduce"),problem["frequency"]
        );
        assign(db, &task, item, &member, &prompt)?;
        event(db, "improvement.assigned", &task, "host",
            json!({"issue":key,"group_id":group,"worker":member,"item_id":item,"signal":problem["last_signal"],"source_rev":problem["source_rev"]}))?;
        Ok(true)
    })?;
    if registered {
        let _ = work.dir.keep();
    }
    Ok(registered)
}

pub(crate) fn assign(
    db: &Connection,
    task: &str,
    item: &str,
    member: &str,
    prompt: &str,
) -> Result<String> {
    let job = enqueue(db, task, member, "work_fix", prompt)?;
    // 宿主直接派给工程师，没有上游成员回合。
    checklist::assign(db, item, &job, member, &job)?;
    db.execute("UPDATE problems SET state='fixing',updated_at=? WHERE id=(SELECT source FROM tasks WHERE id=?)",
        params![now(),task])?;
    Ok(job)
}

// 只在整批通过且推送确认后，按本次候选的独立复核回执记下修复经验。
pub(crate) fn remember(db: &Connection, task: &str, commit: &str) -> Result<()> {
    let row = one(db, "SELECT p.cluster,t.title,t.group_id,l.base,l.candidate,
        v.id verification,v.member_id,json_extract(v.data,'$.tree_hash') tree_hash,
        json_extract(c.spec,'$.target') target,json_extract(c.spec,'$.case') test,c.receipt reproduced
        FROM tasks t JOIN problems p ON p.id=t.source JOIN work_lists l ON l.task_id=t.id
        JOIN work_items i ON i.list_id=t.id AND i.kind='independent'
        JOIN work_reviews r ON r.list_id=t.id AND r.summary=i.proof
        JOIN events e ON e.id=r.receipt JOIN events v ON v.id=json_extract(e.data,'$.report')
        JOIN work_items f ON f.list_id=t.id AND f.kind='reproduce' JOIN work_checks c ON c.receipt=f.proof
        WHERE t.id=? AND v.kind='verification.submitted' AND r.verdict='supported' LIMIT 1", [task])?;
    let key = id("MEM");
    let member = field(&row, "member_id");
    let text = format!(
        "{}。用例 {} / {} 在基线 {} 失败，在候选 {} 通过。独立验证和全量测试通过，已合入 {}。",
        field(&row, "title"),
        field(&row, "target"),
        field(&row, "test"),
        field(&row, "base"),
        field(&row, "candidate"),
        commit
    );
    let scope = "本次修复和独立验证";
    db.execute("INSERT INTO goal_memory(id,goal_id,group_id,member_id,task_id,topic,text,scope,groups,verification,verdict,evidence,created_at)
        VALUES(?,'e0-self',?,?,?,?,?,?,'[]',?,'supported',?,?)",
        params![key,field(&row,"group_id"),member,task,field(&row,"cluster"),text,scope,field(&row,"verification"),row.to_string(),now()])?;
    event(
        db,
        "memory.written",
        task,
        member,
        json!({"id":key,"verification":row["verification"],"topic":row["cluster"],"scope":scope,"groups":[],"verdict":"supported","sha256":sha(&text)}),
    )?;
    Ok(())
}

pub(crate) fn finish(db: &Connection, issue: &str, group: &str, reason: &str) -> Result<()> {
    close_group(db, group, reason)?;
    db.execute("UPDATE problems SET state='unresolved',updated_at=? WHERE id=? AND state IN ('fixing','checking')",
        params![now(),issue])?;
    Ok(())
}

pub(super) fn close_group(db: &Connection, group: &str, reason: &str) -> Result<()> {
    if !group.is_empty()
        && db.execute(
            "UPDATE group_lifecycle SET close_requested=1,reason=?,
       stage=CASE WHEN stage='preparing' THEN 'preparing' ELSE 'closing' END,updated_at=?
       WHERE group_id=? AND stage IN ('preparing','ready') AND close_requested=0",
            params![reason, now(), group],
        )? == 1
    {
        let goal: String = db.query_row("SELECT goal_id FROM groups WHERE id=?", [group], |r| {
            r.get(0)
        })?;
        event(
            db,
            "group.closing",
            "",
            "host",
            json!({"group_id":group,"goal_id":goal,"reason":reason}),
        )?;
    }
    Ok(())
}

pub(super) fn revoke_task(db: &Connection, task: &str, reason: &str) -> Result<()> {
    control::stop_by(db, task, reason, "host")?;
    db.execute(
        "UPDATE problems SET state='open',updated_at=? WHERE id=(SELECT source FROM work_lists WHERE task_id=?)",
        params![now(), task],
    )?;
    Ok(())
}

// 源码目录撤销与阻止后续领取同一事务。
pub(crate) fn revoke(db: &Connection) -> Result<()> {
    end_observation(db, None)?;
    for row in query(
        db,
        "SELECT t.id FROM tasks t JOIN work_lists l ON l.task_id=t.id
        WHERE t.origin='improvement' AND t.state IN ('queued','running','waiting','unknown')
        AND NOT EXISTS(SELECT 1 FROM work_merges m WHERE m.list_id=t.id AND m.stage='released')",
        [],
    )? {
        revoke_task(db, field(&row, "id"), "源码目录已改变，旧候选不可采用")?;
    }
    Ok(())
}

fn replay(db: &Connection) -> Result<Option<Value>> {
    Ok(query(db,"SELECT r.signal,r.source_rev,g.goal_rev,e.task_id,r.spec,s.cluster
        FROM problem_replays r JOIN problem_signals s ON s.id=r.signal JOIN events e ON e.id=s.receipt
        JOIN tasks t ON t.id=e.task_id AND t.state<>'stopped'
        JOIN problems p ON p.cluster=s.cluster
        JOIN approval_policy a ON a.kind='source' AND a.rev=r.source_rev
        JOIN goals g ON g.id='e0-self' AND g.state='active'
        WHERE r.receipt='' AND p.state IN ('collecting','unresolved','reverted','superseded') AND json_extract(a.body,'$.directory')<>''
        AND s.rowid>coalesce((SELECT max(prev.rowid) FROM events a
            JOIN problem_signals prev ON prev.id=json_extract(a.data,'$.signal')
            WHERE a.kind='improvement.assigned' AND json_extract(a.data,'$.issue')=p.id),0)
        AND NOT EXISTS(SELECT 1 FROM foreground_waiting)
        ORDER BY r.rowid LIMIT 1",[])?.pop())
}

pub(crate) fn needed(store: &Store) -> Result<bool> {
    store.read(|db| Ok(observe::needed(db)? || replay(db)?.is_some() || issue(db)?.is_some()))
}

pub(crate) fn advance(store: &Store, stop: &AtomicBool) -> Result<bool> {
    advance_with(store, stop, &mut crate::kernel::merge::Host)
}

pub(crate) fn advance_with(
    store: &Store,
    stop: &AtomicBool,
    backend: &mut dyn crate::kernel::merge::Backend,
) -> Result<bool> {
    store.write(observe::advance)?;
    let Some(slot) = crate::kernel::merge::locked(store)? else {
        return Ok(false);
    };
    if let Some(pending) = store.read(replay)? {
        let current = || {
            store.read(|db| {
                ensure!(
                    !stop.load(Ordering::Acquire) && replay(db)?.as_ref() == Some(&pending),
                    "前台有工作或复现依据已变化"
                );
                Ok(())
            })
        };
        let result = check::replay_issue(store, &pending, &current);
        return store.receipt(|db| {
            if stop.load(Ordering::Acquire) || replay(db)?.as_ref() != Some(&pending) {
                return Ok(false);
            }
            let result = match &result {
                Ok(out) => out,
                Err(err) => {
                    event(
                        db,
                        "problem.replay_failed",
                        "",
                        "host",
                        json!({"signal":pending["signal"],"reason_hash":sha(err.to_string())}),
                    )?;
                    &Value::Null
                }
            };
            crate::problems::replayed(db, &pending, result)?;
            Ok(true)
        });
    }
    drop(slot);
    start(store, stop, backend)
}

#[cfg(test)]
mod tests;
