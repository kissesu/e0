//! 每个活动回合使用独立的 stdio 通道。只向拥有该回合的进程发中断。
use super::{Client, home::Home};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env,
    io::{BufRead, BufReader, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::AtomicBool,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

pub(super) fn locate() -> Result<PathBuf> {
    #[cfg(e0_replay_tests)]
    anyhow::ensure!(
        env::var_os("E0_CODEX_BIN").map(PathBuf::from)
            == Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex.cjs")),
        "离线复跑只能使用 Codex 协议替身"
    );
    #[cfg(debug_assertions)]
    if let Some(path) = env::var_os("E0_CODEX_BIN") {
        let p = PathBuf::from(path);
        anyhow::ensure!(
            p.is_absolute() && p.is_file(),
            "指定的 Codex 测试程序不存在"
        );
        return Ok(p);
    }
    let mut dirs = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/bin"));
    }
    dirs.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    dirs.into_iter()
        .filter(|p| p.is_absolute())
        .map(|p| p.join("codex"))
        .find(|p| p.is_file())
        .context("找不到本机 Codex 客户端")
}

fn isolated_env(cmd: &mut Command, root: &Path) -> Result<()> {
    let private = root.join("home");
    std::fs::create_dir_all(&private)?;
    cmd.env_clear()
        .env(
            "PATH",
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
        )
        .env("HOME", private)
        .env("LANG", "en_US.UTF-8");
    #[cfg(debug_assertions)]
    if env::var_os("E0_CODEX_BIN").is_some() {
        for (name, value) in env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"E0_FIXTURE_") {
                cmd.env(name, value);
            }
        }
    }
    Ok(())
}

pub(super) fn version(root: &Path) -> Result<String> {
    let mut cmd = Command::new(locate()?);
    isolated_env(&mut cmd, root)?;
    let out = cmd
        .arg("--version")
        .env("CODEX_HOME", root)
        .current_dir("/")
        .stdin(Stdio::null())
        .output()?;
    let text = std::str::from_utf8(&out.stdout)?;
    let version = text
        .trim()
        .strip_prefix("codex-cli ")
        .context("客户端没有返回版本号")?;
    anyhow::ensure!(
        out.status.success()
            && !version.is_empty()
            && version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+')),
        "原生客户端版本无效"
    );
    Ok(version.to_owned())
}

pub(super) struct Server {
    pub(super) client: Client,
    member: Option<Arc<AtomicBool>>,
    cancel_probe: Option<Arc<AtomicBool>>,
    output: Receiver<Result<Value>>,
    backlog: VecDeque<Value>,
    id: u64,
    _home: Option<Home>,
}

impl Server {
    pub fn connect_probe(cancel: Option<Arc<AtomicBool>>) -> Result<Self> {
        Self::open(None, false, cancel, None)
    }

    pub fn connect_mode(root: Option<&Path>, isolated: bool) -> Result<Self> {
        Self::open(
            root.map(|path| Home::attach(path, isolated)).transpose()?,
            isolated,
            None,
            None,
        )
    }

    pub(super) fn open(
        home: Option<Home>,
        isolated: bool,
        cancel_probe: Option<Arc<AtomicBool>>,
        member: Option<Arc<AtomicBool>>,
    ) -> Result<Self> {
        let root = home.as_ref().map(|h| h.root.as_path());
        let mut cmd = Command::new(locate()?);
        cmd.args([
            "app-server",
            "--listen",
            "stdio://",
            "--forced-login-method",
            "chatgpt",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
        // Finder 启动时 PATH 常不包含原生客户端及其 MCP 依赖。
        let mut dirs = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect::<Vec<_>>();
        for p in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ] {
            if !dirs.iter().any(|d| d == Path::new(p)) {
                dirs.push(p.into());
            }
        }
        if let Some(user) = env::var_os("HOME") {
            dirs.push(PathBuf::from(user).join(".local/bin"));
        }
        cmd.env("PATH", env::join_paths(dirs)?);
        for name in [
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
            "OPENAI_BASE_URL",
            "CODEX_THREAD_ID",
            "CODEX_SQLITE_HOME",
            "CODEX_EXEC_SERVER_URL",
            "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
            "REX_BLOCK",
            "REX_SESSION",
            "REX_WINDOW",
            "ELECTRON_RUN_AS_NODE",
        ] {
            cmd.env_remove(name);
        }
        if let Some(h) = &home {
            if isolated {
                isolated_env(&mut cmd, &h.root)?;
            }
            cmd.env("CODEX_HOME", &h.root)
                .env("CODEX_SQLITE_HOME", &h.root);
        }
        // 不让目标里的相对路径影响客户端发现、认证或目录读取。
        cmd.current_dir("/");
        let (client, pipe) = Client::spawn(&mut cmd, root, "codex", member.as_deref())
            .context("无法启动 Codex App Server")?;
        let (tx, rx) = mpsc::sync_channel(64);
        thread::spawn(move || {
            for line in BufReader::new(pipe).lines() {
                let msg = line
                    .context("读取 Codex 事件失败")
                    .and_then(|s| serde_json::from_str(&s).context("Codex 返回无效 JSON"));
                let failed = msg.is_err();
                if tx.send(msg).is_err() || failed {
                    break;
                }
            }
        });
        let mut this = Self {
            client,
            cancel_probe,
            member,
            output: rx,
            backlog: VecDeque::new(),
            id: 0,
            _home: home,
        };
        this.rpc("initialize",json!({"clientInfo":{"name":"e0","title":"e0","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}))?;
        #[cfg(target_os = "macos")]
        this.client.initialized()?;
        this.send(json!({"method":"initialized"}))?;
        Ok(this)
    }

    pub fn send(&mut self, payload: Value) -> Result<()> {
        let input = self.client.input.as_mut().context("Codex 通道已关闭")?;
        serde_json::to_writer(&mut *input, &payload)?;
        input.write_all(b"\n")?;
        input.flush()?;
        Ok(())
    }

    pub fn request(&mut self, method: &str, params: Value) -> Result<u64> {
        self.id += 1;
        self.send(json!({"id":self.id,"method":method,"params":params}))?;
        Ok(self.id)
    }

    fn read(&self, timeout: Duration) -> Result<Option<Value>> {
        match self.output.recv_timeout(timeout) {
            Ok(msg) => msg.map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => bail!("Codex 连接中断，待核对原回合"),
        }
    }

    pub fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.batch([(method, params)])?.pop().unwrap()
    }

    // 同一 stdio 连接写完这组独立请求再收件。按 id 归位，保留期间抵达的通知。
    pub fn batch<const N: usize>(
        &mut self,
        calls: [(&str, Value); N],
    ) -> Result<Vec<Result<Value>>> {
        if let Some(cancel) = &self.member {
            self.client.pause(cancel)?;
        }
        let mut pending = std::collections::HashMap::new();
        let mut replies: Vec<_> = (0..N).map(|_| None).collect();
        for (index, (method, params)) in calls.into_iter().enumerate() {
            pending.insert(self.request(method, params)?, (index, method));
        }
        let mut deadline = Instant::now() + Duration::from_secs(60);
        while !pending.is_empty() {
            if let Some(cancel) = &self.member {
                deadline += self.client.pause(cancel)?;
            }
            let wait = deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(75));
            if let Some(cancel) = &self.cancel_probe {
                self.client.check_probe(cancel)?;
            }
            let Some(msg) = self.read(wait)? else {
                if Instant::now() < deadline {
                    continue;
                }
                bail!("Codex {} 等待超时", pending.values().next().unwrap().1);
            };
            if msg.get("method").is_none()
                && let Some((index, method)) = msg["id"].as_u64().and_then(|id| pending.remove(&id))
            {
                replies[index] = Some(if let Some(error) = msg.get("error") {
                    let message =
                        crate::db::redact(error["message"].as_str().unwrap_or("原生请求失败"));
                    Err(anyhow::anyhow!(
                        "Codex {method} [{}] {}",
                        error["code"],
                        message
                    ))
                } else {
                    msg.get("result").cloned().context("Codex 缺少响应结果")
                });
            } else if msg.get("id").is_some()
                && msg.get("method").is_some()
                && msg["method"] != "item/tool/call"
            {
                self.decline(&msg)?;
            } else {
                self.backlog.push_back(msg);
            }
        }
        Ok(replies.into_iter().flatten().collect())
    }

    pub fn update_settings(&mut self, session: &str, params: Value) -> Result<Value> {
        let expected = |msg: &Value| {
            msg["method"] == "thread/settings/updated" && msg["params"]["threadId"] == session
        };
        self.backlog.retain(|v| !expected(v));
        self.rpc("thread/settings/update", params)?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(index) = self.backlog.iter().position(expected) {
                let mut msg = self.backlog.remove(index).unwrap();
                return Ok(msg["params"]["threadSettings"].take());
            }
            let msg = self
                .read(deadline.saturating_duration_since(Instant::now()))?
                .context("Codex 没有确认沙箱设置")?;
            self.backlog.push_back(msg);
        }
    }

    pub fn next(&mut self) -> Result<Option<Value>> {
        if let Some(msg) = self.backlog.pop_front() {
            return Ok(Some(msg));
        }
        self.read(Duration::from_millis(75))
    }

    /// 已确定的授权由沙箱执行。意外到达的交互请求不能默许。
    pub fn decline(&mut self, msg: &Value) -> Result<()> {
        let id = &msg["id"];
        let result = match msg["method"].as_str().unwrap_or_default() {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                json!({"decision":"decline"})
            }
            "applyPatchApproval" | "execCommandApproval" => json!({"decision":"denied"}),
            "item/permissions/requestApproval" => json!({"permissions":{},"scope":"turn"}),
            "item/tool/requestUserInput" => json!({"answers":{}}),
            "mcpServer/elicitation/request" => {
                json!({"action":"decline","content":null,"_meta":null})
            }
            _ => {
                return self.send(
                    json!({"id":id,"error":{"code":-32601,"message":"当前宿主不提供该操作"}}),
                );
            }
        };
        self.send(json!({"id":id,"result":result}))
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn reap(child: &mut std::process::Child) {
    let group = child.id() as libc::pid_t;
    // 等官方客户端落盘。组长退出时保留其进程号，直到同组的工具也已收到清理信号。
    // 直接 try_wait 会回收组长，导致遗漏后代或误伤复用该进程号的其他任务。
    let mut finished = false;
    for _ in 0..50 {
        // SAFETY: 只查询自己尚未回收的子进程，零初始化使未返回状态时的 si_pid 为 0。
        unsafe {
            let mut state: libc::siginfo_t = std::mem::zeroed();
            if libc::waitid(
                libc::P_PID,
                group as libc::id_t,
                &mut state,
                libc::WNOHANG | libc::WEXITED | libc::WNOWAIT,
            ) == 0
            {
                if state.si_pid() == group {
                    finished = true;
                    break;
                }
            } else if std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD) {
                return;
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: process_group(0) 为本次客户端创建独立组，组长仍归当前 Child 所有。
    if unsafe { libc::killpg(group, libc::SIGTERM) } == 0 {
        thread::sleep(Duration::from_millis(if finished { 50 } else { 500 }));
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
    let _ = child.wait();
}
