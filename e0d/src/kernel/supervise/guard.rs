//! 守护者只持自己的锁，目录写锁终身由实际服务持有。
use super::{bundle, channel::*, upgrade};
use crate::db::id;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs,
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

pub(super) fn detached(exe: &Path, root: &Path, command: &str, operation: &str) -> Result<Child> {
    let mut cmd = Command::new(exe);
    cmd.arg(command)
        .arg("--data")
        .arg(root)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if !operation.is_empty() {
        cmd.arg("--handoff").arg(operation);
    }
    Ok(cmd.spawn()?)
}

fn validated(exe: &Path, expected: &Value, loaded: &fs::Metadata) -> Result<()> {
    if let Some(app) = bundle::packaged(exe) {
        ensure!(bundle::inspect(app)? == *expected, "守护程序所在版本已改变");
    } else {
        // 开发目录的可执行文件可能被重新编译。进程已在装载时核实摘要，
        // 同一文件未改变时免去每次拉起之前再从主线程重复散列。
        let actual = exe.metadata()?;
        ensure!(
            actual.dev() == loaded.dev()
                && actual.ino() == loaded.ino()
                && actual.len() == loaded.len()
                && actual.ctime() == loaded.ctime()
                && actual.ctime_nsec() == loaded.ctime_nsec(),
            "守护程序与实际运行文件不符"
        );
    }
    Ok(())
}

pub(super) fn run(root: &Path, plan: Option<&Path>, mut handoff: String) -> Result<()> {
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    if handoff.is_empty() && root.join(PENDING).try_exists()? {
        let result = upgrade::recover(&root);
        if root.join(PENDING).try_exists()? {
            result?;
            return Ok(());
        }
        // 准备阶段中断时恢复只清理副本。若机器刚启动，仍由本次打开程序拉起原服务。
        if let Err(e) = result {
            eprintln!("已恢复原程序。{}", crate::db::redact(&e.to_string()));
        }
    }
    let Some(_gate) = lock(&root, GUARD)? else {
        return Ok(());
    };
    let exe = std::env::current_exe()?;
    let loaded = exe.metadata()?;
    let manifest = bundle::manifest()?;
    let guard = id("guard");
    let stopped = root.join("stopped.json");
    let mut attempted = String::new();
    let mut launches = 0u32;
    loop {
        validated(&exe, &manifest, &loaded)?;
        let mut command = Command::new(&exe);
        command
            .arg("serve")
            .arg("--data")
            .arg(&root)
            .arg("--guard")
            .arg(&guard)
            .stdin(Stdio::null())
            .current_dir(&root);
        if let Some(p) = plan {
            command.arg("--plan").arg(p);
        }
        if !handoff.is_empty() {
            command.arg("--handoff").arg(&handoff);
        }
        let mut child = command.spawn().context("无法启动同包后台")?;
        let mut verified = None;
        let status = loop {
            if let Some(exit) = child.try_wait()? {
                break exit;
            }
            if verified.is_none()
                && let Ok(info) = read(&root.join("instance.json"))
                && info["pid"] == child.id()
                && info["build"] == manifest["build"]
                && let Some(dataset) = info["dataset"].as_str()
                && let Ok(state) = rpc(&root, &manifest, dataset, "upgrade.ready", Value::Null)
                && state["instance"] == info["instance"]
                && state["active"] == true
                && state["manifest"] == manifest
            {
                verified = Some(info);
            }
            // 升级器意外退出且原服务仍在等待时，由独立进程续接。
            // 不能在持有守护锁的线程内同步等待自身退出。
            if root.join(PENDING).exists()
                && lock(&root, UPDATE)?.is_some()
                && let Ok(t) = upgrade::Transfer::load(&root)
                && t.operation != attempted
            {
                attempted = t.operation;
                let mut recovery = detached(&exe, &root, "recover-upgrade", "")?;
                thread::spawn(move || {
                    let _ = recovery.wait();
                });
            }
            thread::sleep(Duration::from_millis(250));
        };
        let explicit = read(&stopped).is_ok_and(|marker| marker["guard"] == guard);
        if explicit {
            fs::remove_file(&stopped)?;
            return Ok(());
        }
        if status.success() || root.join(PENDING).exists() {
            return Ok(());
        }
        // 只有自己启动、已向该数据目录发布身份的异常实例才允许恢复。
        let previous = match verified {
            Some(info) => info,
            None => read(&root.join("instance.json")).context("后台未完成启动握手")?,
        };
        ensure!(
            previous["pid"] == child.id()
                && previous["build"] == manifest["build"]
                && previous["directory"] == root.to_str().unwrap_or_default(),
            "原实例归属不明，停止自动恢复"
        );
        handoff.clear();
        launches = launches.saturating_add(1);
        thread::sleep(Duration::from_millis(100 * u64::from(launches.min(25))));
    }
}
