//! 自我改进入口。收集群没有访问源码和原始回执的能力。只有获准的目标才能启动修复。
use crate::{approval, control, db::*, ensemble, environment, ingress, supervise};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

mod prompt;
pub(crate) mod source;

const GOAL: &str = "e0-self";

pub(crate) fn summary(db: &Connection) -> Result<Value> {
    let problems = query(
        db,
        "SELECT id,code,reproduce,priority,frequency,state,first_signal,last_signal,created_at,updated_at,
            (SELECT json_extract(e.data,'$.action') FROM problem_signals s JOIN events e ON e.id=s.receipt
             WHERE s.id=problems.last_signal AND problems.code='environment') action
            FROM problems ORDER BY priority DESC,updated_at DESC LIMIT 100",
        [],
    )?;
    let signals = query(
        db,
        "SELECT id,code,receipt,metric,reproduce,created_at FROM problem_signals ORDER BY rowid DESC LIMIT 100",
        [],
    )?;
    let mut runs=query(db,"SELECT i.id,i.issue,i.stage,i.fix_group,i.fix_task,i.check_group,i.check_task,i.proposal,
        i.initial_commit,i.commit_id,i.adopted_cursor,i.reason,i.baseline,i.comparison,i.created_at,i.updated_at,
        json_extract(i.initial_manifest,'$.build') old_build,json_extract(i.candidate,'$.build') new_build,
        i.initial_manifest,i.candidate,
        (SELECT e.id FROM events e JOIN task_releases t ON e.task_id=t.task_id JOIN releases r ON r.id=t.release_id
            WHERE i.adopted_cursor>0 AND e.seq>i.adopted_cursor AND e.kind='accepted' AND e.build=json_extract(i.candidate,'$.build')
            AND r.manifest=i.candidate ORDER BY e.seq LIMIT 1) first_use
        FROM improvement_runs i ORDER BY i.rowid DESC LIMIT 50",[])?;
    let checks = query(
        db,
        "SELECT c.receipt,c.run,c.kind,c.revision,c.round,c.status,c.passed,c.at,c.result_hash,
            json_extract(e.data,'$.command') command FROM improvement_checks c JOIN events e ON e.id=c.receipt
         ORDER BY c.rowid DESC LIMIT 250",
        [],
    )?;
    let receipts=query(db,"SELECT id,kind,at,json_extract(data,'$.run') run,json_extract(data,'$.version_receipt') handshake
        FROM events WHERE kind IN ('improvement.adopted','improvement.verified','improvement.reverted','improvement.handoff',
        'improvement.compared','improvement.regressed','improvement.rebuilt') ORDER BY seq DESC LIMIT 200",[])?;
    for row in &mut runs {
        let before = parsed(field(row, "initial_manifest"));
        let candidate = parsed(field(row, "candidate"));
        if let Some(object) = row.as_object_mut() {
            object.remove("initial_manifest");
            object.remove("candidate");
        }
        row["permit"] = json!(
            candidate.is_object()
                && before["build"].is_string()
                && approval::has_permit(db, &before, &candidate)?
        );
        for key in ["baseline", "comparison"] {
            row[key] = parsed(field(row, key));
        }
    }
    Ok(
        json!({"problems":problems,"signals":signals,"runs":runs,"checks":checks,"receipts":receipts}),
    )
}

pub(crate) mod check;
mod rollout;
pub(crate) use rollout::loaded;

fn load(db: &Connection, key: &str) -> Result<Value> {
    one(db,"SELECT i.*,p.code,p.reproduce,p.frequency,p.cluster,p.last_signal,
        t.state fix_state,t.cleaned fix_cleaned,t.rev fix_rev,g.state goal_state,g.goal_rev current_goal,
        (SELECT stage FROM group_lifecycle WHERE group_id=i.fix_group) fix_stage,
        (SELECT stage FROM group_lifecycle WHERE group_id=i.check_group) check_stage,
        (SELECT state FROM proposals WHERE id=i.proposal) decision,
        (SELECT rev FROM approval_policy WHERE kind='source') current_source
        FROM improvement_runs i JOIN problems p ON p.id=i.issue
        JOIN tasks t ON t.id=i.fix_task JOIN goals g ON g.id='e0-self' WHERE i.id=?",[key])
}

fn start(db: &Connection, root: &Path) -> Result<Option<Value>> {
    let Some(issue) = query(
        db,
        "SELECT p.*,s.rev source_rev,g.goal_rev FROM problems p
        JOIN goals g ON g.id=p.goal_id AND g.state='active'
        JOIN approval_policy s ON s.kind='source' AND json_extract(s.body,'$.directory')<>''
        WHERE p.state='open' AND p.goal_id='e0-self'
        AND NOT EXISTS (SELECT 1 FROM problem_signals ps JOIN events ev ON ps.receipt=ev.id JOIN tasks src ON src.id=ev.task_id
          WHERE ps.id=p.last_signal AND src.origin='improvement')
        ORDER BY p.priority DESC,p.created_at LIMIT 1",
        [],
    )?
    .pop() else {
        return Ok(None);
    };
    let key = id("IM");
    let issue_id = field(&issue, "id");
    let task = ingress::new_task(
        db,
        GOAL,
        "improvement",
        "",
        &format!("修复：{}", crate::problems::issue_title(&issue)),
    )?;
    let (group, member) = ensemble::improvement_group(db, root, &task, issue_id, false)?;
    let at = now();
    let manifest = supervise::manifest()?;
    db.execute("INSERT INTO improvement_runs(id,issue,stage,source_rev,goal_rev,initial_manifest,fix_group,fix_task,first_signal,signal_count,created_at,updated_at)
        VALUES(?,?,'preparing',?,?,?,?,?,?,?,?,?)",params![key,issue_id,issue["source_rev"].as_i64(),
        issue["goal_rev"].as_i64(),manifest.to_string(),group,task,issue["last_signal"].as_str(),issue["frequency"].as_i64(),at,at])?;
    db.execute("UPDATE problems SET state='fixing' WHERE id=?", [issue_id])?;
    event(
        db,
        "improvement.assigned",
        &task,
        "host",
        json!({"run":key,"issue":issue_id,"group_id":group,"worker":member,"signal":issue["last_signal"],"source_rev":issue["source_rev"]}),
    )?;
    Ok(Some(load(db, &key)?))
}

fn close_group(db: &Connection, group: &str, reason: &str) -> Result<()> {
    if !group.is_empty()
        && db.execute(
            "UPDATE group_lifecycle SET close_requested=1,reason=?,
       stage=CASE WHEN stage='preparing' THEN 'preparing' ELSE 'closing' END,updated_at=?
       WHERE group_id=? AND stage IN ('preparing','ready') AND close_requested=0",
            params![reason, now(), group],
        )? == 1
    {
        event(
            db,
            "group.closing",
            "",
            "host",
            json!({"group_id":group,"goal_id":GOAL,"reason":reason}),
        )?;
    }
    Ok(())
}

fn invalidate(db: &Connection, row: &Value, stage: &str, reason: &str) -> Result<()> {
    for task in ["fix_task", "check_task"] {
        if !field(row, task).is_empty() {
            control::stop_by(db, field(row, task), reason, "host")?;
        }
    }
    for group in ["fix_group", "check_group"] {
        close_group(db, field(row, group), reason)?;
    }
    db.execute(
        "DELETE FROM release_permits WHERE proposal=? OR proposal=nullif(?,'')",
        params![field(row, "id"), field(row, "proposal")],
    )?;
    db.execute(
        "UPDATE proposals SET state='invalidated',resolved_at=? WHERE id=? AND state='pending'",
        params![now(), field(row, "proposal")],
    )?;
    db.execute(
        "UPDATE improvement_runs SET stage=?,reason=?,updated_at=? WHERE id=?",
        params![stage, redact(reason), now(), field(row, "id")],
    )?;
    db.execute(
        "UPDATE problems SET state=? WHERE id=?",
        params![
            if stage == "cancelled" {
                "open"
            } else {
                "unresolved"
            },
            field(row, "issue")
        ],
    )?;
    event(
        db,
        "improvement.stopped",
        field(row, "fix_task"),
        "host",
        json!({"run":row["id"],"stage":stage,"reason":reason}),
    )?;
    Ok(())
}

/// 修复者只可领取专用临时回合。收窄后丢弃旧候选，原问题由改进调度器按新范围重新领用。
pub(super) fn revoke_task(db: &Connection, task: &str) -> Result<()> {
    let key: String = db.query_row(
        "SELECT id FROM improvement_runs WHERE fix_task=?1 OR check_task=?1",
        [task],
        |r| r.get(0),
    )?;
    invalidate(
        db,
        &load(db, &key)?,
        "cancelled",
        "授权已收窄，按新范围重新修复",
    )
}

/// 目录撤销与阻止后续领取同一事务。正在运行的构建在轮询中取消，不依赖模型自行停下。
pub(crate) fn revoke(db: &Connection) -> Result<()> {
    let rows = query(
        db,
        "SELECT id FROM improvement_runs WHERE stage NOT IN ('cancelled','failed','reverted','superseded','observing')",
        [],
    )?;
    for id in rows {
        let row = load(db, field(&id, "id"))?;
        invalidate(db, &row, "cancelled", "源码目录已改变，旧候选不可采用")?;
    }
    Ok(())
}

fn current(db: &Connection, row: &Value) -> Result<()> {
    let live = load(db, field(row, "id"))?;
    ensure!(
        live["stage"] == row["stage"]
            && live["current_source"] == row["source_rev"]
            && live["current_goal"] == row["goal_rev"]
            && live["goal_state"] == "active",
        "目标、授权或处理阶段已改变"
    );
    ensure!(
        live["fix_rev"] == 1
            && !matches!(field(&live, "fix_state"), "unknown" | "failed" | "stopped"),
        "修复任务已改变或中止"
    );
    if !field(row, "check_task").is_empty() {
        let active:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE id=? AND rev=1 AND state IN ('queued','running','done'))",
            [field(row,"check_task")],|r|r.get(0))?;
        ensure!(active, "验证任务已经停止");
    }
    Ok(())
}

fn prepare(store: &Store, row: &Value) -> Result<bool> {
    if row["fix_stage"] != "ready" {
        return Ok(false);
    }
    let base = source::checkout(store, row)?;
    store.write(|db| {
        current(db, row)?;
        let task = field(row, "fix_task");
        let member = format!("{}-en-1", field(row, "fix_group"));
        let job = enqueue(db, task, &member, "improve_fix", &prompt::prompt(row))?;
        db.execute(
            "UPDATE improvement_runs SET stage='fixing',initial_commit=?,updated_at=? WHERE id=?",
            params![base, now(), field(row, "id")],
        )?;
        event(
            db,
            "improvement.checkout",
            task,
            "host",
            json!({"run":row["id"],"group_id":row["fix_group"],"job_id":job,"commit":base}),
        )?;
        Ok(true)
    })
}

fn freeze(store: &Store, row: &Value) -> Result<bool> {
    if row["fix_state"] != "done" || row["fix_cleaned"] != 1 {
        return Ok(false);
    }
    let revision = source::candidate(store, row)?;
    store.write(|db|{
        current(db,row)?;
        let task=ingress::new_task(db,GOAL,"improvement","",&format!("独立复跑：{}",crate::problems::issue_title(row)))?;
        let (group,member)=ensemble::improvement_group(db,&store.root,&task,field(row,"issue"),true)?;
        ensure!(row["fix_group"]!=group,"不能由修复群自行验证");
        db.execute("UPDATE improvement_runs SET stage='checking',commit_id=?,check_group=?,check_task=?,updated_at=? WHERE id=?",
            params![revision.commit,group,task,now(),field(row,"id")])?;
        db.execute("UPDATE problems SET state='checking' WHERE id=?",[field(row,"issue")])?;
        event(db,"improvement.frozen",&task,"host",json!({"run":row["id"],"group_id":group,"worker":member,"fix_task":row["fix_task"],
            "revision":revision.commit,"protected":revision.protected,"diff_hash":sha(revision.diff)}))?;
        close_group(db,field(row,"fix_group"),"源码提交已固定，交给独立验证群")?;
        Ok(true)
    })
}

fn foreground(db: &Connection) -> Result<bool> {
    Ok(
        db.query_row("SELECT EXISTS(SELECT 1 FROM foreground_waiting)", [], |r| {
            r.get(0)
        })?,
    )
}

fn next(db: &Connection, root: &Path) -> Result<Option<Value>> {
    if foreground(db)? {
        return Ok(None);
    }
    if let Some(key)=query(db,"SELECT id FROM improvement_runs WHERE stage NOT IN ('failed','cancelled','reverted','observing','superseded') ORDER BY rowid LIMIT 1",[])?.pop(){
        return Ok(Some(load(db,field(&key,"id"))?))
    }
    start(db, root)
}

fn replay(db: &Connection) -> Result<Option<Value>> {
    Ok(query(db,"SELECT r.signal,r.source_rev,g.goal_rev,e.task_id,r.spec,s.cluster
        FROM problem_replays r JOIN problem_signals s ON s.id=r.signal JOIN events e ON e.id=s.receipt
        JOIN tasks t ON t.id=e.task_id AND t.state<>'stopped'
        JOIN problems p ON p.cluster=s.cluster
        JOIN approval_policy a ON a.kind='source' AND a.rev=r.source_rev
        JOIN goals g ON g.id='e0-self' AND g.state='active'
        WHERE r.receipt='' AND p.state IN ('collecting','unresolved','reverted','superseded') AND json_extract(a.body,'$.directory')<>''
        AND s.rowid>coalesce((SELECT max(prev.rowid) FROM improvement_runs i
            JOIN problem_signals prev ON prev.id=i.first_signal WHERE i.issue=p.id),0)
        AND NOT EXISTS(SELECT 1 FROM foreground_waiting)
        ORDER BY r.rowid LIMIT 1",[])?.pop())
}

pub(crate) fn needed(store: &Store) -> Result<bool> {
    store.read(|db|Ok(db.query_row("SELECT
      EXISTS(SELECT 1 FROM improvement_runs i WHERE i.cleaned=0 AND i.stage IN ('observing','superseded','failed','cancelled','reverted'))
      OR EXISTS(SELECT 1 FROM improvement_runs i WHERE i.stage='observing' AND EXISTS(SELECT 1 FROM events e WHERE e.seq>i.since AND e.kind IN ('local.reminder','problem.report','task.completed','task.failed','version.loaded')))
      OR NOT EXISTS(SELECT 1 FROM foreground_waiting) AND (
        EXISTS(SELECT 1 FROM improvement_runs i WHERE i.stage NOT IN ('failed','cancelled','reverted','superseded','observing')
          AND (i.stage<>'fixing' OR EXISTS(SELECT 1 FROM tasks t WHERE t.id=i.fix_task AND t.state IN ('done','failed','stopped','unknown'))))
        OR EXISTS(SELECT 1 FROM problems p JOIN goals g ON p.goal_id=g.id CROSS JOIN approval_policy a
          WHERE a.kind='source' AND json_extract(a.body,'$.directory')<>'' AND p.state='open' AND g.state='active' AND g.id='e0-self'
          AND NOT EXISTS(SELECT 1 FROM improvement_runs WHERE stage='fixing')
          AND NOT EXISTS (SELECT 1 FROM problem_signals ps JOIN events ev ON ps.receipt=ev.id JOIN tasks src ON src.id=ev.task_id
            WHERE ps.id=p.last_signal AND src.origin='improvement')))",[],|r|r.get::<_,bool>(0))? || replay(db)?.is_some()))
}

pub(crate) fn advance(store: &Store, stop: &std::sync::atomic::AtomicBool) -> Result<bool> {
    rollout::clean(store)?;
    store.write(rollout::observe)?;
    let Some(_slot) = crate::kernel::merge::locked(store)? else {
        return Ok(false);
    };
    if let Some(pending) = store.read(replay)? {
        let current = || {
            store.read(|db| {
                ensure!(
                    !stop.load(std::sync::atomic::Ordering::Acquire)
                        && replay(db)?.as_ref() == Some(&pending),
                    "前台有工作或复现依据已变化"
                );
                Ok(())
            })
        };
        let result = check::replay_issue(store, &pending, &current);
        return store.receipt(|db| {
            if stop.load(std::sync::atomic::Ordering::Acquire)
                || replay(db)?.as_ref() != Some(&pending)
            {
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
    drop(_slot);
    let row = store.write(|db| next(db, &store.root))?;
    let Some(row) = row else { return Ok(false) };
    let step = || -> Result<bool> {
        if row["goal_state"] == "paused" {
            return Ok(false);
        }
        current_read(store, &row)?;
        match field(&row, "stage") {
            "preparing" => prepare(store, &row),
            "fixing" => freeze(store, &row),
            "checking" if row["check_stage"] == "ready" => check::verify(store, &row, stop),
            "checking" => Ok(false),
            "rebuilding" => rollout::rebuild(store, &row, stop),
            _ => rollout::transfer(store, &row),
        }
    };
    match step() {
        Ok(done) => Ok(done),
        Err(_) if stop.load(std::sync::atomic::Ordering::Acquire) => Ok(false),
        Err(err) => {
            store.write(|db| {
                let live = load(db, field(&row, "id"))?;
                if live["stage"] == row["stage"] && live["goal_state"] != "paused" {
                    invalidate(db, &row, "failed", &format!("{err:#}"))?;
                }
                Ok(())
            })?;
            rollout::clean(store)?;
            Ok(true)
        }
    }
}

fn current_read(store: &Store, row: &Value) -> Result<()> {
    store.read(|db| current(db, row))
}

#[cfg(test)]
mod tests;
