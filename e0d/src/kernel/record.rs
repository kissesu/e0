//! 只追加的记录与数据格式。事件写入、哈希链和格式迁移属于宿主内核。
use crate::db::*;
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub const SCHEMA_VERSION: i64 = 7;

// 正式交接和确认回执共用同一写事务。未确认就退出时旧程序仍能接手。
pub(crate) fn migrate(db: &Connection) -> Result<()> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    ensure!(
        version == 0 || version == SCHEMA_VERSION,
        "当前运行版本不支持数据格式 {version}"
    );
    db.execute_batch(include_str!("record.sql"))?;
    db.execute_batch(include_str!("approval/schema.sql"))?;
    db.execute_batch(include_str!("phone/schema.sql"))?;
    db.execute_batch(include_str!("../problems.sql"))?;
    db.execute_batch(include_str!("improve/schema.sql"))?;
    db.execute_batch(include_str!("../schema.sql"))?;
    db.execute_batch(include_str!("versions.sql"))?;
    db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}
pub fn event(db: &Connection, kind: &str, task: &str, member: &str, data: Value) -> Result<String> {
    let (goal, flow, group, post): (String, String, String, String) = db
        .query_row(
            "SELECT goal_id,flow_id,group_id,post_id FROM tasks WHERE id=?",
            [task],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .unwrap_or_else(|| (String::new(), String::new(), "core".into(), String::new()));
    let prev: String = db
        .query_row(
            "SELECT hash FROM events ORDER BY seq DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default();
    let key = id("EV");
    let at = now();
    let data = clean(data);
    let get = |k: &str, default: &str| data[k].as_str().unwrap_or(default).to_owned();
    let mut cause = get("cause", "");
    if cause.is_empty() && !task.is_empty() {
        cause = db
            .query_row(
                "SELECT id FROM events WHERE task_id=? ORDER BY seq DESC LIMIT 1",
                [task],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default();
    }
    let record = json!({"id":key,"at":at,"kind":kind,"goal_id":get("goal_id",&goal),"flow_id":get("flow_id",&flow),
        "task_id":task,"group_id":get("group_id",&group),"member_id":member,"action_id":get("action_id",field(&data,"action")),
        "attempt_id":get("attempt_id",""),"cause":cause,"build":build(),"corrects":get("corrects",""),
        "post_id":get("post_id",&post),"read_of":get("read_of",""),"data":data,"prev_hash":prev});
    let hash = sha(serde_json::to_vec(&record)?);
    db.execute("INSERT INTO events(id,at,kind,goal_id,flow_id,task_id,group_id,member_id,action_id,attempt_id,cause,build,data,corrects,post_id,read_of,prev_hash,hash)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",params![key,at,kind,field(&record,"goal_id"),field(&record,"flow_id"),task,field(&record,"group_id"),member,
        field(&record,"action_id"),field(&record,"attempt_id"),cause,build(),record["data"].to_string(),field(&record,"corrects"),field(&record,"post_id"),field(&record,"read_of"),prev,hash])?;
    crate::problems::observe(db, kind, &key, &data)?;
    Ok(key)
}
