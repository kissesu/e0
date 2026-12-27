//! 群间投递、消息板与项目记忆共用当前协作调用的写事务。
//! 公开任务只作关联，接手群各有任务和尝试，外部意图只归属原始公开任务。
use super::*;
use access::*;

mod access;
mod claims;
mod effects;
mod inbox;
mod memory;
mod posts;
mod tools;

pub(crate) use claims::refresh_claims;
pub(crate) use inbox::reply_materials;

pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch(include_str!("board.sql"))?;
    refresh_claims(db, "")
}
pub(super) fn catalog() -> Vec<catalog::Operation> {
    tools::operations()
}

pub(super) fn execute(
    db: &Connection,
    root: &Path,
    a: &Actor,
    name: &str,
    args: &Value,
) -> Result<Value> {
    let permission = match name {
        "e0_board_post" | "e0_board_reply" => "board_write",
        "e0_board_search" | "e0_board_read" | "e0_task_claim" => "board_read",
        _ => "",
    };
    require(db, a, permission)?;
    if !matches!(
        name,
        "e0_board_search"
            | "e0_board_read"
            | "e0_memory_search"
            | "e0_memory_read"
            | "e0_effect_resolve"
    ) {
        ensure!(
            db.query_row(
                "SELECT state='active' FROM projects WHERE id=?",
                [&a.project],
                |r| r.get::<_, bool>(0)
            )?,
            "项目已暂停，不能开始新的协作"
        );
    }
    match name {
        "e0_group_message" => inbox::direct(db, root, a, args),
        "e0_board_post" => posts::publish(db, root, a, args, false),
        "e0_board_reply" => posts::publish(db, root, a, args, true),
        "e0_board_read" => posts::read(db, a, field(args, "post")),
        "e0_board_search" => search(db, a, args, true),
        "e0_task_claim" => claims::claim(db, root, a, args),
        "e0_memory_write" => memory::write(db, root, a, args),
        "e0_memory_read" => memory::read(db, a, field(args, "id")),
        "e0_memory_search" => search(db, a, args, false),
        "e0_effect_claim" => effects::claim(db, a, args),
        "e0_effect_resolve" => effects::resolve(db, a, args),
        _ => bail!("未找到该协作操作"),
    }
}
pub(super) fn recover_effect(db: &Connection, a: &Actor, saved: &Value) -> Result<Value> {
    effects::recover(db, a, saved)
}
pub(super) fn check_read(db: &Connection, a: &Actor) -> Result<()> {
    require(db, a, "board_read")
}
pub(super) fn registered_effects(db: &Connection, task: &str) -> Result<Vec<Value>> {
    query(db,"SELECT e.id AS intent,e.purpose,e.state,e.receipt FROM effect_intents e
        JOIN board_claims c ON e.public_task=c.public_task WHERE c.task_id=? AND c.active=1 ORDER BY e.rowid",[task])
}
pub(super) fn context(db: &Connection, a: &Actor) -> Result<String> {
    inbox::incoming(db, a)
}
pub(super) fn release(db: &Connection, group: &str) -> Result<()> {
    claims::release(db, group)
}
pub fn check_transfer(db: &Connection, task: &str, from: &str, to: &str) -> Result<()> {
    claims::check_transfer(db, task, from, to)
}
pub(super) fn source_restricted(db: &Connection, task: &str, project: &str) -> Result<bool> {
    Ok(origins(db, task, project)?
        .iter()
        .any(|row| !row["groups"].as_array().is_some_and(Vec::is_empty)))
}
pub(super) fn check_share(db: &Connection, a: &Actor, task: &str, groups: &Value) -> Result<()> {
    if let Some(source) = task_scope(db, a, task)? {
        subset(&source, groups)?;
    }
    Ok(())
}
pub(super) fn transfer(
    db: &Connection,
    task: &str,
    next: &str,
    from: &str,
    to: &str,
) -> Result<()> {
    claims::transfer(db, task, next, from, to)
}
