//! 群内及群间协作。先在事务外读取复核材料，写入时从本次派发反查身份。
use crate::checklist;
use crate::db::{
    Store, child, clean, enqueue, event, field, id, now, one, parsed, person, query, redact,
    sha as hash,
};
use crate::environment::{ReviewTree, tree_record};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;

mod ability;
mod board;
mod catalog;
mod config;
mod delegation;
mod delivery;
mod organization;
mod records;
mod repair;
mod roster;
mod verification;

pub(crate) use ability::freeze_abilities;
pub use ability::{ability_paths, ability_receipt, active_abilities, bind_abilities};
pub use board::check_transfer;
pub(crate) use board::{reconcile, refresh_claims, reply_materials};
pub(crate) use config::confirmed_config;
pub(crate) use config::release_revisions;
pub use config::{capture, read_config, save_config, save_config_with_draft};
pub use delivery::{context, finish};
pub(crate) use delivery::{finish_reply, turn_context};
pub(crate) use organization::{Improvement, improvement_group};
pub use organization::{effective_grant, prepared, scope};
pub use repair::human_input;
pub use roster::init;
pub(crate) use verification::archive_for_job;
pub use verification::receipt_success;

const CORE: &str = "core";

pub fn settle(db: &Connection) -> Result<()> {
    delegation::settle(db)?;
    organization::settle(db)
}

// 所有跨群通知、委派和接手共享同一条入队路径。任务继承流程与快照，
// 接收方只能看到转交的材料，不继承原话和原附件。
fn route(
    db: &Connection,
    root: &Path,
    parent: &str,
    group: &str,
    kind: &str,
    title: &str,
) -> Result<(String, String)> {
    let goal: String = db.query_row("SELECT goal_id FROM tasks WHERE id=?", [parent], |r| {
        r.get(0)
    })?;
    let member = organization::recipient(db, &goal, group)?;
    let task = crate::db::child_as(db, parent, group, &member, title, kind)?;
    let job = db.query_row(
        "SELECT id FROM jobs WHERE task_id=? AND kind=?",
        params![task, kind],
        |r| r.get::<_, String>(0),
    )?;
    capture(db, root, &task)?;
    Ok((task, job))
}

struct Actor {
    job: String,
    kind: String,
    task: String,
    snapshot: String,
    goal: String,
    group: String,
    member: String,
    role: String,
    attempt: String,
    rev: i64,
    // 复核可以引用同群的另一任务。读取失败也交给原来的复核入口处理，修正提交仍能保留候选。
    tree: Option<(String, Result<String>)>,
}

impl Actor {
    fn resolve(db: &Connection, job: &str) -> Result<Self> {
        db.query_row(
            "SELECT j.id,j.kind,t.id,t.snapshot,t.goal_id,t.group_id,m.id,m.role,j.attempt_id,t.rev
             FROM jobs j JOIN tasks t ON j.task_id=t.id
             JOIN members m ON m.id=j.member_id AND m.group_id=t.group_id
             JOIN groups g ON g.id=m.group_id LEFT JOIN goals p ON p.id=t.goal_id
             WHERE j.id=? AND j.state IN ('claimed','running') AND t.state IN ('queued','running')
               AND m.status='active' AND g.status='active' AND j.rev=t.rev
               AND (g.id='core' OR (t.goal_id<>'' AND g.goal_id=t.goal_id))
               AND (t.goal_id='' OR (p.state<>'terminated' AND p.goal_rev=t.goal_rev))",
            [job],
            |r| {
                Ok(Self {
                    job: r.get(0)?,
                    kind: r.get(1)?,
                    task: r.get(2)?,
                    snapshot: r.get(3)?,
                    goal: r.get(4)?,
                    group: r.get(5)?,
                    member: r.get(6)?,
                    role: r.get(7)?,
                    attempt: r.get(8)?,
                    rev: r.get(9)?,
                    tree: None,
                })
            },
        )
        .context("任务、成员或已生效的依据不再允许本次调用")
    }
    fn tree_hash(&self, task: &str) -> Result<&str> {
        let (_, digest) = self
            .tree
            .as_ref()
            .filter(|(id, _)| id == task)
            .context("复核依据已变更，请重试")?;
        digest.as_deref().map_err(|err| anyhow::anyhow!("{err}"))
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
    let grant = catalog::permissions(db, &group)?;
    let name = person(db)?;
    Ok(catalog::catalog()
        .iter()
        .filter(|op| op.allows(&group, &role, &grant))
        .map(|op| op.spec(&name))
        .collect())
}

pub(crate) fn understanding_only(tools: &mut Vec<Value>, needs_name: bool) {
    tools.retain(|op| op["name"] == "e0_goal_understanding");
    for tool in tools {
        tool["inputSchema"]["required"] = json!(catalog::initial_fields(needs_name));
    }
}

fn authorize(
    db: &Connection,
    job_id: &str,
    call_id: &str,
    name: &str,
    args: &Value,
) -> Result<(Actor, &'static catalog::Operation)> {
    ensure!(!call_id.trim().is_empty(), "工具调用缺少请求号");
    let actor = Actor::resolve(db, job_id)?;
    ensure!(
        !matches!(actor.kind.as_str(), "health" | "improve_fix"),
        "本回合不接受额外的协作操作"
    );
    ensure!(
        actor.kind != "work_fix" || name == "e0_check",
        "修复回合只能申请宿主检查，交回后由宿主安排验证"
    );
    ensure!(
        actor.kind != "goal_understanding" || name == "e0_goal_understanding",
        "本回合仅补交目标理解"
    );
    let grant = catalog::permissions(db, &actor.group)?;
    let op = catalog::catalog()
        .iter()
        .find(|op| op.name == name && op.allows(&actor.group, &actor.role, &grant))
        .context("该角色无权执行这项操作")?;
    op.validate(args)?;
    Ok((actor, op))
}

pub struct PreparedCall<'a> {
    store: &'a Store,
    job: &'a str,
    id: &'a str,
    name: &'a str,
    args: &'a Value,
    tree: Option<ReviewTree>,
    search: Option<(String, Value)>,
    start: Option<checklist::Start>,
}

pub fn prepare_call<'a>(
    store: &'a Store,
    job: &'a str,
    id: &'a str,
    name: &'a str,
    args: &'a Value,
) -> Result<PreparedCall<'a>> {
    let mut call = PreparedCall {
        store,
        job,
        id,
        name,
        args,
        tree: None,
        search: None,
        start: None,
    };
    if name == "e0_work_start" {
        let source = store.read(|db| {
            let (actor, _) = authorize(db, job, id, name, args)?;
            if db.query_row(
                "SELECT EXISTS(SELECT 1 FROM member_calls WHERE job_id=? AND call_id=?)",
                params![job, id],
                |r| r.get::<_, bool>(0),
            )? {
                return Ok(None);
            }
            Ok(Some(checklist::prepare(
                db,
                &actor.task,
                &clean(args.clone()),
            )?))
        })?;
        if let Some((project, rev)) = source {
            call.start = Some(checklist::Start::prepare(store, project, rev)?);
        }
        return Ok(call);
    }
    if matches!(
        name,
        "e0_record_search" | "e0_board_search" | "e0_memory_search" | "e0_ability_search"
    ) {
        call.search = store.read(|db| {
            let (actor, _) = authorize(db, job, id, name, args)?;
            if db.query_row(
                "SELECT EXISTS(SELECT 1 FROM member_calls WHERE job_id=? AND call_id=?)",
                params![job, id],
                |r| r.get::<_, bool>(0),
            )? {
                return Ok(None);
            }
            let args = clean(args.clone());
            let result = match name {
                "e0_record_search" => records::search(db, &actor, &args)?,
                "e0_ability_search" => ability::search(db, &store.root, &actor, &args)?,
                _ => board::execute(db, &store.root, &actor, name, &args)?,
            };
            Ok(Some((actor.goal, result)))
        })?;
        return Ok(call);
    }
    let proof = match name {
        "e0_verify_request"
        | "e0_verification_submit"
        | "e0_check_request"
        | "e0_review_submit"
        | "e0_check" => None,
        "e0_result_submit" if args.get("repair").is_some() => None,
        "e0_memory_write" | "e0_board_reply" if args.get("verification").is_some() => {
            Some(field(args, "verification"))
        }
        _ => return Ok(call),
    };
    let record = store.read(|db| {
        let (actor, _) = authorize(db, job, id, name, args)?;
        // 重放已受理的请求不依赖仍有工作树，指纹和回执在写事务里照常核对。
        if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM member_calls WHERE job_id=? AND call_id=?)",
            params![job, id],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(None);
        }
        let task = if let Some(key) = proof {
            let row = board::proof_record(db, &actor, key)?;
            let data = parsed(field(&row, "data"));
            if !field(&data["candidate"], "id").is_empty() {
                return Ok(None);
            }
            field(&row, "task_id").to_owned()
        } else {
            actor.task
        };
        Ok(Some(tree_record(db, &task)?))
    })?;
    call.tree = record.map(|row| ReviewTree::read(&store.root, row));
    Ok(call)
}

impl PreparedCall<'_> {
    pub fn run(self) -> Result<Value> {
        self.write(|_| Ok(()), |_, _| Ok(()), || false)
    }

    pub(crate) fn write(
        self,
        before: impl Fn(&Connection) -> Result<()>,
        after: impl FnOnce(&Connection, &mut Value) -> Result<()>,
        at_mac: impl FnOnce() -> bool,
    ) -> Result<Value> {
        let Self {
            store,
            job,
            id,
            name,
            args,
            tree,
            search,
            start,
        } = self;
        if name == "e0_check"
            && let Some(tree) = &tree
        {
            let hash = tree.hash.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
            checklist::check::run(
                store,
                field(&tree.record, "id"),
                job,
                id,
                hash,
                &clean(args.clone()),
                &before,
            )?;
        }
        let run = |db: &Connection, digest| {
            before(db)?;
            let mut value = dispatch(
                db,
                &store.root,
                (job, id),
                name,
                args,
                digest,
                search,
                start.as_ref(),
                at_mac(),
            )?;
            after(db, &mut value)?;
            Ok(value)
        };
        let Some(mut tree) = tree else {
            let value = store.write(|db| run(db, None))?;
            if let Some(start) = start
                && value["worktree"] == json!(start.dir.path().join("work"))
            {
                let _ = start.dir.keep();
            }
            return Ok(value);
        };
        let task = field(&tree.record, "id").to_owned();
        // 等到轮到本次写入后再核对摘要，目录扫描不持有数据库事务。
        store.write_after(
            || {
                tree.refresh(&store.root)?;
                Ok(tree)
            },
            |db, tree| {
                ensure!(
                    tree_record(db, &task)? == tree.record,
                    "复核依据已变更，请重试"
                );
                run(db, Some((task, tree.hash)))
            },
        )
    }
}

// 已持有事务的内部调用仅能使用不需要读工作树的操作。
pub fn call(
    db: &Connection,
    root: &Path,
    job_id: &str,
    call_id: &str,
    name: &str,
    args: &Value,
) -> Result<Value> {
    dispatch(
        db,
        root,
        (job_id, call_id),
        name,
        args,
        None,
        None,
        None,
        false,
    )
}

fn dispatch(
    db: &Connection,
    root: &Path,
    (job_id, call_id): (&str, &str),
    name: &str,
    args: &Value,
    tree: Option<(String, Result<String>)>,
    search: Option<(String, Value)>,
    start: Option<&checklist::Start>,
    at_mac: bool,
) -> Result<Value> {
    let name = if name == "problem.report" {
        "e0_problem_report"
    } else {
        name
    };
    let (mut actor, op) = authorize(db, job_id, call_id, name, args)?;
    actor.tree = tree;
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
        match name {
            "e0_effect_claim" => {
                return board::recover_effect(db, &actor, &serde_json::from_str(&result)?);
            }
            "e0_board_read" | "e0_board_search" => board::check_read(db, &actor)?,
            "e0_ability_search" | "e0_ability_use" => {
                ability::replay(db, root, &actor, name, &serde_json::from_str(&result)?)?;
            }
            _ => {}
        }
        return Ok(serde_json::from_str(&result)?);
    }
    // 复核之后再取用参数，调用者不能借请求参数覆盖真实身份、任务或授权。
    let args = clean(args.clone());
    op.validate(&args)?;
    let temporary =
        name == "e0_group_create" && args["kind"] != "service" && args["temporary"] != false;
    let assigned = name == "e0_task_delegate"
        || name == "e0_task_create"
            && args.get("member").is_some()
            && args["member"] != actor.member;
    if temporary || assigned {
        checklist::available(db, &actor.task, &args)?;
    }
    if actor.group == CORE
        && actor.goal.is_empty()
        && (name == "e0_group_create" && args["kind"] != "service"
            || name == "e0_task_delegate" && args.get("group").is_some())
    {
        let source = one(
            db,
            "SELECT m.text,m.id FROM messages m JOIN tasks t ON t.source=m.id WHERE t.id=? AND m.role='human'",
            [&actor.task],
        )?;
        let text = field(&source, "text").trim();
        let fallback = format!("消息 {} 的附件", field(&source, "id"));
        let description = if text.is_empty() { &fallback } else { text };
        let title = description
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(48)
            .collect::<String>();
        actor.goal =
            crate::control::create_goal(db, &actor.task, &actor.member, &title, description)?;
    }
    let mut response = if name == "e0_work_start" {
        start
            .context("请先准备清单工作树")?
            .register(db, &actor.task, &actor.member, &args)?
    } else if name == "e0_check" {
        checklist::check::bind(
            db,
            &actor.task,
            &actor.job,
            call_id,
            &actor.member,
            &actor.attempt,
            actor.tree_hash(&actor.task)?,
            &args,
        )?
    } else if let Some((goal, mut result)) = search {
        ensure!(goal == actor.goal, "检索期间目标已改变");
        if name == "e0_board_search" {
            board::check_read(db, &actor)?;
        } else if name == "e0_ability_search" {
            ability::replay(db, root, &actor, name, &result)?;
            let hits: Vec<_> = result["abilities"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| field(v, "id"))
                .collect();
            result["id"] = actor
                .record(
                    db,
                    "capability.search",
                    json!({"query":args["query"],"hits":hits}),
                )?
                .into();
        }
        result
    } else {
        execute(db, root, &actor, name, &args, at_mac)?
    };
    if temporary {
        checklist::reserve(db, field(&args, "item_id"), field(&response, "group_id"))?;
    }
    if assigned {
        let owner = args["group"].as_str().unwrap_or(field(&args, "member"));
        let job = if name == "e0_task_create" {
            db.query_row(
                "SELECT id FROM jobs WHERE task_id=?",
                [field(&response, "id")],
                |r| r.get::<_, String>(0),
            )?
        } else {
            field(&response, "job_id").to_owned()
        };
        checklist::assign(db, field(&args, "item_id"), &job, owner, job_id)?;
        response["item_id"] = args["item_id"].clone();
        response["end_turn"] = json!(true);
    }
    // 挂起没有执行检查。原回合恢复后同一请求号仍可取到补跑的正式凭证。
    if name == "e0_check" && response["end_turn"] == true {
        return Ok(response);
    }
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

fn execute(
    db: &Connection,
    root: &Path,
    a: &Actor,
    name: &str,
    args: &Value,
    at_mac: bool,
) -> Result<Value> {
    let text = field(args, "text");
    let member = field(args, "member");
    if matches!(
        name,
        "e0_task_delegate"
            | "e0_group_handoff"
            | "e0_result_submit"
            | "e0_plan_submit"
            | "e0_task_create"
    ) {
        ensure!(!db.query_row(
            "SELECT EXISTS(SELECT 1 FROM group_delegations WHERE target_task=? AND state='pending' AND returned_at IS NULL)",
            [&a.task],|r|r.get::<_,bool>(0))?, "请先确认接手当前委派及其修订");
    }
    match name {
        "e0_record_search" | "e0_board_search" | "e0_memory_search" | "e0_ability_search" => {
            bail!("请在只读连接上准备检索")
        }
        name if name.starts_with("e0_ability_") => ability::execute(db, root, a, name, args),
        "e0_media_analysis" => records::image_result(db, a, args),
        "e0_problem_report" => crate::problems::report(db, &a.task, &a.member, args),
        "e0_group_create" if args["kind"] == "service" => roster::service(db, root, a, args),
        "e0_group_create" => organization::create(db, root, a, args),
        "e0_group_config" => organization::configure(db, root, a, args),
        "e0_group_release" => organization::release(db, a, args),
        "e0_task_delegate" if args.get("group").is_some() => {
            delegation::send(db, root, a, args, false)
        }
        "e0_group_handoff" => delegation::send(db, root, a, args, true),
        "e0_task_claim" => {
            ensure!(
                args.get("public_task").is_some() != args.get("delegation").is_some(),
                "请选择一项委派或公开任务"
            );
            if args.get("public_task").is_some() {
                board::execute(db, root, a, name, args)
            } else {
                delegation::claim(db, a, args)
            }
        }
        "e0_task_progress" => delegation::progress(db, a, args),
        "e0_member_add" => roster::add(db, root, a, args),
        "e0_member_state" => roster::change(db, a, args),
        "e0_member_message"
        | "e0_task_delegate"
        | "e0_plan_submit"
        | "e0_check_request"
        | "e0_review_submit"
        | "e0_result_submit"
        | "e0_verify_request"
        | "e0_correction"
        | "e0_verification_submit" => delivery::submit(db, root, a, name, args),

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
                "SELECT EXISTS(SELECT 1 FROM tasks t WHERE t.id=? AND t.group_id=? AND t.goal_id=? AND t.state IN ('done','failed')
                    AND (?='co' OR EXISTS(SELECT 1 FROM jobs j WHERE j.task_id=t.id AND j.member_id=?)))",
                params![task,a.group,a.goal,a.role,a.member],|r|r.get::<_,bool>(0))?,"只能重开本群同目标内有权处理的已结束任务");
            crate::control::reopen(db, task, &a.member, field(args, "reason"))?;
            Ok(json!({"id":task}))
        }
        "e0_goal_assign" => {
            crate::goals::assign(db, &a.goal, member, &a.member)?;
            Ok(json!({"goal_id":a.goal,"coordinator":member}))
        }
        "e0_commitment" => {
            let key = if let Some(key) = args["id"].as_str() {
                ensure!(args["text"].is_null()&&args["due_at"].is_null()&&db.execute("UPDATE commitments SET state='done',closed_at=? WHERE id=? AND goal_id=? AND state='open' AND (member_id=? OR ?='co')",params![now(),key,a.goal,a.member,a.role])?==1,"没有可完成的本目标承诺");
                // 原回合可能在跟进排队后兑现。只收回尚未领取、未经修订的那次派发。
                if let Some(task) = db.query_row(
                    "SELECT id FROM tasks WHERE origin='commitment' AND follow_id=? AND state='queued' AND rev=1",
                    [key], |r| r.get::<_, String>(0),
                ).optional()? {
                    crate::control::stop_by(db, &task, "承诺已兑现", "host")?;
                }
                key.to_owned()
            } else {
                let key = id("CM");
                let due = args["due_at"].as_i64().context("需要跟进时间")?;
                ensure!(
                    due > now() && !text.trim().is_empty(),
                    "需要承诺内容和未来的跟进时间"
                );
                db.execute("INSERT INTO commitments(id,goal_id,task_id,member_id,text,due_at,created_at) VALUES(?,?,?,?,?,?,?)",params![key,a.goal,a.task,a.member,text,due,now()])?;
                key
            };
            a.record(db, "commitment.updated", json!({"id":key,"change":args}))?;
            Ok(json!({"id":key}))
        }
        "e0_goal_create" => {
            ensure!(a.goal.is_empty(), "当前工作已有关联目标");
            let key = crate::control::create_goal(
                db,
                &a.task,
                &a.member,
                field(args, "name"),
                field(args, "goal"),
            )?;
            Ok(json!({"id":key}))
        }
        "e0_goal_understanding" => {
            ensure!(!a.goal.is_empty(), "当前工作尚未关联目标");
            if let Some(goal) = crate::control::initial_goal(db, &a.task, &a.kind, &a.member)? {
                for key in catalog::initial_fields(goal.needs_name) {
                    crate::db::required(args, key)?;
                }
            }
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
            if a.group == CORE
                && a.role == "co"
                && let Some(name) = args["name"].as_str()
            {
                crate::control::suggest_name(db, &a.goal, &a.member, name)?;
            }
            crate::control::understand(db, &a.task, &a.member, &description)?;
            Ok(json!({"id":a.goal}))
        }
        "e0_human_request" => {
            ensure!(
                args.get("share_ability").is_none(),
                "只能通过能力共享操作提出公开授权"
            );
            ensure!(
                args.get("watch").is_none(),
                "只能通过关注操作提出持续读取授权"
            );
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
            if args["kind"] == "system" {
                // 说明须在对话正文中可见。只有离席提问才占用本轮答复。
                if at_mac {
                    let key =
                        crate::db::message(db, &a.task, &a.member, "system", text, json!({}))?;
                    return Ok(json!({"id":key,"wait_for_reply":false}));
                }
                let mut question = args.clone();
                question["kind"] = json!("question");
                let key = crate::control::propose(db, &a.task, &a.member, question)?;
                a.record(
                    db,
                    "human.requested",
                    json!({"id":key,"kind":"system","wait_for_reply":true}),
                )?;
                return Ok(json!({"id":key,"wait_for_reply":true}));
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
        _ => board::execute(db, root, a, name, args),
    }
}
