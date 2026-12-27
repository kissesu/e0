//! 只在切换时使用。源库只读打开，所有核对均针对 SQLite 在线备份取得的一致副本。
//! 目标目录由调用方持锁，调度者在成功提交前不得启动。
use crate::{db::*, ensemble};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, backup::Backup, params};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::{NamedTempFile, TempDir};

const TABLES: [&str; 9] = [
    "inbox",
    "inference",
    "media",
    "messages",
    "notes",
    "runs",
    "settings",
    "timers",
    "watch",
];
const MEMBERS: [&str; 8] = ["", "co-1", "re-1", "en-1", "ve-1", "ch-1", "ch-2", "ch-3"];

fn millis(seconds: i64) -> Result<i64> {
    seconds.checked_mul(1000).context("时间超出毫秒范围")
}

fn number(row: &Value, key: &str) -> Result<i64> {
    row[key]
        .as_i64()
        .with_context(|| format!("原记录缺少整数 {key}"))
}

fn key(prefix: &str, n: i64) -> String {
    format!("{prefix}-P-{n}")
}

// 原型在运行期独占 host.lock。只读持有已有文件的共享锁，避免备份期间又启动旧服务。
fn stopped_source(source: &Path) -> Result<Option<File>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(source.join("host.lock"))
    {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    file.try_lock_shared().context("原型仍在运行，未开始导入")?;
    Ok(Some(file))
}

fn source_copy(path: &Path, temp: &TempDir) -> Result<Connection> {
    ensure!(path.symlink_metadata()?.is_file(), "原型数据库不是普通文件");
    let source = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    source.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    let mut copy = Connection::open(temp.path().join("snapshot.sqlite"))?;
    Backup::new(&source, &mut copy)?.run_to_completion(256, Duration::from_millis(10), None)?;
    drop(source);
    copy.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    let ok: String = copy.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    ensure!(ok == "ok", "原型数据库未通过一致性检查");
    ensure!(
        !copy.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "原型数据库存在失效关系"
    );
    let n: i64 = copy.query_row(
        "SELECT COUNT(*) FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'",
        [],
        |r| r.get(0),
    )?;
    ensure!(
        n == TABLES.len() as i64,
        "原型表集合发生变化，需要核对后再导入"
    );
    for table in TABLES {
        ensure!(
            copy.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name=? AND type='table')",
                [table],
                |r| r.get::<_, bool>(0)
            )?,
            "缺少原型表 {table}"
        );
    }
    Ok(copy)
}

fn fresh(db: &Connection) -> Result<()> {
    let used:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM settings WHERE imported<>'' OR model_rev<>1 OR default_rev<>1 OR generation<>0
        OR follows_paused<>0 OR model<>'' OR provider<>'codex' OR effort<>'low')
        OR (SELECT count(*) FROM groups)<>1 OR (SELECT count(*) FROM members)<>7
        OR EXISTS(SELECT 1 FROM events WHERE kind NOT IN ('group.created','member.added'))",[],|r|r.get(0))?;
    ensure!(!used, "目标已经使用，不能覆盖");
    for table in [
        "legacy_map",
        "projects",
        "decisions",
        "requests",
        "messages",
        "media",
        "tasks",
        "follows",
        "jobs",
        "attempts",
        "artifacts",
        "sessions",
        "revisions",
        "outbox",
        "handoffs",
        "config_drafts",
    ] {
        ensure!(
            !db.prepare(&format!("SELECT 1 FROM {table} LIMIT 1"))?
                .exists([])?,
            "目标已有业务记录，不能覆盖"
        );
    }
    Ok(())
}

fn mapping(
    db: &Connection,
    entity: &str,
    original: i64,
    current: &str,
    details: Value,
) -> Result<()> {
    db.execute(
        "INSERT INTO legacy_map(entity,original,current,details) VALUES(?,?,?,?)",
        params![entity, original, current, details.to_string()],
    )?;
    Ok(())
}

fn verify_row(
    db: &Connection,
    sql: &str,
    args: impl rusqlite::Params,
    entity: &str,
    n: i64,
) -> Result<()> {
    ensure!(
        db.prepare_cached(sql)?.exists(args)?,
        "{entity} 第 {n} 项核对不一致"
    );
    Ok(())
}

fn count(db: &Connection, table: &str) -> Result<i64> {
    Ok(db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?)
}

struct Change {
    target: PathBuf,
    staged: PathBuf,
    original: String,
    new_hash: String,
}

fn config_changes(
    db: &Connection,
    store: &Store,
    source: &Path,
    staging: &Path,
) -> Result<Vec<Change>> {
    let mut changes = Vec::with_capacity(MEMBERS.len());
    for (index, member) in MEMBERS.iter().enumerate() {
        let suffix = if member.is_empty() {
            "GROUP.md".to_owned()
        } else {
            format!("members/{member}/AGENT.md")
        };
        let from = source.join("config").join(&suffix);
        ensure!(
            from.canonicalize()? == from && from.symlink_metadata()?.is_file(),
            "原型配置路径不正确"
        );
        let text = fs::read_to_string(&from).context("无法读取原型配置")?;
        let prior = ensemble::read_config(db, &store.root, member)?;
        ensure!(
            prior["text"] == prior["default_text"] && prior["error"].is_null(),
            "目标配置已经编辑，不能覆盖"
        );
        ensemble::migrate_config(db, staging, member, &text)?;
        let staged = staging.join("groups/core").join(&suffix);
        let prepared = fs::read_to_string(&staged)?;
        let new_hash = sha(&prepared);
        let config = ensemble::read_config(db, staging, member)?;
        ensure!(
            config["rev"] == new_hash && config["error"].is_null(),
            "第 {} 份配置未通过核对",
            index + 1
        );
        let metadata = json!({"member_id":member,"source_sha256":sha(&text),"sha256":new_hash});
        mapping(
            db,
            "config",
            index as i64,
            &format!("groups/core/{suffix}"),
            metadata,
        )?;
        changes.push(Change {
            target: store.root.join("groups/core").join(suffix),
            staged,
            original: field(&prior, "text").into(),
            new_hash,
        });
    }
    Ok(changes)
}

// 只发布已经核对的八个文件。若最后的磁盘写入或 SQLite 提交失败，恢复尚未被外部修改的出厂内容。
fn publish(changes: &[Change], written: &mut usize) -> Result<()> {
    for change in changes {
        ensure!(
            fs::read_to_string(&change.target)? == change.original,
            "导入期间目标配置已修改"
        );
        fs::rename(&change.staged, &change.target)?;
        *written += 1;
        ensure!(
            sha(fs::read(&change.target)?) == change.new_hash,
            "落盘后的配置摘要不一致"
        );
    }
    Ok(())
}

fn restore(changes: &[Change]) -> Result<()> {
    for change in changes.iter().rev() {
        if sha(fs::read(&change.target)?) == change.new_hash {
            let mut file =
                NamedTempFile::new_in(change.target.parent().context("找不到配置目录")?)?;
            file.write_all(change.original.as_bytes())?;
            file.as_file().sync_all()?;
            file.persist(&change.target)?;
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Entry {
    task: String,
    source: String,
    at: i64,
    kind: String,
    state: String,
}

fn settings(db: &Connection, old: &Connection) -> Result<Value> {
    ensure!(
        count(old, "settings")? == 1 && count(old, "inference")? == 1,
        "原型设置缺失或重复"
    );
    let s = one(old, "SELECT paused,generation FROM settings", [])?;
    let m = one(old, "SELECT model,effort FROM inference WHERE id=1", [])?;
    let paused = number(&s, "paused")?;
    let generation = number(&s, "generation")?;
    ensure!(matches!(paused, 0 | 1), "原暂停状态不正确");
    let model = m["model"].as_str().context("原型模型字段缺失")?;
    let effort = required(&m, "effort")?;
    db.execute("UPDATE settings SET follows_paused=?,generation=?,provider='codex',model=?,effort=? WHERE id=1",params![paused,generation,model,effort])?;
    verify_row(
        db,
        "SELECT 1 FROM settings WHERE id=1 AND follows_paused=? AND generation=? AND provider='codex' AND model=? AND effort=?",
        params![paused, generation, model, effort],
        "设置",
        1,
    )?;
    mapping(db, "settings", 1, "1", s)?;
    mapping(db, "inference", 1, "1", m.clone())?;
    Ok(json!({"paused":paused==1,"model":model,"effort":effort}))
}

fn author(role: &str) -> Result<(&'static str, &'static str)> {
    Ok(match role {
        "你" => ("human", ""),
        "宿主" => ("host", ""),
        "协调者" => ("core", "co-1"),
        "研究者" => ("core", "re-1"),
        "工程师" => ("core", "en-1"),
        "验证者" => ("core", "ve-1"),
        "协调者的检查者" => ("core", "ch-1"),
        "研究者的检查者" => ("core", "ch-2"),
        "工程师的检查者" => ("core", "ch-3"),
        _ => bail!("发现无法对应原始作者的消息"),
    })
}

fn task_state(state: &str, sent: Option<i64>) -> Result<&'static str> {
    Ok(match state {
        "完成" => "done",
        "失败" => "failed",
        "中断" => "unknown",
        "已停止" => "stopped",
        "运行中" if sent != Some(0) => "unknown",
        "等待" if sent == Some(1) => "unknown",
        "等待" | "运行中" => "queued",
        _ => bail!("发现无法判定的原型任务状态"),
    })
}

fn inbox(db: &Connection, old: &Connection, prefs: &Value) -> Result<HashMap<i64, Entry>> {
    let rows=query(old,"SELECT i.*,
        (SELECT MIN(id) FROM messages m WHERE m.event=i.id AND m.role='你') human,
        (SELECT m.role FROM messages m WHERE m.event=i.id AND m.role NOT IN ('你','宿主') ORDER BY m.id DESC LIMIT 1) author,
        r.started,r.updated,r.model,r.effort,r.activity,r.external
        FROM inbox i LEFT JOIN runs r ON r.event=i.id ORDER BY i.id",[])?;
    let mut entries = HashMap::with_capacity(rows.len());
    for row in rows {
        let n = number(&row, "id")?;
        let kind = required(&row, "kind")?;
        let at = millis(number(&row, "at")?)?;
        let external = row["external"].as_i64();
        if let Some(v) = external {
            ensure!(matches!(v, 0 | 1), "原型执行边界不正确");
        }
        let state = task_state(required(&row, "state")?, external)?;
        let source = row["human"]
            .as_i64()
            .map(|num| key("M", num))
            .unwrap_or_default();
        let text = field(&row, "text");
        let result = redact(field(&row, "result"));
        let run = external.is_some();
        let is_work = matches!(kind, "say" | "复核方案" | "提醒")
            || run
            || matches!(state, "queued" | "unknown");
        let task = if is_work { key("T", n) } else { String::new() };
        let caller = if kind == "复核方案" {
            "re-1"
        } else {
            "co-1"
        };
        let by = if let Some(label) = row["author"].as_str() {
            author(label)?.1
        } else if run || state == "queued" {
            caller
        } else {
            ""
        };
        let source_actor = if kind == "复核方案" || kind == "提醒" {
            "host"
        } else {
            "human"
        };
        let model = row["model"].as_str().unwrap_or(field(prefs, "model"));
        let effort = row["effort"].as_str().unwrap_or(field(prefs, "effort"));
        let updated = millis(row["updated"].as_i64().unwrap_or(number(&row, "at")?))?;
        if is_work {
            let origin = match kind {
                "提醒" => "timer",
                "复核方案" => "watch",
                _ => "human",
            };
            let title = if kind == "复核方案" {
                "方案复核".to_owned()
            } else {
                redact(text).chars().take(120).collect::<String>()
            };
            let progress = if state == "unknown" {
                "原型调用已中断，实际结果未知"
            } else {
                &result
            };
            let build_id = if state == "queued" { build() } else { "" };
            db.execute("INSERT INTO tasks(id,flow_id,project_id,group_id,member_id,source,title,state,created_at,updated_at,origin,snapshot,progress,provider,model,effort,build,cleaned)
                 VALUES(?1,?2,'','core',?3,?4,?5,?6,?7,?8,?9,?1,?10,'codex',?11,?12,?13,?14)",
                params![task,key("FL",n),by,source,title,state,at,updated,origin,progress,model,effort,build_id,state!="queued"])?;
            verify_row(
                db,
                "SELECT 1 FROM tasks WHERE id=? AND state=? AND source=? AND created_at=? AND updated_at=? AND model=? AND effort=? AND cleaned=?",
                params![
                    task,
                    state,
                    source,
                    at,
                    updated,
                    model,
                    effort,
                    state != "queued"
                ],
                "收件",
                n,
            )?;
        }
        let metadata = json!({"original":n,"key":redact(field(&row,"key")),"kind":kind,"at":at,
            "state":row["state"],"result":result,"sha256":sha(text),"message_id":source,
            "task_id":task,"mapped_state":state,"source":"personal"});
        let entry = event(db, "personal.inbox", &task, source_actor, metadata.clone())?;
        let mut details = metadata;
        if source.is_empty() {
            details["text"] = redact(text).into();
        }
        mapping(db, "inbox", n, &entry, details)?;
        if run || (state == "queued" && kind != "复核方案") {
            let job = key("J", n);
            let attempt = if run { key("AT", n) } else { String::new() };
            let job_state = if kind == "复核方案" && state == "queued" {
                "stopped"
            } else {
                state
            };
            let job_kind = if kind == "复核方案" {
                "watch"
            } else {
                "human"
            };
            let prompt = if job_state == "queued" {
                redact(text)
            } else {
                String::new()
            };
            db.execute("INSERT INTO jobs(id,task_id,member_id,kind,prompt,state,rev,created_at,attempt_id,result)
                 VALUES(?,?,?,?,?,?,1,?,?,?)",
                 params![job,task,caller,job_kind,prompt,job_state,at,attempt,result])?;
            if run {
                let started = millis(number(&row, "started")?)?;
                let outcome = if state == "queued" {
                    "unsent"
                } else if state == "done" {
                    "delivered"
                } else {
                    state
                };
                db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,state,provider,model,effort,ended_at,ephemeral,build)
                    VALUES(?,?,?,?,1,?,?,'codex',?,?,?,1,'')",
                    params![attempt,job,task,caller,started,outcome,model,effort,updated])?;
                verify_row(
                    db,
                    "SELECT 1 FROM attempts WHERE id=? AND task_id=? AND job_id=? AND created_at=? AND ended_at=? AND model=? AND effort=? AND state=? AND session_id=''",
                    params![attempt, task, job, started, updated, model, effort, outcome],
                    "运行记录",
                    n,
                )?;
                let info = json!({"original":n,"external":external,"attempt_id":attempt,"activity":redact(field(&row,"activity")),
                    "state":outcome,"session":"原型临时会话，后续新开","source":"personal"});
                mapping(db, "runs", n, &attempt, info.clone())?;
                event(db, "personal.run", &task, caller, info)?;
            }
        }
        entries.insert(
            n,
            Entry {
                task,
                source,
                at,
                kind: kind.to_owned(),
                state: state.to_owned(),
            },
        );
    }
    Ok(entries)
}

fn messages(db: &Connection, old: &Connection, entries: &HashMap<i64, Entry>) -> Result<()> {
    let mut previous = None;
    for m in query(
        old,
        "SELECT id,at,role,text,event FROM messages ORDER BY id",
        [],
    )? {
        let n = number(&m, "id")?;
        let from = number(&m, "event")?;
        let e = entries.get(&from).context("原消息未关联收件记录")?;
        let (role, member) = author(required(&m, "role")?)?;
        let msg = key("M", n);
        let at = millis(number(&m, "at")?)?;
        let text = m["text"].as_str().context("原消息缺少正文")?;
        let reply = if role == "human" { "" } else { &e.source };
        let kind = match role {
            "human" => "human",
            _ if e.kind == "提醒" => "reminder",
            "host" if matches!(e.state.as_str(), "unknown" | "failed") => "failure",
            "host" => "host",
            _ => "reply",
        };
        db.execute(
            "INSERT INTO messages(seq,id,at,task_id,member_id,role,text,kind,reply_to)
             VALUES(?,?,?,?,?,?,?,?,?)",
            params![n, msg, at, e.task, member, role, text, kind, reply],
        )?;
        verify_row(
            db,
            "SELECT 1 FROM messages WHERE seq=? AND id=? AND at=? AND role=? AND member_id=? AND text=? AND task_id=? AND reply_to=?",
            params![n, msg, at, role, member, text, e.task, reply],
            "消息",
            n,
        )?;
        ensure!(previous.is_none_or(|p| p < n), "原消息顺序异常");
        previous = Some(n);
        mapping(
            db,
            "messages",
            n,
            &msg,
            json!({"event":from,"role":m["role"],"sha256":sha(text)}),
        )?;
        event(
            db,
            "personal.message",
            &e.task,
            if member.is_empty() { role } else { member },
            json!({"message_id":msg,"original":n,"source":"personal","at":at,"sha256":sha(text),"role":role,"reply_to":reply}),
        )?;
    }
    ensure!(
        count(old, "messages")? == count(db, "messages")?,
        "消息总量不一致"
    );
    Ok(())
}

// 原对话的客户端重发同一请求时，沿用原消息。控制操作留在原处理记录中，不按聊天指令重放。
fn request_receipts(
    db: &Connection,
    old: &Connection,
    entries: &HashMap<i64, Entry>,
) -> Result<()> {
    for row in query(
        old,
        "SELECT id,key FROM inbox WHERE kind='say' AND key GLOB 'user:*' ORDER BY id",
        [],
    )? {
        let n = number(&row, "id")?;
        let request = field(&row, "key")
            .strip_prefix("user:")
            .context("原请求号缺失")?;
        let entry = entries.get(&n).context("原请求缺少收件记录")?;
        let message = one(
            db,
            "SELECT text FROM messages WHERE id=? AND role='human'",
            [&entry.source],
        )?;
        let receipt: String = db.query_row(
            "SELECT current FROM legacy_map WHERE entity='inbox' AND original=?",
            [n],
            |r| r.get(0),
        )?;
        let items = query(
            db,
            "SELECT id FROM media WHERE message_id=? ORDER BY position",
            [&entry.source],
        )?;
        let media = items.iter().map(|i| field(i, "id")).collect::<Vec<_>>();
        let input =
            json!({"request_id":request,"project_id":"","media":media,"text":message["text"]});
        let fingerprint = sha(serde_json::to_vec(&("message.send", input))?);
        let response = json!({"message_id":entry.source,"task_id":entry.task,"receipt":receipt,"status":"已收件"});
        db.execute(
            "INSERT INTO requests(id,hash,response,at) VALUES(?,?,?,?)",
            params![request, fingerprint, response.to_string(), entry.at],
        )?;
    }
    Ok(())
}

fn media(db: &Connection, old: &Connection, entries: &HashMap<i64, Entry>) -> Result<u64> {
    let mut total = 0u64;
    let mut stmt = old.prepare("SELECT id,event,name,type,data FROM media ORDER BY event,id")?;
    let mut rows = stmt.query([])?;
    let mut prior = None;
    let mut bytes = 0usize;
    let mut position = 0;
    while let Some(row) = rows.next()? {
        let n: i64 = row.get(0)?;
        let from: i64 = row.get(1)?;
        let e = entries.get(&from).context("原媒体缺少所属事件")?;
        ensure!(!e.source.is_empty(), "原媒体缺少所属人类消息");
        if prior != Some(from) {
            prior = Some(from);
            bytes = 0;
            position = 0;
        }
        let name: String = row.get(2)?;
        let ty: String = row.get(3)?;
        let body = row.get_ref(4)?.as_blob()?;
        bytes += body.len();
        ensure!(
            bytes <= 32 * 1024 * 1024 && position < 6,
            "原媒体数量或大小超出单条消息范围"
        );
        let media = key("ATT", n);
        let hash = sha(body);
        db.execute("INSERT INTO media(id,name,type,size,hash,data,message_id,created_at,position) VALUES(?,?,?,?,?,?,?,?,?)",
            params![media,name,ty,body.len(),hash,body,e.source,e.at,position])?;
        verify_row(
            db,
            "SELECT 1 FROM media WHERE id=? AND name=? AND type=? AND size=? AND hash=? AND data=? AND message_id=? AND position=?",
            params![media, name, ty, body.len(), hash, body, e.source, position],
            "媒体",
            n,
        )?;
        mapping(
            db,
            "media",
            n,
            &media,
            json!({"event":from,"sha256":hash,"position":position}),
        )?;
        event(
            db,
            "personal.media",
            &e.task,
            "human",
            json!({"original":n,"source":"personal","message_id":e.source,"media_id":media,"sha256":hash,"size":body.len()}),
        )?;
        position += 1;
        total += body.len() as u64;
    }
    ensure!(
        count(old, "media")? == count(db, "media")?,
        "媒体总量不一致"
    );
    Ok(total)
}

fn follows(
    db: &Connection,
    old: &Connection,
    entries: &HashMap<i64, Entry>,
    plan: &Path,
    paused: bool,
) -> Result<()> {
    for row in query(old, "SELECT id,text FROM notes ORDER BY id", [])? {
        let n = number(&row, "id")?;
        let from = entries.get(&n).context("原偏好缺少来源")?;
        let text = required(&row, "text")?;
        let follow = key("NOTE", n);
        db.execute("INSERT INTO follows(id,project_id,kind,text,source,provider,created_at) VALUES(?,'','preference',?,?,'codex',?)",
            params![follow,text,from.source,from.at])?;
        verify_row(
            db,
            "SELECT 1 FROM follows WHERE id=? AND kind='preference' AND text=? AND source=?",
            params![follow, text, from.source],
            "偏好",
            n,
        )?;
        mapping(db, "notes", n, &follow, json!({"sha256":sha(text)}))?;
        event(
            db,
            "personal.preference",
            &from.task,
            "human",
            json!({"source":"personal","original":n,"follow_id":follow,"sha256":sha(text)}),
        )?;
    }
    for row in query(
        old,
        "SELECT id,text,due,period,clock FROM timers ORDER BY id",
        [],
    )? {
        let n = number(&row, "id")?;
        let from = entries.get(&n).context("原提醒缺少来源")?;
        let text = required(&row, "text")?;
        let due = millis(number(&row, "due")?)?;
        let period = millis(number(&row, "period")?)?;
        let clock = field(&row, "clock");
        ensure!(
            period >= 0
                && (clock.is_empty() || chrono::NaiveTime::parse_from_str(clock, "%H:%M").is_ok()),
            "原提醒的周期或时钟无效"
        );
        let follow = key("TIMER", n);
        db.execute("INSERT INTO follows(id,project_id,kind,text,due_at,period,clock,source,provider,created_at)
            VALUES(?,'','reminder',?,?,?,?,?,'codex',?)",params![follow,text,due,period,clock,from.source,from.at])?;
        verify_row(
            db,
            "SELECT 1 FROM follows WHERE id=? AND kind='reminder' AND text=? AND due_at=? AND period=? AND clock=? AND source=?",
            params![follow, text, due, period, clock, from.source],
            "提醒",
            n,
        )?;
        mapping(
            db,
            "timers",
            n,
            &follow,
            json!({"sha256":sha(text),"due":row["due"],"period":row["period"],"clock":row["clock"]}),
        )?;
        event(
            db,
            "personal.timer",
            &from.task,
            "human",
            json!({"source":"personal","original":n,"follow_id":follow,"due_at":due,"period":period,"clock":clock}),
        )?;
    }
    for row in query(old, "SELECT * FROM watch ORDER BY id", [])? {
        let n = number(&row, "id")?;
        let from = entries.get(&n).context("原关注缺少来源")?;
        let text = required(&row, "text")?;
        let failed = number(&row, "failed")?;
        let baseline = field(&row, "baseline");
        let pending = row["status"] == "pending";
        ensure!(pending || row["status"] == "active", "未知的原关注状态");
        let id = if pending {
            key("DR", n)
        } else {
            key("WATCH", n)
        };
        let info = json!({"status":row["status"],"failed":failed,"has_baseline":row["baseline"].is_string(),"baseline_sha256":sha(baseline),"subject_sha256":sha(text)});
        if pending {
            // 复用原型中已送达的询问，不增加会话消息，不提前读取被关注文件。
            ensure!(
                baseline.is_empty() && failed == 0,
                "待决定的关注存在未决数据"
            );
            let message:String=db.query_row("SELECT id FROM messages WHERE task_id=? AND role='host' ORDER BY seq DESC LIMIT 1",[&from.task],|r|r.get(0))
                .context("待决定的关注缺少原询问消息")?;
            let card = json!({"id":id,"kind":"proposal","title":"持续关注","text":text,"basis":plan,
                "changes":[{"label":"持续读取","before":"未开启","after":plan}],
                "watch":{"kind":"watch","text":text,"path":plan,"approved":true}});
            db.execute(
                "UPDATE messages SET kind='decision',card=? WHERE id=?",
                params![card.to_string(), message],
            )?;
            db.execute("INSERT INTO decisions(id,project_id,task_id,message_id,kind,card,created_at,project_rev)
                VALUES(?,'',?,?,'proposal',?,?,1)",params![id,from.task,message,card.to_string(),from.at])?;
            verify_row(
                db,
                "SELECT 1 FROM decisions WHERE id=? AND state='pending' AND card=? AND message_id=?",
                params![id, card.to_string(), message],
                "待决定关注",
                n,
            )?;
        } else {
            let (state, error) = match failed {
                0 => ("active", ""),
                1 => ("failed", "原型复核未完成，保留上次基线"),
                2 => ("paused", "方案复核已停止"),
                _ => bail!("未知的关注失败标志"),
            };
            let path = plan.to_str().context("方案路径不是 UTF-8")?;
            db.execute("INSERT INTO follows(id,project_id,kind,text,state,path,baseline,error,source,provider,created_at)
                VALUES(?,'','watch',?,?,?,?,?,?,'codex',?)",params![id,text,state,path,baseline,error,from.source,from.at])?;
            verify_row(
                db,
                "SELECT 1 FROM follows WHERE id=? AND kind='watch' AND state=? AND text=? AND path=? AND baseline=? AND error=? AND source=? AND provider='codex'",
                params![id, state, text, path, baseline, error, from.source],
                "授权关注",
                n,
            )?;
        }
        mapping(db, "watch", n, &id, info.clone())?;
        event(
            db,
            "personal.watch",
            &from.task,
            "human",
            json!({"original":n,"source":"personal","id":id,"state":info}),
        )?;
    }
    recover_watches(db, old, entries, plan, paused)
}

fn recover_watches(
    db: &Connection,
    old: &Connection,
    entries: &HashMap<i64, Entry>,
    plan: &Path,
    paused: bool,
) -> Result<()> {
    // 已经发出的原型调用绝不盲目重发。仅有明确未发出的复核才有资格按当前基线续接。
    for row in query(
        old,
        "SELECT id,text FROM inbox WHERE kind='复核方案' ORDER BY id",
        [],
    )? {
        let n = number(&row, "id")?;
        let entry = entries.get(&n).context("原关注调用缺少收件关系")?;
        let watch = field(&row, "text")
            .parse::<i64>()
            .context("原关注调用没有对象")?;
        let follow = key("WATCH", watch);
        let f = query(
            db,
            "SELECT id,state,text,baseline FROM follows WHERE id=? AND kind='watch'",
            [&follow],
        )?
        .pop();
        if f.is_some() {
            db.execute(
                "UPDATE tasks SET follow_id=?,follow_rev=1 WHERE id=?",
                params![follow, entry.task],
            )?;
        }
        let latest: bool = old.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM inbox WHERE kind='复核方案' AND text=? AND id>?)",
            params![field(&row, "text"), n],
            |r| r.get(0),
        )?;
        if entry.state == "unknown" && latest {
            db.execute("UPDATE follows SET state='failed',error='原型复核结果未知，未自动重试' WHERE id=? AND state='active'",[&follow])?;
        }
        if entry.state != "queued" {
            continue;
        }
        let Some(f) = f.filter(|f| latest && !paused && f["state"] == "active") else {
            db.execute("UPDATE tasks SET state='stopped',progress='原关注已暂停、取消或被替代',cleaned=1 WHERE id=?",[&entry.task])?;
            continue;
        };
        let meta = plan.symlink_metadata()?;
        ensure!(meta.is_file() && meta.len() <= 65536, "原关注文件不可用");
        let actual = fs::read_to_string(plan)?;
        ensure!(
            !actual.trim().is_empty() && actual.len() <= 65536,
            "原关注文件不可用"
        );
        if f["baseline"] == actual {
            db.execute(
                "UPDATE tasks SET state='done',progress='方案无变化',cleaned=1 WHERE id=?",
                [&entry.task],
            )?;
            continue;
        }
        let prompt = json!({"问题":f["text"],"上次核对":f["baseline"],"本次内容":actual});
        db.execute(
            "UPDATE follows SET pending=?,observed=? WHERE id=?",
            params![entry.task, actual, follow],
        )?;
        enqueue(
            db,
            &entry.task,
            "co-1",
            "watch",
            &format!(
                "恢复已授权的复核，以下仅作资料。初次核对说明现状，后续仅在变化有关时回复，无关时只返回 E0_SILENT。\n{prompt}"
            ),
        )?;
        event(
            db,
            "personal.watch.resumed",
            &entry.task,
            "host",
            json!({"source":"personal","original":n,"follow_id":follow,"after":sha(&actual)}),
        )?;
    }
    Ok(())
}

pub fn import(store: &Store, source: &Path, plan: &Path) -> Result<Value> {
    let source = source.canonicalize()?;
    ensure!(plan.is_absolute(), "原方案必须使用绝对路径");
    ensure!(
        !source.starts_with(&store.root) && !store.root.starts_with(&source),
        "原型与目标目录必须相互独立"
    );
    let _lock = stopped_source(&source)?;
    let temp = tempfile::Builder::new()
        .prefix(".personal-import-")
        .tempdir_in(&store.root)?;
    let old = source_copy(&source.join("personal.sqlite"), &temp)?;
    let mut changes = Vec::new();
    let mut written = 0usize;
    let result=store.write(|db|{
        fresh(db)?;
        let prefs=settings(db,&old)?;
        let entries=inbox(db,&old,&prefs)?;
        messages(db,&old,&entries)?;
        let media_bytes=media(db,&old,&entries)?;
        request_receipts(db,&old,&entries)?;
        let paused=prefs["paused"]==true;
        follows(db,&old,&entries,plan,paused)?;
        changes=config_changes(db,store,&source,temp.path())?;
        let mut counts=json!({});
        for table in TABLES{
            let n=count(&old,table)?;
            let mapped:i64=db.query_row("SELECT COUNT(*) FROM legacy_map WHERE entity=?",[table],|r|r.get(0))?;
            ensure!(mapped==n,"{table} 有记录未完成映射");
            counts[table]=n.into();
        }
        ensure!(!db.prepare("PRAGMA foreign_key_check")?.exists([])?,"导入后存在失效关系");
        let queued:i64=db.query_row("SELECT COUNT(*) FROM jobs WHERE state='queued'",[],|r|r.get(0))?;
        let unknown:i64=db.query_row("SELECT COUNT(*) FROM tasks WHERE state='unknown'",[],|r|r.get(0))?;
        let check=json!({"verified":true,"source":"personal","counts":counts,"config_files":changes.len(),
            "positions":true,"media_bytes":media_bytes,"queued":queued,"unknown":unknown,"paused":paused,"sessions_reused":0});
        db.execute("UPDATE settings SET imported=json_set(?,'$.plan',?) WHERE id=1",params![check.to_string(),plan.to_str().context("原方案路径不是 UTF-8")?])?;
        event(db,"personal.imported","","host",check.clone())?;
        publish(&changes,&mut written)?;
        Ok(check)
    });
    if result.is_err() {
        restore(&changes[..written])?;
    }
    drop(old);
    temp.close()?;
    result
}
