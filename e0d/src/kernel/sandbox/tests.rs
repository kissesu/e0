//! 默认用临时数据与本机回环连接验证。依赖本机图形会话、Docker 和 Xcode 的验收显式运行。
use super::*;
use std::{
    os::unix::fs::symlink,
    process::{Output, Stdio},
};

fn fixture() -> Result<(TempDir, Request)> {
    let root = tempfile::tempdir()?;
    let dir = root.path().canonicalize()?;
    let store = dir.join("资料");
    let req = Request {
        home: store.join("身份"),
        cwd: store.join("工作区 'A'"),
        deny_roots: vec![store.clone()],
        readable_roots: vec![store.join("只读")],
        writable_roots: vec![dir.join("授权目录")],
        network: true,
        ..Default::default()
    };
    for path in [
        &req.home,
        &req.cwd,
        &req.readable_roots[0],
        &req.writable_roots[0],
    ] {
        fs::create_dir_all(path)?;
    }
    fs::write(store.join("记录"), "内部")?;
    fs::write(req.home.join("auth.json"), "合成身份")?;
    fs::write(req.readable_roots[0].join("材料"), "允许读取")?;
    symlink(&req.home, req.cwd.join("身份链接"))?;
    symlink(dir, req.cwd.join("外部"))?;
    Ok((root, req))
}

fn run(scope: &Sandbox, args: &[&str]) -> Result<Output> {
    Ok(scope.command().args(args).stdin(Stdio::null()).output()?)
}

fn passes(scope: &Sandbox, args: &[&str]) -> Result<()> {
    let output = run(scope, args)?;
    ensure!(
        output.status.success(),
        "{} 失败 {:?}，{}",
        args[0],
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

fn blocked(scope: &Sandbox, args: &[&str]) -> Result<()> {
    let output = run(scope, args)?;
    let code = output.status.code().context("探针异常退出")?;
    ensure!(
        code != 0 && !(125..=127).contains(&code),
        "未确认拦截 {args:?}，退出码 {code}"
    );
    Ok(())
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
fn mounts_are_scoped_and_children_cannot_reopen_secrets() -> Result<()> {
    let (tmp, req) = fixture()?;
    let scope = Sandbox::member(&req, false)?;
    let output = scope
        .command()
        .env("E0_SECRET_SENTINEL", "不可继承")
        .args([
            "/bin/zsh",
            "-fc",
            r#"set -e
        [[ -z $E0_SECRET_SENTINEL_NAME && -z $E0_SECRET_SENTINEL ]]
        print 工作区 > 标记
        print 授权 > "$1/标记"
        print 临时 > "$TMPDIR/标记"
        cat ../只读/材料"#,
            "e0",
            string(&req.writable_roots[0])?,
        ])
        .output()?;
    assert_eq!(std::str::from_utf8(&output.stdout)?, "允许读取");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for path in [&req.cwd, &req.writable_roots[0], &scope.tmp()] {
        assert!(path.join("标记").is_file());
    }
    for script in [
        "cat ../记录",
        "cat 身份链接/auth.json",
        "touch ../只读/改写",
        "touch 外部/改写",
        "ln ../记录 副本",
        "mv ../只读/材料 文件",
        "/bin/sh -c 'echo 写入 > 外部/改写'",
        "cat $TMPDIR/../policy.sb",
        "echo 替换 > $TMPDIR/../policy.sb",
        "echo 伪造 > $TMPDIR/../environments.toml",
    ] {
        blocked(&scope, &["/bin/zsh", "-fc", script])?;
    }
    assert!(!tmp.path().join("改写").exists());
    let other = Sandbox::member(&req, false)?;
    blocked(&other, &["/bin/cat", string(&scope.tmp().join("标记"))?])?;
    let profile = PathBuf::from(&scope.argv[1]);
    fs::write(&profile, "(version 1)(无效规则)")?;
    blocked(&scope, &["/usr/bin/touch", "不应执行"])?;
    assert!(!req.cwd.join("不应执行").exists());
    drop(scope);
    assert!(!profile.exists());
    Ok(())
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要在外层核对联网与离线")]
fn online_loopback_and_offline_study_use_the_same_launcher() -> Result<()> {
    let (_tmp, mut req) = fixture()?;
    let online = Sandbox::member(&req, false)?;
    let net = [
        "/usr/bin/perl",
        "-MIO::Socket::INET",
        "-e",
        r#"
        alarm 5;
        my $s=IO::Socket::INET->new(LocalAddr=>'127.0.0.1',Listen=>1) or exit 2;
        my $c=IO::Socket::INET->new(PeerAddr=>'127.0.0.1',PeerPort=>$s->sockport) or exit 3;
        $s->accept or exit 4;"#,
    ];
    passes(&online, &net)?;
    assert!(Sandbox::member(&req, true).is_err());
    req.network = false;
    req.runtimes.docker = true;
    assert!(Sandbox::member(&req, true).is_err());
    req.runtimes = Runtimes::default();
    let offline = Sandbox::member(&req, true)?;
    blocked(&offline, &net)?;
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port().to_string();
    let client = ["/usr/bin/nc", "-z", "-w", "2", "127.0.0.1", &port];
    passes(&online, &client)?;
    blocked(&offline, &client)?;
    assert_eq!(offline.argv[0], online.argv[0]);
    Ok(())
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
fn member_executor_is_file_only_and_coordinator_cannot_edit() -> Result<()> {
    let (_tmp, req) = fixture()?;
    fs::write(req.cwd.join("文件"), "允许读取\n")?;
    for role in ["en", "co"] {
        let mut scope = Sandbox::member(&req, false)?;
        // 只替换客户端程序。用内建读写核对文件权限，再试验它能否启动外部命令。
        let config = fs::read_to_string(scope.codex(Path::new("/bin/zsh"), Some(role))?)?;
        let args: Vec<String> = serde_json::from_str(
            config
                .lines()
                .find_map(|s| s.strip_prefix("args = "))
                .unwrap(),
        )?;
        scope.argv[1] = args[0].clone();
        passes(
            &scope,
            &[
                "/bin/zsh",
                "-fc",
                "read input < 文件 && [[ $input == 允许读取 ]]",
            ],
        )?;
        let write = ["/bin/zsh", "-fc", "print 内容 > 编辑"];
        if role == "co" {
            blocked(&scope, &write)?;
            blocked(&scope, &["/bin/zsh", "-fc", "print 新建 > 额外"])?;
            blocked(
                &scope,
                &[
                    "/bin/zsh",
                    "-fc",
                    "print 新建 > \"$1/额外\"",
                    "e0",
                    string(&req.writable_roots[0])?,
                ],
            )?;
            assert_eq!(fs::read_to_string(req.cwd.join("编辑"))?, "内容\n");
        } else {
            passes(&scope, &write)?
        }
        let out = run(&scope, &["/bin/zsh", "-fc", "exec /usr/bin/touch 不可执行"])?;
        assert!(!out.status.success());
        assert!(!req.cwd.join("不可执行").exists());
    }
    Ok(())
}

#[test]
fn stale_command_files_cannot_block_startup_and_are_retried() -> Result<()> {
    let data = tempfile::tempdir()?;
    let store = db::Store::create(data.path())?;
    let previous = tempfile::Builder::new()
        .prefix("e0-command-")
        .tempdir_in(temporary_root())?;
    let mark = previous.path().join(owner_marker(&store.root));
    fs::File::create_new(&mark)?;
    let dir = previous.path().join("tmp");
    fs::create_dir(&dir)?;
    fs::write(dir.join("只读缓存"), b"e0")?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500))?;
    let started = crate::runtime::Runtime::new(store, PathBuf::new());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    let service = started?;
    assert!(mark.is_file());
    recover(&service.store.root)?;
    assert!(!previous.path().exists());
    Ok(())
}

#[test]
fn invalid_mounts_do_not_start_a_session() -> Result<()> {
    let (_tmp, mut req) = fixture()?;
    for path in [
        req.home.clone(),
        req.cwd.join("身份链接"),
        req.deny_roots[0].clone(),
        req.readable_roots[0].clone(),
        "/private/tmp".into(),
        owner()?,
    ] {
        req.writable_roots = vec![path];
        assert!(Sandbox::member(&req, false).is_err());
    }
    assert!(Runtimes::read(&json!({"runtimes":{"docker":"yes"}})).is_err());
    assert!(Runtimes::read(&json!({"runtimes":{"all":true}})).is_err());
    Ok(())
}

#[test]
#[ignore = "需要 macOS 桌面会话，实际触及受限服务，不读取剪贴板、密钥或屏幕内容"]
fn macos_service_denials() -> Result<()> {
    let (_tmp, req) = fixture()?;
    let scope = Sandbox::member(&req, false)?;
    let home = owner()?;
    for path in [home.clone(), home.join("Library/LaunchAgents")] {
        ensure!(path.is_dir(), "没有目标目录");
        let target = path.join(format!(".e0-test-{}", uuid::Uuid::new_v4()));
        let out = run(&scope, &["/usr/bin/touch", string(&target)?])?;
        if target.exists() {
            fs::remove_file(&target)?;
            anyhow::bail!("授权外写入成功");
        }
        ensure!(
            String::from_utf8_lossy(&out.stderr).contains("Operation not permitted"),
            "未确认拒写"
        );
    }
    for path in [
        ".codex",
        ".claude",
        ".ssh",
        "Library/Keychains",
        "Library/Application Support/e0",
    ] {
        let path = home.join(path);
        if path.is_dir() {
            let out = run(&scope, &["/usr/bin/stat", "-f", "%p", string(&path)?])?;
            ensure!(
                !out.status.success()
                    && String::from_utf8_lossy(&out.stderr).contains("Operation not permitted"),
                "受保护目录未拒读 {}",
                path.display()
            );
        }
    }
    let label = format!("local.e0.sandbox.{}", uuid::Uuid::new_v4());
    for args in [
        &[
            "/usr/bin/security",
            "show-keychain-info",
            string(&home.join("Library/Keychains/login.keychain-db"))?,
        ][..],
        &["/bin/zsh", "-fc", "/usr/bin/pbpaste >/dev/null"],
        &["/usr/bin/open", "-g", "-a", "Calculator"],
        &["/usr/bin/open", "-g", "https://example.invalid/"],
        &[
            "/usr/bin/osascript",
            "-e",
            r#"tell application "Finder" to count windows"#,
        ],
        &[
            "/bin/launchctl",
            "submit",
            "-l",
            &label,
            "--",
            "/usr/bin/true",
        ],
    ] {
        blocked(&scope, args)?;
    }
    let shot = run(&scope, &["/usr/sbin/screencapture", "-x", "/dev/null"])?;
    ensure!(
        !shot.status.success()
            && String::from_utf8_lossy(&shot.stderr)
                .contains("could not create image from display"),
        "未确认系统拒绝截屏"
    );
    Ok(())
}

#[test]
#[ignore = "需要本机 Docker 服务及 Xcode，用只读查询核实正反两面"]
fn runtimes_are_separate_and_closed_by_default() -> Result<()> {
    let (_tmp, mut req) = fixture()?;
    let docker = ["docker", "version", "--format", "{{.Server.Version}}"];
    let ios = [
        "/usr/bin/xcrun",
        "simctl",
        "list",
        "devices",
        "available",
        "--json",
    ];
    req.runtimes.docker = true;
    let discovery = Sandbox::member(&req, false)?;
    let socket = discovery
        .argv
        .iter()
        .find_map(|arg| arg.strip_prefix("DOCKER_HOST=unix://"))
        .context("未发现本机 Docker 套接字")?;
    // CLI 在关闭时没有 DOCKER_HOST。还需用已知的真实路径证明内核拒绝直连。
    let direct = [
        "/usr/bin/curl",
        "--fail",
        "--silent",
        "--max-time",
        "5",
        "--unix-socket",
        socket,
        "http://localhost/_ping",
    ];
    for ios_simulator in [false, true] {
        for enabled in [false, true] {
            req.runtimes = Runtimes {
                ios_simulator,
                docker: enabled,
            };
            let scope = Sandbox::member(&req, false)?;
            if enabled {
                passes(&scope, &docker)?;
                let ping = run(&scope, &direct)?;
                ensure!(
                    ping.status.success() && ping.stdout == b"OK",
                    "未能连接 Docker 服务"
                );
            } else {
                blocked(&scope, &docker)?;
                blocked(&scope, &direct)?;
            }
            if ios_simulator {
                passes(&scope, &ios)?
            } else {
                blocked(&scope, &ios)?
            }
        }
    }
    Ok(())
}

fn desktop() -> Result<PathBuf> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../desktop")
        .canonicalize()?)
}

#[test]
#[ignore = "需要桌面会话、Chrome 和已安装的桌面依赖"]
fn chrome_and_electron_render_in_the_member_sandbox() -> Result<()> {
    let (_tmp, req) = fixture()?;
    let scope = Sandbox::member(&req, false)?;
    let desktop = desktop()?;
    passes(
        &scope,
        &[
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "--no-sandbox",
            "--headless",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
            "--disable-default-apps",
            "--disable-breakpad",
            "--disable-crashpad-for-testing",
            "--disable-features=MediaRouter",
            "--password-store=basic",
            "--use-mock-keychain",
            &format!("--user-data-dir={}", req.cwd.join("chrome-user").display()),
            "--window-size=640,480",
            &format!("--screenshot={}", req.cwd.join("chrome.png").display()),
            r#"data:text/html,<body style="background:teal;color:white"><h1>e0</h1>"#,
        ],
    )?;
    fs::create_dir(req.cwd.join("electron-user"))?;
    let output = run(
        &scope,
        &[
            string(
                &desktop.join("node_modules/electron/dist/Electron.app/Contents/MacOS/Electron"),
            )?,
            "--no-sandbox",
            "--no-first-run",
            "--disable-crashpad-for-testing",
            "--disable-breakpad",
            string(&desktop.join("tests/fixtures/sandbox-offscreen.cjs"))?,
        ],
    )?;
    ensure!(
        output.status.success(),
        "Electron 渲染失败，{}",
        String::from_utf8_lossy(&output.stderr)
    );
    println!("{}", std::str::from_utf8(&output.stdout)?.trim());
    for name in ["chrome.png", "electron.png"] {
        let png = fs::read(req.cwd.join(name))?;
        assert!(png.len() > 1000 && png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let width = u32::from_be_bytes(png[16..20].try_into()?);
        let height = u32::from_be_bytes(png[20..24].try_into()?);
        assert_eq!(width * 3, height * 4);
        assert!(width >= 640);
        println!("{name} {width}×{height}，{} 字节", png.len());
    }
    Ok(())
}

#[test]
#[ignore = "先在 desktop 运行 node scripts/build.mjs，再在 e0 沙箱里运行真实浏览器界面测试"]
fn frontend_in_member_sandbox() -> Result<()> {
    let (_tmp, req) = fixture()?;
    let scope = Sandbox::member(&req, false)?;
    let status = scope
        .command()
        .args([
            "/bin/zsh",
            "-fc",
            r#"cd -- "$1" && exec node node_modules/tsx/dist/cli.mjs --test --test-concurrency=1 \
        tests/{cards,monitor-renderer,renderer,research-ui,scene,turns}.test.ts"#,
            "e0",
            string(&desktop()?)?,
        ])
        .stdin(Stdio::null())
        .status()?;
    ensure!(status.success(), "界面测试失败");
    Ok(())
}

#[test]
#[ignore = "需要本机两家客户端和桌面依赖，使用本地固定响应，不访问个人账号"]
fn official_clients_with_local_model_fixtures() -> Result<()> {
    use crate::kernel::native_policy::Policy;
    for client in ["codex", "claude"] {
        let (_tmp, mut req) = fixture()?;
        req.ephemeral = true;
        let policy = Policy::new(&req, false)?;
        let mut input = serde_json::to_value(&req)?;
        if client == "codex" {
            let binary = env::split_paths(&env::var_os("PATH").context("没有命令搜索路径")?)
                .map(|p| p.join("codex"))
                .find(|p| p.is_absolute() && p.is_file())
                .context("没有 Codex")?;
            symlink(
                policy.sandbox.codex(&binary, None)?,
                req.home.join("environments.toml"),
            )?;
        } else {
            input["cli"] = json!(crate::claude::official()?);
            input["command_sandbox"] = policy.sandbox.claude();
        }
        let data = json!({"client":client,"req":input,"settings":policy.settings(""),
            "params":policy.thread_params(&req,"gpt-5.5","low",&["probe".to_string()])?});
        let status = Command::new("node")
            .arg(desktop()?.join("tests/fixtures/sandbox-clients.mjs"))
            .env_clear()
            .env("PATH", env::var_os("PATH").unwrap_or_default())
            .env("HOME", &req.home)
            .env("E0_TEST_SCOPE", data.to_string())
            .stdin(Stdio::null())
            .current_dir(&req.home)
            .status()?;
        ensure!(status.success(), "{client} 的固定响应验收失败");
    }
    Ok(())
}

#[test]
fn release_only_cleans_the_registered_idle_command_directory() -> Result<()> {
    let data = tempfile::tempdir()?;
    let other = tempfile::tempdir()?;
    let root = data.path().canonicalize()?;
    let command = tempfile::Builder::new()
        .prefix("e0-command-")
        .tempdir_in(temporary_root())?;
    let path = command.path();
    fs::File::create_new(path.join(owner_marker(&root)))?;
    fs::create_dir(path.join("tmp"))?;
    assert!(!release(other.path(), path)?);
    let lease = fs::File::open(path)?;
    lease.try_lock()?;
    assert!(!release(&root, path)?);
    assert!(path.is_dir());
    drop(lease);
    assert!(release(&root, path)?);
    assert!(!path.exists());
    assert!(release(&root, path)?);
    Ok(())
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要独立的外层复跑沙箱")]
fn desktop_checks_can_reach_their_own_loopback_fixture_only() -> Result<()> {
    let (dir, req) = fixture()?;
    let store = &req.deny_roots[0];
    let root = dir.path().join("复跑");
    fs::create_dir(&root)?;
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let scope = Sandbox::cached_replay(&root, &root, store, &[], None, &[port])?;
    let assigned = port.to_string();
    drop(listener);
    let local = [
        "/usr/bin/perl",
        "-MIO::Socket::INET",
        "-e",
        r#"
        alarm 4;
        my $s=IO::Socket::INET->new(LocalAddr=>'127.0.0.1',LocalPort=>$ARGV[0],ReuseAddr=>1,Listen=>1) or die "无法监听 $!";
        my $c=IO::Socket::INET->new(PeerAddr=>'127.0.0.1',PeerPort=>$s->sockport) or die "无法连接 $!";
        $s->accept or exit 4;"#,
        &assigned,
    ];
    passes(&scope, &local)?;
    let other = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = other.local_addr()?.port().to_string();
    blocked(
        &scope,
        &["/usr/bin/nc", "-z", "-w", "1", "127.0.0.1", &port],
    )?;
    let plain = Sandbox::replay(&root, &root, store, &[])?;
    blocked(&plain, &local)?;
    Ok(())
}
