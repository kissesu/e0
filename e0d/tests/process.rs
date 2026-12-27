#![cfg(all(debug_assertions, target_os = "macos"))]
use anyhow::{Context, Result, ensure};
use e0d::{
    claude,
    db::sha,
    native::{self, Request},
};
use serde_json::Value;
use std::{
    env, fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

fn data(tmp: &Path) -> PathBuf {
    tmp.join("state")
}
fn ledger_dir(tmp: &Path, group: &str) -> PathBuf {
    data(tmp).join("native/.processes").join(group)
}
fn marker(tmp: &Path, group: &str) -> PathBuf {
    tmp.join(format!("{group}.pid"))
}
fn pids(tmp: &Path, group: &str) -> Result<[i32; 2]> {
    let keys: [i32; 2] = serde_json::from_slice(&fs::read(marker(tmp, group))?)?;
    ensure!(
        keys.iter().all(|v| *v > 1) && keys[0] != keys[1],
        "工具未返回两个独立进程"
    );
    Ok(keys)
}

fn alive(tmp: &Path, group: &str) -> Result<()> {
    for pid in pids(tmp, group)? {
        // 只核对本次替身主动返回的两个独立会话，不枚举其他进程。
        ensure!(
            unsafe { libc::getsid(pid) } == pid && unsafe { libc::getpgid(pid) } == pid,
            "工具未独立运行"
        );
    }
    Ok(())
}

fn gone(tmp: &Path, group: &str) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    for pid in pids(tmp, group)? {
        while unsafe { libc::kill(pid, 0) } == 0 {
            ensure!(Instant::now() < deadline, "本测试派生的工具未退出");
            thread::sleep(Duration::from_millis(15));
        }
        ensure!(
            std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH),
            "无法确认工具已退出"
        );
    }
    Ok(())
}

fn phase(tmp: &Path, group: &str, provider: &str, mode: &str) -> Result<()> {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let fixture = tests.join("process.cjs");
    let output = Command::new(env::current_exe()?)
        .args(["--exact", "isolated_client", "--nocapture"])
        .env_clear()
        .env("PATH", env::var_os("PATH").unwrap_or_default())
        .env("TMPDIR", tmp)
        .env("HOME", tmp.join("home"))
        .env("CODEX_HOME", tmp.join("account"))
        .env("CLAUDE_CONFIG_DIR", tmp.join("claude"))
        .env("E0_CODEX_BIN", tests.join("fixtures/codex.cjs"))
        .env("E0_CLAUDE_BRIDGE", &fixture)
        .env("E0_FIXTURE_MODULE", &fixture)
        .env("E0_PROCESS_ROOT", tmp)
        .env("E0_PROCESS_MARKER", marker(tmp, group))
        .env("E0_PROCESS_GROUP", group)
        .env("E0_PROCESS_PROVIDER", provider)
        .env("E0_PROCESS_MODE", mode)
        .output()?;
    ensure!(
        output.status.code() == Some(if mode == "中途退出" { 75 } else { 0 }),
        "替身阶段 {mode} 异常。{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[test]
fn isolated_client() -> Result<()> {
    let Some(dir) = env::var_os("E0_PROCESS_ROOT") else {
        return Ok(());
    };
    let tmp = Path::new(&dir);
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    ensure!(
        env::var_os("E0_CODEX_BIN").as_deref()
            == Some(tests.join("fixtures/codex.cjs").as_os_str())
            && env::var_os("E0_CLAUDE_BRIDGE").as_deref()
                == Some(tests.join("process.cjs").as_os_str()),
        "只能在测试专用替身中运行"
    );
    let group = env::var("E0_PROCESS_GROUP")?;
    let mode = env::var("E0_PROCESS_MODE")?;
    let provider = env::var("E0_PROCESS_PROVIDER")?;
    let root = data(tmp);
    if mode == "重启" {
        native::recover(&root)?;
        native::recover(&root)?;
        return Ok(());
    }
    let cwd = root.join("work").join(&group);
    fs::create_dir_all(&cwd)?;
    fs::create_dir_all(tmp.join("account"))?;
    if mode == "拒绝登记" {
        let dir = ledger_dir(tmp, &group);
        fs::create_dir_all(dir.parent().unwrap())?;
        symlink(tmp.join("account"), &dir)?;
    }
    let req = Request {
        home: root
            .join("native")
            .join(&provider)
            .join(&group)
            .join("co-1"),
        cwd,
        model: "test".into(),
        effort: "low".into(),
        deny_roots: vec![root.clone()],
        prompt: mode.clone(),
        ..Request::default()
    };
    let mut swapped = None;
    let mut emit = |v: Value| -> Result<()> {
        if v["kind"] == "delta" {
            alive(tmp, &group)?;
            ensure!(
                native::verify_released(&root, &group).is_err(),
                "运行中的客户端被错误释放"
            );
            if mode == "中途退出" {
                // 跳过所有 Drop，模拟故障退出。确认进程在另一进程重新打开的证据中仍可定位。
                std::process::exit(75);
            }
            native::recover(&root)?;
            alive(tmp, &group)?;
            if mode == "挂起" {
                let path = fs::read_dir(ledger_dir(tmp, &group))?
                    .next()
                    .context("缺少登记文件")??
                    .path();
                fs::rename(&path, tmp.join("held"))?;
                fs::write(&path, "不属于原客户端")?;
                swapped = Some(path);
            }
        }
        Ok(())
    };
    let start = Instant::now();
    let result = if provider == "codex" {
        native::run(req, Arc::default(), &mut emit, |_, _, _| unreachable!())
    } else {
        claude::run(req, Arc::default(), &mut emit, |_, _, _| unreachable!())
    };
    if mode == "拒绝登记" {
        ensure!(
            result.is_err() && !marker(tmp, &group).exists(),
            "登记失败仍提交了工作"
        );
        ensure!(
            fs::read_dir(tmp.join("account"))?.next().is_none(),
            "误写测试身份目录"
        );
        return Ok(());
    }
    if mode == "断线" {
        ensure!(result.is_err(), "客户端断线被当作完成");
    } else {
        ensure!(result?.text == "就绪", "没有拿到替身回执");
    }
    gone(tmp, &group)?;
    if mode == "挂起" {
        ensure!(
            start.elapsed() < Duration::from_secs(6),
            "客户端退出等待时间过长"
        );
        let pid: i32 =
            fs::read_to_string(marker(tmp, &group).with_extension("pid.client"))?.parse()?;
        ensure!(
            pid > 1
                && unsafe { libc::kill(pid, 0) } < 0
                && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH),
            "挂起客户端尚未退出"
        );
        let path = swapped.context("未模拟换件")?;
        assert_eq!(fs::read_to_string(&path)?, "不属于原客户端");
        ensure!(
            native::verify_released(&root, &group).is_err(),
            "登记损坏时仍判定通过"
        );
        fs::rename(tmp.join("held"), path)?;
    }
    native::verify_released(&root, &group)?;
    ensure!(!ledger_dir(tmp, &group).exists(), "仍有本群进程记录");
    Ok(())
}

#[test]
fn registration_failure_and_unresponsive_client_have_bounded_cleanup() -> Result<()> {
    let tmp = TempDir::new()?;
    let root = tmp.path().canonicalize()?;
    phase(&root, "first", "codex", "挂起")?;
    phase(&root, "second", "codex", "拒绝登记")
}

#[test]
fn client_exit_and_disconnect_release_two_detached_generations() -> Result<()> {
    let tmp = TempDir::new()?;
    let root = tmp.path().canonicalize()?;
    phase(&root, "first", "codex", "正常退出")?;
    phase(&root, "second", "codex", "断线")?;
    phase(&root, "third", "claude", "正常退出")?;
    Ok(())
}

#[test]
fn restart_and_group_release_only_reap_the_owned_client() -> Result<()> {
    let tmp = TempDir::new()?;
    let root = tmp.path().canonicalize()?;
    phase(&root, "first", "codex", "中途退出")?;
    phase(&root, "second", "claude", "中途退出")?;
    alive(&root, "first")?;
    alive(&root, "second")?;
    native::verify_released(&data(&root), "first")?;
    native::verify_released(&data(&root), "first")?;
    gone(&root, "first")?;
    alive(&root, "second")?;
    phase(&root, "second", "claude", "重启")?;
    gone(&root, "second")?;
    ensure!(
        !ledger_dir(&root, "second").exists(),
        "重启后没有释放进程记录"
    );
    Ok(())
}

#[test]
fn damaged_or_misplaced_ledger_is_not_authority_to_signal() -> Result<()> {
    let tmp = TempDir::new()?;
    let root = tmp.path().canonicalize()?;
    phase(&root, "first", "codex", "中途退出")?;
    let dir = ledger_dir(&root, "first");
    let moved = ledger_dir(&root, "second");
    fs::rename(&dir, &moved)?;
    assert!(native::verify_released(&data(&root), "second").is_err());
    alive(&root, "first")?;
    symlink(&moved, &dir)?;
    assert!(native::verify_released(&data(&root), "first").is_err());
    fs::remove_file(&dir)?;
    fs::rename(moved, &dir)?;
    let path = fs::read_dir(&dir)?.next().context("缺少登记文件")??.path();
    let original = fs::read_to_string(&path)?;
    assert_eq!(original.lines().count(), 3);
    fs::write(&path, format!("{original}损坏的尾部"))?;
    assert!(native::verify_released(&data(&root), "first").is_err());
    alive(&root, "first")?;
    assert!(path.exists());
    fs::write(&path, original)?;
    native::verify_released(&data(&root), "first")?;
    gone(&root, "first")
}

#[test]
fn reused_pid_with_another_birth_time_is_never_signalled() -> Result<()> {
    let tmp = TempDir::new()?;
    let root = tmp.path().canonicalize()?;
    phase(&root, "first", "codex", "中途退出")?;
    let dir = ledger_dir(&root, "first");
    let path = fs::read_dir(&dir)?.next().context("缺少登记文件")??.path();
    let original = fs::read_to_string(&path)?;
    // 名字、目录、进程号均相同，只改变记录中的创建时间。保持记录结构和链式校验完整。
    let mut digest = path.file_name().unwrap().to_str().unwrap().to_string();
    let mut simulated = String::new();
    for line in original.lines() {
        let mut v: Value = serde_json::from_str(line.split_once(' ').unwrap().1)?;
        for field in ["client", "child", "parent"] {
            if let Some(item) = v.get_mut(field) {
                item["born_us"] = Value::from(item["born_us"].as_u64().unwrap() + 1);
            }
        }
        let json = serde_json::to_string(&v)?;
        digest = sha(format!("{digest}{json}"));
        simulated.push_str(&format!("{digest} {json}\n"));
    }
    fs::write(&path, simulated)?;
    native::verify_released(&data(&root), "first")?;
    alive(&root, "first")?;
    fs::create_dir_all(dir)?;
    fs::write(&path, original)?;
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    native::verify_released(&data(&root), "first")?;
    gone(&root, "first")
}
