//! 稳定成果的能力修订和真实使用回执。宿主不直接执行成果中的命令。
use super::*;
use std::path::PathBuf;

mod access;
mod freeze;
mod proof;
mod revisions;
mod tools;
mod usage;

pub use access::{ability_paths, bind_abilities};
pub(crate) use freeze::freeze_abilities;
pub use usage::ability_receipt;

pub fn active_abilities(db: &Connection) -> Result<Vec<String>> {
    let mut stmt = db.prepare("SELECT ability_id FROM ability_selections s WHERE state='active'
        AND seq=(SELECT max(seq) FROM ability_selections WHERE family=s.family) ORDER BY ability_id")?;
    Ok(stmt
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn catalog() -> Vec<catalog::Operation> {
    tools::catalog()
}

pub(super) fn context(db: &Connection, a: &Actor) -> Result<&'static str> {
    let bound = db.query_row(
        // 对照实验中三组只见同一份工具定义，不能单独提示某组去查新增能力。
        "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='study_policy')
            AND EXISTS(SELECT 1 FROM ability_bindings WHERE task_id=? AND ability_id<>'')",
        [&a.task],
        |r| r.get::<_, bool>(0),
    )?;
    Ok(
        if bound && !matches!(a.kind.as_str(), "watch" | "discussion") {
            "\n需要复用已有方法时，可用 e0_ability_search 检索本次可用的能力。e0_ability_use 只选择修订，按返回的命令在原生沙箱中调用。"
        } else {
            ""
        },
    )
}

pub(super) fn reference(db: &Connection, a: &Actor, key: &str, groups: &Value) -> Result<()> {
    let row = access::item(db, key)?;
    access::available(db, &row, &a.project, &a.group)?;
    if row["project_id"] == a.project {
        for task in ["origin_task", "task_id"] {
            board::check_share(db, a, field(&row, task), groups)?;
        }
    }
    Ok(())
}

pub(super) fn replay(
    db: &Connection,
    root: &Path,
    a: &Actor,
    name: &str,
    result: &Value,
) -> Result<()> {
    if name == "e0_ability_search" {
        for item in result["abilities"].as_array().into_iter().flatten() {
            access::load(db, root, a, field(item, "id"))?;
        }
    } else if name == "e0_ability_use" {
        access::load(db, root, a, field(result, "id"))?;
    }
    Ok(())
}

pub(super) fn execute(
    db: &Connection,
    root: &Path,
    a: &Actor,
    name: &str,
    args: &Value,
) -> Result<Value> {
    if name != "e0_ability_search"
        && !a.project.is_empty()
        && !(name == "e0_ability_share" && args["enabled"] == false)
    {
        ensure!(
            db.query_row(
                "SELECT state='active' FROM projects WHERE id=?",
                [&a.project],
                |r| r.get::<_, bool>(0)
            )?,
            "项目已暂停，不能开始新的能力操作"
        );
    }
    match name {
        "e0_ability_register" => revisions::register(db, root, a, args),
        "e0_ability_state" => revisions::change(db, root, a, args),
        "e0_ability_share" => access::share(db, root, a, args),
        "e0_ability_search" => usage::search(db, root, a, args),
        "e0_ability_use" => usage::select(db, root, a, args),
        "e0_ability_evidence" => usage::evidence(db, root, a, args),
        _ => bail!("没有这项能力操作"),
    }
}
