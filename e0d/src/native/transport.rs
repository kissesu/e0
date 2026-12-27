//! 每个活动回合使用独立的 stdio 通道。只向拥有该回合的进程发中断。
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{OpenOptionsExt, PermissionsExt, symlink},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

fn locate() -> Result<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(path) = env::var_os("E0_CODEX_BIN") {
        let p = PathBuf::from(path);
        ensure!(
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

fn source_home() -> Result<PathBuf> {
    let path = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".codex")))
        .context("找不到 Codex 登录目录")?;
    Ok(path.canonicalize().unwrap_or(path))
}

/// 保留成员自己的会话、索引和上下文。仅在原生客户端运行时引用官方文件。
/// 不复制认证内容，不在用户的 Codex 会话库中创建 e0 线程。
struct Home {
    root: PathBuf,
    links: Vec<PathBuf>,
    _lock: File,
}

impl Home {
    fn attach(root: &Path) -> Result<Self> {
        let source = source_home()?;
        ensure!(root.is_absolute(), "原生会话目录必须使用绝对路径");
        fs::create_dir_all(root)?;
        ensure!(!root.is_symlink(), "原生会话目录不能是链接");
        let root = root.canonicalize()?;
        ensure!(
            root != source && !source.starts_with(&root) && !root.starts_with(&source),
            "不能使用官方客户端的原始会话目录"
        );
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(root.join("e0.lock"))?;
        lock.try_lock().context("成员会话正在使用中")?;
        let mut this = Self {
            root,
            links: vec![],
            _lock: lock,
        };
        // 独立目录内的钩子没有用户原始路径上的信任记录，不迁移信任。
        for name in [
            "config.toml",
            "AGENTS.override.md",
            "AGENTS.md",
            "rules",
            "agents",
            "skills",
            "plugins",
            "auth.json",
        ] {
            let target = source.join(name);
            let dest = this.root.join(name);
            if dest.is_symlink() {
                fs::remove_file(&dest)?;
            }
            ensure!(!dest.exists(), "成员运行目录已有非托管的 {name}，请先核对");
            if target.exists() {
                symlink(&target, &dest)?;
                this.links.push(dest);
            }
        }
        Ok(this)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        for link in self.links.iter().rev() {
            // 原生客户端若以原子替换刷新凭据，也不能让副本留在成员目录。
            if link.is_symlink()
                || (link.file_name().is_some_and(|n| n == "auth.json") && link.is_file())
            {
                let _ = fs::remove_file(link);
            }
        }
    }
}

pub(super) struct Server {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<Result<Value>>,
    backlog: VecDeque<Value>,
    id: u64,
    _home: Option<Home>,
}

impl Server {
    pub fn connect(root: Option<&Path>) -> Result<Self> {
        let home = root.map(Home::attach).transpose()?;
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
            "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
            "REX_BLOCK",
            "REX_SESSION",
            "REX_WINDOW",
            "ELECTRON_RUN_AS_NODE",
        ] {
            cmd.env_remove(name);
        }
        if let Some(h) = &home {
            cmd.env("CODEX_HOME", &h.root)
                .env("CODEX_SQLITE_HOME", &h.root);
        }
        // 不让项目里的相对路径影响客户端发现、认证或目录读取。
        cmd.current_dir("/");
        let mut child = cmd.spawn().context("无法启动 Codex App Server")?;
        let input = child.stdin.take();
        let pipe = child.stdout.take().context("无法读取 Codex 输出")?;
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
            child,
            input,
            output: rx,
            backlog: VecDeque::new(),
            id: 0,
            _home: home,
        };
        this.rpc("initialize",json!({"clientInfo":{"name":"e0_next","title":"e0 Next","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}))?;
        this.send(json!({"method":"initialized"}))?;
        Ok(this)
    }

    pub fn send(&mut self, payload: Value) -> Result<()> {
        let input = self.input.as_mut().context("Codex 通道已关闭")?;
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

    /// 短控制面请求有超时，执行回合没有固定的时长或用量限制。
    pub fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.request(method, params)?;
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let msg = self
                .read(deadline.saturating_duration_since(Instant::now()))?
                .with_context(|| format!("Codex {method} 等待超时"))?;
            if msg.get("method").is_none() && msg["id"] == id {
                if let Some(e) = msg.get("error") {
                    let message =
                        crate::db::redact(e["message"].as_str().unwrap_or("原生请求失败"));
                    bail!("Codex {method} [{}] {}", e["code"], message);
                }
                return msg.get("result").cloned().context("Codex 缺少响应结果");
            }
            if msg.get("id").is_some()
                && msg.get("method").is_some()
                && msg["method"] != "item/tool/call"
            {
                self.decline(&msg)?;
            } else {
                self.backlog.push_back(msg);
            }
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

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.input.take());
        // 先交由官方客户端落盘，再回收该回合专用的进程组。
        for _ in 0..50 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let group = self.child.id() as libc::pid_t;
        // SAFETY: process_group(0) 让子进程成为自己的组长；不使用调用者的进程组。
        unsafe {
            libc::killpg(group, libc::SIGTERM);
        }
        for _ in 0..25 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
        let _ = self.child.wait();
    }
}
