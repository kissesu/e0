use anyhow::{Context, Result, ensure};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Params, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, LazyLock, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use uuid::Uuid;

pub use crate::record::event;
pub(crate) use crate::record::migrate;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
pub fn id(prefix: &str) -> String {
    format!("{}-{}", prefix, &Uuid::new_v4().simple().to_string()[..16])
}
pub fn sha(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes.as_ref()))
}
// 引用称呼的宿主文案和成员指令按当前快照展开。历史消息和签名正文保持原文。
pub(crate) fn person(db: &Connection) -> Result<String> {
    Ok(db.query_row(
        "SELECT coalesce((SELECT name FROM human_profile WHERE id=1),'e0')",
        [],
        |r| r.get(0),
    )?)
}

pub fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
pub fn required<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    let text = field(v, k);
    ensure!(!text.trim().is_empty(), "缺少字段 {k}");
    Ok(text)
}
pub fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}
pub fn build() -> &'static str {
    static BUILD: LazyLock<String> = LazyLock::new(|| {
        let path = std::env::current_exe().expect("无法定位运行版本");
        sha(fs::read(path).expect("无法读取运行版本"))
    });
    &BUILD
}

// 只对可展示的文本应用。供应商认证对象、原生会话文件从不送进事件流。
pub fn redact(text: &str) -> String {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(?:\b(?:sk-(?:ant-|proj-)?|gh[pousr]_|github_pat_|xox[baprs]-|eyJ)[a-z0-9_./+=-]{12,}|\bbearer\s+[a-z0-9_.+/=-]+|(?:[a-z0-9_]*?(?:api[_-]?key|access[_-]?token|refresh[_-]?token|id[_-]?token|secret|password|authorization|set-cookie|cookie|auth[_-]?token))["']?\s*[:=]\s*["']?[^"'\r\n,;&]+|-----BEGIN [^-]*PRIVATE KEY-----(?s:.*?)-----END [^-]*PRIVATE KEY-----)"#).unwrap()
    });
    TOKEN.replace_all(text, "[已脱敏]").into_owned()
}
// 运行中和结束回执使用相同的输出窗口，先脱敏再按行取尾部。
pub(crate) fn command_tail(text: &str) -> String {
    let safe = redact(text);
    let mut lines = safe
        .trim_end()
        .rsplit(['\r', '\n'])
        .filter(|s| !s.is_empty())
        .take(6)
        .map(|s| s.chars().take(280).collect::<String>())
        .collect::<Vec<_>>();
    lines.reverse();
    lines.join("\n")
}
pub fn clean(v: Value) -> Value {
    match v {
        Value::String(s) => {
            let t = redact(&s);
            if t.len() <= 65536 {
                Value::String(t)
            } else {
                let head = &t[..t.floor_char_boundary(32768)];
                let tail = &t[t.ceil_char_boundary(t.len() - 32768)..];
                json!({"head":head,"tail":tail,"bytes":s.len(),"sha256":sha(&s),"truncated":true})
            }
        }
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, v)| {
                    let compact = key.to_lowercase().replace(['_', '-'], "");
                    let sensitive = matches!(
                        compact.as_str(),
                        "password"
                            | "token"
                            | "accesstoken"
                            | "apikey"
                            | "refreshtoken"
                            | "authorization"
                            | "cookie"
                            | "clientsecret"
                            | "idtoken"
                            | "authtoken"
                            | "privatekey"
                            | "secret"
                            | "encryptedcontent"
                    );
                    (
                        key,
                        if sensitive {
                            json!("[已脱敏]")
                        } else {
                            clean(v)
                        },
                    )
                })
                .collect(),
        ),
        Value::Array(v) => Value::Array(v.into_iter().map(clean).collect()),
        other => other,
    }
}

#[derive(Clone)]
pub struct Store {
    pub root: PathBuf,
    pub dataset: String,
    writer: Arc<Writer>,
}

// 同一个库只用一条写连接。先取号再等连接，长事务结束时后来者不能插队。
struct Writer {
    next: AtomicU64,
    ready: Condvar,
    turn: Mutex<(u64, Connection)>,
}

impl Writer {
    fn get(root: &Path) -> Result<Arc<Self>> {
        static WRITERS: LazyLock<Mutex<HashMap<PathBuf, Weak<Writer>>>> =
            LazyLock::new(Default::default);
        let mut writers = WRITERS.lock().unwrap();
        if let Some(writer) = writers.get(root).and_then(Weak::upgrade) {
            return Ok(writer);
        }
        writers.retain(|_, writer| writer.strong_count() > 0);
        let writer = Arc::new(Self {
            next: AtomicU64::new(0),
            ready: Condvar::new(),
            turn: Mutex::new((0, open(root)?)),
        });
        writers.insert(root.to_owned(), Arc::downgrade(&writer));
        Ok(writer)
    }

    fn run<T>(&self, op: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        let mut turn = self.turn.lock().unwrap_or_else(|err| err.into_inner());
        while turn.0 != ticket {
            turn = self.ready.wait(turn).unwrap_or_else(|err| err.into_inner());
        }
        // 持锁到事务提交或回滚。即使调用方异常退出，下一位也能继续。
        turn.0 += 1;
        self.ready.notify_all();
        op(&mut turn.1)
    }
}

pub fn open(root: &Path) -> Result<Connection> {
    let db = Connection::open(root.join("e0.sqlite"))?;
    db.busy_timeout(Duration::from_secs(10))?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL; PRAGMA recursive_triggers=ON;")?;
    Ok(db)
}
impl Store {
    pub(crate) fn attach(root: PathBuf, dataset: String) -> Result<Self> {
        Ok(Self {
            writer: Writer::get(&root)?,
            root,
            dataset,
        })
    }

    pub fn create(path: &Path) -> Result<Self> {
        fs::create_dir_all(path)?;
        let root = path.canonicalize()?;
        let writer = Writer::get(&root)?;
        let dataset = writer.run(|db| {
            db.execute_batch("PRAGMA journal_mode=WAL;")?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            migrate(&tx)?;
            tx.execute(
                "INSERT OR IGNORE INTO settings(id,dataset) VALUES(1,?)",
                [id("data")],
            )?;
            let dataset = tx.query_row("SELECT dataset FROM settings", [], |r| r.get(0))?;
            tx.commit()?;
            Ok(dataset)
        })?;
        Ok(Self {
            root,
            dataset,
            writer,
        })
    }
    pub fn write<T>(&self, op: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.write_after(|| Ok(()), |db, ()| op(db))
    }
    pub(crate) fn write_after<T, U>(
        &self,
        prepare: impl FnOnce() -> Result<U>,
        op: impl FnOnce(&Connection, U) -> Result<T>,
    ) -> Result<T> {
        self.writer.run(|db| {
            let ready = prepare()?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let result = op(&tx, ready)?;
            tx.commit()?;
            Ok(result)
        })
    }
    // 只重试未提交的数据库回执，调用客户端和执行工具不在这个闭包里。
    pub(crate) fn receipt<T>(&self, op: impl Fn(&Connection) -> Result<T>) -> Result<T> {
        use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked, SystemIoFailure};
        match self.write(&op) {
            Err(err)
                if matches!(
                    err.downcast_ref::<rusqlite::Error>()
                        .and_then(|e| e.sqlite_error_code()),
                    Some(DatabaseBusy | DatabaseLocked | SystemIoFailure)
                ) =>
            {
                self.write(op)
            }
            result => result,
        }
    }
    pub fn read<T>(&self, op: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut db = open(&self.root)?;
        db.pragma_update(None, "query_only", true)?;
        let tx = db.transaction()?;
        let result = op(&tx)?;
        tx.commit()?;
        Ok(result)
    }
}

pub fn query(db: &Connection, sql: &str, args: impl Params) -> Result<Vec<Value>> {
    let mut stmt = db
        .prepare_cached(sql)
        .with_context(|| format!("查询失败 {sql}"))?;
    let keys = stmt
        .column_names()
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    let rows = stmt.query_map(args, |r| {
        use rusqlite::types::ValueRef;
        let mut obj = serde_json::Map::new();
        for (index, k) in keys.iter().enumerate() {
            let value = match r.get_ref(index)? {
                ValueRef::Text(_) => json!(r.get::<_, String>(index)?),
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(n) => json!(n),
                ValueRef::Null => continue,
                ValueRef::Blob(_) => return Err(rusqlite::Error::InvalidQuery),
            };
            obj.insert(k.clone(), value);
        }
        Ok(Value::Object(obj))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
pub fn one(db: &Connection, sql: &str, args: impl Params) -> Result<Value> {
    query(db, sql, args)?
        .into_iter()
        .next()
        .context("指定的记录不存在")
}
pub fn once(
    db: &Connection,
    method: &str,
    input: &Value,
    op: impl FnOnce() -> Result<Value>,
) -> Result<Value> {
    let request = required(input, "request_id")?;
    ensure!(request.len() <= 160, "请求号过长");
    let hash = sha(serde_json::to_vec(&(method, input))?);
    if let Some((old, response)) = db
        .query_row(
            "SELECT hash,response FROM requests WHERE id=?",
            [request],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    {
        ensure!(old == hash, "请求号已用于其他内容");
        return Ok(serde_json::from_str(&response)?);
    }
    let result = op()?;
    db.execute(
        "INSERT INTO requests(id,hash,response,at) VALUES(?,?,?,?)",
        params![request, hash, result.to_string(), now()],
    )?;
    Ok(result)
}

pub fn enqueue(
    db: &Connection,
    task: &str,
    member: &str,
    kind: &str,
    prompt: &str,
) -> Result<String> {
    let key = id("J");
    let changed=db.execute("INSERT INTO jobs(id,task_id,member_id,kind,prompt,rev,created_at)
        SELECT ?,id,?,?,?,rev,? FROM tasks WHERE id=? AND state NOT IN('stopped','done','unknown','failed')",
        params![key,member,kind,prompt,now(),task])?;
    ensure!(changed == 1, "任务当前不可派发");
    event(
        db,
        "job.queued",
        task,
        member,
        json!({"job_id":key,"kind":kind}),
    )?;
    Ok(key)
}
pub fn child(
    db: &Connection,
    parent: &str,
    group: &str,
    member: &str,
    title: &str,
) -> Result<String> {
    child_as(db, parent, group, member, title, "autonomous")
}

pub fn child_as(
    db: &Connection,
    parent: &str,
    group: &str,
    member: &str,
    title: &str,
    kind: &str,
) -> Result<String> {
    let key = id("T");
    let at = now();
    // 任务标题供人类辨认，成员的操作说明只交给实际执行这一回合的成员。
    let prompt = title;
    let display = match kind {
        "group_message" | "board" | "board_claim" | "group_delegate" | "group_handoff" => {
            let by: String = db.query_row(
                "SELECT g.name FROM tasks t JOIN groups g ON g.id=t.group_id WHERE t.id=?",
                [parent],
                |r| r.get(0),
            )?;
            match kind {
                "group_message" => format!("处理来自{by}的直接消息"),
                "group_delegate" => format!("接手{by}委派的工作"),
                "group_handoff" => format!("接手{by}移交的工作"),
                "board_claim" => format!("接手{by}发布的工作"),
                _ => format!("查看{by}的消息板通知"),
            }
        }
        _ => title.to_owned(),
    };
    let title = display.as_str();
    let changed=db.execute("INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,parent_id,title,goal_rev,created_at,updated_at,origin,snapshot,build,provider,model,effort,model_rev)
        SELECT ?1,flow_id,goal_id,?2,?3,
          CASE WHEN ?8='autonomous' AND group_id=?2 AND origin NOT IN ('group','board') THEN source ELSE '' END,
          id,?4,goal_rev,?5,?6,CASE WHEN ?8='autonomous' AND group_id=?2 AND origin NOT IN ('group','board') THEN 'team' ELSE 'group' END,
          snapshot,build,provider,model,effort,model_rev FROM tasks WHERE id=?7 AND state NOT IN('stopped','unknown')",
        params![key,group,member,title,at,at,parent,kind])?;
    ensure!(changed == 1, "未找到可继续的上游任务");
    event(
        db,
        "task.created",
        &key,
        member,
        json!({"parent_id":parent,"title":title}),
    )?;
    enqueue(db, &key, member, kind, prompt)?;
    Ok(key)
}

pub fn message(
    db: &Connection,
    task: &str,
    member: &str,
    kind: &str,
    text: &str,
    card: Value,
) -> Result<String> {
    let (goal, reply, group): (String, String, String) = if task.is_empty() {
        (field(&card, "goal_id").into(), String::new(), "core".into())
    } else {
        db.query_row("SELECT COALESCE(m.goal_id,t.goal_id),t.source,t.group_id FROM tasks t LEFT JOIN messages m ON t.source=m.id WHERE t.id=?",[task],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?
    };
    let internal = group != "core"
        || !task.is_empty()
            && db.query_row(
                "SELECT origin IN ('group','board','health') FROM tasks WHERE id=?",
                [task],
                |row| row.get::<_, bool>(0),
            )?;
    if internal && member.is_empty() && kind == "failure" {
        // 下游故障保留在原任务，由委派方接收。内部成员没有人类对话通道。
        return event(
            db,
            "group.failure",
            task,
            "host",
            json!({"reason":redact(text)}),
        );
    }
    ensure!(!internal, "只有核心群能直接答复{}", person(db)?);
    let key = id("M");
    let at = now();
    let role = if member.is_empty() { "host" } else { "core" };
    db.execute("INSERT INTO messages(id,at,goal_id,task_id,group_id,member_id,role,text,kind,reply_to,card) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
        params![key,at,goal,task,group,member,role,redact(text),kind,reply,clean(card).to_string()])?;
    let intent = if matches!(kind, "failure" | "reminder" | "decision") {
        kind
    } else if kind == "answer"
        && role == "core"
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE id=? AND role='human' AND group_id='core')",
            [&reply],
            |r| r.get::<_, bool>(0),
        )?
    {
        "answer"
    } else {
        "message"
    };
    db.execute("INSERT INTO outbox(id,at,message_id,kind,receiver,intent,state) VALUES(?,?,?,?,'human',?,'local')",
        params![id("OUT"),at,key,intent,key])?;
    if intent == "answer" || intent == "decision" && role == "core" {
        crate::checklist::reply(db, task, &reply, &key, kind)?;
    }
    event(
        db,
        "message.delivered",
        task,
        member,
        json!({"message_id":key,"goal_id":goal,"kind":kind,"sha256":sha(text)}),
    )?;
    Ok(key)
}

pub fn new_task(
    db: &Connection,
    goal: &str,
    origin: &str,
    source: &str,
    title: &str,
) -> Result<String> {
    let at = now();
    let key = id("T");
    let goal_rev: i64 = if goal.is_empty() {
        0
    } else {
        db.query_row(
            "SELECT goal_rev FROM goals WHERE id=? AND state NOT IN ('terminated','done')",
            [goal],
            |r| r.get(0),
        )
        .context("目标已结束或不存在")?
    };
    let title = title.chars().take(120).collect::<String>();
    db.execute("INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,title,goal_rev,created_at,updated_at,origin,snapshot)
        VALUES(?,?,?,'core',?,?,?,?,?,?,?,?)",params![key,id("FL"),goal,crate::goals::coordinator(db,goal)?,source,title,goal_rev,at,at,origin,key])?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_members_write_receipts_in_one_queue() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(dir.path())?;
        let barrier = std::sync::Barrier::new(8);
        let other = Store::create(dir.path())?;
        std::thread::scope(|scope| -> Result<()> {
            let handles: Vec<_> = (0..8).map(|n| {
                let store = if n % 2 == 0 { &store } else { &other };
                let barrier = &barrier;
                scope.spawn(move || -> Result<()> {
                    let member = format!("en-{n}");
                    barrier.wait();
                    for i in 0..500 {
                        store.receipt(|db| event(db, "receipt", "", &member,
                            json!({"action":format!("{n}-{i}"),"stage":"completed","item":{"type":"commandExecution","exitCode":0}})))?;
                    }
                    Ok(())
                })
            }).collect();
            for handle in handles {
                handle.join().unwrap()?;
            }
            Ok(())
        })?;
        store.read(|db| {
            let rows = query(db, "SELECT member_id,count(DISTINCT action_id) n FROM events WHERE kind='receipt' GROUP BY member_id", [])?;
            assert_eq!(rows.len(), 8);
            assert!(rows.iter().all(|row| row["n"] == 500));
            assert_eq!(one(db, "SELECT count(*) n FROM events WHERE kind IN ('turn.unknown','task.unknown')", [])?["n"], 0);
            assert_eq!(one(db, "SELECT count(*) n FROM events a JOIN events b ON b.seq=a.seq+1 WHERE a.hash<>b.prev_hash", [])?["n"], 0);
            Ok(())
        })
    }

    #[test]
    fn receipt_retries_only_the_rolled_back_write() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(dir.path())?;
        let writes = std::cell::Cell::new(0);
        let action = id("action");
        store.receipt(|db| {
            writes.set(writes.get() + 1);
            event(db, "receipt", "", "en-1", json!({"action":action}))?;
            if writes.get() == 1 {
                // 活跃的读游标使 DROP TABLE 返回 SQLITE_LOCKED，回滚本次回执。
                let mut statement = db.prepare("SELECT * FROM settings")?;
                let mut rows = statement.query([])?;
                rows.next()?;
                db.execute("DROP TABLE settings", [])?;
            }
            Ok(())
        })?;
        assert_eq!(writes.get(), 2);
        assert_eq!(
            store.read(|db| one(
                db,
                "SELECT count(*) n FROM events WHERE action_id=?",
                [&action]
            ))?["n"],
            1
        );
        Ok(())
    }
}
