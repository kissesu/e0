#![cfg(all(debug_assertions, target_os = "macos"))]
//! 只在隔离目录重建换版断点。实际调用同包 e0d，绝不运行桌面入口或真实客户端。
use anyhow::{Context, Result, bail, ensure};
use e0d::{
    db::{Store, once, one, required, sha},
    ensemble, ingress, ipc, queue,
};
use rusqlite::{Connection, backup::Backup, params};
use serde_json::{Value, json};
use std::{
    fs,
    io::BufReader,
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use uuid::Uuid;

fn wait<T>(label: &str, mut check: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    let end = Instant::now() + Duration::from_secs(35);
    loop {
        if let Some(value) = check()? {
            return Ok(value);
        }
        ensure!(Instant::now() < end, "等待{label}超时");
        thread::sleep(Duration::from_millis(60));
    }
}

fn sign(path: &Path) -> Result<()> {
    let result = Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-", "--timestamp=none"])
        .arg(path)
        .output()?;
    ensure!(
        result.status.success(),
        "临时签名失败。{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

fn package(app: &Path) -> Result<Value> {
    let dir = app.join("Contents/Resources");
    fs::create_dir_all(dir.join("app/dist"))?;
    fs::create_dir_all(dir.join("runtime"))?;
    fs::create_dir_all(app.join("Contents/MacOS"))?;
    fs::write(
        app.join("Contents/Info.plist"),
        r#"<plist version="1.0"><dict>
        <key>CFBundleIdentifier</key><string>local.e0</string>
        <key>CFBundleExecutable</key><string>fixture</string>
        <key>CFBundlePackageType</key><string>APPL</string>
        <key>CFBundleVersion</key><string>1</string>
        </dict></plist>"#,
    )?;
    let exe = env!("CARGO_BIN_EXE_e0d");
    fs::copy(exe, app.join("Contents/MacOS/fixture"))?;
    fs::copy(exe, dir.join("e0d"))?;
    sign(&dir.join("e0d"))?;
    let pkg = br#"{"name":"e0","main":"dist/main.cjs","version":"0.1.0"}"#;
    let main = b"module.exports = {}";
    let bridge = b"export {}";
    let funnel = include_bytes!("fixtures/phone-funnel.sh");
    fs::write(dir.join("app/package.json"), pkg)?;
    fs::write(dir.join("app/dist/main.cjs"), main)?;
    fs::write(dir.join("runtime/claude.mjs"), bridge)?;
    fs::write(dir.join("runtime/e0-funnel"), funnel)?;
    fs::set_permissions(
        dir.join("runtime/e0-funnel"),
        fs::Permissions::from_mode(0o700),
    )?;
    let manifest = json!({
        "version":"0.1.0","protocol":1,"data_format":1,
        "source_hash":sha(b"test"),"lock_hash":sha(include_bytes!("../Cargo.lock")),
        "build":sha(fs::read(dir.join("e0d"))?),"main_hash":sha(main),
        "desktop_hash":sha(serde_json::to_vec(&[("dist/main.cjs",sha(main)),("package.json",sha(pkg))])?),
        "funnel_hash":sha(funnel),
        "bridge_hash":sha(serde_json::to_vec(&[("claude.mjs",sha(bridge)),("e0-funnel",sha(funnel))])?)
    });
    fs::write(dir.join("release.json"), serde_json::to_vec(&manifest)?)?;
    sign(app)?;
    Ok(manifest)
}

// 测试程序与后台二进制的摘要不同，握手必须使用签名后登记的实际构建。
fn rpc(root: &Path, manifest: &Value, method: &str, args: Value) -> Result<Value> {
    let info: Value = serde_json::from_slice(&fs::read(root.join("instance.json"))?)?;
    ensure!(
        info["directory"] == json!(root) && info["build"] == manifest["build"],
        "隔离实例不符"
    );
    let mut socket = UnixStream::connect(root.join("e0.sock"))?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(socket.try_clone()?);
    ipc::send(&mut socket, &json!({"id":1,"method":"hello","params":info}))?;
    ensure!(
        ipc::receive(&mut reader)?.context("缺少握手")?["result"] == info,
        "握手不符"
    );
    ipc::send(&mut socket, &json!({"id":2,"method":method,"params":args}))?;
    let reply = ipc::receive(&mut reader)?.context("未返回结果")?;
    if let Some(msg) = reply["error"].as_str() {
        bail!("{msg}")
    }
    Ok(reply["result"].clone())
}

struct Lab {
    _tmp: TempDir,
    probe: Option<TempDir>,
    store: Store,
    app: PathBuf,
    stage: PathBuf,
    manifest: Value,
    transfer: Value,
    request: Value,
    response: Value,
    children: Vec<Child>,
}

impl Lab {
    fn new() -> Result<Self> {
        let tmp = tempfile::Builder::new()
            .prefix("e0-restore-")
            .tempdir_in(option_env!("E0_REPLAY_TMP").unwrap_or("/tmp"))?;
        let base = tmp.path().canonicalize()?;
        let app = base.join("installed.app");
        let manifest = package(&app)?;
        let store = Store::create(&base.join("state"))?;
        let request = json!({"request_id":"restore","text":"1 小时后提醒我核对原始决定","goal_id":"","media":[]});
        let response = store.write(|db| {
            ensemble::init(db, &store.root)?;
            once(db, "message.send", &request, || ingress::send(db, &request))
        })?;
        let op = Uuid::new_v4().to_string();
        let stage = base.join(format!(".e0-{op}.app"));
        let mut next = manifest.clone();
        next["main_hash"] = json!(sha(b"candidate"));
        let transfer = json!({
            "app":app,"dataset":store.dataset,"operation":op,"previous":manifest,"next":next,
            "reason":"","trial":null,"point":Self::position(&store)?,"step":"preparing",
            "installed_inode":app.metadata()?.ino(),"staged_inode":0,"probe_inode":0
        });
        Ok(Self {
            _tmp: tmp,
            probe: None,
            store,
            app,
            stage,
            manifest,
            transfer,
            request,
            response,
            children: vec![],
        })
    }

    fn position(store: &Store) -> Result<Value> {
        store.read(|db| {
            one(
                db,
                "SELECT dataset,(SELECT max(seq) FROM events) cursor,
            (SELECT hash FROM events ORDER BY seq DESC LIMIT 1) hash,
            (SELECT count(*) FROM requests) requests,(SELECT count(*) FROM messages) messages,
            (SELECT count(*) FROM jobs) jobs,(SELECT count(*) FROM attempts) attempts,
            (SELECT count(*) FROM jobs WHERE state IN ('claimed','running')) running FROM settings",
                [],
            )
        })
    }

    fn save(&self) -> Result<()> {
        fs::write(
            self.store.root.join("upgrade.json"),
            serde_json::to_vec(&self.transfer)?,
        )?;
        Ok(())
    }

    fn claim(&self, db: &Connection, input: &Value) -> Result<Value> {
        let task = required(input, "task_id")?;
        ensemble::capture(db, &self.store.root, task)?;
        let job: String =
            db.query_row("SELECT id FROM jobs WHERE task_id=?", [task], |r| r.get(0))?;
        queue::claim(db, &job, false)
    }

    fn command(&self, mode: &str, root: &Path) -> Command {
        let dir = self.app.parent().unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut cmd = Command::new(self.app.join("Contents/Resources/e0d"));
        cmd.env_clear()
            .env("HOME", dir)
            .env("TMPDIR", dir)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("CODEX_HOME", dir.join("account"))
            .env("E0_CODEX_BIN", fixtures.join("codex.cjs"))
            .env("E0_CLAUDE_BRIDGE", fixtures.join("claude.cjs"))
            .env("E0_FIXTURE_LOG", dir.join("calls"))
            .env("E0_CLAUDE_LOG", dir.join("claude-calls"))
            .current_dir(dir)
            .arg(mode)
            .arg("--data")
            .arg(root)
            .stdin(Stdio::null());
        cmd
    }

    fn start(&mut self, mode: &str) -> Result<()> {
        let mut cmd = self.command(mode, &self.store.root);
        if mode == "serve" {
            cmd.arg("--handoff")
                .arg(self.transfer["operation"].as_str().unwrap());
        }
        self.children.push(cmd.spawn()?);
        Ok(())
    }

    fn call(&self, method: &str, params: Value) -> Result<Value> {
        rpc(&self.store.root, &self.manifest, method, params)
    }

    fn recover(&self) -> Result<Value> {
        let recovery = self.command("recover-upgrade", &self.store.root).output()?;
        ensure!(
            recovery.status.success(),
            "恢复失败。{}",
            String::from_utf8_lossy(&recovery.stderr)
        );
        Ok(serde_json::from_slice(&recovery.stdout)?)
    }

    fn ready(&self, active: bool) -> Result<Value> {
        wait("隔离后台握手", || {
            Ok(self
                .call("upgrade.ready", json!({}))
                .ok()
                .filter(|ready| ready["active"] == active))
        })
    }

    fn loads(&self, phase: &str) -> Result<usize> {
        self.store.read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM release_loads WHERE operation=? AND phase=?",
                params![self.transfer["operation"].as_str(), phase],
                |r| r.get(0),
            )?)
        })
    }

    fn check(&self) -> Result<Value> {
        let live = self.ready(true)?;
        assert_eq!(live["manifest"], self.manifest);
        assert_eq!(live["point"]["dataset"], self.store.dataset);
        assert_eq!(
            self.call("message.send", self.request.clone())?,
            self.response
        );
        let counts = wait("原有提醒被一次性处理", || {
            self.store.read(|db| {
                let n = one(
                    db,
                    "SELECT (SELECT count(*) FROM follows) reminders,
                (SELECT count(*) FROM events WHERE kind='message.received' AND task_id=?1) received,
                (SELECT count(*) FROM attempts WHERE state!='unissued' AND task_id=?1) attempts",
                    [required(&self.response, "task_id")?],
                )?;
                Ok((n["reminders"] != 0).then_some(n))
            })
        })?;
        assert_eq!(counts, json!({"reminders":1,"received":1,"attempts":1}));
        ensure!(
            !self.store.root.join("upgrade.json").exists() && !self.stage.exists(),
            "交接目录仍在"
        );
        // 断点恢复可能打断启动预热。两个客户端都只允许握手和查询，不能开会话或执行回合。
        for (file, key, allowed) in [
            (
                "calls",
                "method",
                &[
                    "initialize",
                    "initialized",
                    "account/read",
                    "account/rateLimits/read",
                    "model/list",
                ][..],
            ),
            ("claude-calls", "op", &["catalog"][..]),
        ] {
            let path = self.app.parent().unwrap().join(file);
            if path.try_exists()? {
                for line in fs::read_to_string(path)?.lines() {
                    let req: Value = serde_json::from_str(line)?;
                    let method = required(&req, key)?;
                    ensure!(allowed.contains(&method), "恢复期间不应调用 {method}");
                }
            }
        }
        Ok(live)
    }

    fn stop(&mut self) -> Result<()> {
        for child in &mut self.children {
            drop(child.stdin.take());
        }
        wait("临时后台及守护进程退出", || {
            let _ = self.call("shutdown", json!({}));
            for child in &mut self.children {
                if child.try_wait()?.is_none() {
                    return Ok(None);
                }
            }
            let root = &self.store.root;
            if root.join("instance.json").exists() || root.join("stopped.json").exists() {
                return Ok(None);
            }
            if let Ok(file) = fs::File::open(root.join("guard.lock"))
                && file.try_lock().is_err()
            {
                return Ok(None);
            }
            Ok(Some(()))
        })
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[test]
fn cold_guard_cleans_a_preparing_operation_before_serving() -> Result<()> {
    let mut lab = Lab::new()?;
    // 创建暂存目录后尚来不及回写 inode 即断电。没有原守护，也没有第二次打开。
    fs::create_dir(&lab.stage)?;
    lab.save()?;
    lab.start("guard")?;
    lab.check()?;
    assert_eq!(lab.loads("failed")?, 1);
    assert_eq!(lab.loads("confirmed")?, 0);
    lab.stop()
}

#[test]
fn probe_releases_its_copy_on_parent_eof_then_recovery_removes_it() -> Result<()> {
    let mut lab = Lab::new()?;
    let op = lab.transfer["operation"].as_str().unwrap().to_owned();
    let tmp = tempfile::Builder::new()
        .prefix(&format!("e0-probe-{op}"))
        .rand_bytes(0)
        .tempdir_in(option_env!("E0_REPLAY_TMP").unwrap_or("/tmp"))?;
    let dir = tmp.path().canonicalize()?;
    lab.probe = Some(tmp);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    lab.transfer["probe_inode"] = json!(dir.metadata()?.ino());
    lab.save()?;
    let token = format!("probe-{op}");
    fs::write(
        dir.join("probe.json"),
        serde_json::to_vec(&json!({"id":token,"inode":lab.transfer["probe_inode"]}))?,
    )?;
    let mut copy = Connection::open(dir.join("e0.sqlite"))?;
    lab.store.read(|source| {
        Backup::new(source, &mut copy)?.run_to_completion(128, Duration::from_millis(10), None)?;
        Ok(())
    })?;
    drop(copy);
    let child = lab
        .command("probe", &dir)
        .arg("--probe-id")
        .arg(token)
        .stdin(Stdio::piped())
        .spawn()?;
    lab.children.push(child);
    let ready = wait("副本握手", || {
        Ok(rpc(&dir, &lab.manifest, "upgrade.ready", json!({})).ok())
    })?;
    assert_eq!(ready["probe"], true);
    assert_eq!(ready["point"], lab.transfer["point"]);
    // 恢复者已接手，但原试运行还持有副本的写锁，不能越过它提前删除。
    lab.start("guard")?;
    wait("登记准备中断", || {
        Ok((lab.loads("failed")? == 1).then_some(()))
    })?;
    ensure!(
        dir.join("e0.sqlite").is_file() && ipc::Owner::acquire(&dir).is_err(),
        "试运行仍在占用副本"
    );
    drop(lab.children[0].stdin.take());
    ensure!(
        wait("试运行随父管道退出", || Ok(
            lab.children[0].try_wait()?
        ))?
        .success(),
        "试运行未正常退出"
    );
    lab.check()?;
    assert!(!dir.exists(), "隔离数据库副本未释放");
    lab.stop()
}

#[test]
fn a_committed_but_inactive_handoff_resumes_the_confirmed_build() -> Result<()> {
    let mut lab = Lab::new()?;
    // 在隔离库留下需要恢复的未知回合。临时触发器仅延迟这笔任务的汇总状态。
    let unknown = lab.store.write(|db| {
        let input =
            json!({"request_id":"lost","goal_id":"","text":"核对发出后失联的工作","media":[]});
        let received = once(db, "message.send", &input, || ingress::send(db, &input))?;
        let claimed = lab.claim(db, &received)?;
        let job = required(&claimed, "job_id")?;
        queue::begin(db, job, required(&claimed, "attempt_id")?)?;
        db.execute_batch(
            "CREATE TEMP TRIGGER defer_status BEFORE UPDATE OF state ON tasks
            WHEN NEW.state='unknown' BEGIN SELECT RAISE(IGNORE); END;",
        )?;
        queue::unknown(db, job, "失联")?;
        // 仅在确认已落盘、尚未重新启动时让队列恢复失败。回执由原程序经 RPC 写入。
        db.execute_batch(
            "CREATE TRIGGER fail_activation BEFORE UPDATE OF state ON tasks
            WHEN NEW.state='unknown' AND EXISTS(SELECT 1 FROM release_loads WHERE phase='confirmed')
            AND NOT EXISTS(SELECT 1 FROM release_loads WHERE phase='started')
            BEGIN SELECT RAISE(ABORT,'模拟确认后调度中断'); END;",
        )?;
        Ok(required(&received, "task_id")?.to_owned())
    })?;
    fs::create_dir(&lab.stage)?;
    let current = lab.transfer["previous"].take();
    lab.transfer["previous"] = lab.transfer["next"].take();
    lab.transfer["next"] = current;
    lab.transfer["step"] = json!("starting");
    lab.transfer["installed_inode"] = json!(lab.stage.metadata()?.ino());
    lab.transfer["staged_inode"] = json!(lab.app.metadata()?.ino());
    lab.transfer["point"] = Lab::position(&lab.store)?;
    assert_eq!(lab.transfer["point"]["running"], 0);
    lab.save()?;
    lab.start("serve")?;
    let ready = lab.ready(false)?;
    assert_eq!(ready["point"], lab.transfer["point"]);
    assert_eq!(ready["handoff"], lab.transfer["operation"]);
    let err = lab
        .call(
            "upgrade.confirm",
            json!({"operation":ready["handoff"],"instance":ready["instance"]}),
        )
        .unwrap_err();
    ensure!(
        err.to_string().contains("模拟确认后调度中断"),
        "未命中指定故障。{err}"
    );
    assert_eq!(lab.loads("confirmed")?, 1);
    assert_eq!(lab.ready(false)?["instance"], ready["instance"]);
    let report = lab.recover()?;
    assert_eq!(report["reverted"], false);
    assert_eq!(report["evidence"]["instance"], ready["instance"]);
    assert_eq!(report["evidence"]["hash"], ready["point"]["hash"]);
    assert_eq!(report["evidence"]["cursor"], ready["point"]["cursor"]);
    let live = lab.check()?;
    assert_ne!(live["instance"], ready["instance"]);
    assert_eq!(lab.loads("confirmed")?, 1);
    assert_eq!(lab.loads("reverted")?, 0);
    let blocked=lab.store.read(|db|one(db,
        "SELECT state,(SELECT count(*) FROM attempts WHERE task_id=?1) attempts FROM tasks WHERE id=?1",
        [unknown]))?;
    assert_eq!(blocked, json!({"state":"unknown","attempts":1}));
    lab.stop()
}

#[test]
fn restoring_respects_recovery_events_already_committed_after_the_checkpoint() -> Result<()> {
    let mut lab = Lab::new()?;
    fs::create_dir(&lab.stage)?;
    let claimed = lab.store.write(|db| lab.claim(db, &lab.response))?;
    let attempt = required(&claimed, "attempt_id")?;
    lab.transfer["step"] = json!("restoring");
    lab.transfer["staged_inode"] = json!(lab.stage.metadata()?.ino());
    lab.transfer["reason"] = json!("交接时原回合未发出");
    lab.transfer["point"] = Lab::position(&lab.store)?;
    assert_eq!(lab.transfer["point"]["running"], 1);
    lab.save()?;
    // 模拟旧程序已释放一次未发出的领取，但尚未来得及写回退确认就断电。
    assert!(lab.store.write(queue::recover)?.is_empty());
    let later = Lab::position(&lab.store)?;
    assert_ne!(later["hash"], lab.transfer["point"]["hash"]);
    assert_eq!(later["running"], 0);
    let original = lab.transfer["point"]["hash"].take();
    lab.transfer["point"]["hash"] = json!(sha(b"wrong"));
    lab.save()?;
    let wrong = lab.command("recover-upgrade", &lab.store.root).output()?;
    assert!(!wrong.status.success());
    assert!(lab.stage.exists() && lab.store.root.join("upgrade.json").exists());
    assert_eq!(Lab::position(&lab.store)?, later);
    lab.transfer["point"]["hash"] = original;
    lab.save()?;
    let report = lab.recover()?;
    assert_eq!(report["reverted"], true);
    assert_eq!(report["evidence"]["cursor"], later["cursor"]);
    assert_eq!(report["evidence"]["hash"], later["hash"]);
    let live = lab.check()?;
    assert_eq!(report["evidence"]["instance"], live["instance"]);
    assert_eq!(lab.loads("failed")?, 1);
    assert_eq!(lab.loads("reverted")?, 1);
    assert_eq!(lab.loads("confirmed")?, 0);
    let evidence = lab.store.read(|db| {
        one(
            db,
            "SELECT (SELECT state FROM attempts WHERE id=?1) original,
        (SELECT count(*) FROM attempts WHERE prior=?1) resumed,
        (SELECT count(*) FROM events WHERE kind='job.recovered' AND attempt_id=?1) recovered",
            [attempt],
        )
    })?;
    assert_eq!(
        evidence,
        json!({"original":"unissued","resumed":1,"recovered":1})
    );
    lab.stop()
}
