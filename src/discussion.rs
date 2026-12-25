// 项目讨论。对话保存在业务库，过程写入统一事件，模型始终以只读方式运行。
use super::*;
use provider::discussion::{File, Talk};
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    process::{Child, Stdio},
    sync::{Arc, Mutex},
    time::Instant,
};
mod legacy;
mod task;
pub use legacy::{import, total};
pub use task::{convert, source};

const DEFAULT: (&str, &str) = ("claude", "claude-sonnet-5-5");
// 每页正文的大致字节数，窗口的响应上限是 400 万字符。
const PAGE: usize = 1_000_000;
pub const BUSY: &str = "项目讨论正在回复，请等待结束或停止后再更改仓库";
// 未能导入的旧文件及原因。这些讨论继续从原文件读取。
pub type Failed = BTreeMap<String, String>;

fn dir(root: &Path, p: &str) -> PathBuf {
    root.join("chat").join(p)
}
fn read_file(path: &Path) -> Result<Vec<u8>> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err("不是普通文件".into());
    }
    let mut raw = Vec::new();
    file.read_to_end(&mut raw)?;
    Ok(raw)
}
fn file_name(name: &str) -> bool {
    let word = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    name.split_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && word(&stem.replace('-', "_"))
            && (1..=10).contains(&ext.len())
            && word(ext)
    })
}
fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

struct Chat {
    id: String,
    provider: String,
    model: String,
    place: Option<String>,
    origin: Option<String>,
}
fn current(db: &Db, p: &str) -> Result<Option<Chat>> {
    Ok(db
        .query_row(
            "select id,provider,model,place,origin from discussion where project=? and archived is null",
            [p],
            |r| {
                Ok(Chat {
                    id: r.get(0)?,
                    provider: r.get(1)?,
                    model: r.get(2)?,
                    place: r.get(3)?,
                    origin: r.get(4)?,
                })
            },
        )
        .optional()?)
}
fn ensure(db: &Db, root: &Path, failed: &Failed, p: &str) -> Result<Chat> {
    if let Some(chat) = current(db, p)? {
        return Ok(chat);
    }
    let old = legacy::pending(root, failed, p);
    let (provider, model, origin) = match &old {
        Some(c) => (c.provider.as_str(), c.model.as_str(), c.origin.as_deref()),
        None => (DEFAULT.0, DEFAULT.1, None),
    };
    db.execute(
        "insert into discussion values(?1,?2,?3,?4,null,?5,null,?6)",
        params![id(), p, provider, model, now(), origin],
    )?;
    current(db, p)?.ok_or_else(|| "讨论未建立".into())
}
fn running(db: &Db, p: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "select message_id from discussion_message m join discussion d on d.id=m.discussion
             where running=1 and project=?",
            [p],
            |r| r.get(0),
        )
        .optional()?)
}
pub fn idle(db: &Db, p: &str) -> Result<()> {
    if running(db, p)?.is_some() {
        return Err(BUSY.into());
    }
    Ok(())
}

fn message(db: &Db, text: String, detail: &str) -> Result<V> {
    let mut m: V = serde_json::from_str(detail)?;
    let task = rows(
        db,
        "select json_object('id',t.task_id,'n',display_no,'stage',stage,'start',x.start)
         from discussion_task x join task t on t.project_id=x.project and t.task_id=x.task_id
         join progress g on g.task_id=t.task_id where x.message_id=?",
        [m["id"].as_str()],
    )?;
    m["text"] = json!(text);
    if let Some(task) = task.get(0) {
        m["task"] = task.clone();
    }
    Ok(m)
}
// 从新到旧取一页，返回时恢复时间顺序。未导入的旧文件排在最前，序号不大于零。
fn page(db: &Db, root: &Path, failed: &Failed, chat: &Chat, before: i64) -> Result<(Vec<V>, V)> {
    let mut st = db.prepare(
        "select seq,text,detail from discussion_message where discussion=? and seq<? order by seq desc",
    )?;
    let mut found = st.query(params![chat.id, before])?;
    let (mut out, mut size) = (Vec::new(), 0);
    while let Some(r) = found.next()? {
        let (seq, text, detail): (i64, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        size += text.len() + detail.len();
        if size > PAGE && !out.is_empty() {
            out.reverse();
            return Ok((out, json!(seq + 1)));
        }
        out.push(message(db, text, &detail)?);
    }
    let old = match &chat.origin {
        Some(file) if failed.contains_key(file) => legacy::messages(root, file).unwrap_or_default(),
        _ => vec![],
    };
    for (i, m) in old.iter().enumerate().rev() {
        let seq = i as i64 + 1 - old.len() as i64;
        if seq >= before {
            continue;
        }
        size += m.to_string().len();
        if size > PAGE && !out.is_empty() {
            out.reverse();
            return Ok((out, json!(seq + 1)));
        }
        out.push(m.clone());
    }
    out.reverse();
    Ok((out, V::Null))
}
pub fn view(db: &Db, root: &Path, failed: &Failed, p: &str, b: &V) -> Result<V> {
    let notices: Vec<_> = failed
        .iter()
        .filter(|(file, _)| legacy::owner(file).is_some_and(|(q, _)| q == p))
        .map(|(file, why)| format!("旧讨论 {file} 尚未导入，继续使用原文件 · {why}"))
        .collect();
    let Some(chat) = current(db, p)?.or_else(|| legacy::pending(root, failed, p)) else {
        return Ok(
            json!({"provider":DEFAULT.0,"model":DEFAULT.1,"messages":[],"running":null,
            "more":null,"notices":notices}),
        );
    };
    let before = b["before"].as_i64().unwrap_or(i64::MAX);
    let (messages, more) = page(db, root, failed, &chat, before)?;
    Ok(
        json!({"provider":chat.provider,"model":chat.model,"messages":messages,
        "running":running(db, p)?,"more":more,"notices":notices}),
    )
}
pub fn latest(db: &Db, p: &str) -> Result<V> {
    let Some(chat) = current(db, p)? else {
        return Ok(json!({"message":null,"running":null}));
    };
    let last: Option<(String, String)> = db
        .query_row(
            "select text,detail from discussion_message where discussion=? and turn_id is not null
             order by seq desc limit 1",
            [&chat.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let last = last.map(|(t, d)| message(db, t, &d)).transpose()?;
    Ok(json!({"message":last,"running":running(db, p)?}))
}
// 附件由主进程读取，读取前先确认它属于当前讨论，并给出登记的摘要。
pub fn attachment(db: &Db, root: &Path, failed: &Failed, p: &str, b: &V) -> Result<V> {
    let name = field(b, "file", 80)?;
    if !file_name(name) {
        return Err("文件无效".into());
    }
    let chat = current(db, p)?
        .or_else(|| legacy::pending(root, failed, p))
        .ok_or("文件不存在")?;
    let kind: Option<String> = db
        .query_row(
            "select json_extract(a.value,'$.type') from discussion_message m,json_each(m.detail,'$.attachments') a
             where m.discussion=?1 and json_extract(a.value,'$.file')=?2",
            params![chat.id, name],
            |r| r.get(0),
        )
        .optional()?;
    let kind = match (kind, &chat.origin) {
        (Some(kind), _) => kind,
        (None, Some(file)) if failed.contains_key(file) => legacy::messages(root, file)?
            .iter()
            .flat_map(|m| m["attachments"].as_array().cloned().unwrap_or_default())
            .find(|a| a["file"] == name)
            .and_then(|a| a["type"].as_str().map(str::to_owned))
            .ok_or("文件不存在")?,
        _ => return Err("文件不存在".into()),
    };
    let digest: Option<String> = db
        .query_row(
            "select digest from blob where blob_id=? and kind='attachment'",
            [name],
            |r| r.get(0),
        )
        .optional()?;
    Ok(json!({"type":kind,"digest":digest}))
}

// 费用按记录顺序累加。导入的旧记录在前，与旧侧栏逐位相同。
#[derive(Default)]
struct Sum(i64, f64, i64);
impl Sum {
    fn add(&mut self, tokens: i64, cost: f64) {
        self.0 += tokens;
        self.1 += cost;
        self.2 += 1;
    }
    fn json(&self) -> V {
        json!({"tokens":self.0,"cost":self.1,"turns":self.2})
    }
}
pub fn usage(db: &Db, root: &Path, failed: &Failed, p: &str, from: i64) -> Result<V> {
    let mut sums: [Sum; 4] = Default::default();
    let mut add = |project: &str, time: i64, tokens: i64, cost: f64| {
        let (own, today) = (project == p, time >= from);
        for (sum, keep) in sums.iter_mut().zip([own && today, own, today, true]) {
            if keep {
                sum.add(tokens, cost);
            }
        }
    };
    if failed.contains_key(legacy::LEDGER) {
        for e in legacy::ledger(root, false)?.1 {
            add(&e.project, e.time, e.input + e.output, e.cost);
        }
    }
    for sql in [
        "select project,observed,input+output,cost from discussion_usage order by seq",
        "select t.project_id,u.observed,coalesce(u.total,0),coalesce(u.estimate_usd_micro,0)/1e6
         from model_meter u join turn t using(turn_id) join session s using(project_id,session_id)
         where s.controller='discussion' order by u.rowid",
    ] {
        let mut st = db.prepare(sql)?;
        let mut found = st.query([])?;
        while let Some(r) = found.next()? {
            add(&r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        }
    }
    let [today, project, today_all, all] = sums;
    Ok(
        json!({"today":today.json(),"project":project.json(),"todayAll":today_all.json(),"all":all.json()}),
    )
}

// 换了供应商或无法续接时，把近期记录带给新会话。
fn transcript(messages: &[V]) -> String {
    let lines: Vec<_> = messages[messages.len().saturating_sub(30)..]
        .iter()
        .filter(|m| m["text"].as_str().is_some_and(|t| !t.trim().is_empty()))
        .map(|m| {
            let who = if m["role"] == "user" {
                "用户"
            } else {
                "助手"
            };
            format!(
                "{who}：{}",
                clip(m["text"].as_str().unwrap_or_default(), 3000)
            )
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "以下是本项目讨论中此前的对话记录：\n{}\n\n---\n\n",
        lines.join("\n\n")
    )
}
fn note(folder: Option<&str>, context: &str) -> String {
    let mut lines = vec![
        "你在 e0 桌面应用的「项目讨论」里和用户对话。请用用户使用的语言直接、具体地回答。"
            .to_owned(),
        match folder {
            Some(folder) => format!(
                "项目仓库是 {folder}，你可以读取其中的文件来回答，需要时先读 README、AGENTS.md 或 CLAUDE.md。讨论只读，不能修改任何文件。需要改动时说明方案，由用户转为任务后执行。"
            ),
            None => "用户还没有为这个项目绑定仓库，你看不到项目文件。".to_owned(),
        },
    ];
    if !context.is_empty() {
        lines.push(format!("项目当前状态：\n{context}"));
    }
    lines.join("\n")
}

fn files(root: &Path, p: &str, b: &V) -> Result<(Vec<V>, Vec<File>)> {
    let list = b["files"].as_array().cloned().unwrap_or_default();
    if list.len() > 10 {
        return Err("一次最多附带 10 个文件".into());
    }
    let mut kept = Vec::new();
    let mut paths = Vec::new();
    for f in &list {
        let file = field(f, "file", 80)?;
        let kind = field(f, "type", 200)?;
        let name = field(f, "name", 480)?;
        let path = dir(root, p).join(file);
        let meta = path.symlink_metadata()?;
        if !file_name(file) || !meta.is_file() || f["size"] != meta.len() || meta.len() == 0 {
            return Err("附件无效".into());
        }
        field(f, "digest", 64)?;
        paths.push(File {
            name: name.to_owned(),
            kind: kind.to_owned(),
            path,
        });
        kept.push(
            json!({"id":field(f, "id", 64)?,"name":name,"type":kind,"file":file,"size":f["size"]}),
        );
    }
    Ok((kept, paths))
}

fn reopened(why: &str) -> String {
    format!("原会话无法续接或无法确认只读，已新开只读会话并带上近期记录 · {why}")
}
pub struct Turn {
    project: String,
    discussion: String,
    key: String,
    talk: Talk,
}
// 用户消息、回复和统一会话在同一事务登记，提交后才启动模型进程。
pub fn begin(
    db: &Db,
    root: &Path,
    failed: &Failed,
    p: &str,
    b: &V,
    (receipt, request): (&str, &str),
) -> Result<(V, Turn)> {
    if running(db, p)?.is_some() {
        return Err("上一条回复还没结束".into());
    }
    let text = clip(b["text"].as_str().unwrap_or_default(), 50000);
    let context = clip(b["context"].as_str().unwrap_or_default(), 8000);
    let (attachments, paths) = files(root, p, b)?;
    if text.trim().is_empty() && attachments.is_empty() {
        return Err("消息为空".into());
    }
    let folder = workspace::repository::folder(db, root, p)?;
    let folder = folder["path"].as_str();
    let chat = ensure(db, root, failed, p)?;
    // 会话绑定在工作目录上。仓库换绑或解绑后重新开始各自的会话。
    let place = folder.map(hash);
    if chat.place != place {
        db.execute(
            "delete from discussion_thread where discussion=?",
            [&chat.id],
        )?;
        db.execute(
            "update discussion set place=?1 where id=?2",
            params![place, chat.id],
        )?;
    }
    let history = transcript(&page(db, root, failed, &chat, i64::MAX)?.0);
    let known: Option<(String, Option<i64>)> = db
        .query_row(
            "select thread,spent from discussion_thread where discussion=? and provider=?",
            params![chat.id, chat.provider],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    // 旧版的 Codex 会话依靠命令行读取文件，没有 e0 的读取工具，续接后看不到项目文件。
    // 导入的会话没有累计费用，据此识别。
    let old = chat.provider == "codex" && matches!(known, Some((_, None)));
    let resume = known.map(|k| k.0).filter(|_| !old);

    let (key, time) = (id(), now());
    let mut user = json!({"id":id(),"role":"user","time":time});
    if !attachments.is_empty() {
        user["attachments"] = json!(attachments);
    }
    let mut reply = json!({"id":key,"role":"assistant","time":time,"provider":chat.provider,"model":chat.model});
    if old {
        reply["notice"] = json!(reopened("旧版会话没有只读的读取工具"));
    }
    db.execute(
        "insert into model values(?1,'discussion',?2,null,?3,null)",
        params![key, chat.model, chat.provider],
    )?;
    db.execute(
        "insert into session values(?1,?2,null,null,null,'discussion',?3,?1,1)",
        params![key, p, chat.provider],
    )?;
    db.execute(
        "insert into turn values(?1,?2,?1,1,null,'queued',null)",
        params![key, p],
    )?;
    settings::snapshot(db, p, &key)?;
    db.execute(
        "insert into blob values(?1,?2,?1,?3,?4,'prompt',1)",
        params![key, p, hash(&text), text.len()],
    )?;
    db.execute(
        "insert into message values(?1,?2,?1,?3,?4,null,?1,1,?1,'queued','skip',1)",
        params![key, p, request, receipt],
    )?;
    db.execute(
        "insert into message_part values(?1,?2,1,0,'text',?2)",
        params![p, key],
    )?;
    for (i, f) in b["files"].as_array().into_iter().flatten().enumerate() {
        db.execute(
            "insert into blob values(?1,?2,?3,?4,?5,'attachment',1)",
            params![
                f["file"].as_str(),
                p,
                key,
                f["digest"].as_str(),
                f["size"].as_i64()
            ],
        )?;
        db.execute(
            "insert into message_part values(?1,?2,1,?3,'attachment',?4)",
            params![p, key, i as i64 + 1, f["file"].as_str()],
        )?;
    }
    session::transition(db, &key, "sending")?;
    let seq: i64 = db.query_row(
        "select max(coalesce(max(seq),0),0)+1 from discussion_message where discussion=?",
        [&chat.id],
        |r| r.get(0),
    )?;
    let insert = "insert into discussion_message values(?1,?2,?3,?4,?5,?6,?7)";
    db.execute(
        insert,
        params![
            chat.id,
            seq,
            user["id"].as_str(),
            text,
            user.to_string(),
            None::<String>,
            0
        ],
    )?;
    db.execute(
        insert,
        params![chat.id, seq + 1, key, "", reply.to_string(), key, 1],
    )?;
    let turn = Turn {
        project: p.to_owned(),
        discussion: chat.id,
        key,
        talk: Talk {
            provider: chat.provider,
            model: chat.model,
            read: folder.is_some(),
            dir: folder.map_or_else(|| dir(root, p), PathBuf::from),
            note: note(folder, &context),
            history,
            text: if text.trim().is_empty() {
                "请看附件。".into()
            } else {
                text.clone()
            },
            resume,
            files: paths,
        },
    };
    let (mut user, mut reply) = (user, reply);
    user["text"] = json!(text);
    reply["text"] = json!("");
    Ok((json!({"user":user,"reply":reply}), turn))
}
pub fn choose(db: &Db, root: &Path, failed: &Failed, p: &str, b: &V) -> Result<()> {
    let (provider, model) = analysis::selection(b)?;
    let chat = ensure(db, root, failed, p)?;
    db.execute(
        "update discussion set provider=?1,model=?2 where id=?3",
        params![provider, model, chat.id],
    )?;
    Ok(())
}
// 新对话只归档，不删除。没有内容时仅清除续接位置。
pub fn reset(db: &Db, root: &Path, failed: &Failed, p: &str) -> Result<()> {
    if running(db, p)?.is_some() {
        return Err("请先停止当前回复".into());
    }
    let chat = ensure(db, root, failed, p)?;
    if page(db, root, failed, &chat, i64::MAX)?.0.is_empty() {
        db.execute(
            "delete from discussion_thread where discussion=?",
            [&chat.id],
        )?;
        return Ok(());
    }
    db.execute(
        "update discussion set archived=?1 where id=?2",
        params![now(), chat.id],
    )?;
    db.execute(
        "insert into discussion values(?1,?2,?3,?4,?5,?6,null,null)",
        params![id(), p, chat.provider, chat.model, chat.place, now()],
    )?;
    Ok(())
}

// 离开时结束整个进程组。先请求退出，仍未退出再强制结束。
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let group = -(self.0.id() as i32);
        if self.0.try_wait().ok().flatten().is_none() {
            unsafe {
                libc::kill(group, libc::SIGTERM);
            }
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(300)
                && self.0.try_wait().ok().flatten().is_none()
            {
                thread::sleep(Duration::from_millis(10));
            }
        }
        unsafe {
            libc::kill(group, libc::SIGKILL);
        }
        let _ = self.0.wait();
    }
}
pub struct Run {
    turn: Turn,
    // 只用于离开时结束进程组。
    process: Option<Process>,
    stream: mpsc::Receiver<V>,
    // 已取出、尚未提交的事件。写入失败时留到下次重试。
    backlog: Vec<V>,
    lost: bool,
    usage: V,
}
fn launch(root: &Path, turn: &Turn) -> Result<(Child, mpsc::Receiver<V>)> {
    fs::create_dir_all(dir(root, &turn.project))?;
    let mut child = provider::discussion::command(root, &turn.talk)?
        .process_group(0)
        .current_dir(&turn.talk.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let input = child.stdin.take().ok_or("模型程序没有输入通道")?;
    let out = child.stdout.take().ok_or("模型程序没有输出通道")?;
    let err = child.stderr.take().ok_or("模型程序没有诊断通道")?;
    let tail = Arc::new(Mutex::new(String::new()));
    let kept = tail.clone();
    let errors = thread::spawn(move || {
        for line in BufReader::new(err).split(b'\n').map_while(|l| l.ok()) {
            let line = String::from_utf8_lossy(&line);
            let mut tail = kept.lock().unwrap();
            tail.push(' ');
            tail.push_str(line.trim());
            let skip = tail.chars().count().saturating_sub(400);
            *tail = tail.chars().skip(skip).collect();
        }
    });
    let (tx, stream) = mpsc::sync_channel(256);
    let talk = turn.talk.clone();
    thread::spawn(move || {
        let send = |v| -> Result<()> { Ok(tx.send(v)?) };
        if let Err(e) = provider::discussion::run(&talk, BufReader::new(out), input, send) {
            // 进程退出时诊断信息可能稍晚到达。
            let start = Instant::now();
            while !errors.is_finished() && start.elapsed() < Duration::from_millis(500) {
                thread::sleep(Duration::from_millis(10));
            }
            let tail = tail.lock().unwrap().trim().to_owned();
            let text = if tail.is_empty() {
                e.to_string()
            } else {
                format!("{e} · {tail}")
            };
            let _ = tx.send(json!({"kind":"failed","text":text}));
        }
    });
    Ok((child, stream))
}

fn detail(db: &Db, key: &str) -> Result<V> {
    let raw: String = db.query_row(
        "select detail from discussion_message where turn_id=?",
        [key],
        |r| r.get(0),
    )?;
    Ok(serde_json::from_str(&raw)?)
}
fn save(db: &Db, key: &str, detail: &V) -> Result<()> {
    db.execute(
        "update discussion_message set detail=?1 where turn_id=?2",
        params![detail.to_string(), key],
    )?;
    Ok(())
}
fn record(db: &Db, key: &str, event: &V) -> Result<()> {
    let seq = session::next(db, key)?;
    let source = json!([key, event["kind"], seq]).to_string();
    session::fact(db, key, seq, &source, &event.to_string())
}
// 续接会话上报的是累计费用。减去上次的累计才是本轮，上次未知时不记费用。
fn charge(db: &Db, turn: &Turn, usage: &V) -> Result<V> {
    let mut usage = usage.clone();
    if turn.talk.provider != "claude" {
        return Ok(usage);
    }
    // 没有用到缓存时可能不上报这两项，按零计，否则总数成为未知，侧栏显示为零。
    for name in ["cache_read_input_tokens", "cache_creation_input_tokens"] {
        if usage[name].is_null() {
            usage[name] = json!(0);
        }
    }
    let total = usage.as_object_mut().and_then(|u| u.remove("totalMicro"));
    let slot = params![turn.discussion, turn.talk.provider];
    let spent: Option<Option<i64>> = db
        .query_row(
            "select spent from discussion_thread where discussion=? and provider=?",
            slot,
            |r| r.get(0),
        )
        .optional()?;
    if let (Some(spent), Some(total)) = (spent, total.and_then(|v| v.as_i64()))
        && spent.is_none_or(|s| total >= s)
    {
        if let Some(spent) = spent {
            usage["usdMicro"] = json!(total - spent);
        }
        db.execute(
            "update discussion_thread set spent=?1 where discussion=?2 and provider=?3",
            params![total, turn.discussion, turn.talk.provider],
        )?;
    }
    Ok(usage)
}
fn finish(db: &Db, turn: &Turn, state: &str, error: Option<&str>, usage: &V) -> Result<()> {
    let key = &turn.key;
    let mut d = detail(db, key)?;
    let text: String = db.query_row(
        "select text from discussion_message where turn_id=?",
        [key],
        |r| r.get(0),
    )?;
    if !usage.is_null() {
        let usage = charge(db, turn, usage)?;
        settings::meter(db, key, &usage)?;
        d["usage"] = json!({});
        let (input, output, micro): (Option<i64>, Option<i64>, Option<i64>) = db.query_row(
            "select total-output,output,estimate_usd_micro from model_meter where turn_id=?",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        for (name, value) in [("input", input), ("output", output)] {
            if let Some(value) = value {
                d["usage"][name] = json!(value);
            }
        }
        if let Some(micro) = micro {
            d["usage"]["cost"] = json!(micro as f64 / 1e6);
        }
    }
    let empty = state == "completed" && text.trim().is_empty();
    let error = if empty {
        Some("模型没有返回正文")
    } else {
        error
    };
    if let Some(error) = error {
        d["error"] = json!(clip(&policy::redact::redact(error), 600));
    }
    if state == "stopped" {
        d["stopped"] = json!(true);
    }
    save(db, key, &d)?;
    db.execute(
        "update discussion_message set running=0 where turn_id=?",
        [key],
    )?;
    db.execute(
        "update tool set status='interrupted' where turn_id=? and status='started'",
        [key],
    )?;
    if state == "completed" && !empty {
        session::answer(db, &turn.project, key, &text)?;
        session::transition(db, key, "completed")?;
    } else {
        db.execute(
            "update message set delivery_state='unknown' where message_id=? and delivery_state='sending'",
            [key],
        )?;
        db.execute(
            "update turn set state=?1 where turn_id=?2",
            params![if empty { "failed" } else { state }, key],
        )?;
    }
    record(
        db,
        key,
        &json!({"kind":state,"text":d["error"],"usage":usage}),
    )
}

enum Next {
    Continue,
    Done,
    Again,
}
fn apply(db: &Db, turn: &Turn, usage: &mut V, events: &[V]) -> Result<Next> {
    let key = &turn.key;
    let stopped = events.iter().any(|e| e["kind"] == "stopped");
    let mut i = 0;
    while let Some(event) = events.get(i) {
        i += 1;
        match event["kind"].as_str().unwrap_or_default() {
            "accepted" => {
                let thread = field(event, "thread", 200)?;
                let model = field(event, "model", 200)?;
                db.execute(
                    "update turn set provider_turn=?1 where turn_id=?2",
                    params![field(event, "turn", 200)?, key],
                )?;
                db.execute(
                    "update model set actual=?1 where binding_id=?2",
                    params![model, key],
                )?;
                session::transition(db, key, "accepted")?;
                // 新会话的费用从零累计，续接沿用已记下的累计。
                db.execute(
                    "insert into discussion_thread values(?1,?2,?3,0) on conflict do update
                     set thread=excluded.thread,spent=case when thread=excluded.thread then spent else 0 end",
                    params![turn.discussion, turn.talk.provider, thread],
                )?;
                let mut d = detail(db, key)?;
                d["model"] = json!(model);
                save(db, key, &d)?;
                record(db, key, event)?;
            }
            "delta" => {
                let mut text = event["text"].as_str().unwrap_or_default().to_owned();
                while let Some(more) = events.get(i).filter(|e| e["kind"] == "delta") {
                    text.push_str(more["text"].as_str().unwrap_or_default());
                    i += 1;
                }
                db.execute(
                    "update discussion_message set text=text||?1 where turn_id=?2",
                    params![text, key],
                )?;
                record(db, key, &json!({"kind":"delta","text":text}))?;
            }
            "tool" => {
                let call = field(event, "call", 128)?;
                let started = event["state"] == "started";
                let status: Option<String> = db
                    .query_row(
                        "select status from tool where turn_id=? and call_id=?",
                        [key, call],
                        |r| r.get(0),
                    )
                    .optional()?;
                if status.as_deref() != (!started).then_some("started") {
                    continue;
                }
                let mut event = event.clone();
                if started {
                    let target =
                        policy::redact::redact(event["target"].as_str().unwrap_or_default());
                    let tool = field(&event, "tool", 128)?;
                    let line = if tool == "commandExecution" {
                        target.clone()
                    } else {
                        format!("{tool} {target}")
                    };
                    let mut d = detail(db, key)?;
                    let mut list = d["activity"].as_array().cloned().unwrap_or_default();
                    list.push(json!(clip(line.trim(), 200)));
                    let skip = list.len().saturating_sub(30);
                    d["activity"] = json!(list[skip..]);
                    save(db, key, &d)?;
                    event["target"] = json!(clip(&target, 2000));
                }
                let seq = session::next(db, key)?;
                session::tool_row(db, &turn.project, key, seq, &event, &event.to_string())?;
                record(db, key, &event)?;
            }
            "usage" => *usage = event["usage"].clone(),
            state @ ("final" | "stopped" | "failed" | "unverified") => {
                let why = event["text"].as_str().unwrap_or("未说明原因");
                // 用户已经停止时，不再报告失败，也不重开会话。
                let state = if stopped && state != "final" {
                    "stopped"
                } else {
                    state
                };
                let accepted: bool = db.query_row(
                    "select state<>'sending' from turn where turn_id=?",
                    [key],
                    |r| r.get(0),
                )?;
                // 原会话还没有接收本轮就失败或无法核实时，不改用其他权限，只重开一次只读会话。
                if matches!(state, "failed" | "unverified")
                    && !accepted
                    && turn.talk.resume.is_some()
                {
                    let why = clip(&policy::redact::redact(why), 300);
                    let mut d = detail(db, key)?;
                    d["notice"] = json!(reopened(&why));
                    save(db, key, &d)?;
                    record(db, key, &json!({"kind":"unverified","text":why}))?;
                    return Ok(Next::Again);
                }
                let used = if event["usage"].is_object() {
                    &event["usage"]
                } else {
                    &*usage
                };
                match state {
                    "final" => finish(db, turn, "completed", None, used)?,
                    "stopped" => finish(db, turn, "stopped", None, used)?,
                    "failed" => finish(db, turn, "failed", Some(why), used)?,
                    _ => {
                        let why = format!("无法确认会话只读，已停止 · {why}");
                        finish(db, turn, "failed", Some(&why), used)?;
                    }
                }
                return Ok(Next::Done);
            }
            _ => {}
        }
    }
    Ok(Next::Continue)
}

fn retryable(e: &(dyn std::error::Error + 'static)) -> bool {
    use rusqlite::ErrorCode::*;
    e.downcast_ref::<rusqlite::Error>()
        .and_then(|e| e.sqlite_error_code())
        .is_some_and(|c| {
            matches!(
                c,
                DatabaseBusy | DatabaseLocked | DiskFull | SystemIoFailure
            )
        })
}

// 服务中断后，正在进行的回复按已收到的内容结束，下一次发送继续原会话。
pub fn recover(db: &Db) -> Result<()> {
    let keys = db
        .prepare("select turn_id from discussion_message where running=1")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for key in keys {
        let mut d = detail(db, &key)?;
        d["error"] = json!("e0 服务中断，已保留收到的内容，可以继续发送");
        save(db, &key, &d)?;
        db.execute(
            "update discussion_message set running=0 where turn_id=?",
            [&key],
        )?;
        db.execute(
            "update tool set status='interrupted' where turn_id=? and status='started'",
            [&key],
        )?;
        db.execute(
            "update message set delivery_state='unknown' where message_id=? and delivery_state='sending'",
            [&key],
        )?;
        db.execute(
            "update turn set state='interrupted' where turn_id=?",
            [&key],
        )?;
        record(db, &key, &json!({"kind":"interrupted"}))?;
    }
    Ok(())
}

impl App {
    // 启动失败也走同一条事件通道，由写入循环登记原因。
    pub fn start_talk(&mut self, turn: Turn) {
        let run = match launch(&self.root, &turn) {
            Ok((child, stream)) => Run {
                turn,
                process: Some(Process(child)),
                stream,
                backlog: vec![],
                lost: false,
                usage: V::Null,
            },
            Err(e) => Run {
                turn,
                process: None,
                stream: mpsc::channel().1,
                backlog: vec![json!({"kind":"failed","text":e.to_string()})],
                lost: true,
                usage: V::Null,
            },
        };
        self.talks.push(run);
    }
    // 先收下已经产生的内容，再结束进程。若恰好已经结束，保留原结果。
    pub fn stop_talk(&mut self, p: &str) -> Result<V> {
        if let Some(run) = self.talks.iter_mut().find(|r| r.turn.project == p) {
            run.backlog.extend(run.stream.try_iter());
            run.process = None;
            run.lost = true;
            run.backlog.push(json!({"kind":"stopped"}));
            self.pump_talks()?;
        }
        Ok(V::Null)
    }
    pub fn pump_talks(&mut self) -> Result<()> {
        // 重开的回合排在末尾，留到下一次处理。
        let (mut i, mut end) = (0, self.talks.len());
        while i < end {
            let run = &mut self.talks[i];
            while run.backlog.len() < 512 && !run.lost {
                match run.stream.try_recv() {
                    Ok(event) => run.backlog.push(event),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        run.lost = true;
                        run.backlog
                            .push(json!({"kind":"failed","text":"模型进程中断"}));
                    }
                }
            }
            if run.backlog.is_empty() {
                i += 1;
                continue;
            }
            let tx = self.db.transaction()?;
            let next = match apply(&tx, &run.turn, &mut run.usage, &run.backlog) {
                Ok(next) => {
                    tx.commit()?;
                    next
                }
                // 磁盘或锁的问题稍后重试。回执内容有误时重试没有意义，直接结束本轮。
                Err(e) if retryable(&*e) => return Err(e),
                Err(e) => {
                    drop(tx);
                    let why = format!("模型回执无效 · {e}");
                    let tx = self.db.transaction()?;
                    finish(&tx, &run.turn, "failed", Some(&why), &V::Null)?;
                    tx.commit()?;
                    Next::Done
                }
            };
            let halt = run.backlog.iter().any(|e| e["halt"] == true);
            run.backlog.clear();
            self.told.insert(run.turn.project.clone());
            match next {
                Next::Continue => i += 1,
                Next::Done => {
                    end -= 1;
                    // 输入已经关闭。留时间让客户端写完会话记录，再结束残留进程。
                    if let Some(mut process) = self.talks.remove(i).process {
                        thread::spawn(move || {
                            let start = Instant::now();
                            while !halt
                                && start.elapsed() < Duration::from_secs(5)
                                && process.0.try_wait().ok().flatten().is_none()
                            {
                                thread::sleep(Duration::from_millis(50));
                            }
                        });
                    }
                }
                // 重开已经登记，立即换上新进程。其他项目随后写入失败而提前返回，也不会丢下这一轮。
                Next::Again => {
                    end -= 1;
                    let mut turn = self.talks.remove(i).turn;
                    turn.talk.resume = None;
                    self.start_talk(turn);
                }
            }
        }
        Ok(())
    }
    // 只提示哪些项目的讨论有变化，正文由窗口按项目读取。
    pub fn tell(&mut self, updates: &mpsc::SyncSender<String>) {
        if !self.told.is_empty()
            && updates
                .try_send(json!({"discussion":self.told}).to_string())
                .is_ok()
        {
            self.told = BTreeSet::new();
        }
    }
}

#[cfg(test)]
mod tests;
