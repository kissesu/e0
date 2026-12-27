//! 切换只在临时的原型库和独立 e0d 数据目录中验证。
use anyhow::Result;
use e0d::{
    control,
    db::{Store, field, one, query, sha},
    ensemble, follow, migration,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use tempfile::TempDir;

struct Fixture {
    _dir: TempDir,
    source: PathBuf,
    plan: PathBuf,
    store: Store,
}
impl Fixture {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("旧的本机资料");
        fs::create_dir_all(source.join("config"))?;
        let plan = dir.path().join("方案.md");
        fs::write(&plan, "本次观察内容")?;
        let store = Store::create(&dir.path().join("独立目标"))?;
        store.write(|db| ensemble::init(db, &store.root))?;
        for member in ["", "co-1", "re-1", "en-1", "ve-1", "ch-1", "ch-2", "ch-3"] {
            let file = if member.is_empty() {
                source.join("config/GROUP.md")
            } else {
                source.join(format!("config/members/{member}/AGENT.md"))
            };
            fs::create_dir_all(file.parent().unwrap())?;
            let identity = if member.is_empty() {
                "核心群是 e0 核心团队中直接与人类协作的 Agent 群。"
            } else {
                "分工来自人类配置。"
            };
            let doc = format!(
                "# 本机 {member}\n\n## 角色\n\n{identity}\n\n## 能力\n\n为 {member} 自定义的要求。\n\n## 职责\n\n忠实于原始任务。\n\n## 规范\n\n保留 {member} 的修改。\n"
            );
            fs::write(file, doc)?;
        }
        let db = Connection::open(source.join("personal.sqlite"))?;
        db.execute_batch("
          CREATE TABLE inbox(id INTEGER PRIMARY KEY,key TEXT,at INTEGER,kind TEXT,text TEXT,state TEXT,result TEXT);
          CREATE TABLE inference(id INTEGER PRIMARY KEY,model TEXT,effort TEXT);
          CREATE TABLE media(id INTEGER PRIMARY KEY,event INTEGER,name TEXT,type TEXT,data BLOB);
          CREATE TABLE messages(id INTEGER PRIMARY KEY,at INTEGER,role TEXT,text TEXT,event INTEGER);
          CREATE TABLE notes(id INTEGER PRIMARY KEY,text TEXT);
          CREATE TABLE runs(event INTEGER PRIMARY KEY,started INTEGER,updated INTEGER,model TEXT,effort TEXT,activity TEXT,external INTEGER);
          CREATE TABLE settings(paused INTEGER,generation INTEGER);
          CREATE TABLE timers(id INTEGER PRIMARY KEY,text TEXT,due INTEGER,period INTEGER,clock TEXT);
          CREATE TABLE watch(id INTEGER PRIMARY KEY,text TEXT,status TEXT,baseline TEXT,failed INTEGER);
          INSERT INTO settings VALUES(1,73);
          INSERT INTO inference VALUES(1,'原型选择的模型','low');
          INSERT INTO inbox VALUES
            (1,'user:一',1767000000,'say','带附件的消息','完成','已回复'),
            (2,'user:二',1767000001,'say','保存本机偏好','完成','已记录'),
            (3,'user:三',1767000002,'say','到点提醒','完成','已安排'),
            (4,'user:四',1767000003,'say','关注方案','完成','已授权'),
            (5,'user:五',1767000004,'say','曾发出','运行中','正在执行'),
            (6,'user:六',1767000005,'say','未发出','运行中','准备中'),
            (7,'user:七',1767000006,'say','等候中','等待','已入箱'),
            (8,'user:八',1767000007,'say','已中断','中断','结果待复查'),
            (9,'user:九',1767000008,'configure','','完成','设置已更新');
          INSERT INTO messages VALUES
            (1,1767000000,'你','带附件的消息',1),
            (3,1767000001,'你','保存本机偏好',2),
            (4,1767000001,'宿主','已记下偏好',2),
            (6,1767000001,'研究者','保留原始回答',1),
            (7,1767000001,'验证者','完成独立核对',1),
            (9,1767000002,'你','到点提醒',3),
            (10,1767000002,'协调者','已安排',3),
            (11,1767000003,'你','关注方案',4),
            (12,1767000003,'宿主','是否持续关注',4),
            (14,1767000004,'你','曾发出',5),
            (15,1767000005,'你','未发出',6),
            (17,1767000006,'你','等候中',7),
            (19,1767000007,'你','已中断',8);
          INSERT INTO media VALUES (2,1,'原图.png','image/png',x'89504e470d0a1a0a'),(9,1,'原音.wav','audio/wav',x'00000102');
          INSERT INTO notes VALUES(2,'先核对原话');
          INSERT INTO timers VALUES(3,'核对材料',1767000900,86400,'09:05');
          INSERT INTO watch VALUES(4,'原始关注问题','active','原始关注基线',0);
          INSERT INTO runs VALUES
            (1,1767000000,1767000001,'原来版本','low','',1),
            (5,1767000004,1767000005,'原来版本','medium','工具已运行',1),
            (6,1767000005,1767000005,'原来版本','low','',0),
            (8,1767000007,1767000008,'原来版本','low','',1);
        ")?;
        drop(db);
        Ok(Self {
            _dir: dir,
            source,
            plan,
            store,
        })
    }
    fn original(&self) -> Result<Connection> {
        Ok(Connection::open(self.source.join("personal.sqlite"))?)
    }
    fn run(&self) -> Result<Value> {
        migration::import(&self.store, &self.source, &self.plan)
    }
    fn digest(&self) -> Result<String> {
        Ok(sha(fs::read(self.source.join("personal.sqlite"))?))
    }
    fn clean(&self) -> Result<()> {
        assert!(!fs::read_dir(&self.store.root)?.any(|r| {
            r.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".personal-import-")
        }));
        Ok(())
    }
}

#[test]
fn verifies_the_full_import_without_replaying_any_unknown_operation() -> Result<()> {
    let f = Fixture::new()?;
    let before = f.digest()?;
    let summary = f.run()?;
    assert_eq!(
        summary["counts"],
        json!({"inbox":9,"messages":13,"media":2,"notes":1,"watch":1,"timers":1,"settings":1,"inference":1,"runs":4})
    );
    assert_eq!(summary["config_files"], 8);
    assert_eq!(summary["queued"], 2);
    assert_eq!(summary["unknown"], 2);
    assert_eq!(summary["paused"], true);
    assert_eq!(summary["media_bytes"], 12);
    assert!(!summary.to_string().contains("原始关注问题"));
    f.store.read(|db|{
        let transcript=query(db,"SELECT seq,id,text,role,member_id,at,reply_to FROM messages ORDER BY seq",[])?;
        assert_eq!(transcript.iter().map(|v|v["seq"].as_i64().unwrap()).collect::<Vec<_>>(),[1,3,4,6,7,9,10,11,12,14,15,17,19]);
        assert_eq!(transcript[3]["text"],"保留原始回答");
        assert_eq!(transcript[3]["member_id"],"re-1");
        assert_eq!(transcript[3]["reply_to"],transcript[0]["id"]);
        assert_eq!(transcript[4]["member_id"],"ve-1");
        assert_eq!(transcript[4]["role"],"core");
        assert_eq!(transcript[4]["at"],1767000001000_i64);
        let media=query(db,"SELECT message_id,name,hash,position FROM media ORDER BY position",[])?;
        assert_eq!(media[0]["message_id"],transcript[0]["id"]);
        assert_eq!(media[1]["name"],"原音.wav");
        assert_eq!(media[1]["hash"],sha([0,0,1,2]));
        assert_eq!(media[1]["position"],1);
        let settings=one(db,"SELECT provider,model,effort,follows_paused,generation FROM settings",[])?;
        assert_eq!(settings,json!({"provider":"codex","model":"原型选择的模型","effort":"low","follows_paused":1,"generation":73}));
        let watch=one(db,"SELECT baseline,state,provider,text FROM follows WHERE kind='watch'",[])?;
        assert_eq!(watch,json!({"baseline":"原始关注基线","state":"active","provider":"codex","text":"原始关注问题"}));
        let timer=one(db,"SELECT due_at,period,clock FROM follows WHERE kind='reminder'",[])?;
        assert_eq!(timer,json!({"due_at":1767000900000_i64,"period":86400000,"clock":"09:05"}));
        let notes=one(db,"SELECT text,source FROM follows WHERE kind='preference'",[])?;
        assert_eq!(notes["text"],"先核对原话");
        assert_eq!(notes["source"],transcript[1]["id"]);
        let ready=query(db,"SELECT prompt FROM jobs WHERE state='queued' ORDER BY created_at",[])?;
        assert_eq!(ready,json!([{"prompt":"未发出"},{"prompt":"等候中"}]).as_array().unwrap().clone());
        assert!(query(db,"SELECT id FROM tasks WHERE state IN ('unknown','done') AND cleaned=0",[])?.is_empty());
        assert!(query(db,"SELECT * FROM sessions",[])?.is_empty());
        assert!(query(db,"SELECT * FROM outbox",[])?.is_empty());
        Ok(())
    })?;
    let group = f
        .store
        .write(|db| ensemble::read_config(db, &f.store.root, ""))?;
    let member = f
        .store
        .write(|db| ensemble::read_config(db, &f.store.root, "en-1"))?;
    assert!(
        field(&group, "text")
            .contains("核心群就是 e0 的核心团队，也是唯一直接与人类协作的 Agent 群")
    );
    assert!(field(&member, "text").contains("保留 en-1 的修改。"));
    assert!(field(&member, "text").contains("为 en-1 自定义的要求。"));
    assert!(f.run().is_err());
    assert_eq!(before, f.digest()?);
    f.clean()
}

#[test]
fn pending_permission_keeps_its_original_message_and_reads_nothing() -> Result<()> {
    let f = Fixture::new()?;
    f.original()?
        .execute("UPDATE watch SET status='pending',baseline=NULL", [])?;
    fs::remove_file(&f.plan)?;
    f.run()?;
    let request=f.store.read(|db|{
        assert!(query(db,"SELECT * FROM follows WHERE kind='watch'",[])?.is_empty());
        assert_eq!(one(db,"SELECT COUNT(*) AS n FROM messages",[])?["n"],13);
        one(db,"SELECT d.id,d.state,m.text,m.kind FROM decisions d JOIN messages m ON d.message_id=m.id",[])
    })?;
    assert_eq!(request["state"], "pending");
    assert_eq!(request["text"], "是否持续关注");
    assert_eq!(request["kind"], "decision");
    fs::write(&f.plan, "已授权材料")?;
    f.store.write(|db| {
        control::apply(
            db,
            &f.store.root,
            &json!({"id":request["id"],"rev":1,"action":"approve"}),
        )
    })?;
    f.store.read(|db| {
        let w = one(
            db,
            "SELECT baseline,provider,state FROM follows WHERE kind='watch'",
            [],
        )?;
        assert_eq!(w["provider"], "codex");
        assert_eq!(w["baseline"], "");
        assert_eq!(w["state"], "active");
        Ok(())
    })?;
    f.clean()
}

#[test]
fn failed_import_cannot_overwrite_the_original_or_leave_an_incomplete_target() -> Result<()> {
    let f = Fixture::new()?;
    let original = f.digest()?;
    let last = f.source.join("config/members/ch-3/AGENT.md");
    let old = fs::read(&last)?;
    fs::write(&last, "没有四段的配置")?;
    let marker = f.store.root.join("groups/core/GROUP.md");
    let before = fs::read(&marker)?;
    assert!(f.run().is_err());
    assert_eq!(before, fs::read(&marker)?);
    f.store.read(|db| {
        for table in [
            "messages",
            "jobs",
            "attempts",
            "follows",
            "requests",
            "legacy_map",
            "media",
        ] {
            assert!(query(db, &format!("SELECT 1 FROM {table}"), [])?.is_empty());
        }
        assert_eq!(
            one(db, "SELECT imported FROM settings", [])?["imported"],
            ""
        );
        Ok(())
    })?;
    fs::write(&last, old)?;
    assert_eq!(original, f.digest()?);
    f.clean()?;
    f.run()?;
    f.clean()
}

#[test]
fn rejects_unmapped_data_and_preserves_prior_target_edits() -> Result<()> {
    let f = Fixture::new()?;
    let user_file = f.store.root.join("groups/core/members/re-1/AGENT.md");
    let note = format!("{}\n目标已有的本地修改", fs::read_to_string(&user_file)?);
    fs::write(&user_file, &note)?;
    assert!(f.run().is_err());
    assert_eq!(note, fs::read_to_string(user_file)?);
    assert!(
        f.store
            .read(|db| query(db, "SELECT * FROM tasks", []))?
            .is_empty()
    );
    let g = Fixture::new()?;
    g.original()?.execute(
        "INSERT INTO messages VALUES(21,1767000099,'找不到的角色','无权猜测',9)",
        [],
    )?;
    assert!(g.run().is_err());
    g.clean()?;
    f.clean()
}

#[test]
fn watch_recovery_preserves_prior_authorization_and_unknown_effects() -> Result<()> {
    for (external, expected) in [(0, "active"), (1, "failed")] {
        let f = Fixture::new()?;
        let src = f.original()?;
        src.execute("UPDATE settings SET paused=0", [])?;
        src.execute(
            "INSERT INTO inbox VALUES(10,'watch:test',1767000123,'复核方案','4','运行中','复核中')",
            [],
        )?;
        src.execute(
            "INSERT INTO runs VALUES(10,1767000123,1767000124,'原模型','low','',?)",
            params![external],
        )?;
        drop(src);
        f.run()?;
        let watch = f.store.read(|db| {
            one(
                db,
                "SELECT state,pending,baseline,observed FROM follows WHERE kind='watch'",
                [],
            )
        })?;
        assert_eq!(watch["state"], expected);
        assert_eq!(watch["baseline"], "原始关注基线");
        assert_eq!(watch["pending"] != "", external == 0);
        assert_eq!(watch["observed"] == "本次观察内容", external == 0);
        follow::scan(&f.store)?;
        let jobs = f.store.read(|db| {
            query(
                db,
                "SELECT id FROM jobs WHERE state='queued' AND kind='watch'",
                [],
            )
        })?;
        assert_eq!(jobs.len(), usize::from(external == 0));
        f.clean()?;
    }
    Ok(())
}

#[test]
#[cfg(debug_assertions)]
fn imported_cli_restarts_only_unsent_jobs_and_reuses_original_request_numbers() -> Result<()> {
    use std::{
        io::Write,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };
    let f = Fixture::new()?;
    f.original()?
        .execute_batch("UPDATE inference SET model='test';UPDATE runs SET model='test';")?;
    let before = f.digest()?;
    // 并行构建可能替换 target/debug/e0d。整次启停与 RPC 必须握手同一份构建。
    let binary = f._dir.path().join("e0d");
    if fs::hard_link(env!("CARGO_BIN_EXE_e0d"), &binary).is_err() {
        fs::copy(env!("CARGO_BIN_EXE_e0d"), &binary)?;
    }
    let executable = &binary;
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let trace = f._dir.path().join("离线调用.jsonl");
    let empty = f._dir.path().join("空白客户端");
    fs::create_dir(&empty)?;
    let command = |cmd: &str| {
        let mut child = Command::new(executable);
        child
            .arg(cmd)
            .arg("--data")
            .arg(&f.store.root)
            .arg("--plan")
            .arg(&f.plan)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", f._dir.path())
            .env("TMPDIR", f._dir.path())
            .env("CODEX_HOME", &empty)
            .env("E0_CODEX_BIN", base.join("codex.cjs"))
            .env("E0_FIXTURE_MODULE", base.join("team.cjs"))
            .env("E0_FIXTURE_LOG", &trace);
        child
    };
    let imported = command("import").arg("--source").arg(&f.source).output()?;
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let report: Value = serde_json::from_slice(&imported.stdout)?;
    assert_eq!(report["queued"], 2);
    assert_eq!(report["unknown"], 2);
    assert!(report["verified"] == true && !trace.exists());
    let rpc = |method: &str, input: Value| -> Result<Value> {
        let mut child = Command::new(executable)
            .args(["rpc", method, "--data"])
            .arg(&f.store.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())?;
        let answer = child.wait_with_output()?;
        anyhow::ensure!(
            answer.status.success(),
            "本机通信未完成，{}",
            String::from_utf8_lossy(&answer.stderr)
        );
        Ok(serde_json::from_slice(&answer.stdout)?)
    };
    for _ in 0..2 {
        let mut server = command("serve").stdin(Stdio::null()).spawn()?;
        let probe = (|| -> Result<Value> {
            let start = Instant::now();
            loop {
                let poll = rpc("status", json!({}));
                if let Ok(status) = &poll
                    && status["running"] == 0
                    && status["queued"] == 0
                {
                    break;
                }
                anyhow::ensure!(
                    server.try_wait()?.is_none() && start.elapsed() < Duration::from_secs(20),
                    "导入后调度未完成，{poll:?}"
                );
                thread::sleep(Duration::from_millis(120));
            }
            let duplicate = rpc(
                "message.send",
                json!({"request_id":"七","text":"等候中","media":[],"project_id":""}),
            )?;
            anyhow::ensure!(
                duplicate["message_id"] == "M-P-17",
                "重复请求号未返回原消息"
            );
            anyhow::ensure!(
                rpc(
                    "message.send",
                    json!({"request_id":"七","text":"修改重复内容","media":[],"project_id":""})
                )
                .is_err(),
                "同号不同内容被误受理"
            );
            rpc("view.read", json!({"project_id":""}))
        })();
        if rpc("shutdown", json!({})).is_err() {
            let _ = server.kill();
        }
        let exit = server.wait()?;
        let check = probe?;
        assert!(exit.success());
        assert_eq!(check["messages"].as_array().unwrap().len(), 15);
        assert_eq!(check["follows_paused"], true);
        assert_eq!(check["members"].as_array().unwrap().len(), 7);
    }
    let log = fs::read_to_string(&trace)?;
    let turns = log
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|r| r["method"] == "turn/start")
        .collect::<Vec<_>>();
    assert_eq!(turns.len(), 2);
    assert_eq!(f.digest()?, before);
    f.clean()
}

#[test]
fn source_lock_and_wal_protect_a_consistent_read_only_snapshot() -> Result<()> {
    let f = Fixture::new()?;
    let lock = fs::File::create(f.source.join("host.lock"))?;
    lock.try_lock()?;
    let before = f.digest()?;
    assert!(f.run().unwrap_err().to_string().contains("仍在运行"));
    assert_eq!(before, f.digest()?);
    f.clean()?;
    drop(lock);
    let src = f.original()?;
    src.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        UPDATE notes SET text='已经提交的偏好';
        BEGIN IMMEDIATE; UPDATE notes SET text='尚未提交的修改'",
    )?;
    let group = f.source.join("config/GROUP.md");
    let quote = "历史原文「核心群是 e0 核心团队中直接与人类协作的 Agent 群」";
    fs::write(&group, format!("{}\n{quote}", fs::read_to_string(&group)?))?;
    f.run()?;
    let source_text: String = src.query_row("SELECT text FROM notes", [], |r| r.get(0))?;
    assert_eq!(source_text, "尚未提交的修改");
    src.execute_batch("ROLLBACK")?;
    let note = f
        .store
        .read(|db| one(db, "SELECT text FROM follows WHERE kind='preference'", []))?;
    assert_eq!(note["text"], "已经提交的偏好");
    let body = fs::read_to_string(f.store.root.join("groups/core/GROUP.md"))?;
    assert!(body.contains("核心群就是 e0 的核心团队，也是唯一直接与人类协作的 Agent 群"));
    assert!(body.contains(quote));
    f.clean()
}
