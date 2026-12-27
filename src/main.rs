use rusqlite::{Connection as Db, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
mod accounts;
mod analysis;
mod backup;
mod board;
mod bots;
mod cause;
mod confirmation;
mod discovery;
mod discussion;
mod experience;
mod flow;
mod guard;
mod memory;
mod policy;
mod provider;
mod release;
mod research;
mod rewind;
mod session;
mod settings;
mod storage;
mod submission;
mod workspace;
pub use workspace::managed::ManagedTurn;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn field<'a>(v: &'a V, key: &str, max: usize) -> Result<&'a str> {
    let s = v[key].as_str().ok_or("缺少参数")?.trim();
    if s.is_empty() || s.len() > max || s.contains('\0') || s.contains(char::REPLACEMENT_CHARACTER)
    {
        return Err("内容为空、过长或编码无效".into());
    }
    Ok(s)
}
fn rows(db: &Db, q: &str, args: impl rusqlite::Params) -> Result<V> {
    let mut st = db.prepare(q)?;
    let data = st
        .query_map(args, |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(V::Array(
        data.iter()
            .map(|x| serde_json::from_str(x))
            .collect::<serde_json::Result<Vec<_>>>()?,
    ))
}
struct InstanceLock(fs::File);

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // 并行启动的子进程可能短暂持有副本，不能依赖最后一个描述符关闭才解锁。
        let _ = self.0.unlock();
    }
}

fn lock(root: &Path) -> Result<InstanceLock> {
    let lock = fs::File::open(root)?;
    match lock.try_lock() {
        Ok(()) => Ok(InstanceLock(lock)),
        Err(fs::TryLockError::WouldBlock) => Err("该实例已在使用".into()),
        Err(fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

struct App {
    owner: String,
    vault: backup::Vault,
    // 本人选定要切换的恢复目录，服务退出前执行。
    leaving: Option<String>,
    runner: Option<analysis::Runner>,
    workers: Vec<flow::Worker>,
    checks: Vec<flow::check::Runner>,
    unsettled: Option<(flow::Job, flow::Output)>,
    talks: Vec<discussion::Run>,
    // 讨论有变化、尚未通知窗口的项目。
    told: std::collections::BTreeSet<String>,
    // 未能导入的旧讨论文件。
    failed: discussion::Failed,
    db: Db,
    privacy: Db,
    drafts: Db,
    root: PathBuf,
    instance: String,
    epoch: i64,
    build: String,
    _lock: InstanceLock,
}
impl App {
    fn open(root: PathBuf) -> Result<Self> {
        let lock = lock(&root)?;
        let (mut db, privacy, drafts, new) = storage::open(&root)?;
        // 执行线程用另一条连接写入。先读后写的延迟事务升级时，SQLite 不等待，直接报告数据库已锁定，
        // 因此写入事务一开始就取得写锁。只读视图另行使用延迟事务。
        db.set_transaction_behavior(TransactionBehavior::Immediate);
        db.execute_batch(include_str!("../schema/delivery.sql"))?;
        let build = hash(fs::read(env::current_exe()?)?);
        if new {
            let instance = id();
            let lineage = id();
            let tx = db.transaction()?;
            tx.execute(
                "insert into root values(?1,1,?2,?3)",
                params![instance, lineage, now()],
            )?;
            privacy.execute(
                "insert into privacy_root values(?1,1,?2)",
                params![instance, lineage],
            )?;
            tx.execute(
                "insert into memory_gate values(?1,?2,0,'isolated')",
                params![instance, lineage],
            )?;
            tx.execute(
                "insert into actor values('local',?1,'desktop','owner','preview',?2)",
                params![instance, now()],
            )?;
            tx.execute(
                "insert into bot values('general',?1,'general','通用 Bot',1,'enabled',?2)",
                params![instance, now()],
            )?;
            tx.execute_batch("insert into bot_revision values('general',1,'跟踪目标并提出建议','仅当前项目',null,'local','初始化')")?;
            tx.execute(
                "insert into policy values('ordinary',1,'built-in','临时文本',?1,1)",
                [hash(flow::execution::RULE)],
            )?;
            tx.commit()?;
        }
        policy::settle(&db)?;
        // 尝试先于模型选择建立，执行开始前引用这条占位记录。
        db.execute(
            "insert or ignore into model values('unassigned','executor','unassigned',null,'e0',null)",
            [],
        )?;
        let instance: String = db.query_row("select instance_id from root", [], |r| r.get(0))?;
        memory::recover(&mut db, &privacy, &instance)?;
        let tx = db.transaction()?;
        let epoch = tx.query_row("select coalesce(max(epoch),0)+1 from instance", [], |r| {
            r.get(0)
        })?;
        tx.execute(
            "insert or ignore into build values(?1,'preview','local',?1,'preview','3')",
            [&build],
        )?;
        tx.execute(
            "insert into instance values(?1,?2,'preview',?3,'1',?4)",
            params![
                instance,
                epoch,
                hash(root.as_os_str().as_encoded_bytes()),
                build
            ],
        )?;
        tx.execute_batch("insert into control select project_id,control_rev+1,0,paused,'local' from control c where pilot_enabled=1 and control_rev=(select max(control_rev) from control where project_id=c.project_id)")?;
        tx.commit()?;
        let mut app = Self {
            owner: id(),
            vault: backup::Vault::new(&root, None),
            leaving: None,
            runner: None,
            workers: vec![],
            checks: vec![],
            unsettled: None,
            talks: vec![],
            told: Default::default(),
            failed: Default::default(),
            db,
            privacy,
            drafts,
            root,
            instance,
            epoch,
            build,
            _lock: lock,
        };
        let tx = app.db.transaction()?;
        analysis::recover(&tx)?;
        session::recover(&tx)?;
        discussion::recover(&tx)?;
        flow::check::recover(&tx, &app.root)?;
        tx.commit()?;
        app.failed = discussion::import(&mut app.db, &app.root);
        app.recover_jobs()?;
        Ok(app)
    }
    fn call(&mut self, v: &V) -> Result<V> {
        let cmd = field(v, "cmd", 32)?;
        let p = field(v, "project", 80)?;
        if p != "global"
            && !self.db.query_row(
                "select exists(select 1 from readable_project where project_id=?)",
                [p],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err("未找到项目".into());
        }
        let body = &v["body"];
        if cmd == "installation" && p == "global" {
            return release::inspect(self, body);
        }
        if cmd == "projects" {
            return Ok(
                json!({"projects":rows(&self.db,"select json_object('id',project_id,'name',display_name) from readable_project order by rev",[])?, "build":self.build,"epoch":self.epoch,"instance":self.instance}),
            );
        }
        if matches!(cmd, "reserveSubmission" | "ackSubmission") {
            return self.submission(p, cmd, body);
        }
        if backup::COMMANDS.contains(&cmd) && p == "global" {
            if v["owner"] != self.owner {
                return Err(confirmation::SOURCE.into());
            }
            if cmd == "switchRestore" {
                self.settled()?;
            }
            let (view, leave) = self.vault.call(cmd, body)?;
            if leave {
                self.leaving = Some(field(body, "name", 64)?.to_owned());
            }
            return Ok(view);
        }
        // 模型列表由连接线程另行读取。
        if cmd == "discussionModels" && p == "global" {
            return Ok(V::Null);
        }
        if p == "global" && cmd != "project" {
            return Err("请选择项目".into());
        }
        match cmd {
            "discussion" => return discussion::view(&self.db, &self.root, &self.failed, p, body),
            "discussionReply" => return discussion::latest(&self.db, p),
            "discussionFile" => {
                return discussion::attachment(&self.db, &self.root, &self.failed, p, body);
            }
            "discussionUsage" => {
                let from = body["from"].as_i64().ok_or("开始时间无效")?;
                return discussion::usage(&self.db, &self.root, &self.failed, p, from);
            }
            "stopDiscussion" => return self.stop_talk(p),
            // 讨论正在读取仓库，结束前不更换。
            "bindRepository" | "unbindRepository" => discussion::idle(&self.db, p)?,
            _ => {}
        }
        if cmd == "rewind" {
            let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Deferred)?;
            return rewind::read(&tx, p, body);
        }
        if matches!(cmd, "accounts" | "cancelAccounts" | "loginCodex") {
            if body.as_object().is_none_or(|o| o.len() != 1)
                || uuid::Uuid::parse_str(field(body, "ticket", 36)?).is_err()
            {
                return Err("查询参数无效".into());
            }
            if cmd == "loginCodex" && v["owner"] != self.owner {
                return Err(confirmation::SOURCE.into());
            }
            return Ok(V::Null);
        }
        if cmd == "settings" {
            let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Deferred)?;
            return settings::read(&tx, p, body);
        }
        if cmd == "repository" {
            return workspace::repository::folder(&self.db, &self.root, p);
        }
        if cmd == "checks" {
            return flow::check::read(&self.db, p, body);
        }
        if cmd == "evidence" {
            return self.inspect_evidence(p, field(body, "id", 64)?);
        }
        if cmd == "history" {
            return analysis::history(&self.db, p, field(body, "id", 64)?, body);
        }
        if cmd == "memorySearch" {
            return memory::search(&self.db, p, body);
        }
        if cmd == "read" {
            let tx = self
                .db
                .transaction_with_behavior(TransactionBehavior::Deferred)?;
            let mut view = board::snapshot(&tx, p, body)?;
            // 动态分片按游标重放，不能混入实时卷读数。
            if view["partial"] != true && view["unchanged"] != true {
                view["reduceMotion"] = json!(settings::value(&tx, p, "reduceMotion")? == 1);
            }
            if view["partial"] != true {
                view["capacity"] = flow::capacity(
                    &tx,
                    p,
                    workspace::free(&self.root).ok(),
                    self.unsettled.is_some(),
                )?
                .into();
                view["shortage"] = json!(flow::shortage(&tx, workspace::free(&self.root).ok())?);
            }
            tx.commit()?;
            return Ok(view);
        }
        if cmd == "ackBoard" {
            return board::ack(&self.db, p, field(body, "cursor", 128)?);
        }
        if cmd == "draft" || cmd == "saveDraft" {
            let mut draft = board::draft(&self.drafts, &self.db, p, cmd, body)?;
            // 旧草稿没有选项，仍可从未确认的提交恢复。显式保存的修改优先。
            if cmd == "draft" && draft["text"] != "" && draft.get("options").is_none() {
                self.restore_options(p, body, &mut draft)?;
            }
            return Ok(draft);
        }
        if cmd == "turnEvents" {
            return session::events(&self.db, p, body);
        }
        let request = field(v, "request", 80)?;
        let digest = hash(body.to_string());
        let sensitive = confirmation::required(cmd, body);
        if sensitive && v["owner"] != self.owner {
            return Err(confirmation::SOURCE.into());
        }
        // 同一请求号只执行一次，重复提交取回原结果，内容变化则拒绝。
        let prior:Option<(String,String)>=self.db.query_row("select args_digest,result_ref from request where scope=?1 and target=?2 and request_id=?3 and actor_id='local'",params![p,cmd,request],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((original, result)) = prior {
            if original != digest {
                return Err("同一请求内容已改变".into());
            }
            return Ok(serde_json::from_str(&result)?);
        }
        if self.unsettled.is_some() && matches!(cmd, "prepareTask" | "executeTask" | "retryCleanup")
        {
            return Err("执行回执尚未落库，请恢复磁盘空间后重试".into());
        }
        let selected: Option<String> = match cmd {
            "reviseQuestion" => self
                .db
                .query_row(
                    "select recipient from session where project_id=? and session_id=?",
                    params![p, body["id"].as_str()],
                    |r| r.get(0),
                )
                .optional()?,
            "executeTask" if body.get("provider").is_none() => self
                .db
                .query_row("select provider from profile where project=?", [p], |r| {
                    r.get(0)
                })
                .optional()?
                .flatten(),
            "ask" | "reviewTask" | "executeTask" => body["provider"].as_str().map(str::to_owned),
            _ => None,
        };
        let pin = match selected.as_deref() {
            Some("claude") if accounts::claude::enabled() => {
                Some(format!("claude:{}", accounts::claude::pin(&self.root)))
            }
            Some("codex")
                if accounts::dispatch::uses_cli(&self.root)
                    && matches!(cmd, "ask" | "reviseQuestion") =>
            {
                Some(
                    v["cliIdentity"]
                        .as_str()
                        .filter(|s| s.starts_with("cli:"))
                        .ok_or(accounts::dispatch::CLI_LOGIN)?
                        .to_owned(),
                )
            }
            // 执行在发送之前由执行线程读取本机登录，见 dispatch::attach。
            Some("codex") if accounts::dispatch::uses_cli(&self.root) => None,
            Some("codex") => accounts::dispatch::pin(&self.root),
            _ => None,
        };
        let target = if sensitive {
            confirmation::check(&self.db, &self.root, p, cmd, body)?
        } else {
            None
        };
        let body = target.as_ref().unwrap_or(body);
        if matches!(cmd, "forget" | "correct" | "memoryPolicy")
            || (cmd == "maintenance" && body["op"] == "stop")
            || (cmd == "bot" && body["enabled"] == false)
            || (cmd == "lesson"
                && matches!(body["op"].as_str(), Some("withdraw" | "undo" | "unshare")))
        {
            memory::protect(
                &mut self.db,
                &self.privacy,
                &self.instance,
                p,
                cmd,
                body,
                request,
            )?;
        }
        let receipt = id();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "insert into request values(?1,?2,?3,'local',?4,?5,null,?6,null)",
            params![receipt, self.instance, p, cmd, request, digest],
        )?;
        let mut turn = None;
        let mut planned = None;
        let result = if cmd == "discuss" {
            let origin = (receipt.as_str(), request);
            let (sent, next) = discussion::begin(&tx, &self.root, &self.failed, p, body, origin)?;
            turn = Some(next);
            sent
        } else if cmd == "discussionModel" {
            discussion::choose(&tx, &self.root, &self.failed, p, body)?;
            V::Null
        } else if cmd == "resetDiscussion" {
            discussion::reset(&tx, &self.root, &self.failed, p)?;
            V::Null
        } else if cmd == "discussionTask" {
            discussion::convert(&tx, &self.root, p, body, &receipt)?
        } else if cmd == "setPreference" {
            settings::write(&tx, p, body, &receipt)?
        } else if cmd == "saveCheck" {
            settings::save_check(&tx, p, body, &receipt)?
        } else if cmd == "removeCheck" {
            settings::remove_check(&tx, p, body, &receipt)?
        } else if cmd == "runCheck" {
            let (result, plan) = flow::check::start(&tx, &self.root, p, body, &receipt)?;
            planned = Some(plan);
            result
        } else if cmd == "cancelCheck" {
            flow::check::cancel(&tx, p, body, &receipt)?
        } else if cmd == "reviewTask" {
            flow::review::start(&tx, &self.root, p, body, &receipt)?
        } else if cmd == "executeTask" {
            match flow::execution::start(&tx, &self.root, p, body, &receipt, request) {
                Ok(result) => result,
                Err(e) => {
                    drop(tx);
                    // 系统保护故障没有派发，仍要在原卡留下原因和重试入口。
                    if guard::blocked(&e.to_string()) {
                        self.refuse(p, field(body, "attempt", 64)?, &e.to_string())?;
                    }
                    return Err(e);
                }
            }
        } else {
            board::command(
                &tx,
                p,
                cmd,
                body,
                &receipt,
                if cmd == "prepareTask" {
                    workspace::free(&self.root)?
                } else {
                    0
                },
            )?
        };
        if let Some(pin) = pin {
            let turn = match cmd {
                "executeTask" => &result["message"],
                "reviseQuestion" => &body["id"],
                _ => &result["id"],
            };
            if let Some(turn) = turn.as_str() {
                if let Some(account) = pin.strip_prefix("claude:") {
                    accounts::claude::bind(&tx, p, turn, account)?;
                } else {
                    accounts::dispatch::bind(&tx, p, turn, &pin)?;
                }
            }
        }
        tx.execute(
            "update request set result_ref=?1 where receipt_id=?2",
            params![result.to_string(), receipt],
        )?;
        let preparing = self.unsettled.iter().filter(|(j, _)| j.stage == "prepare");
        for job in self
            .workers
            .iter()
            .map(|(j, _)| j)
            .chain(preparing.map(|(j, _)| j))
        {
            if cmd == "pause" && body["enabled"] == true {
                job.pause(p, None);
            }
            if cmd == "cancel" {
                job.pause(p, body["attempt"].as_str());
            }
        }
        tx.commit()?;
        for runner in &self.checks {
            if cmd == "pause" && body["enabled"] == true {
                runner.stop(p, None, flow::check::PAUSE);
            }
            if cmd == "cancelCheck" {
                runner.stop(p, body["id"].as_str(), flow::check::CANCEL);
            }
        }
        // 先落库再启动，异常退出后才能按记录清理。
        self.checks.extend(planned.map(flow::check::Runner::launch));
        if let Some(turn) = turn {
            self.start_talk(turn);
        }
        let mut result = result;
        if cmd == "discussionTask" && result["start"] == true {
            result["reason"] = json!(self.advance()?);
        }
        Ok(result)
    }
    // 切换数据会结束服务，先确认没有正在进行的工作。
    fn settled(&self) -> Result<()> {
        if self.runner.is_some()
            || self.unsettled.is_some()
            || !self.workers.is_empty()
            || !self.checks.is_empty()
            || !self.talks.is_empty()
        {
            return Err("还有任务、讨论、分析或验证正在运行，请等待结束或停止后再切换".into());
        }
        Ok(())
    }
    // 切换前另存一份当前数据，之后可以从备份回到这里。锁一直持有到切换结束。
    fn leave(self, name: &str) -> Result<()> {
        let Self {
            root,
            db,
            privacy,
            drafts,
            _lock,
            ..
        } = self;
        backup::keep(&backup::Source::pin(&root)?, "switch")?;
        for db in [db, privacy, drafts] {
            db.close().map_err(|(_, e)| e)?;
        }
        backup::switch(&root, name)
    }
}
// 第二项表示数据打不开时，只提供备份与恢复。
fn root_dir() -> Result<(PathBuf, bool)> {
    let mut args = env::args().skip(1);
    let path = PathBuf::from(args.next().ok_or("缺少预览目录")?);
    let mode = args.next();
    let recover = args.next();
    if args.next().is_some() || recover.as_deref().is_some_and(|v| v != "--recover") {
        return Err("启动参数无效".into());
    }
    let home = PathBuf::from(env::var("HOME")?).join("Library/Application Support");
    let temp = env::temp_dir().canonicalize()?;
    let parent = path.parent().ok_or("目录无效")?.canonicalize()?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("目录无效")?;
    let allowed = match mode.as_deref() {
        None | Some("--isolated") => {
            parent == temp
                && name.starts_with("e0-test-")
                && !temp.ancestors().any(|dir| {
                    matches!(
                        dir.file_name().and_then(|n| n.to_str()),
                        Some("e0-Preview" | "e0-Preview-Backups" | "e0-Window")
                    )
                })
        }
        Some("--preview") => {
            name == "e0-Preview" && parent == home.canonicalize()? && parent != temp
        }
        _ => false,
    };
    if !allowed {
        return Err("拒绝非隔离数据根".into());
    }
    let root = parent.join(name);
    if !root.exists() {
        fs::create_dir(&root)?
    }
    let meta = root.symlink_metadata()?;
    if !meta.is_dir()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.permissions().mode() & 0o077 != 0
    {
        return Err("预览数据根必须为本人独占目录".into());
    }
    Ok((root, recover.is_some()))
}
fn frame(s: &mut UnixStream) -> Result<V> {
    let mut line = String::new();
    BufReader::new(s).take(524289).read_line(&mut line)?;
    if !line.ends_with('\n') || line.len() > 524288 {
        return Err("请求帧无效".into());
    }
    let v: V = serde_json::from_str(&line)?;
    // 一条讨论可带 5 万字正文和项目状态，全为汉字时约 180 KB。其他命令仍限 128 KB。
    if line.len() > 131072 && v["cmd"] != "discuss" {
        return Err("请求帧无效".into());
    }
    Ok(v)
}
// 只调整已到达请求的顺序，不打断在途事务，也不等待凑批。
fn urgent(v: &V) -> bool {
    v["cmd"] == "cancel"
        || v["cmd"] == "cancelCheck"
        || v["cmd"] == "interrupt"
        || v["cmd"] == "stopDiscussion"
        || v["cmd"] == "pause" && v["body"]["enabled"] == true
}
fn next_request<T>(
    rx: &mpsc::Receiver<(T, V)>,
    pending: &mut std::collections::VecDeque<(T, V)>,
    wait: Duration,
) -> Option<(T, V)> {
    if pending.is_empty() {
        pending.push_back(rx.recv_timeout(wait).ok()?);
    }
    pending.extend(rx.try_iter().take(64 - pending.len()));
    let index = pending.iter().position(|(_, v)| urgent(v)).unwrap_or(0);
    pending.remove(index)
}

fn replies() -> mpsc::SyncSender<(UnixStream, V)> {
    let (tx, rx) = mpsc::sync_channel::<(UnixStream, V)>(16);
    let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
    for _ in 0..4 {
        let incoming = rx.clone();
        thread::spawn(move || {
            loop {
                let reply = incoming.lock().unwrap().recv();
                let Ok((mut socket, value)) = reply else {
                    break;
                };
                let _ = writeln!(socket, "{value}");
            }
        });
    }
    tx
}

fn version(db: &Db) -> Result<i64> {
    Ok(db.query_row("pragma main.data_version", [], |r| r.get(0))?)
}

fn main() -> Result<()> {
    unsafe {
        libc::umask(0o077);
    }
    let (root, recover) = root_dir()?;
    let mut app = match App::open(root.clone()) {
        Err(e) if recover => return backup::serve(root, e.to_string()),
        app => app?,
    };
    let socket = PathBuf::from(format!("/tmp/e0-{}.sock", id()));
    let listener = UnixListener::bind(&socket)?;
    let token = id() + &id();
    let (tx, rx) = mpsc::sync_channel::<(UnixStream, V)>(64);
    let (stop, done) = mpsc::channel();
    thread::spawn(move || {
        let _ = std::io::stdin().read_line(&mut String::new());
        let _ = stop.send(());
    });
    println!(
        "{}",
        json!({"path":socket,"owner":app.owner,"token":token,"epoch":app.epoch,"version":1,"build":app.build})
    );
    for _ in 0..4 {
        let tx = tx.clone();
        let listener = listener.try_clone()?;
        let token = token.clone();
        let epoch = app.epoch;
        let root = app.root.clone();
        let owner = app.owner.clone();
        thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let mut s = s;
                let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
                let _ = s.set_write_timeout(Some(Duration::from_millis(200)));
                if let Ok(mut v) = frame(&mut s)
                    && v["token"] == token
                    && v["version"] == 1
                    && v["epoch"] == epoch
                {
                    // 不接受客户端自行声明的账号。提交时由本机读取并绑定身份，
                    // 派发时在实际发送进程中重新读取并核对同一账号。
                    if let Some(obj) = v.as_object_mut() {
                        obj.remove("cliIdentity");
                    }
                    if v["owner"] == owner
                        && accounts::dispatch::uses_cli(&root)
                        && ((v["cmd"] == "ask" && v["body"]["provider"] == "codex")
                            || v["cmd"] == "reviseQuestion")
                        && let Ok(identity) = accounts::cli_identity()
                    {
                        v["cliIdentity"] = json!(identity);
                    }
                    let _ = tx.try_send((s, v));
                }
            }
        });
    }
    let mut sent: i64 =
        app.db
            .query_row("select coalesce(max(rowid),0) from activity", [], |r| {
                r.get(0)
            })?;
    let mut grant: i64 =
        app.db
            .query_row("select coalesce(max(rev),0) from board_grant", [], |r| {
                r.get(0)
            })?;
    let mut last = std::time::Instant::now();
    let mut maintenance = last;
    let mut schedule = true;
    let mut analyze = true;
    let mut changes = app.db.total_changes();
    let mut committed = version(&app.db)?;
    let responses = replies();
    let mut accounts = accounts::Queries::new(responses.clone(), app.root.clone());
    let mut login: Option<accounts::Login> = None;
    let controls = replies();
    let mut pending = std::collections::VecDeque::new();
    let (updates, stream) = mpsc::sync_channel::<String>(16);
    thread::spawn(move || {
        for batch in stream {
            if writeln!(std::io::stdout(), "{batch}").is_err() {
                break;
            }
        }
    });
    let mut lesson_timer = std::time::Instant::now();
    let mut talk_timer = std::time::Instant::now();
    loop {
        if lesson_timer.elapsed() >= Duration::from_secs(3600) {
            lesson_timer = std::time::Instant::now();
            if experience::tick(&app.db).is_err() {
                eprintln!("经验整理失败，下一小时重试");
            }
        }
        if done.try_recv().is_ok() {
            break;
        }
        let busy = schedule
            || analyze
            || (!app.workers.is_empty() && app.unsettled.is_none())
            || app.runner.is_some()
            || !app.talks.is_empty()
            || !app.told.is_empty()
            || !app.checks.is_empty()
            || changes != app.db.total_changes();
        if let Some((s, v)) = next_request(
            &rx,
            &mut pending,
            Duration::from_millis(if busy { 40 } else { 400 }),
        ) {
            let result = app.call(&v);
            if app.leaving.is_some() {
                // 服务随后退出，在这里直接答复。
                let mut s = s;
                let _ = writeln!(s, "{}", json!({"ok":true,"data":null}));
                break;
            }
            if result.is_ok() && v["cmd"] == "accounts" {
                accounts.start(s, &v);
            } else if result.is_ok() && v["cmd"] == "loginCodex" {
                accounts::Login::start(&mut login, &app.root, s, &v, responses.clone());
            } else if result.is_ok() && v["cmd"] == "discussionModels" {
                let (root, responses) = (app.root.clone(), responses.clone());
                thread::spawn(move || {
                    // 没有安装 Codex 时列表为空，不影响使用 Claude。
                    let list = provider::discussion::models(&root).unwrap_or_else(|_| json!([]));
                    let _ = responses.try_send((s, json!({"ok":true,"data":{"codex":list}})));
                });
            } else {
                let res = match result {
                    Ok(r) => {
                        match v["cmd"].as_str() {
                            Some("cancelAccounts") => {
                                accounts.cancel(&v);
                                if let Some(job) = &login {
                                    job.cancel(&v)
                                }
                            }
                            Some("ask" | "reviseQuestion" | "checkQuota") => analyze = true,
                            Some("pause" | "reviewTask" | "interrupt") => {
                                schedule = true;
                                analyze = true;
                            }
                            Some(
                                "rewind" | "read" | "repository" | "settings" | "ackBoard"
                                | "history" | "evidence" | "installation" | "projects" | "draft"
                                | "saveDraft" | "reserveSubmission" | "ackSubmission" | "note"
                                | "setPreference" | "profile" | "forget" | "memoryPolicy"
                                | "memorySearch" | "lesson" | "maintenance" | "turnEvents"
                                | "discussion" | "discussionReply" | "discussionFile"
                                | "discussionUsage" | "discuss" | "stopDiscussion"
                                | "discussionModel" | "resetDiscussion" | "checks" | "saveCheck"
                                | "removeCheck" | "runCheck" | "cancelCheck" | "backupStatus"
                                | "backupProgress" | "createBackup" | "exportBackup"
                                | "prepareRestore" | "discardRestore",
                            ) => {}
                            _ => schedule = true,
                        }
                        json!({"ok":true,"data":r})
                    }
                    Err(e) => json!({"ok":false,"error":e.to_string()}),
                };
                // 慢读或队列满只影响响应，已提交的操作由原收据恢复。
                let _ = if urgent(&v) { &controls } else { &responses }.try_send((s, res));
            }
        }
        // 正文约每 100 毫秒提交一次，窗口随后读取。
        if !app.talks.is_empty() && talk_timer.elapsed() >= Duration::from_millis(100) {
            talk_timer = std::time::Instant::now();
            if let Err(e) = app.pump_talks() {
                eprintln!("讨论内容写入失败，稍后重试：{e}");
            }
        }
        app.tell(&updates);
        // 受管执行器使用独立连接，total_changes 只统计本连接。
        let observed = version(&app.db)?;
        if app.db.total_changes() != changes || observed != committed {
            let current = app.db.total_changes();
            if board::notify(&app.db, &updates, &mut sent, &mut grant)? {
                changes = current;
                committed = observed;
            }
        }
        if last.elapsed() > Duration::from_millis(180) {
            last = std::time::Instant::now();
            app.settle_checks();
            if analyze || app.runner.is_some() {
                let before = app.db.total_changes();
                let running = app.runner.is_some();
                if let Err(e) = app.pump() {
                    eprintln!("分析处理失败：{e}")
                }
                // 取消已在请求中落库。回收旧进程时即使没有新写入，也要再检查一次队首。
                analyze = (running && app.runner.is_none()) || app.db.total_changes() != before;
                // 只读回合完成或启动失败后，立即结算关联复核。
                if analyze && app.runner.is_none() {
                    schedule = true;
                }
            }
            // 只有改变调度条件的写命令、在途执行和低频租约检查会唤醒看板。
            let due = maintenance.elapsed() > Duration::from_secs(30);
            if due {
                maintenance = last;
                analyze = true;
            }
            if schedule || (!app.workers.is_empty() && app.unsettled.is_none()) || due {
                let before = app.db.total_changes();
                schedule = match app.tick().and_then(|()| app.advance().map(drop)) {
                    Ok(()) => app.db.total_changes() != before,
                    Err(e) => {
                        // 回滚也会增加 total_changes，等待下一次事件或低频维护。
                        eprintln!("推进中断：{e}");
                        false
                    }
                };
            }
        }
    }
    app.stop_checks();
    if let Some(job) = login {
        job.shutdown()
    }
    accounts.shutdown();
    if let Err(e) = app.settle_preparations() {
        eprintln!("退出时准备回执未登记，重启后核对：{e}");
    }
    if let Some(name) = app.leaving.take() {
        let root = app.root.clone();
        backup::settle(&root, app.leave(&name));
    }
    fs::remove_file(socket)?;
    Ok(())
}

// 数据库拒绝经过符号链接的路径。系统临时目录可能是链接，测试一律换成物理路径。
#[cfg(test)]
fn test_dir() -> PathBuf {
    env::temp_dir().canonicalize().expect("临时目录不可用")
}
// 用例准备夹具时使用的开发工具，不进入被测服务。
#[cfg(test)]
fn node(args: &[&str]) -> Result<String> {
    let made = std::process::Command::new("node").args(args).output()?;
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    Ok(String::from_utf8(made.stdout)?)
}
// 全新检出中没有 SDK 桥。多个用例同时运行时只构建一次，避免读到写了一半的文件。
#[cfg(test)]
fn sdk_bridge() -> Result<()> {
    static BUILD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = BUILD.lock().unwrap_or_else(|e| e.into_inner());
    if !Path::new("dist/claude.mjs").exists() {
        node(&["desktop/build-claude.cjs"])?;
    }
    Ok(())
}

// 模拟执行线程正在写入：返回时另一条连接已持有写锁，半秒后提交。
#[cfg(test)]
fn busy_writer(root: &Path) -> Result<thread::JoinHandle<()>> {
    let db = Db::open(root.join("business.db"))?;
    storage::configure(&db)?;
    let (ready, started) = mpsc::channel();
    let handle = thread::spawn(move || {
        let tx = Transaction::new_unchecked(&db, TransactionBehavior::Immediate).unwrap();
        tx.execute(
            "insert into build values('busy','preview','local','busy','preview','3')",
            [],
        )
        .unwrap();
        ready.send(()).unwrap();
        thread::sleep(Duration::from_millis(500));
        tx.commit().unwrap();
    });
    started.recv()?;
    Ok(handle)
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Result<Self> {
            let dir = Self(test_dir().join(format!("e0-test-{}", id())));
            fs::create_dir(&dir.0)?;
            Ok(dir)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            for dir in [&self.0, &backup::store(&self.0)] {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }
    #[test]
    fn i2_stop_precedes_backlog() {
        let (tx, rx) = mpsc::channel();
        for (n, cmd) in ["read", "note", "cancel", "draft"].into_iter().enumerate() {
            tx.send((n, json!({"cmd":cmd,"body":{"enabled":false}})))
                .unwrap();
        }
        let mut pending = std::collections::VecDeque::new();
        for expected in [2, 0, 1, 3] {
            assert_eq!(
                next_request(&rx, &mut pending, Duration::ZERO).unwrap().0,
                expected
            );
        }
    }
    #[test]
    fn i2_restart_draft() -> Result<()> {
        let dir = Fixture::new()?;
        let mut app = App::open(dir.0.clone())?;
        let p = app.call(
            &json!({"cmd":"project","project":"global","request":id(),"body":{"name":"恢复"}}),
        )?["id"]
            .clone();
        let save = json!({"cmd":"saveDraft","project":p,"body":{"mode":"task","text":"重启前输入","rev":0}});
        app.call(&save)?;
        drop(app);
        let mut app = App::open(dir.0.clone())?;
        assert!(app.call(&save).is_err());
        assert_eq!(
            app.call(&json!({"cmd":"draft","project":p,"body":{"mode":"task"}}))?["text"],
            "重启前输入"
        );
        Ok(())
    }
    #[test]
    fn incompatible_drafts_leave_business_untouched() -> Result<()> {
        let dir = Fixture::new()?;
        let app = App::open(dir.0.clone())?;
        storage::fixture_v3(&app.db)?;
        app.db.execute_batch(
            "drop table schema_history; drop table pending_submission; pragma user_version=2",
        )?;
        app.drafts.execute_batch("pragma user_version=99")?;
        drop(app);
        assert!(App::open(dir.0.clone()).is_err());
        let db = Db::open(dir.0.join("business.db"))?;
        assert!(!db.table_exists(None, "pending_submission")?);
        Ok(())
    }
    #[test]
    fn reject_linked_sentinel() -> Result<()> {
        let dir = Fixture::new()?;
        drop(App::open(dir.0.clone())?);
        let data = dir.0.join("business.db");
        fs::hard_link(&data, dir.0.join("legacy.db"))?;
        let before = hash(fs::read(&data)?);
        let modified = data.metadata()?.modified()?;
        assert!(App::open(dir.0.clone()).is_err());
        assert_eq!(modified, data.metadata()?.modified()?);
        assert_eq!(before, hash(fs::read(data)?));
        Ok(())
    }

    #[test]
    fn sidecar_cannot_redirect_to_legacy_config() -> Result<()> {
        let legacy = Fixture::new()?;
        let config = legacy.0.join("legacy.conf");
        fs::write(&config, "模拟旧配置")?;
        let modified = config.metadata()?.modified()?;
        let dir = Fixture::new()?;
        drop(App::open(dir.0.clone())?);
        std::os::unix::fs::symlink(&config, dir.0.join("drafts.db-wal"))?;
        assert!(App::open(dir.0.clone()).is_err());
        assert_eq!(modified, config.metadata()?.modified()?);
        assert_eq!(fs::read_to_string(config)?, "模拟旧配置");
        Ok(())
    }

    #[test]
    fn a1_blank_install() -> Result<()> {
        let dir = Fixture::new()?;
        let mut identity = None;
        for epoch in 1..=2 {
            let mut app = App::open(dir.0.clone())?;
            assert_eq!(app.epoch, epoch);
            assert_eq!(identity.get_or_insert(app.instance.clone()), &app.instance);
            assert_eq!(
                app.call(&json!({"cmd":"projects","project":"global","body":{}}))?["projects"],
                json!([])
            );
            for table in [
                "task",
                "attempt",
                "decision",
                "grant",
                "board_grant",
                "session",
                "activity",
                "control",
                "bot_project",
                "memory",
                "analysis_run",
            ] {
                let count: i64 =
                    app.db
                        .query_row(&format!("select count(*) from [{table}]"), [], |row| {
                            row.get(0)
                        })?;
                assert_eq!(count, 0, "{table}");
            }
        }
        Ok(())
    }

    #[test]
    fn a1_external_event_after_restart() -> Result<()> {
        type BoardGrant = (i64, String, i64, String);
        fn grants(app: &App) -> Result<Vec<BoardGrant>> {
            let mut stmt = app
                .db
                .prepare("select rev, project, allowed, nonce from board_grant order by rev")?;
            Ok(stmt
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .collect::<rusqlite::Result<_>>()?)
        }
        let dir = Fixture::new()?;
        let mut app = App::open(dir.0.clone())?;
        assert!(grants(&app)?.is_empty());
        let project = app.call(
            &json!({"cmd":"project","project":"global","request":id(),"body":{"name":"隔离"}}),
        )?["id"]
            .clone();
        let created = grants(&app)?;
        assert_eq!(created.len(), 1);
        let (rev, owner, allowed, nonce) = &created[0];
        assert_eq!((*rev, *allowed, nonce.len()), (1, 1, 32));
        assert_eq!(project, owner.as_str());
        drop(app);
        let mut app = App::open(dir.0.clone())?;
        assert_eq!(grants(&app)?, created);
        let read = json!({"cmd":"read","project":project,"body":{}});
        let before = app.call(&read)?;
        let mut hook = json!({"cmd":"hook","project":project,"body":{"hook_event_name":"SessionStart","session_id":"external"}});
        assert_eq!(app.call(&hook).unwrap_err().to_string(), "缺少参数");
        hook["request"] = json!(id());
        assert!(
            app.call(&hook)
                .unwrap_err()
                .to_string()
                .contains("不支持此命令")
        );
        app.pump()?;
        app.tick()?;
        let after = app.call(&read)?;
        for key in ["cursor", "feed", "tasks"] {
            assert_eq!(before[key], after[key]);
        }
        assert_eq!(grants(&app)?, created);
        assert!(app.runner.is_none() && app.workers.is_empty());
        Ok(())
    }

    #[test]
    fn migrate_two_projects_under_one_lock() -> Result<()> {
        let dir = Fixture::new()?;
        let mut app = App::open(dir.0.clone())?;
        let mut projects = vec![];
        for name in ["甲", "乙"] {
            let project = app.call(
                &json!({"cmd":"project","project":"global","request":id(),"body":{"name":name}}),
            )?;
            projects.push(project["id"].clone());
            assert!(App::open(dir.0.clone()).is_err());
        }
        storage::fixture_v3(&app.db)?;
        app.db.execute_batch(
            "drop table schema_history; drop table pending_submission; pragma user_version=2",
        )?;
        drop(app);
        for _ in 0..2 {
            let mut app = App::open(dir.0.clone())?;
            assert!(app.db.table_exists(None, "pending_submission")?);
            assert_eq!(
                app.db
                    .query_row("pragma user_version", [], |r| r.get::<_, i64>(0))?,
                7
            );
            for project in &projects {
                let state = app.call(&json!({"cmd":"read","project":project,"body":{}}))?;
                assert_eq!(state["tasks"], json!([]));
            }
        }
        Ok(())
    }
    // 与窗口相同：主进程附上来源凭证，一次提交。
    fn ask(app: &mut App, target: &V, p: &V, rev: i64) -> Result<V> {
        let body = json!({"id":target,"rev":rev,"question":"合成提问","provider":"claude","model":"fixture"});
        app.call(&json!({"cmd":"ask","project":p,"request":id(),"body":body,"owner":app.owner}))
    }
    // 普通任务策略出现之前的实例只有 preview 一行，格式 2 至 7 都可能如此。
    #[test]
    fn earlier_library_without_ordinary_policy_stays_usable() -> Result<()> {
        for version in 2..=7 {
            let dir = Fixture::new()?;
            let mut app = App::open(dir.0.clone())?;
            let p = app.call(
                &json!({"cmd":"project","project":"global","request":id(),"body":{"name":"早期"}}),
            )?["id"]
                .clone();
            let send = |app: &mut App, cmd: &str, body: V| {
                app.call(&json!({"cmd":cmd,"project":p,"request":id(),"body":body}))
            };
            let first = send(
                &mut app,
                "create",
                json!({"title":"前置","acceptance":"原验收"}),
            )?;
            send(
                &mut app,
                "create",
                json!({"title":"后继","scope":"原范围","deps":[first["id"]]}),
            )?;
            send(&mut app, "note", json!({"text":"保留的讨论"}))?;
            let draft = json!({"mode":"note","text":"保留的草稿","rev":0});
            send(&mut app, "saveDraft", draft)?;
            let view = |app: &mut App| -> Result<(V, Vec<V>, V)> {
                let read = send(app, "read", json!({}))?;
                let notes = read["feed"].as_array().unwrap().iter();
                Ok((
                    read["tasks"].clone(),
                    notes
                        .filter(|e| e["type"] == "note")
                        .map(|e| e["text"].clone())
                        .collect(),
                    send(app, "draft", json!({"mode":"note"}))?["text"].clone(),
                ))
            };
            let before = view(&mut app)?;
            assert_eq!(before.0.as_array().unwrap().len(), 2);
            assert_eq!(before.1, ["保留的讨论"]);
            assert_eq!(before.2, "保留的草稿");
            policy::earlier(&app.db)?;
            storage::fixture(&app.db, version)?;
            assert!(policy::require(&app.db).is_err());
            drop(app);
            for _ in 0..2 {
                let mut app = App::open(dir.0.clone())?;
                policy::require(&app.db)?;
                assert_eq!(view(&mut app)?, before, "格式 {version}");
                let kept: (i64, i64) = app.db.query_row(
                    "select count(*),sum(policy_id='preview' and enabled=1) from policy",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                assert_eq!(kept, (2, 1));
            }
            let mut app = App::open(dir.0.clone())?;
            // 任务分析和项目提问都要经过确认票据、策略核对和入队。
            for (target, rev) in [(&first["id"], 1), (&p, 0)] {
                let entry = ask(&mut app, target, &p, rev)?;
                let key = entry["id"].as_str().unwrap();
                policy::check(&app.db, key, "queued", None)?;
            }
        }
        Ok(())
    }
    #[test]
    fn altered_policy_is_never_restored() -> Result<()> {
        let digest = hash(flow::execution::PRIOR[0]);
        // 标为 true 的从只有 preview 的早期实例开始。
        for (early, sql) in [
            (false, "update policy set enabled=0".to_owned()),
            (
                false,
                format!("update policy set enabled=0,integrity='{digest}'"),
            ),
            (false, "update policy set source='other'".into()),
            (false, "update policy set protected_scope='all'".into()),
            (false, "update policy set integrity='unknown'".into()),
            (false, "update policy set revision=2".into()),
            (false, "delete from policy".into()),
            (true, "update policy set enabled=0".into()),
            (true, "update policy set source='other'".into()),
            (true, "update policy set integrity='unknown'".into()),
        ] {
            let dir = Fixture::new()?;
            let mut app = App::open(dir.0.clone())?;
            let p = app.call(
                &json!({"cmd":"project","project":"global","request":id(),"body":{"name":"停用"}}),
            )?["id"]
                .clone();
            if early {
                policy::earlier(&app.db)?;
            }
            app.db.execute(&sql, [])?;
            let rows = |app: &App| {
                rows(
                    &app.db,
                    "select json_array(policy_id,revision,source,protected_scope,integrity,enabled) from policy",
                    [],
                )
            };
            let before = rows(&app)?;
            drop(app);
            for _ in 0..2 {
                let mut app = App::open(dir.0.clone())?;
                assert_eq!(rows(&app)?, before, "{sql}");
                assert!(policy::require(&app.db).is_err(), "{sql}");
                let refused = ask(&mut app, &p, &p, 0).unwrap_err().to_string();
                assert!(refused.contains("保护策略"), "{sql} {refused}");
            }
        }
        Ok(())
    }
    #[test]
    fn reject_changed_digest_and_future_version() -> Result<()> {
        let dir = Fixture::new()?;
        let app = App::open(dir.0.clone())?;
        app.db
            .execute_batch("update schema_history set digest='invalid'")?;
        drop(app);
        assert!(
            App::open(dir.0.clone())
                .err()
                .unwrap()
                .to_string()
                .contains("摘要")
        );
        Db::open(dir.0.join("business.db"))?.execute_batch("pragma user_version=99")?;
        assert!(
            App::open(dir.0.clone())
                .err()
                .unwrap()
                .to_string()
                .contains("版本")
        );
        Ok(())
    }
}

#[cfg(test)]
mod session_tests;

#[cfg(test)]
mod research_tests;

#[cfg(test)]
mod w8_tests {
    use super::*;
    struct Installation(PathBuf);
    impl Drop for Installation {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> Result<Installation> {
        let root = Installation(test_dir().join(format!("e0-test-{}", id())));
        fs::create_dir(&root.0)?;
        Ok(root)
    }
    #[test]
    fn w8_reports_running_service() -> Result<()> {
        let root = fixture()?;
        let mut app = App::open(root.0.clone())?;
        let mut read = json!({"cmd":"installation","project":"global","body":{}});
        let view = app.call(&read)?;
        assert_eq!(view["build"], app.build);
        assert_eq!(view["schema"], 7);
        assert_eq!(view.as_object().unwrap().len(), 5);
        read["body"] = json!({"action":"trial2"});
        assert!(app.call(&read).is_err());
        Ok(())
    }
}
