//! 试运行只在在线备份产生的独立数据库上启动握手，永不构造 Runtime。
use super::{bundle, channel::*};
use crate::{
    db::Store,
    ipc::{Owner, Server},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, backup::Backup};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

fn location(operation: &str) -> Result<PathBuf> {
    Ok(Path::new("/tmp")
        .canonicalize()?
        .join(format!("e0-probe-{operation}")))
}

pub(super) fn allocate(operation: &str) -> Result<u64> {
    let dir = location(operation)?;
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let inode = dir.symlink_metadata()?.ino();
    private(&dir, inode)?;
    Ok(inode)
}

fn private(dir: &Path, inode: u64) -> Result<()> {
    let info = dir.symlink_metadata()?;
    ensure!(
        info.is_dir()
            && info.ino() == inode
            && info.mode() & 0o777 == 0o700
            && info.uid() == unsafe { libc::geteuid() }
            && dir.canonicalize()? == dir,
        "试运行目录与登记不符或并非当前用户独享"
    );
    Ok(())
}

pub(super) fn clear(operation: &str, inode: u64) -> Result<()> {
    let dir = location(operation)?;
    if !dir.try_exists()? {
        return Ok(());
    }
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.uid() == unsafe { libc::geteuid() },
        "隔离试运行目录归属不明"
    );
    if inode == 0 {
        // 新建目录后、记录 inode 前退出的情形，仅允许移除空目录。
        fs::remove_dir(dir)?;
        return Ok(());
    }
    ensure!(meta.ino() == inode, "试运行目录已被更换");
    let _owner = wait(|| lock(&dir, "owner.lock"), "试运行程序交还目录")?;
    private(&dir, inode)?;
    fs::remove_dir_all(dir)?;
    Ok(())
}

pub(super) fn serve(root: &Path, token: &str) -> Result<()> {
    let marker = read(&root.join("probe.json"))?;
    ensure!(
        token.starts_with("probe-") && marker["id"] == token,
        "只能试运行隔离副本"
    );
    let inode = marker["inode"].as_u64().context("缺少试运行目录登记")?;
    private(root, inode)?;
    let owner = Owner::acquire(root)?;
    let manifest = bundle::manifest()?;
    private(root, inode)?;
    let db = readonly(root)?;
    let format: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    ensure!(
        manifest["data_format"] == format,
        "候选程序不兼容当前数据格式"
    );
    let original = position(&db)?;
    drop(db);
    private(root, inode)?;
    let store = Store::create(root)?;
    let point = store.read(|db| {
        ensure!(
            db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? == "ok"
                && !db.prepare("PRAGMA foreign_key_check")?.exists([])?,
            "试运行副本一致性检查失败"
        );
        position(db)
    })?;
    ensure!(point == original, "试运行更改了交接位置");
    let server = Server::bind(owner, &store)?;
    let stop = Arc::new(AtomicBool::new(false));
    let parent = stop.clone();
    std::thread::spawn(move || {
        // 升级器被强制结束时管道随即关闭，副本不能独自留在后台。
        let _ = std::io::stdin().read_exact(&mut [0u8; 1]);
        parent.store(true, Ordering::Release);
    });
    server.serve(
        stop.clone(),
        Arc::new(move |method, _| match method {
            "upgrade.ready" => Ok(json!({"point":point,"manifest":manifest,"probe":true})),
            "shutdown" => {
                stop.store(true, Ordering::Release);
                Ok(json!({"stopping":true}))
            }
            _ => bail!("试运行禁止执行业务操作"),
        }),
    )
}

pub(super) fn check(
    root: &Path,
    app: &Path,
    expected: &Value,
    operation: &str,
    inode: u64,
) -> Result<Value> {
    let dir = location(operation)?;
    private(&dir, inode)?;
    let token = format!("probe-{operation}");
    write(&dir.join("probe.json"), &json!({"id":token,"inode":inode}))?;
    let source = readonly(root)?;
    private(&dir, inode)?;
    let path = dir.join("e0.sqlite");
    let file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)?;
    let mut backup = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    private(&dir, inode)?;
    let actual = path.symlink_metadata()?;
    ensure!(
        actual.is_file() && actual.ino() == file.metadata()?.ino() && actual.nlink() == 1,
        "试运行副本已被更换"
    );
    Backup::new(&source, &mut backup)?.run_to_completion(256, Duration::from_millis(10), None)?;
    drop(source);
    let before = position(&backup)?;
    drop(backup);
    drop(file);
    private(&dir, inode)?;
    let dataset = before["dataset"].as_str().context("原数据集丢失")?;
    let mut child = Command::new(bundle::executable(app))
        .arg("probe")
        .arg("--data")
        .arg(&dir)
        .arg("--probe-id")
        .arg(&token)
        .current_dir(&dir)
        .env_clear()
        .env("HOME", dir.join("home"))
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let result = (|| -> Result<()> {
        let reply = wait(
            || {
                if let Some(status) = child.try_wait()? {
                    let mut reason = String::new();
                    if let Some(mut stream) = child.stderr.take() {
                        stream.read_to_string(&mut reason)?;
                    }
                    bail!(
                        "候选试运行退出 {status}。{}",
                        crate::db::redact(reason.trim())
                    )
                }
                if !dir.join("instance.json").is_file() {
                    return Ok(None);
                }
                Ok(Some(rpc(
                    &dir,
                    expected,
                    dataset,
                    "upgrade.ready",
                    json!({}),
                )?))
            },
            "候选握手",
        )?;
        ensure!(
            reply["manifest"] == *expected && reply["point"] == before && reply["probe"] == true,
            "试运行返回的版本、数据或交接位置不符"
        );
        rpc(&dir, expected, dataset, "shutdown", json!({}))?;
        ensure!(
            wait(|| Ok(child.try_wait()?), "试运行退出")?.success(),
            "候选未正常停止"
        );
        ensure!(frontier(&dir)? == before, "试运行产生了业务动作");
        Ok(())
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result?;
    clear(operation, inode)?;
    Ok(before)
}
