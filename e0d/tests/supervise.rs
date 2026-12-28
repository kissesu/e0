#![cfg(all(debug_assertions, target_os = "macos"))]
//! 仅向测试自己启动的客户端发信号。临时数据目录、替身和本机账户始终分开。
use anyhow::{Context, Result, bail, ensure};
use e0d::{
    db::{Store, id, sha},
    ensemble, ingress, ipc,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    fs,
    io::BufReader,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

fn until<T>(mut test: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(value) = test()? {
            return Ok(value);
        }
        ensure!(Instant::now() < end, "等待隔离服务超时");
        thread::sleep(Duration::from_millis(40));
    }
}

struct Fixture {
    _tmp: TempDir,
    root: PathBuf,
    exe: PathBuf,
    host: Option<Child>,
}
impl Fixture {
    fn new() -> Result<Self> {
        let tmp = tempfile::Builder::new()
            .prefix("e0-guard-")
            .tempdir_in("/tmp")?;
        let root = tmp.path().canonicalize()?.join("state");
        fs::DirBuilder::new().mode(0o700).create(&root)?;
        // 其他集成套件可能正在重新链接 target/debug/e0d。守护必须坚持同一份实际文件。
        let exe = root.parent().unwrap().join("e0d");
        fs::copy(env!("CARGO_BIN_EXE_e0d"), &exe)?;
        Ok(Self {
            _tmp: tmp,
            root,
            exe,
            host: None,
        })
    }
    fn command(&self, cmd: &str) -> Command {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let sandbox = self.root.parent().unwrap();
        let mut command = Command::new(&self.exe);
        command
            .env_clear()
            .env("HOME", sandbox)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("CODEX_HOME", sandbox.join("account"))
            .env("E0_CODEX_BIN", fixture.join("codex.cjs"))
            .env("E0_CLAUDE_BRIDGE", fixture.join("claude.cjs"))
            .env("E0_FIXTURE_LOG", sandbox.join("calls"))
            .arg(cmd)
            .arg("--data")
            .arg(&self.root)
            .stdin(Stdio::null());
        command
    }
    fn spawn(&mut self, cmd: &str) -> Result<()> {
        let mut command = self.command(cmd);
        if cmd == "probe" {
            command.stdin(Stdio::piped());
            command.args(["--probe-id", "probe-isolated"]);
        }
        self.host = Some(command.spawn()?);
        Ok(())
    }
    fn identity(&self) -> Result<Value> {
        Ok(serde_json::from_slice(&fs::read(
            self.root.join("instance.json"),
        )?)?)
    }
    fn call(&self, method: &str, p: Value) -> Result<Value> {
        let info = self.identity()?;
        let mut socket = UnixStream::connect(self.root.join("e0.sock"))?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut reader = BufReader::new(socket.try_clone()?);
        ipc::send(&mut socket, &json!({"id":1,"method":"hello","params":info}))?;
        ensure!(
            ipc::receive(&mut reader)?.context("缺少握手")?["result"] == info,
            "实例身份错误"
        );
        ipc::send(&mut socket, &json!({"id":2,"method":method,"params":p}))?;
        let reply = ipc::receive(&mut reader)?.context("缺少响应")?;
        if let Some(msg) = reply["error"].as_str() {
            bail!("{msg}")
        }
        Ok(reply["result"].clone())
    }
    fn stop(&mut self) -> Result<()> {
        self.call("shutdown", json!({}))?;
        ensure!(
            until(|| Ok(self.host.as_mut().unwrap().try_wait()?))?.success(),
            "同包守护没有正常结束"
        );
        self.host = None;
        ensure!(
            !self.root.join("instance.json").exists() && !self.root.join("e0.sock").exists(),
            "显式停止后仍有监听实例"
        );
        Ok(())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(mut child) = self.host.take() {
            // 启动超时时可能尚未发布套接字。保留测试数据直到所启动的服务和守护者
            // 都退出，不能直接杀掉守护者后把仍在启动的服务留在外面。
            while matches!(child.try_wait(), Ok(None)) {
                let _ = self.call("shutdown", json!({}));
                thread::sleep(Duration::from_millis(100));
            }
            let _ = child.wait();
        }
    }
}

#[test]
fn crash_restarts_the_owned_worker_but_shutdown_and_a_second_guard_do_not() -> Result<()> {
    let mut f = Fixture::new()?;
    f.spawn("guard")?;
    let status = until(|| Ok(f.call("status", json!({})).ok()))?;
    let info = f.identity()?;
    let binary = sha(fs::read(&f.exe)?);
    ensure!(
        info["build"] == binary && info["directory"] == json!(f.root),
        "未确认隔离构建及目录"
    );
    ensure!(f.command("guard").status()?.success(), "第二个守护不能抢占");
    assert_eq!(f.identity()?, info);
    let request =
        json!({"request_id":id("request"),"text":"1 小时后提醒我核对交接","goal_id":"","media":[]});
    let reply = f.call("message.send", request.clone())?;
    let db = Connection::open(f.root.join("e0.sqlite"))?;
    until(|| {
        Ok(db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=? AND state='done')",
                [reply["task_id"].as_str().unwrap()],
                |r| r.get::<_, bool>(0),
            )?
            .then_some(()))
    })?;
    let pid = i32::try_from(info["pid"].as_u64().context("进程号缺失")?)?;
    let mut own = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let len = std::mem::size_of_val(&own) as i32;
    ensure!(
        pid > 1
            && unsafe {
                libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, own.as_mut_ptr().cast(), len)
            } == len
            && unsafe { own.assume_init() }.pbi_ppid == f.host.as_ref().unwrap().id(),
        "不能确认是本测试守护者的子进程"
    );
    ensure!(
        unsafe { libc::kill(pid, libc::SIGKILL) } == 0,
        "没有模拟到故障退出"
    );
    let next = until(|| {
        if f.call("status", json!({})).is_err() {
            return Ok(None);
        }
        let actual = f.identity()?;
        Ok((actual["instance"] != info["instance"]).then_some(actual))
    })?;
    assert_eq!(next["build"], binary);
    assert_eq!(next["dataset"], status["dataset"]);
    assert_eq!(f.call("message.send", request)?, reply);
    assert_eq!(
        db.query_row("SELECT count(*) FROM follows", [], |r| r.get::<_, usize>(0))?,
        1
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM events WHERE kind='message.received'",
            [],
            |r| r.get::<_, usize>(0)
        )?,
        1
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM release_loads WHERE phase='started'",
            [],
            |r| r.get::<_, usize>(0)
        )?,
        2
    );
    assert!(
        f.call(
            "desktop.loaded",
            json!({"instance":next["instance"],"build":binary,"main_hash":"无效"})
        )
        .is_err()
    );
    f.stop()?;
    ensure!(ipc::Owner::acquire(&f.root).is_ok(), "显式关停未交还写锁");
    Ok(())
}

#[test]
fn trial_never_dispatches_an_already_queued_message_or_touches_the_account() -> Result<()> {
    let mut f = Fixture::new()?;
    let store = Store::create(&f.root)?;
    store.write(|db| {
        ensemble::init(db, &f.root)?;
        ingress::send(
            db,
            &json!({"request_id":"trial","goal_id":"","text":"试运行不应发送此消息","media":[]}),
        )?;
        Ok(())
    })?;
    let result = f
        .command("probe")
        .args(["--probe-id", "probe-isolated"])
        .output()?;
    assert!(!result.status.success());
    let inode = f.root.metadata()?.ino();
    let marker = |inode| {
        fs::write(
            f.root.join("probe.json"),
            json!({"id":"probe-isolated","inode":inode}).to_string(),
        )
    };
    marker(inode + 1)?;
    let rejected = || {
        f.command("probe")
            .args(["--probe-id", "probe-isolated"])
            .output()
    };
    assert!(!rejected()?.status.success(), "试运行接受了错误的目录");
    marker(inode)?;
    fs::set_permissions(&f.root, fs::Permissions::from_mode(0o750))?;
    assert!(!rejected()?.status.success(), "试运行接受了公开目录");
    fs::set_permissions(&f.root, fs::Permissions::from_mode(0o700))?;
    f.spawn("probe")?;
    let ready = until(|| Ok(f.call("upgrade.ready", json!({})).ok()))?;
    assert_eq!(ready["probe"], true);
    assert_eq!(ready["point"]["jobs"], 1);
    assert_eq!(ready["point"]["attempts"], 0);
    assert!(f.call("message.send", json!({})).is_err());
    f.stop()?;
    let attempts = store.read(|db| {
        Ok(db.query_row("SELECT count(*) FROM attempts", [], |r| r.get::<_, i64>(0))?)
    })?;
    assert_eq!(attempts, 0);
    ensure!(
        !f.root.parent().unwrap().join("calls").exists(),
        "试运行触及原生客户端"
    );
    Ok(())
}
