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
        (0..=SCHEMA_VERSION).contains(&version),
        "当前数据格式高于运行版本"
    );
    if version == 1 {
        db.execute_batch(
            "DROP VIEW IF EXISTS public_abilities;
            DROP INDEX IF EXISTS task_project;
            DROP INDEX IF EXISTS board_project;
            ALTER TABLE projects RENAME TO goals;
            ALTER TABLE decisions RENAME COLUMN project_rev TO goal_rev;",
        )?;
        if db.table_exists(None, "project_memory")? {
            db.execute_batch("ALTER TABLE project_memory RENAME TO goal_memory;")?;
        }
        for table in [
            "revisions",
            "decisions",
            "messages",
            "tasks",
            "follows",
            "artifacts",
            "events",
            "groups",
            "handoffs",
            "group_delegations",
            "board_posts",
            "group_messages",
            "goal_memory",
            "effect_intents",
            "abilities",
            "ability_calls",
        ] {
            if db.table_exists(None, table)? {
                db.execute_batch(&format!(
                    "ALTER TABLE {table} RENAME COLUMN project_id TO goal_id;"
                ))?;
            }
        }
    }
    if version < 3 && db.table_exists(None, "groups")? {
        db.execute_batch("ALTER TABLE groups ADD COLUMN kind TEXT NOT NULL DEFAULT 'work' CHECK(kind IN ('core','work','service'));
            UPDATE groups SET kind='core' WHERE id='core';")?;
    }
    if (1..4).contains(&version) {
        db.execute_batch(
            "ALTER TABLE goals ADD COLUMN coordinator TEXT NOT NULL DEFAULT 'co-1';
        ALTER TABLE attempts ADD COLUMN session_goal TEXT NOT NULL DEFAULT '';
        ALTER TABLE sessions RENAME TO previous_sessions;",
        )?;
    }
    // 第 6 版的监控与评测开关没有对应的人类入口，第 7 版删除。
    if version == 6 && db.table_exists(None, "improvement_runs")? {
        db.execute_batch("ALTER TABLE improvement_runs DROP COLUMN evaluation_rev;")?;
    }
    if version == 6 && db.table_exists(None, "approval_policy")? {
        db.execute_batch("DELETE FROM approval_policy WHERE kind IN ('monitor','evaluation');")?;
    }
    db.execute_batch(include_str!("record.sql"))?;
    db.execute_batch(include_str!("approval/schema.sql"))?;
    db.execute_batch(include_str!("../problems.sql"))?;
    db.execute_batch(include_str!("improve/schema.sql"))?;
    db.execute_batch(include_str!("../schema.sql"))?;
    db.execute_batch(include_str!("versions.sql"))?;
    if (1..4).contains(&version) {
        db.execute_batch(
            "INSERT INTO sessions(member_id,provider,session_id,identity,compact,updated_at)
            SELECT member_id,provider,session_id,identity,compact,updated_at FROM previous_sessions;
            DROP TABLE previous_sessions;",
        )?;
        // 老会话可能混有多个目标。保留原生身份和审计线索，接手时重开总对话。
        for session in query(db,"SELECT s.member_id,s.provider,s.session_id FROM sessions s JOIN members m ON m.id=s.member_id
            WHERE m.group_id='core' AND EXISTS(SELECT 1 FROM attempts a JOIN tasks t ON t.id=a.task_id
            WHERE a.member_id=s.member_id AND a.provider=s.provider AND a.session_id=s.session_id AND t.goal_id<>'')",[])? {
            event(db,"session.partitioned","",field(&session,"member_id"),json!({"session":session["session_id"],"provider":session["provider"]}))?;
        }
    }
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
