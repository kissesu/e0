//! 群内协作。调用者持有宿主的短事务，任何成员操作都从本次派发反查身份。
use crate::db::{
    child, clean, enqueue, event, field, id, now, one, parsed, query, redact, sha as hash,
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;

mod catalog;
mod config;
mod delivery;
mod records;
mod repair;
mod roster;
mod verification;

pub use config::{capture, migrate_config, read_config, save_config, save_config_with_draft};
pub use delivery::{context, finish};
pub use repair::human_input;
pub use roster::init;
pub use verification::receipt_success;

const CORE: &str = "core";

struct Actor {
    job: String,
    kind: String,
    task: String,
    snapshot: String,
    project: String,
    group: String,
    member: String,
    role: String,
    attempt: String,
    rev: i64,
}

impl Actor {
    fn resolve(db: &Connection, job: &str) -> Result<Self> {
        db.query_row(
            "SELECT j.id,j.kind,t.id,t.snapshot,t.project_id,t.group_id,m.id,m.role,j.attempt_id,t.rev
             FROM jobs j JOIN tasks t ON j.task_id=t.id
             JOIN members m ON m.id=j.member_id AND m.group_id=t.group_id
             JOIN groups g ON g.id=m.group_id LEFT JOIN projects p ON p.id=t.project_id
             WHERE j.id=? AND j.state IN ('claimed','running') AND t.state IN ('queued','claimed','running')
               AND m.status='active' AND g.status='active' AND j.rev=t.rev
               AND (t.project_id='' OR (p.state<>'terminated' AND p.goal_rev=t.goal_rev))",
            [job],
            |r| {
                Ok(Self {
                    job: r.get(0)?,
                    kind: r.get(1)?,
                    task: r.get(2)?,
                    snapshot: r.get(3)?,
                    project: r.get(4)?,
                    group: r.get(5)?,
                    member: r.get(6)?,
                    role: r.get(7)?,
                    attempt: r.get(8)?,
                    rev: r.get(9)?,
                })
            },
        )
        .context("任务、成员或已生效的依据不再允许本次调用")
    }
    fn record(&self, db: &Connection, kind: &str, mut data: Value) -> Result<String> {
        data["attempt_id"] = json!(self.attempt);
        data["job_id"] = json!(self.job);
        event(db, kind, &self.task, &self.member, data)
    }
}

pub fn tools(db: &Connection, member: &str) -> Result<Vec<Value>> {
    let (role, group): (String, String) = db
        .query_row(
            "SELECT m.role,m.group_id FROM members m JOIN groups g ON g.id=m.group_id
          WHERE m.id=? AND m.status='active' AND g.status='active'",
            [member],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .context("该成员当前不可用")?;
    Ok(catalog::catalog()
        .iter()
        .filter(|op| op.allows(&group, &role))
        .map(|op| op.spec())
        .collect())
}

pub fn call(
    db: &Connection,
    root: &Path,
    job_id: &str,
    call_id: &str,
    name: &str,
    args: &Value,
) -> Result<Value> {
    ensure!(!call_id.trim().is_empty(), "工具调用缺少请求号");
    let actor = Actor::resolve(db, job_id)?;
    let op = catalog::catalog()
        .iter()
        .find(|op| op.name == name && op.allows(&actor.group, &actor.role))
        .context("该角色无权执行这项操作")?;
    op.validate(args)?;
    let fingerprint = hash(serde_json::to_vec(&(name, args))?);
    if let Some((saved, result)) = db
        .query_row(
            "SELECT fingerprint,response FROM member_calls WHERE job_id=? AND call_id=?",
            params![job_id, call_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    {
        ensure!(fingerprint == saved, "同一工具请求号不能用于不同内容");
        return Ok(serde_json::from_str(&result)?);
    }
    // 复核之后再取用参数，调用者不能借请求参数覆盖真实身份、任务或授权。
    let args = clean(args.clone());
    op.validate(&args)?;
    let response = execute(db, root, &actor, name, &args)?;
    actor.record(
        db,
        "member.operation",
        json!({"action_id":call_id,"operation":name,"reference":response.get("id")}),
    )?;
    db.execute(
        "INSERT INTO member_calls(job_id,call_id,fingerprint,response) VALUES(?,?,?,?)",
        params![job_id, call_id, fingerprint, response.to_string()],
    )?;
    Ok(response)
}

fn execute(db: &Connection, root: &Path, a: &Actor, name: &str, args: &Value) -> Result<Value> {
    let text = field(args, "text");
    let member = field(args, "member");
    match name {
        "e0_member_add" => roster::add(db, root, a, args),
        "e0_member_state" => roster::change(db, a, args),
        "e0_member_message"
        | "e0_task_delegate"
        | "e0_plan_submit"
        | "e0_check_request"
        | "e0_result_submit"
        | "e0_verify_request"
        | "e0_correction"
        | "e0_verification_submit" => delivery::submit(db, root, a, name, args),
        "e0_record_search" => records::search(db, a, args),
        "e0_record_read" => records::read(db, a, args),
        "e0_task_create" => {
            let owner = if member.is_empty() { &a.member } else { member };
            ensure!(
                owner == a.member || a.role == "co",
                "只能由协调者向其他成员派发任务"
            );
            roster::available(db, a, owner, &["co", "re", "en"])?;
            let dependencies = repair::related(db, a, &args["dependencies"])?;
            let key = child(db, &a.task, &a.group, owner, field(args, "title"))?;
            if !dependencies.is_empty() {
                db.execute(
                    "UPDATE tasks SET dependencies=? WHERE id=?",
                    params![json!(dependencies).to_string(), key],
                )?;
            }
            a.record(
                db,
                "task.opened",
                json!({"id":key,"owner":owner,"reason":args["reason"],"dependencies":dependencies}),
            )?;
            Ok(json!({"id":key,"member":owner}))
        }
        "e0_task_reopen" => {
            let task = field(args, "task");
            ensure!(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks t WHERE t.id=? AND t.group_id=? AND t.project_id=? AND t.state IN ('done','failed')
                    AND (?='co' OR EXISTS(SELECT 1 FROM jobs j WHERE j.task_id=t.id AND j.member_id=?)))",
                params![task,a.group,a.project,a.role,a.member],|r|r.get::<_,bool>(0))?,"只能重开本群同项目内有权处理的已结束任务");
            crate::control::reopen(db, task, &a.member, field(args, "reason"))?;
            Ok(json!({"id":task}))
        }
        "e0_project_create" => {
            ensure!(a.project.is_empty(), "当前工作已有关联项目");
            let key = crate::control::create_project(
                db,
                &a.task,
                &a.member,
                field(args, "name"),
                field(args, "goal"),
            )?;
            Ok(json!({"id":key}))
        }
        "e0_project_understanding" => {
            ensure!(!a.project.is_empty(), "当前工作尚未关联项目");
            let mut description = text.to_owned();
            for (key, label) in [
                ("facts", "已知事实"),
                ("hypotheses", "假设"),
                ("questions", "待确认问题"),
            ] {
                if let Some(value) = args[key].as_str() {
                    description.push_str(&format!("\n\n{label}\n{value}"));
                }
            }
            crate::control::understand(db, &a.task, &a.member, &description)?;
            Ok(json!({"id":a.project}))
        }
        "e0_human_request" => {
            if args["kind"] == "proposal" {
                ensure!(
                    args.get("goal").is_some() || args.get("grant").is_some(),
                    "提议须明确目标或授权的变化"
                );
                ensure!(args.get("basis").is_some(), "提议须给出依据");
                ensure!(args.get("options").is_none(), "提议使用批准或拒绝");
            } else {
                ensure!(
                    args.get("goal").is_none() && args.get("grant").is_none(),
                    "普通回复不会改变目标或授权"
                );
            }
            let key = crate::control::propose(db, &a.task, &a.member, args.clone())?;
            a.record(db, "human.requested", json!({"id":key,"kind":args["kind"]}))?;
            Ok(json!({"id":key}))
        }
        "e0_timer_create" | "e0_watch_create" | "e0_preference_save" => {
            let mut spec = json!({"text":text});
            match name {
                "e0_timer_create" => {
                    spec["kind"] = json!("reminder");
                    spec["due_at"] = args["due_at"].clone();
                    if args["daily"] == true {
                        ensure!(args.get("interval_ms").is_none(), "只能使用一种重复方式");
                        spec["repeat"] = json!("daily");
                    } else if let Some(ms) = args.get("interval_ms") {
                        spec["repeat"] = ms.clone();
                    }
                }
                "e0_watch_create" => {
                    spec["kind"] = json!("watch");
                    spec["path"] = args["path"].clone();
                }
                _ => spec["kind"] = json!("preference"),
            }
            let key = crate::follow::create(db, &a.task, &a.member, &spec)?;
            if name == "e0_watch_create" {
                a.record(db, "human.requested", json!({"id":key,"kind":"proposal"}))?;
            }
            Ok(json!({"id":key}))
        }
        _ => bail!("未找到该协作操作"),
    }
}
