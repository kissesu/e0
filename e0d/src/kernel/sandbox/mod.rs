//! 每个回合持有一份宿主生成的规则和独立临时目录。客户端与 MCP 不继承此沙箱。
use crate::{
    db,
    native::{Request, home},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env, fs,
    os::unix::fs::{FileTypeExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
};
use tempfile::TempDir;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runtimes {
    pub ios_simulator: bool,
    pub docker: bool,
}

impl Runtimes {
    pub fn read(grant: &Value) -> Result<Self> {
        grant
            .get("runtimes")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .context("运行环境授权格式无效")
            .map(Option::unwrap_or_default)
    }

    pub(crate) fn for_goal(goal: &str, grant: &Value) -> Result<Self> {
        let runtimes = Self::read(grant)?;
        ensure!(
            !goal.is_empty() || runtimes == Self::default(),
            "运行环境只能按目标开启"
        );
        Ok(runtimes)
    }

    pub fn label(self) -> &'static str {
        match (self.ios_simulator, self.docker) {
            (true, true) => "iOS 模拟器、Docker",
            (true, false) => "iOS 模拟器",
            (false, true) => "Docker",
            _ => "全部关闭",
        }
    }

    pub fn expands(self, before: Self) -> bool {
        self.ios_simulator && !before.ios_simulator || self.docker && !before.docker
    }
}

fn absolute(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "沙箱路径必须是绝对路径");
    let actual = path
        .canonicalize()
        .with_context(|| format!("无法读取授权路径 {}", path.display()))?;
    ensure!(actual.is_dir(), "沙箱授权路径必须是目录");
    Ok(actual)
}

fn string(path: &Path) -> Result<&str> {
    path.to_str().context("沙箱路径编码无效")
}

fn quote(path: &Path) -> Result<String> {
    Ok(serde_json::to_string(string(path)?)?)
}

#[cfg(target_os = "macos")]
fn base_rules() -> Result<String> {
    // Chromium 用系统的用户临时目录处理进程间握手，忽略应用传入的 TMPDIR。
    let mut buf = [0u8; libc::PATH_MAX as usize];
    // SAFETY: 传入可写缓冲区的真实长度。confstr 的返回长度包含末尾的空字符。
    let size = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    ensure!(
        (2..=buf.len()).contains(&size),
        "无法核对图形进程的用户临时目录"
    );
    let temp = absolute(Path::new(std::str::from_utf8(&buf[..size - 1])?))?;
    let mut rules = String::from(include_str!("base.sb"));
    rules.push_str(&format!("(define user-temp (subpath {}))\n", quote(&temp)?));
    rules.push_str(include_str!("gui.sb"));
    Ok(rules)
}

#[cfg(not(target_os = "macos"))]
fn base_rules() -> Result<String> {
    anyhow::bail!("当前系统不支持 e0 命令沙箱")
}

pub(crate) fn launcher() -> Result<PathBuf> {
    #[cfg(debug_assertions)]
    let file = Path::new(env!("OUT_DIR")).join("e0-sandbox");
    #[cfg(not(debug_assertions))]
    let file = env::current_exe()?
        .parent()
        .context("缺少应用资源目录")?
        .join("runtime/e0-sandbox");
    Ok(file)
}

// e0d 启动时用同一启动器验证基础规则。只缓存不含本回合目录和授权的部分，失败也保留原始原因。
pub(crate) fn rules() -> Result<&'static str> {
    static RULES: LazyLock<Result<String>> = LazyLock::new(|| {
        let rules = base_rules()?;
        #[cfg(not(e0_replay_tests))]
        let result = {
            let dir = temporary_root();
            let probe = Sandbox::prepare(
                dir,
                dir.to_owned(),
                vec![],
                BTreeSet::new(),
                format!("{rules}(allow file-read*)\n"),
                vec![],
            )?;
            probe
                .command()
                .args([&probe.argv[0], "--probe", &probe.argv[1]])
                .output()
        };
        // 离线复跑已在 e0 沙箱中，只验证外层拒读。协议替身不再套一层沙箱。
        #[cfg(e0_replay_tests)]
        let result = Command::new(launcher()?)
            .args(["--probe", "/Users"])
            .output();
        let result = result.context("无法启动 e0 命令沙箱")?;
        ensure!(
            result.status.success(),
            "e0 命令沙箱自检失败（{}）。{}",
            result.status,
            String::from_utf8_lossy(&result.stderr).trim()
        );
        Ok(rules)
    });
    RULES.as_deref().map_err(|err| anyhow::anyhow!("{err:#}"))
}

/// 除客户端的自定义身份目录，还保护默认身份、密钥与本机应用数据。链接本身和真实位置均拒读。
fn protected(user: &Path) -> Result<BTreeSet<PathBuf>> {
    let mut paths = BTreeSet::new();
    for source in home::sources()? {
        paths.insert(source.clone());
        for name in [
            "auth.json",
            "config.toml",
            "sessions",
            "archived_sessions",
            "history.jsonl",
            ".credentials.json",
            "projects",
            "log",
            "logs",
        ] {
            let file = source.join(name);
            if file.is_symlink() {
                paths.insert(file.canonicalize().context("客户端身份链接无效")?);
            }
        }
    }
    let defaults = [
        ".codex",
        ".claude",
        ".claude.json",
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".kube",
        ".config/gcloud",
        ".config/gh",
        ".docker",
        ".orbstack",
        ".npmrc",
        ".netrc",
        ".git-credentials",
        ".cargo/credentials",
        ".cargo/credentials.toml",
        "Library/Keychains",
        "Library/Application Support/e0-backups",
        "Library/LaunchAgents",
        "Library/Application Support/com.apple.TCC",
        "Library/Developer/CoreSimulator",
    ]
    .into_iter()
    .map(|name| user.join(name));
    // 身份目录可能是链接，同时保留用户配置的原路径。
    let custom = ["CODEX_HOME", "CODEX_SQLITE_HOME", "CLAUDE_CONFIG_DIR"]
        .into_iter()
        .filter_map(env::var_os)
        .map(PathBuf::from);
    for file in defaults.chain(custom) {
        if let Ok(actual) = file.canonicalize() {
            paths.insert(actual);
        }
        paths.insert(file);
    }
    paths.insert("/Library/LaunchAgents".into());
    paths.insert("/Library/LaunchDaemons".into());
    paths.insert("/Library/Keychains".into());
    paths.insert("/Library/Application Support/com.apple.TCC".into());
    paths.insert("/private/var/run/docker.sock".into());
    Ok(paths)
}

fn owner() -> Result<PathBuf> {
    let user = PathBuf::from(env::var_os("HOME").context("找不到用户目录")?);
    ensure!(user.is_absolute(), "用户目录必须是绝对路径");
    Ok(user.canonicalize().unwrap_or(user))
}

fn data(user: &Path) -> PathBuf {
    let path = user.join("Library/Application Support/e0");
    path.canonicalize().unwrap_or(path)
}

pub(crate) fn check_watch(path: &Path, actual: &Path) -> Result<()> {
    ensure!(
        !protected(&owner()?)?
            .iter()
            .any(|p| path.starts_with(p) || actual.starts_with(p)),
        "不能关注此私有文件"
    );
    Ok(())
}

pub(super) fn check_grants(roots: &[PathBuf]) -> Result<()> {
    if roots.is_empty() {
        return Ok(());
    }
    let user = owner()?;
    let mut blocked = protected(&user)?;
    blocked.insert(data(&user));
    for root in roots {
        ensure!(
            !blocked
                .iter()
                .any(|p| root.starts_with(p) || p.starts_with(root))
                && !Path::new("/private/tmp").starts_with(root)
                && !root
                    .as_os_str()
                    .as_encoded_bytes()
                    .starts_with(b"/private/tmp/e0-command-"),
            "授权不能覆盖受保护的身份、配置或记录"
        );
    }
    Ok(())
}

pub(crate) fn temporary_root() -> &'static Path {
    #[cfg(e0_replay_tests)]
    return Path::new(env!("E0_REPLAY_TMP"));
    #[cfg(not(e0_replay_tests))]
    Path::new("/private/tmp")
}

fn owner_marker(data: &Path) -> String {
    format!(".e0-{}", db::sha(data.as_os_str().as_encoded_bytes()))
}

/// 原生进程已回收。只清理带有本资料库标记且无人持锁的目录，其他实例与在途回合不受影响。
pub(crate) fn recover(data: &Path) -> Result<()> {
    for entry in fs::read_dir(temporary_root())?.flatten() {
        if entry
            .file_name()
            .as_encoded_bytes()
            .starts_with(b"e0-command-")
            && entry.file_type().is_ok_and(|t| t.is_dir())
            && let Err(error) = release(data, &entry.path())
        {
            eprintln!("上次回合的临时目录未能清理，下次启动时重试。{error}");
        }
    }
    Ok(())
}

// 清单回收只处理指定目录，不扫描或回收其他回合。
pub(crate) fn release(data: &Path, path: &Path) -> Result<bool> {
    if !path.try_exists()? {
        return Ok(true);
    }
    let marker = owner_marker(&absolute(data)?);
    if path.parent() != Some(temporary_root())
        || !path.symlink_metadata()?.is_dir()
        || !path
            .file_name()
            .is_some_and(|s| s.as_encoded_bytes().starts_with(b"e0-command-"))
        || !path
            .join(marker)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file())
    {
        return Ok(false);
    }
    let lease = fs::File::open(path)?;
    match lease.try_lock() {
        Err(fs::TryLockError::WouldBlock) => return Ok(false),
        Err(error) => return Err(error.into()),
        Ok(()) => {}
    }
    // 先清理命令可写的临时内容。只读缓存清理失败时保留实例标记，下次启动再试。
    if let Err(e) = fs::remove_dir_all(path.join("tmp"))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(e.into());
    }
    fs::remove_dir_all(path)?;
    Ok(true)
}

pub(crate) struct Sandbox {
    pub cwd: PathBuf,
    pub protected: BTreeSet<PathBuf>,
    pub digest: String,
    pub argv: Vec<String>,
    files: TempDir,
    _lease: fs::File,
}

impl Sandbox {
    pub fn member(req: &Request, isolated: bool) -> Result<Self> {
        let user = owner()?;
        let mut sensitive = protected(&user)?;
        sensitive.insert(absolute(&req.home)?);
        let deny = req
            .deny_roots
            .iter()
            .map(|p| absolute(p))
            .collect::<Result<Vec<_>>>()?;
        // 正式数据根由宿主按回合重新开放工作材料。其他实例没有它的挂载权限。
        if !deny.contains(&data(&user)) {
            sensitive.insert(data(&user));
        }
        let cwd = absolute(&req.cwd)?;
        let mut roots = Vec::new();
        let mut reads = Vec::new();
        // 数据根内只按本次挂载重新开放工作目录、草稿和材料。身份目录永不重新开放。
        for (path, write) in req
            .readable_roots
            .iter()
            .map(|p| (p, false))
            .chain(std::iter::once((&cwd, true)))
            .chain(req.writable_roots.iter().map(|p| (p, true)))
        {
            let actual = absolute(path)?;
            ensure!(
                !sensitive
                    .iter()
                    .any(|p| actual.starts_with(p) || p.starts_with(&actual))
                    && !deny.iter().any(|p| p.starts_with(&actual))
                    && !Path::new("/private/tmp").starts_with(&actual)
                    && !string(&actual)?.starts_with("/private/tmp/e0-command-"),
                "授权路径覆盖受保护的配置、身份或记录"
            );
            if write {
                if !roots.contains(&actual) {
                    roots.push(actual);
                }
            } else {
                reads.push(actual);
            }
        }
        ensure!(
            !reads
                .iter()
                .any(|r| roots.iter().any(|w| w.starts_with(r) || r.starts_with(w))),
            "授权与只读范围交叠"
        );
        if isolated {
            ensure!(
                !req.network && req.runtimes == Runtimes::default(),
                "研究区命令必须离线且不能使用额外运行环境"
            );
        }
        let mut rules = rules()?.to_owned();
        rules.push_str(
            "(allow file-read*)\n(deny file-read* (regex #\"^/private/tmp/e0-check-\"))\n",
        );
        for path in &deny {
            rules.push_str(&format!("(deny file-read* (subpath {}))\n", quote(path)?));
        }
        for path in &reads {
            rules.push_str(&format!("(allow file-read* (subpath {}))\n", quote(path)?));
        }
        for path in &sensitive {
            rules.push_str(&format!(
                "(deny file-read* process-exec (subpath {}))\n",
                quote(path)?
            ));
        }
        if req.network {
            rules.push_str(include_str!("network.sb"));
        }
        let mut args = vec![];
        if req.runtimes.ios_simulator {
            rules.push_str("(allow mach-lookup (xpc-service-name \"com.apple.CoreSimulator.CoreSimulatorService\") (global-name \"com.apple.CoreSimulator.simdiskimaged\"))\n");
            rules.push_str(&format!(
                "(allow file-read* (subpath {}))\n",
                quote(&user.join("Library/Developer/CoreSimulator"))?
            ));
        }
        if req.runtimes.docker {
            // 只连接本地守护进程，不交出 Docker 身份、OrbStack 控制接口或任意 Unix 套接字。
            let mut host = None;
            for socket in [
                user.join(".docker/run/docker.sock"),
                user.join(".orbstack/run/docker.sock"),
                PathBuf::from("/private/var/run/docker.sock"),
            ] {
                let path = socket.canonicalize().unwrap_or(socket);
                if path.metadata().is_ok_and(|m| m.file_type().is_socket())
                    && path.ends_with("docker.sock")
                {
                    let name = quote(&path)?;
                    rules.push_str(&format!("(allow file-read* (literal {name}))\n(allow network-outbound (remote unix-socket (literal {name})))\n"));
                    host.get_or_insert(format!("DOCKER_HOST=unix://{}", string(&path)?));
                }
            }
            args.extend(host);
        }
        let mut dirs = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect::<Vec<_>>();
        dirs.extend([user.join(".local/bin"), user.join(".cargo/bin")]);
        dirs.extend(
            [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/usr/bin",
                "/bin",
                "/usr/sbin",
                "/sbin",
            ]
            .map(PathBuf::from),
        );
        args.push(format!(
            "PATH={}",
            env::join_paths(dirs)?
                .to_str()
                .context("命令搜索路径编码无效")?
        ));
        if !isolated {
            args.push(format!("HOME={}", string(&user)?));
        }
        let instance = deny
            .iter()
            .filter(|root| req.home.starts_with(root))
            .max_by_key(|p| p.components().count())
            .unwrap_or(&req.home);
        sensitive.extend(deny.iter().cloned());
        let mut sandbox = Self::prepare(instance, cwd, roots, sensitive, rules, args)?;
        if isolated {
            sandbox
                .argv
                .push(format!("HOME={}", string(&sandbox.tmp())?));
        }
        Ok(sandbox)
    }

    /// 宿主复跑不借用用户环境。只读编译工具、锁定依赖和系统库，只写候选副本及临时目录。
    pub(crate) fn replay(root: &Path, cwd: &Path, store: &Path, paths: &[PathBuf]) -> Result<Self> {
        Self::cached_replay(root, cwd, store, paths, None, &[])
    }

    pub(crate) fn cached_replay(
        root: &Path,
        cwd: &Path,
        store: &Path,
        paths: &[PathBuf],
        cache: Option<&Path>,
        ports: &[u16],
    ) -> Result<Self> {
        let root = absolute(root)?;
        let cwd = absolute(cwd)?;
        let store = absolute(store)?;
        ensure!(
            cwd.starts_with(&root) && !root.starts_with(&store) && !store.starts_with(&root),
            "复跑工作区不能与宿主数据交叉"
        );
        let mut rules = rules()?.to_owned();
        // Electron 的调试通道和手机测试的本地中转都由同一次桌面检查启动。
        for port in ports {
            rules.push_str(&format!(
                r#"
                (allow network-bind network-inbound (local ip "localhost:{port}"))
                (allow network-outbound (remote ip "localhost:{port}"))
            "#
            ));
        }
        // dyld 在装载共享缓存前会打开根目录。仅放开目录本身，不递归开放文件内容。
        rules.push_str("(allow file-read-metadata)\n(allow file-read-data (literal \"/\"))\n");
        for path in [
            "/usr",
            "/System",
            "/bin",
            "/sbin",
            "/Library",
            "/Applications",
            "/private/etc",
            "/private/var/db",
            "/dev",
            "/opt/homebrew",
        ]
        .map(PathBuf::from)
        .iter()
        .chain(paths)
        {
            let name = quote(&path.canonicalize().unwrap_or_else(|_| path.clone()))?;
            rules.push_str(&format!("(allow file-read* (subpath {name}))\n(allow file-read-metadata (path-ancestors {name}))\n"));
        }
        // Cargo 增量缓存与本地用量测试需要在副本内建立硬链接。源限于副本，目标还受写范围约束。
        rules.push_str(&format!("(allow file-link (subpath {}))\n", quote(&root)?));
        let mut deny = protected(&owner()?)?;
        deny.insert(store.clone());
        for path in &deny {
            rules.push_str(&format!(
                "(deny file-read* process-exec (subpath {}))\n",
                quote(path)?
            ));
        }
        let mut writes = vec![root];
        if let Some(cache) = cache {
            let cache = absolute(cache)?;
            ensure!(
                cache.starts_with(store.join("checks/build")),
                "编译缓存必须属于本宿主"
            );
            rules.push_str(&format!(
                "(allow file-link process-exec (subpath {}))\n",
                quote(&cache)?
            ));
            writes.push(cache);
        }
        Self::prepare(&store, cwd, writes, deny, rules, vec![])
    }

    fn prepare(
        instance: &Path,
        cwd: PathBuf,
        roots: Vec<PathBuf>,
        protected: BTreeSet<PathBuf>,
        mut rules: String,
        mut args: Vec<String>,
    ) -> Result<Self> {
        let launcher = launcher()?;
        let files = tempfile::Builder::new()
            .prefix("e0-command-")
            .tempdir_in(temporary_root())?;
        fs::set_permissions(files.path(), fs::Permissions::from_mode(0o700))?;
        let lease = fs::File::open(files.path())?;
        lease.try_lock()?;
        fs::File::create_new(files.path().join(owner_marker(instance)))?;
        let tmp = files.path().join("tmp");
        fs::create_dir(&tmp)?;
        fs::create_dir(tmp.join("codex"))?;
        let profile = files.path().join("policy.sb");
        // 其他回合的临时文件和本回合的策略、执行器配置均不可读写。
        rules.push_str("(deny file-read* file-write* (regex #\"^/private/tmp/e0-command-\"))\n");
        for path in roots.iter().chain([&tmp]) {
            let name = quote(path)?;
            rules.push_str(&format!(
                "(allow file-read* file-write* (subpath {name}))\n\
                (allow file-read-metadata (path-ancestors {name}))\n\
                (deny file-write-unlink (literal {name}))\n\
                (allow network-bind (local unix-socket (subpath {name})))\n\
                (allow network-outbound (remote unix-socket (subpath {name})))\n"
            ));
        }
        let digest = db::sha(&rules);
        fs::write(&profile, rules)?;
        let mut argv = vec![
            string(&launcher)?.to_owned(),
            string(&profile)?.to_owned(),
            string(&cwd)?.to_owned(),
            "LANG=en_US.UTF-8".into(),
            "SHELL=/bin/zsh".into(),
            format!("TMPDIR={}", string(&tmp)?),
            format!("XDG_CACHE_HOME={}/cache", string(&tmp)?),
            format!("DOCKER_CONFIG={}/docker", string(&tmp)?),
            format!("CODEX_HOME={}/codex", string(&tmp)?),
        ];
        argv.append(&mut args);
        Ok(Self {
            cwd,
            protected,
            digest,
            argv,
            files,
            _lease: lease,
        })
    }

    pub(crate) fn directory(&self) -> &Path {
        self.files.path()
    }

    fn tmp(&self) -> PathBuf {
        self.files.path().join("tmp")
    }

    pub fn command(&self) -> Command {
        let mut cmd = Command::new(&self.argv[0]);
        cmd.args(&self.argv[1..]).env_clear();
        cmd
    }

    pub fn claude(&self) -> Value {
        json!({"argv":self.argv,"protected":self.protected})
    }

    pub fn codex(&self, binary: &Path, role: Option<&str>) -> Result<PathBuf> {
        let mut args = self.argv[1..].to_vec();
        if let Some(role) = role {
            // exec-server 负责文件操作。即使原生客户端仍展示终端，也不能由它派生命令。
            let profile = self.files.path().join("executor.sb");
            let mut rules = fs::read_to_string(&args[0])?;
            rules.push_str(&format!("(deny process-fork process-exec)\n(allow process-exec (literal \"/usr/bin/env\") (literal {}))\n",quote(&binary.canonicalize()?)?));
            if role == "co" {
                rules.push_str("(deny file-write* (subpath \"/\"))\n");
                rules.push_str(&format!(
                    "(allow file-write* (subpath {}))\n",
                    quote(&self.tmp())?
                ));
            }
            fs::write(&profile, rules)?;
            args[0] = string(&profile)?.to_owned();
        }
        args.extend([
            string(binary)?.to_string(),
            "exec-server".into(),
            "--listen".into(),
            "stdio".into(),
        ]);
        let config = self.files.path().join("environments.toml");
        // local 只用于宿主侧的外接 MCP。线程和回合的唯一执行环境固定为 e0。
        fs::write(
            &config,
            format!(
                "default = \"e0\"\ninclude_local = true\n[[environments]]\nid = \"e0\"\nprogram = {}\nargs = {}\ncwd = {}\n",
                serde_json::to_string(&self.argv[0])?,
                serde_json::to_string(&args)?,
                quote(&self.cwd)?
            ),
        )?;
        Ok(config)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
