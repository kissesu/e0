use rusqlite::{Connection as Db, OptionalExtension, TransactionBehavior, params};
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
mod board;
mod bots;
mod confirmation;
mod discovery;
mod e3;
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
mod vision;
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

struct App {
    vision: Option<vision::Grant>,
    pending: confirmation::Pending,
    owner: String,
    runner: Option<analysis::Runner>,
    workers: Vec<flow::Worker>,
    unsettled: Option<(flow::Job, flow::Output)>,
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
        let lock = fs::File::open(&root)?;
        let lock = match lock.try_lock() {
            Ok(()) => InstanceLock(lock),
            Err(fs::TryLockError::WouldBlock) => return Err("该实例已在使用".into()),
            Err(fs::TryLockError::Error(error)) => return Err(error.into()),
        };
        let (mut db, privacy, drafts, new) = storage::open(&root)?;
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
            tx.execute("insert into actor values('local',?1,'desktop','owner','preview',?2),('audit',?1,'fixture','review','fixture',?2)",params![instance,now()])?;
            tx.execute(
                "insert into bot values('general',?1,'general','通用 Bot',1,'enabled',?2)",
                params![instance, now()],
            )?;
            tx.execute_batch("insert into bot_revision values('general',1,'跟踪目标并提出建议','仅当前项目',null,'local','初始化');
 insert into model values('fixture','executor','fixture','fixture','本地演练',null),('checks','review','checks','checks','独立规则检查',null);")?;
            tx.execute(
                "insert into policy values('preview',1,'built-in','仅演练仓库',?1,1)",
                [hash(flow::RULES)],
            )?;
            tx.execute(
                "insert into policy values('ordinary',1,'built-in','临时文本',?1,1)",
                [hash(flow::execution::RULE)],
            )?;
            tx.commit()?;
        }
        db.execute(
            "update policy set integrity=? where policy_id='ordinary' and revision=1 and source='built-in' and integrity=?",
            [flow::execution::RULE, flow::execution::PRIOR].map(hash),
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
            vision: None,
            pending: Default::default(),
            owner: id(),
            runner: None,
            workers: vec![],
            unsettled: None,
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
        tx.commit()?;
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
            return release::inspect(
                self,
                body,
                env::args().nth(2).as_deref() == Some("--isolated"),
            );
        }
        if cmd == "projects" {
            return Ok(
                json!({"projects":rows(&self.db,"select json_object('id',project_id,'name',display_name) from readable_project order by rev",[])?, "build":self.build,"epoch":self.epoch,"instance":self.instance}),
            );
        }
        if matches!(cmd, "reserveSubmission" | "ackSubmission") {
            return self.submission(p, cmd, body);
        }
        if p == "global" && cmd != "project" {
            return Err("请选择项目".into());
        }
        if cmd == "rewind" {
            let tx = self.db.unchecked_transaction()?;
            return rewind::read(&tx, p, body);
        }
        if matches!(cmd, "accounts" | "cancelAccounts" | "loginCodex") {
            if body.as_object().is_none_or(|o| o.len() != 1)
                || uuid::Uuid::parse_str(field(body, "ticket", 36)?).is_err()
            {
                return Err("查询参数无效".into());
            }
            if cmd == "loginCodex" && (v["loginOwner"] != self.owner || e3::isolated(&self.root)) {
                return Err("必须从本机设置确认登录".into());
            }
            return Ok(V::Null);
        }
        if cmd == "settings" {
            let tx = self.db.unchecked_transaction()?;
            return settings::read(&tx, p, body);
        }
        if cmd == "repository" {
            return workspace::repository::folder(&self.db, &self.root, p);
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
            let tx = self.db.transaction()?;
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
            }
            tx.commit()?;
            return Ok(view);
        }
        if cmd == "ackBoard" {
            return board::ack(&self.db, p, field(body, "cursor", 128)?);
        }
        if cmd == "draft" || cmd == "saveDraft" {
            let mut draft = board::draft(&self.drafts, p, cmd, body)?;
            if cmd == "draft" && draft["text"] != "" {
                self.restore_options(p, body, &mut draft)?;
            }
            return Ok(draft);
        }
        let simulated = session::handles(cmd);
        if simulated {
            if self.root.canonicalize()?.parent() != Some(env::temp_dir().canonicalize()?.as_path())
            {
                return Err("会话演练仅限临时实例".into());
            }
            if let Some(view) = session::read(&self.db, &self.root, p, cmd, body)? {
                return Ok(view);
            }
        }
        let request = field(v, "request", 80)?;
        let digest = hash(body.to_string());
        let direct =
            cmd == "dispatchMessage" && (v.get("preview").is_some() || v.get("ticket").is_some());
        let sensitive = direct || confirmation::required(cmd, body);
        let preview = v.get("preview").is_some();
        if preview && (!sensitive || v["preview"] != self.owner) {
            return Err("无权请求确认".into());
        }
        let selected: Option<String> = match cmd {
            "dispatchMessage" | "reviseQuestion" => self
                .db
                .query_row(
                    "select recipient from session where project_id=? and session_id=?",
                    params![
                        p,
                        body[if cmd == "dispatchMessage" {
                            "session"
                        } else {
                            "id"
                        }]
                        .as_str()
                    ],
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
                let value = if preview {
                    v["cliIdentity"].as_str()
                } else {
                    self.pending.cli_identity(v)
                };
                Some(
                    value
                        .filter(|s| s.starts_with("cli:"))
                        .ok_or(accounts::dispatch::CLI_LOGIN)?
                        .to_owned(),
                )
            }
            Some("codex") => accounts::dispatch::pin(&self.root),
            _ => None,
        };
        let confirmed = if sensitive && !preview {
            self.pending
                .check(&self.db, &self.root, v, false, pin.as_deref())?
        } else {
            None
        };
        let body = confirmed.as_ref().unwrap_or(body);
        if matches!(cmd, "vision" | "visionFrame" | "visionStop") {
            if self.root.canonicalize()?.parent() != Some(env::temp_dir().canonicalize()?.as_path())
            {
                return Err("画面验证仅限隔离实例".into());
            }
            if !preview {
                return self.vision(p, cmd, body, &v["window"]);
            }
        }
        let target = if cmd == "queueMessage" {
            format!("queueMessage:{}", field(body, "session", 64)?)
        } else {
            cmd.to_owned()
        };
        let prior:Option<(String,String)>=self.db.query_row("select args_digest,result_ref from request where scope=?1 and target=?2 and request_id=?3 and actor_id='local'",params![p,target,request],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((original, result)) = prior {
            if original != digest {
                return Err("同一请求内容已改变".into());
            }
            let mut cached: V = serde_json::from_str(&result)?;
            if cmd == "dispatchMessage" && cached["blocked"] != true {
                // 重读交接收据不再次发放发送权。
                cached = json!({"id":cached["id"],"receipt":cached["receipt"],"duplicate":true});
            }
            return Ok(if preview {
                json!({"cached":cached})
            } else {
                cached
            });
        }
        if self.unsettled.is_some()
            && matches!(
                cmd,
                "run"
                    | "prepareTask"
                    | "executeTask"
                    | "retryCleanup"
                    | "approve"
                    | "permit"
                    | "mergeOnly"
                    | "accept"
            )
        {
            return Err("执行回执尚未落库，请恢复磁盘空间后重试".into());
        }
        if preview {
            return self
                .pending
                .check(&self.db, &self.root, v, true, pin.as_deref())?
                .ok_or_else(|| "无法生成确认".into());
        }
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
            params![receipt, self.instance, p, target, request, digest],
        )?;
        if cmd == "dispatchMessage" {
            analysis::direct::check_retry(&tx, p, field(body, "id", 64)?, direct)?;
        }
        let result = if cmd == "setPreference" {
            settings::write(&tx, p, body, &receipt)?
        } else if cmd == "reviewTask" {
            flow::review::start(&tx, &self.root, p, body, &receipt)?
        } else if cmd == "executeTask" {
            flow::execution::start(&tx, &self.root, p, body, &receipt, request)?
        } else if simulated {
            session::write(&tx, &self.root, p, cmd, body, &receipt, request)?
        } else {
            board::command(
                &tx,
                p,
                cmd,
                body,
                &receipt,
                if matches!(cmd, "run" | "prepareTask") {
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
        let launched = if direct && result["blocked"] != true {
            if self.runner.is_some() {
                return Err("文字通道忙，请稍后重新确认".into());
            }
            analysis::direct::launch(&tx, &self.root, p, body, &result)?
        } else {
            None
        };
        tx.execute(
            "update request set result_ref=?1 where receipt_id=?2",
            params![result.to_string(), receipt],
        )?;
        for (job, _) in &self.workers {
            if cmd == "pause" && body["enabled"] == true {
                job.pause(p, None);
            }
            if cmd == "cancel" {
                job.pause(p, body["attempt"].as_str());
            }
        }
        tx.commit()?;
        if launched.is_some() {
            self.runner = launched;
        }
        Ok(result)
    }
}
fn root_dir() -> Result<PathBuf> {
    let mut args = env::args().skip(1);
    let path = PathBuf::from(args.next().ok_or("缺少预览目录")?);
    let mode = args.next();
    if args.next().is_some() {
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
        None | Some("--isolated" | "--e3") => {
            parent == temp
                && if mode.as_deref() == Some("--e3") {
                    e3::isolated(&path)
                } else {
                    name.starts_with("e0-test-")
                }
                && !temp.ancestors().any(|dir| {
                    matches!(
                        dir.file_name().and_then(|n| n.to_str()),
                        Some("e0-Preview" | "e0-Window")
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
    Ok(root)
}
fn frame(s: &mut UnixStream) -> Result<V> {
    let mut line = String::new();
    BufReader::new(s).take(131073).read_line(&mut line)?;
    if !line.ends_with('\n') || line.len() > 131072 {
        return Err("请求帧无效".into());
    }
    Ok(serde_json::from_str(&line)?)
}
// 只调整已到达请求的顺序，不打断在途事务，也不等待凑批。
fn urgent(v: &V) -> bool {
    v["cmd"] == "visionStop"
        || v["cmd"] == "pilot" && v["body"]["enabled"] == false
        || v["cmd"] == "cancel"
        || v["cmd"] == "interrupt"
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
    if env::args().nth(1).is_some_and(|v| v.starts_with("--e3-")) {
        return e3::command(&env::args().skip(1).collect::<Vec<_>>());
    }
    let root = root_dir()?;
    let mut app = App::open(root)?;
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
                    // 不接受客户端自行声明的账号。确认票在数据库写者内绑定身份，
                    // 派发时在实际发送进程中重新读取并核对同一账号。
                    if let Some(obj) = v.as_object_mut() {
                        obj.remove("cliIdentity");
                    }
                    if v["preview"] == owner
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
            || changes != app.db.total_changes();
        if let Some((s, v)) = next_request(
            &rx,
            &mut pending,
            Duration::from_millis(if busy { 40 } else { 400 }),
        ) {
            let result = app.call(&v);
            if result.is_ok() && v["cmd"] == "accounts" {
                accounts.start(s, &v);
            } else if result.is_ok() && v["cmd"] == "loginCodex" {
                accounts::Login::start(&mut login, &app.root, s, &v, responses.clone());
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
                                | "memorySearch" | "lesson" | "maintenance" | "vision"
                                | "visionFrame" | "visionStop",
                            ) => {}
                            Some(cmd) if session::handles(cmd) => {}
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
                schedule = match app.tick() {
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
    if let Some(job) = login {
        job.shutdown()
    }
    accounts.shutdown();
    fs::remove_file(socket)?;
    Ok(())
}

// 数据库拒绝经过符号链接的路径。系统临时目录可能是链接，测试一律换成物理路径。
#[cfg(test)]
fn test_dir() -> PathBuf {
    env::temp_dir().canonicalize().expect("临时目录不可用")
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
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn i2_stop_precedes_backlog() {
        let (tx, rx) = mpsc::channel();
        for (n, cmd) in ["read", "note", "pilot", "draft"].into_iter().enumerate() {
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
            &json!({"cmd":"project","project":"global","request":id(),"body":{"name":"恢复演练"}}),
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
        for key in ["cursor", "feed", "tasks", "pilot"] {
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
                5
            );
            for project in &projects {
                let state = app.call(&json!({"cmd":"read","project":project,"body":{}}))?;
                assert_eq!(state["pilot"], false);
                assert_eq!(state["tasks"], json!([]));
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
    fn w8_restart_rejection_and_rollback() -> Result<()> {
        let root = fixture()?;
        let mut app = App::open(root.0.clone())?;
        let view =
            |app: &App, body: V| release::inspect(app, &body, true).map(|v| v["lab"].clone());
        let cmd = |action: &str| json!({"action":action});
        let read = json!({"cmd":"installation","project":"global","body":{}});
        assert_eq!(app.call(&read)?["build"], app.build);
        assert!(release::inspect(&app, &cmd("trial2"), false).is_err());
        assert!(view(&app, cmd("accept2")).is_err());
        assert!(view(&app, json!({"action":"trial2","spacing":42})).is_err());
        assert_eq!(
            view(&app, cmd("trial2"))?["channels"]["trial"]["version"],
            2
        );
        let stable = view(&app, cmd("accept2"))?;
        assert!(view(&app, cmd("accept2")).is_err());
        let major = view(&app, cmd("trial3"))?;
        assert_ne!(
            major["channels"]["trial"]["actions"],
            stable["channels"]["stable"]["actions"]
        );
        assert!(view(&app, cmd("accept2")).is_err());
        drop(app);
        let app = App::open(root.0.clone())?;
        assert_eq!(view(&app, json!({}))?, major);
        assert_eq!(view(&app, cmd("reject3"))?["digest"], stable["digest"]);
        view(&app, cmd("trial4"))?;
        let result = view(&app, cmd("fail4"))?;
        assert_eq!(result["channels"], stable["channels"]);
        assert!(result["next"].is_null());
        assert!(view(&app, cmd("trial2")).is_err());
        drop(app);
        let mut app = App::open(root.0.clone())?;
        assert!(App::open(root.0.clone()).is_err());
        assert_eq!(view(&app, json!({}))?, result);
        assert_eq!(result["history"].as_array().unwrap().len(), 6);
        assert_eq!(
            app.call(&json!({"cmd":"projects","project":"global"}))?["projects"],
            json!([])
        );
        Ok(())
    }
    #[test]
    fn w8_damaged_layout_and_link_stop() -> Result<()> {
        let root = fixture()?;
        let app = App::open(root.0.clone())?;
        let file = root.0.join("layout-install.json");
        release::inspect(&app, &json!({"action":"trial2"}), true)?;
        let mut state: V = serde_json::from_slice(&fs::read(&file)?)?;
        state["channels"]["trial"]["spacing"] = json!(999);
        fs::write(&file, state.to_string())?;
        let accept = || release::inspect(&app, &json!({"action":"accept2"}), true);
        assert!(accept().is_err());
        assert_eq!(fs::read_to_string(&file)?, state.to_string());
        fs::remove_file(&file)?;
        std::os::unix::fs::symlink(root.0.join("business.db"), &file)?;
        assert!(accept().is_err());
        Ok(())
    }
}
