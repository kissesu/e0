//! 清单检查、合并队列和单次失败复现共用的离线命令沙箱。
use super::*;
use anyhow::bail;
use std::{
    fs,
    io::{Read, Seek},
    os::unix::{fs::symlink, process::CommandExt},
    path::PathBuf,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

pub(crate) struct Output {
    pub code: i32,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}
impl Output {
    pub(crate) fn success(&self) -> bool {
        self.code == 0
    }
    pub(crate) fn digest(&self) -> String {
        sha(format!(
            "{}:{}:{}",
            self.code,
            sha(&self.out),
            sha(&self.err)
        ))
    }
}

pub(crate) struct Replay<'a> {
    pub store: &'a Store,
    pub root: &'a Path,
    pub work: &'a Path,
    pub deps: Option<&'a Path>,
    pub cache: &'a Path,
    pub tree: &'a str,
    pub revision: &'a str,
}
impl Replay<'_> {
    pub(crate) fn perform(
        &self,
        dir: &str,
        bin: &str,
        args: &[&str],
        current: impl Fn() -> Result<()>,
    ) -> Result<Output> {
        // 命令和选项由宿主检查规则指定。隔离用户主目录、凭据、业务库及外部写入。
        let root = self.root.canonicalize()?;
        let home =
            PathBuf::from(std::env::var_os("HOME").context("没有用户目录")?).canonicalize()?;
        let cargo = home.join(".cargo");
        let go_modules = home.join("go/pkg/mod");
        let runtime = home.join(".rustup");
        let local = home.join(".local/bin");
        let node = local
            .join("node")
            .canonicalize()
            .ok()
            .filter(|p| p.is_file());
        // Cargo 按依赖源码的绝对路径判断是否重编。主目录随编译缓存固定，依赖只在首次检查时编译。
        let cache = self.cache.join("cargo");
        let lab = root.join("home");
        let sandbox = root.join("tmp");
        for path in [&cache, &lab, &sandbox] {
            fs::create_dir_all(path)?;
        }
        if !cache.join("registry").try_exists()? && cargo.join("registry").is_dir() {
            symlink(cargo.join("registry"), cache.join("registry"))?;
        }
        // 沙箱里 xcrun 用不了自己的缓存，经 /usr/bin 外壳调一次编译器或链接器要多花约 2 秒。
        // 宿主先查出工具链和 SDK，检查里直接调用。
        let (toolchain, sdk) = xcode()?;
        let tools = [
            toolchain,
            cargo.join("bin"),
            local,
            "/opt/homebrew/bin".into(),
            "/usr/local/bin".into(),
            "/usr/bin".into(),
            "/bin".into(),
            "/usr/sbin".into(),
            "/sbin".into(),
        ];
        let mut paths = vec![
            root.clone(),
            runtime.clone(),
            cargo.join("bin"),
            cargo.join("registry"),
            go_modules.clone(),
        ];
        if let Some(deps) = self.deps {
            paths.push(deps.to_owned());
        }
        if let Some(node) = node {
            if let Some(prefix) = node.parent().and_then(Path::parent) {
                paths.push(prefix.join("include/node"));
                if bin == "npm" {
                    paths.push(prefix.join("lib/node_modules/npm"));
                }
            }
            paths.push(node);
        }
        if Path::new(bin).is_absolute() {
            paths.push(bin.into());
        }
        // 两个 Electron 调试端口和一个手机替身端口。只在桌面测试里开放这三个空闲回环端口。
        let mut listeners = vec![];
        let mut ports = vec![];
        if dir == "desktop" && args.first() == Some(&"node_modules/tsx/dist/cli.mjs") {
            for _ in 0..3 {
                let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
                ports.push(listener.local_addr()?.port());
                listeners.push(listener);
            }
        }
        let scope = crate::kernel::sandbox::Sandbox::cached_replay(
            &root,
            &self.work.join(dir),
            &self.store.root,
            &paths,
            Some(self.cache),
            &ports,
        )?;
        let mut out = tempfile::tempfile_in(&root)?;
        let mut err = tempfile::tempfile_in(&root)?;
        let mut cmd = scope.command();
        cmd.arg(format!(
            "PATH={}",
            std::env::join_paths(tools)?
                .to_str()
                .context("复跑路径编码无效")?
        ))
        .arg(format!("HOME={}", lab.display()))
        .arg(format!("TMPDIR={}", sandbox.display()))
        .arg(format!("CARGO_HOME={}", cache.display()))
        .arg(format!("GOMODCACHE={}", go_modules.display()))
        .arg("GOPROXY=off")
        .arg(format!("RUSTUP_HOME={}", runtime.display()))
        .arg(format!("SDKROOT={}", sdk.display()))
        .args([
            "CARGO_BUILD_JOBS=3",
            "RUST_TEST_THREADS=2",
            "CARGO_NET_OFFLINE=true",
            "E0_BACKGROUND_TEST=1",
        ])
        .arg(format!("E0_SOURCE_TREE={}", self.tree))
        .arg(format!("E0_SOURCE_COMMIT={}", self.revision))
        .arg(format!(
            "CLANG_MODULE_CACHE_PATH={}",
            root.join("clang").display()
        ))
        .arg(format!(
            "SWIFT_MODULECACHE_PATH={}",
            root.join("swift").display()
        ));
        if self.work.join("current.icns").is_file() {
            cmd.arg(format!(
                "E0_REUSE_APP_ICON={}",
                self.work.join("current.icns").display()
            ));
        }
        cmd.arg(format!("CARGO_TARGET_DIR={}", self.cache.display()));
        if args.last().is_some_and(|s| s.ends_with("-screen.ts")) {
            cmd.arg(format!("E0_SCREENS={}", root.join("screens").display()));
        }
        if bin == "cargo" || dir == "desktop" {
            cmd.arg(format!("E0_REPLAY_TMP={}", sandbox.display()));
        }
        if !ports.is_empty() {
            cmd.arg(format!(
                "E0_TEST_PORTS={}",
                ports
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        cmd.arg(bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(err.try_clone()?)
            .process_group(0);
        current()?;
        drop(listeners);
        let mut child = cmd.spawn()?;
        let start = Instant::now();
        let code = loop {
            if let Some(status) = child.try_wait()? {
                break status.code().unwrap_or(-1);
            }
            if start.elapsed() > Duration::from_secs(1200) || current().is_err() {
                // SAFETY: 只停止刚用独立进程组启动且尚未回收的本次复跑。
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.wait();
                bail!("处理依据已变更、宿主停止或命令超时");
            }
            thread::sleep(Duration::from_millis(250));
        };
        let read = |file: &mut fs::File| -> Result<Vec<u8>> {
            file.rewind()?;
            let mut bytes = vec![];
            file.take(16 * 1024 * 1024).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        Ok(Output {
            code,
            out: read(&mut out)?,
            err: read(&mut err)?,
        })
    }
}

fn xcode() -> Result<(PathBuf, PathBuf)> {
    let find = |args: &[&str]| -> Result<PathBuf> {
        let out = std::process::Command::new("/usr/bin/xcrun")
            .args(args)
            .output()?;
        ensure!(out.status.success(), "找不到 Xcode 命令行工具");
        Ok(PathBuf::from(String::from_utf8(out.stdout)?.trim_end()))
    };
    let cc = find(&["--find", "cc"])?;
    Ok((
        cc.parent().context("编译器路径无效")?.to_owned(),
        find(&["--show-sdk-path"])?,
    ))
}

// 单次失败的复现只读已授权源码的 main。在临时副本跑同一条宿主具名检查，绕开失败结果缓存。
pub(super) fn replay_issue(
    store: &Store,
    row: &Value,
    current: &impl Fn() -> Result<()>,
) -> Result<Value> {
    use crate::checklist::{check, preflight};
    let spec = parsed(required(row, "spec")?);
    let source = source::authorized(store, row)?;
    let commit = environment::git(
        &source,
        &["rev-parse", "--verify", "refs/heads/main^{commit}"],
    )?;
    let dir = preflight::workspace()?;
    let work = dir.path().join("code");
    fs::create_dir(&work)?;
    source::archive(&source, &commit, &work)?;
    let desktop = check::needs_desktop(&spec);
    ensure!(preflight::probe(store, desktop).is_none(), "复现环境未就绪");
    let project = json!({"source":source});
    let deps = desktop
        .then(|| check::dependencies(&project, &work))
        .transpose()?;
    let cache = check::build_cache(store, &project, "problem")?;
    check::mount(&work, &cache, deps.as_deref())?;
    let run = Replay {
        store,
        root: dir.path(),
        work: &work,
        cache: &cache,
        deps: deps.as_deref(),
        tree: &commit,
        revision: &commit,
    };
    let mut result = check::targeted(&run, &spec, current)?;
    ensure!(
        environment::git(
            &source,
            &["rev-parse", "--verify", "refs/heads/main^{commit}"]
        )? == commit,
        "主线已改变"
    );
    result["commit"] = commit.into();
    Ok(result)
}
