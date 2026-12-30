use anyhow::{Context, Result, ensure};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Params, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};
use uuid::Uuid;

pub(crate) use crate::record::migrate;
pub use crate::record::event;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
pub fn id(prefix: &str) -> String {
    format!("{}-{}", prefix, &Uuid::new_v4().simple().to_string()[..16])
}
pub fn sha(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes.as_ref()))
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
}

pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_secs(10);

pub fn open(root: &Path) -> Result<Connection> {
    let db = Connection::open(root.join("e0.sqlite"))?;
    db.busy_timeout(BUSY_TIMEOUT)?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL; PRAGMA recursive_triggers=ON;")?;
    Ok(db)
}
impl Store {
    pub fn create(path: &Path) -> Result<Self> {
        fs::create_dir_all(path)?;
        let root = path.canonicalize()?;
        let mut db = open(&root)?;
        db.execute_batch("PRAGMA journal_mode=WAL;")?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        migrate(&tx)?;
        tx.execute(
            "INSERT OR IGNORE INTO settings(id,dataset) VALUES(1,?)",
            [id("data")],
        )?;
        let dataset = tx.query_row("SELECT dataset FROM settings", [], |r| r.get(0))?;
        tx.commit()?;
        Ok(Self { root, dataset })
    }
    pub fn write<T>(&self, op: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut db = open(&self.root)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = op(&tx)?;
        tx.commit()?;
        Ok(result)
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
    ensure!(!internal, "只有核心群能直接答复人类");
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
