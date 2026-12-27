//! 临时实例与真实存储，原生回执用离线夹具，不启动模型。
use anyhow::Result;
use e0d::{
    api,
    db::*,
    ensemble, ingress,
    ipc::{Owner, Server},
    observer, queue,
    runtime::Runtime,
    supervise, versions, view,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

struct Instance {
    server: Server,
    store: Store,
    manifest: Value,
    info: Value,
    _dir: tempfile::TempDir,
}
impl Instance {
    fn new() -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("e0-version-")
            .tempdir_in("/tmp")?;
        let owner = Owner::acquire(dir.path())?;
        let store = Store::create(&owner.root)?;
        store.write(|db| ensemble::init(db, &store.root))?;
        let server = Server::bind(owner, &store)?;
        let mut info: Value = serde_json::from_slice(&fs::read(store.root.join("instance.json"))?)?;
        info["phase"] = json!("started");
        info["cursor"] = json!(store.read(|db| Ok(db.query_row(
            "SELECT max(seq) FROM events",
            [],
            |r| r.get::<_, i64>(0)
        )?))?);
        info["hash"] = json!(store.read(|db| Ok(db.query_row(
            "SELECT hash FROM events ORDER BY seq DESC LIMIT 1",
            [],
            |r| r.get::<_, String>(0)
        )?))?);
        info["operation"] = json!(id("操作"));
        Ok(Self {
            server,
            store,
            manifest: supervise::manifest()?,
            info,
            _dir: dir,
        })
    }
    fn start(&self) -> Result<()> {
        versions::confirm(&self.store, &self.manifest, &self.info)
    }
    fn read(&self, kind: &str) -> Result<Value> {
        observer::query(&self.store, &json!({"kind":kind}))
    }
    fn tail(&self) -> Result<i64> {
        self.store
            .read(|db| Ok(db.query_row("SELECT max(seq) FROM events", [], |r| r.get(0))?))
    }
    fn send(&self) -> Result<String> {
        let got = self.store.write(|db| {
            ingress::send(
                db,
                &json!({"text":"核对领取","media":[],"project_id":"","request_id":id("R")}),
            )
        })?;
        Ok(required(&got, "task_id")?.to_owned())
    }
}

fn claim(db: &Connection, s: &Store, task: &str) -> Result<Value> {
    let job: String = db.query_row(
        "SELECT id FROM jobs WHERE task_id=? ORDER BY rowid DESC LIMIT 1",
        [task],
        |r| r.get(0),
    )?;
    ensemble::capture(db, &s.root, task)?;
    queue::claim(db, &job, false)
}

#[test]
fn handshake_failed_candidate_and_desktop_are_separate_facts() -> Result<()> {
    let app = Instance::new()?;
    let before = app.tail()?;
    for key in ["dataset", "instance", "build", "cursor", "hash"] {
        let mut bad = app.info.clone();
        bad[key] = if key == "cursor" {
            json!(before + 1)
        } else {
            json!("旧程序")
        };
        assert!(versions::confirm(&app.store, &app.manifest, &bad).is_err())
    }
    for cursor in [Value::Null, json!(-1), json!(0)] {
        let mut bad = app.info.clone();
        bad["cursor"] = cursor;
        assert!(versions::confirm(&app.store, &app.manifest, &bad).is_err());
    }
    let mut candidate = app.manifest.clone();
    candidate["bridge_hash"] = json!("不是本次运行的桥");
    assert!(versions::confirm(&app.store, &candidate, &app.info).is_err());
    assert_eq!(before, app.tail()?);
    app.start()?;
    let cursor = app.tail()?;
    app.start()?;
    assert_eq!(app.tail()?, cursor);
    let versions = app.read("versions")?;
    let first = versions["version"]["current"].clone();
    assert!(first.is_string());
    assert_eq!(versions["versions"][0]["build"], build());
    assert_eq!(versions["calls"], json!([]));
    assert_eq!(app.read("abilities")?["abilities"], json!([]));
    assert_eq!(cursor, app.tail()?);
    let mut desktop = app.info.clone();
    desktop["phase"] = json!("desktop");
    assert!(versions::confirm(&app.store, &app.manifest, &desktop).is_err());
    desktop["desktop_loaded"] = json!(true);
    versions::confirm(&app.store, &app.manifest, &desktop)?;
    let failure = json!({"operation":id("UP"),"phase":"failed","reason":"候选与原数据格式不兼容"});
    versions::failed(&app.store, &candidate, &failure)?;
    versions::failed(&app.store, &candidate, &failure)?;
    assert_eq!(app.tail()?, cursor + 2);
    let after = app.read("versions")?;
    assert_eq!(after["versions"].as_array().unwrap().len(), 2);
    assert_eq!(after["versions"][1]["status"], "验证失败");
    assert_eq!(after["version"]["current"], first);
    let workspace = app.store.read(|db| view::read(db, &json!({})))?;
    assert_eq!(workspace["version"], after["version"]);
    assert_eq!(app.tail()?, cursor + 2);
    drop(app.server);
    let _owner = Owner::acquire(&app.store.root)?;
    assert!(versions::confirm(&app.store, &app.manifest, &app.info).is_err());
    Ok(())
}

#[test]
fn adoption_uses_the_current_four_sections_not_the_latest_save_record() -> Result<()> {
    let app = Instance::new()?;
    let path = app.store.root.join("groups/core/members/en-1/AGENT.md");
    let text = fs::read_to_string(&path)? + "\n核对原始记录再答复。\n";
    fs::write(&path, &text)?;
    app.start()?;
    fs::write(path, text.clone() + "下一次编辑")?;
    let result=app.store.read(|db|one(db,
        "SELECT json_array_length(c.config,'$.revisions') n,s.rev,s.text FROM release_choices c
        JOIN json_each(c.config,'$.revisions') v JOIN config_revisions s ON s.rev=json_extract(v.value,'$.rev')
        WHERE json_extract(v.value,'$.member_id')='en-1'",[]))?;
    assert_eq!(result["n"], 8);
    assert_eq!(result["rev"], sha(&text));
    assert_eq!(result["text"], text);
    Ok(())
}

#[test]
fn reverting_and_rejecting_the_candidate_are_atomic() -> Result<()> {
    let app = Instance::new()?;
    app.start()?;
    let before = app.tail()?;
    let mut info = app.info.clone();
    info["operation"] = json!(id("换版"));
    info["phase"] = json!("reverted");
    info["failed_manifest"] = json!({"build":"候选程序"});
    info["reason"] = json!("运行内容不匹配");
    app.store.write(|db|Ok(db.execute_batch(
        "CREATE TRIGGER inject_crash BEFORE INSERT ON release_loads WHEN new.phase='reverted' BEGIN SELECT RAISE(ABORT,'回退中断'); END;")?))?;
    assert!(versions::confirm(&app.store, &app.manifest, &info).is_err());
    assert_eq!(app.tail()?, before);
    app.store
        .write(|db| Ok(db.execute_batch("DROP TRIGGER inject_crash")?))?;
    for _ in 0..2 {
        versions::confirm(&app.store, &app.manifest, &info)?;
        assert_eq!(app.tail()?, before + 2);
        let events = app.store.read(|db| {
            query(
                db,
                "SELECT kind FROM events WHERE seq>? ORDER BY seq",
                [before],
            )
        })?;
        assert_eq!(
            json!(events),
            json!([{"kind":"version.failed"},{"kind":"version.loaded"}])
        );
    }
    Ok(())
}

#[test]
fn a_claim_is_not_an_invocation_or_a_verified_outcome() -> Result<()> {
    let app = Instance::new()?;
    app.start()?;
    let task = app.send()?;
    let job = app.store.write(|db| claim(db, &app.store, &task))?;
    let attempt = field(&job, "attempt_id");
    assert_eq!(app.read("versions")?["calls"], json!([]));
    app.store.write(|db|{
        queue::begin(db,field(&job,"job_id"),attempt)?;
        event(db,"accepted",&task,"co-1",json!({"attempt_id":attempt}))?;
        event(db,"accepted",&task,"co-1",json!({"attempt_id":attempt}))?;
        for delta in [12,3]{
            event(db,"usage",&task,"co-1",json!({"attempt_id":attempt,"usage":{"delta":{"totalTokens":delta},"total":{"totalTokens":9000}}}))?;
        }
        queue::returned(db,field(&job,"job_id"),attempt,"已完成")?;
        queue::delivered(db,field(&job,"job_id"),attempt)?;
        assert!(db.execute("DELETE FROM task_releases WHERE task_id=?",[&task]).is_err());
        assert!(db.execute("UPDATE releases SET abilities='[]'",[]).is_err());
        let a=one(db,"SELECT r.release_id,a.build,r.snapshot FROM task_releases r JOIN attempts a USING(task_id) WHERE a.id=?",[attempt])?;
        assert_eq!(a["snapshot"],job["snapshot"]);
        assert_eq!(a["build"],build());
        Ok(())
    })?;
    let data = app.read("versions")?;
    assert_eq!(data["calls"][0]["count"], 1);
    assert_eq!(data["calls"][0]["id"], data["version"]["current"]);
    assert_eq!(data["gains"], json!([]));
    assert_eq!(data["usage"][0]["tokens"], 15);
    app.store.write(|db| {
        event(
            db,
            "usage",
            &task,
            "co-1",
            json!({"attempt_id":attempt,"usage":{"delta":{}}}),
        )?;
        Ok(())
    })?;
    // 少了一条有效增量，这个自然日就没有可确认的总数。
    let incomplete = app.read("versions")?;
    assert_eq!(incomplete["usage"].as_array().unwrap().len(), 1);
    assert!(incomplete["usage"][0]["tokens"].is_null());
    assert_eq!(incomplete["usage"][0]["missing"], 1);
    assert_eq!(incomplete["usage"][0]["reported"], 15);
    let limited = observer::query(
        &app.store,
        &json!({"kind":"versions","project_id":"未分配"}),
    )?;
    for key in ["usage", "calls", "gains", "deliveries"] {
        assert_eq!(limited[key], json!([]))
    }
    Ok(())
}

#[test]
fn draining_keeps_receiving_and_human_control_until_handoff() -> Result<()> {
    let app = Instance::new()?;
    app.start()?;
    let rt = Runtime::new(app.store.clone(), Default::default())?;
    rt.set_draining(true);
    let send = |value: &str| {
        api::handle(
            &rt,
            "message.send",
            &json!({"text":value,"request_id":id("R"),"media":[],"project_id":""}),
        )
    };
    let row = send("记住：已停止的工作不应开始")?;
    let other = send("记住：交接后完成")?;
    let worker = rt.clone();
    let handle = thread::spawn(move || worker.drive());
    let verify = || -> Result<()> {
        thread::sleep(Duration::from_millis(950));
        assert!(rt.drained());
        let state = api::handle(&rt, "status", &json!({}))?;
        assert_eq!(state["queued"], 2);
        assert_eq!(state["running"], 0);
        api::handle(
            &rt,
            "work.control",
            &json!({"id":row["task_id"],"action":"stop","request_id":id("R"),"rev":1}),
        )?;
        rt.set_draining(false);
        let end = Instant::now() + Duration::from_secs(12);
        loop {
            let ok = app.store.read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=? AND state='done')",
                    [field(&other, "task_id")],
                    |r| r.get::<_, bool>(0),
                )?)
            })?;
            if ok {
                break;
            }
            anyhow::ensure!(Instant::now() < end, "没有恢复领取");
            thread::sleep(Duration::from_millis(20))
        }
        app.store.read(|db| {
            let row = one(
                db,
                "SELECT count(*) n FROM task_releases WHERE task_id=?",
                params![field(&row, "task_id")],
            )?;
            assert_eq!(row["n"], 0);
            assert_eq!(
                db.query_row("SELECT count(*) FROM follows", [], |r| r.get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
    };
    let result = verify();
    rt.shutdown();
    handle.join().unwrap();
    result
}

#[test]
fn missing_project_signature_does_not_block_startup_or_imply_approval() -> Result<()> {
    let app = Instance::new()?;
    app.store.write(|db| {
        db.execute(
            "INSERT INTO groups(id,name,project_id,creator,status,mission,workspace,created_at)
         VALUES('unsigned','待核对的项目群','local','core','active','保留旧记录','',0)",
            [],
        )?;
        Ok(())
    })?;
    app.start()?;
    let task = app.send()?;
    app.store.write(|db| {
        let config = one(
            db,
            "SELECT config FROM release_choices ORDER BY seq DESC LIMIT 1",
            [],
        )?;
        let saved = parsed(field(&config, "config"));
        let rows = saved["revisions"].as_array().unwrap();
        assert_eq!(
            rows.iter()
                .filter(|r| r["group_id"] == "core" && !field(r, "rev").is_empty())
                .count(),
            8
        );
        let missing = rows.iter().find(|r| r["group_id"] == "unsigned").unwrap();
        assert_eq!(missing["error"], "缺少创建团队的配置修订");
        assert_eq!(missing["rev"], "");
        assert!(
            !db.prepare("SELECT 1 FROM events WHERE group_id='unsigned' AND kind='config.saved'")?
                .exists([])?
        );
        claim(db, &app.store, &task)?;
        Ok(())
    })?;
    Ok(())
}
