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
mod analysis;
mod board;
mod confirmation;
mod flow;
mod memory;
mod policy;
mod submission;
mod workspace;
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
fn dbfile(path: &Path, init: &str, new: bool, version: i64) -> Result<Db> {
    if !new && !path.is_file() || path.is_symlink() {
        return Err("数据文件缺失或为链接，已隔离".into());
    }
    let db = Db::open(path)?;
    db.busy_timeout(Duration::from_millis(200))?;
    db.execute_batch("pragma foreign_keys=on;pragma recursive_triggers=on;pragma synchronous=full;pragma trusted_schema=off;")?;
    if new {
        db.execute_batch(init)?;
    }
    let v: i64 = db.query_row("pragma user_version", [], |r| r.get(0))?;
    if v != version {
        return Err("数据库版本不匹配，请核对预览版".into());
    }
    Ok(db)
}
struct App {
    pending: confirmation::Pending,
    owner: String,
    runner: Option<analysis::Runner>,
    worker: Option<flow::Worker>,
    db: Db,
    privacy: Db,
    drafts: Db,
    root: PathBuf,
    instance: String,
    epoch: i64,
    build: String,
}
impl App {
    fn open(root: PathBuf) -> Result<Self> {
        let new = fs::read_dir(&root)?.next().is_none();
        let mut db = dbfile(
            &root.join("business.db"),
            concat!(
                include_str!("../schema/main.sql"),
                include_str!("../schema/runtime.sql")
            ),
            new,
            2,
        )?;
        db.execute_batch(include_str!("../schema/dependencies.sql"))?;
        db.execute_batch(include_str!("../schema/pending.sql"))?;
        let privacy = dbfile(
            &root.join("privacy.db"),
            include_str!("../schema/privacy.sql"),
            new,
            1,
        )?;
        let drafts = dbfile(
            &root.join("drafts.db"),
            include_str!("../schema/drafts.sql"),
            new,
            1,
        )?;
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
            tx.commit()?;
        }
        let instance: String = db.query_row("select instance_id from root", [], |r| r.get(0))?;
        memory::recover(&mut db, &privacy, &instance)?;
        let tx = db.transaction()?;
        let epoch = tx.query_row("select coalesce(max(epoch),0)+1 from instance", [], |r| {
            r.get(0)
        })?;
        tx.execute(
            "insert or ignore into build values(?1,'preview','local',?1,'preview','2')",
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
            pending: Default::default(),
            owner: id(),
            runner: None,
            worker: None,
            db,
            privacy,
            drafts,
            root,
            instance,
            epoch,
            build,
        };
        let tx = app.db.transaction()?;
        analysis::recover(&tx)?;
        tx.commit()?;
        app.recover_jobs()?;
        Ok(app)
    }
    fn call(&mut self, v: &V) -> Result<V> {
        let cmd = field(v, "cmd", 32)?;
        let p = field(v, "project", 80)?;
        if p != "global"
            && !self.db.query_row(
                "select exists(select 1 from project where project_id=?)",
                [p],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err("未找到项目".into());
        }
        let body = &v["body"];
        if cmd == "projects" {
            return Ok(
                json!({"projects":rows(&self.db,"select json_object('id',project_id,'name',display_name) from project order by rowid",[])?, "build":self.build,"epoch":self.epoch,"instance":self.instance}),
            );
        }
        if matches!(cmd, "reserveSubmission" | "ackSubmission") {
            return self.submission(p, cmd, body);
        }
        if p == "global" && cmd != "project" {
            return Err("请选择项目".into());
        }
        if cmd == "evidence" {
            return flow::evidence(&self.db, p, field(body, "id", 64)?);
        }
        if cmd == "history" {
            return analysis::history(&self.db, p, field(body, "id", 64)?);
        }
        if cmd == "read" {
            return board::snapshot(&self.db, p, body);
        }
        if cmd == "draft" || cmd == "saveDraft" {
            let mut draft = board::draft(&self.drafts, p, cmd, body)?;
            if cmd == "draft" && draft["text"] != "" {
                self.restore_options(p, body, &mut draft)?;
            }
            return Ok(draft);
        }
        let request = field(v, "request", 80)?;
        let digest = hash(body.to_string());
        let sensitive = confirmation::required(cmd, body);
        let preview = v.get("preview").is_some();
        if preview && (!sensitive || v["preview"] != self.owner) {
            return Err("无权请求确认".into());
        }
        if sensitive && !preview {
            self.pending.check(&self.db, v, false)?;
        }
        let prior:Option<(String,String)>=self.db.query_row("select args_digest,result_ref from request where scope=?1 and target=?2 and request_id=?3 and actor_id='local'",params![p,cmd,request],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((original, result)) = prior {
            if original != digest {
                return Err("同一请求内容已改变".into());
            }
            let cached: V = serde_json::from_str(&result)?;
            return Ok(if preview {
                json!({"cached":cached})
            } else {
                cached
            });
        }
        if preview {
            return self
                .pending
                .check(&self.db, v, true)?
                .ok_or_else(|| "无法生成确认".into());
        }
        if cmd == "forget" {
            memory::forget(
                &mut self.db,
                &self.privacy,
                &self.instance,
                p,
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
        let result = board::command(
            &tx,
            p,
            cmd,
            body,
            &receipt,
            if cmd == "run" {
                workspace::free(&self.root)?
            } else {
                0
            },
        )?;
        tx.execute(
            "update request set result_ref=?1 where receipt_id=?2",
            params![result.to_string(), receipt],
        )?;
        if let Some((job, _)) = &self.worker {
            if cmd == "pause" && body["enabled"] == true {
                job.pause(p, None);
            }
            if cmd == "cancel" {
                job.pause(p, body["attempt"].as_str());
            }
        }
        tx.commit()?;
        Ok(result)
    }
}
fn root_dir() -> Result<PathBuf> {
    let path = PathBuf::from(env::args().nth(1).ok_or("缺少预览目录")?);
    let home = PathBuf::from(env::var("HOME")?).join("Library/Application Support");
    let temp = env::temp_dir().canonicalize()?;
    let parent = path.parent().ok_or("目录无效")?.canonicalize()?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("目录无效")?;
    if !(parent == temp && name.starts_with("rota-v2-test-")
        || name == "Rota-v2-Preview" && parent == home.canonicalize()?)
    {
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
fn main() -> Result<()> {
    unsafe {
        libc::umask(0o077);
    }
    let root = root_dir()?;
    let lock = fs::File::open(&root)?;
    if unsafe {
        libc::flock(
            std::os::fd::AsRawFd::as_raw_fd(&lock),
            libc::LOCK_EX | libc::LOCK_NB,
        )
    } != 0
    {
        return Err("该实例已在使用".into());
    }
    let mut app = App::open(root)?;
    let socket = PathBuf::from(format!("/tmp/rota-v2-{}.sock", id()));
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
        json!({"path":socket,"owner":app.owner,"token":token,"epoch":app.epoch,"version":1})
    );
    for _ in 0..4 {
        let tx = tx.clone();
        let listener = listener.try_clone()?;
        let token = token.clone();
        let epoch = app.epoch;
        thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let mut s = s;
                let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
                let _ = s.set_write_timeout(Some(Duration::from_millis(200)));
                if let Ok(v) = frame(&mut s)
                    && v["token"] == token
                    && v["version"] == 1
                    && v["epoch"] == epoch
                {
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
    let mut last = std::time::Instant::now();
    let mut maintenance = last;
    let mut schedule = true;
    let mut analyze = true;
    let mut changes = app.db.total_changes();
    let (updates, stream) = mpsc::sync_channel::<String>(16);
    thread::spawn(move || {
        for batch in stream {
            if writeln!(std::io::stdout(), "{batch}").is_err() {
                break;
            }
        }
    });
    loop {
        if done.try_recv().is_ok() {
            break;
        }
        let busy = schedule
            || analyze
            || app.worker.is_some()
            || app.runner.is_some()
            || changes != app.db.total_changes();
        if let Ok((mut s, v)) = rx.recv_timeout(Duration::from_millis(if busy { 40 } else { 400 }))
        {
            let res = match app.call(&v) {
                Ok(r) => {
                    match v["cmd"].as_str() {
                        Some("ask" | "interrupt" | "reviseQuestion") => analyze = true,
                        Some("pause") => {
                            schedule = true;
                            analyze = true;
                        }
                        Some(
                            "read" | "history" | "evidence" | "projects" | "draft" | "saveDraft"
                            | "reserveSubmission" | "ackSubmission" | "note" | "profile"
                            | "remember" | "forget",
                        ) => {}
                        _ => schedule = true,
                    }
                    json!({"ok":true,"data":r})
                }
                Err(e) => json!({"ok":false,"error":e.to_string()}),
            };
            let _ = writeln!(s, "{res}");
        }
        if app.db.total_changes() != changes {
            let current = app.db.total_changes();
            let mut batch = std::collections::BTreeMap::<String, i64>::new();
            let mut until = sent;
            {
                let mut st = app.db.prepare_cached(
                    "select rowid,project,seq from activity where rowid>? order by rowid",
                )?;
                let mut rs = st.query([sent])?;
                while let Some(r) = rs.next()? {
                    until = r.get(0)?;
                    batch.insert(r.get(1)?, r.get(2)?);
                }
            }
            if batch.is_empty()
                || updates
                    .try_send(json!({"committed":batch}).to_string())
                    .is_ok()
            {
                sent = until;
                changes = current;
            }
        }
        if last.elapsed() > Duration::from_millis(180) {
            last = std::time::Instant::now();
            if analyze || app.runner.is_some() {
                let before = app.db.total_changes();
                if let Err(e) = app.pump() {
                    eprintln!("分析处理失败：{e}")
                }
                analyze = app.db.total_changes() != before;
            }
            // 只有改变调度条件的写命令、在途执行和低频租约检查会唤醒看板。
            let due = maintenance.elapsed() > Duration::from_secs(30);
            if due {
                maintenance = last;
                analyze = true;
            }
            if schedule || app.worker.is_some() || due {
                let before = app.db.total_changes();
                if let Err(e) = app.tick() {
                    eprintln!("推进中断：{e}")
                }
                schedule = app.db.total_changes() != before;
            }
        }
    }
    fs::remove_file(socket)?;
    Ok(())
}
