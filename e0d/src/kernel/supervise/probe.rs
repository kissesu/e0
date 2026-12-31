//! 试运行只在在线备份产生的独立数据库上启动握手，永不构造 Runtime。
use super::{bundle, channel::*};
use crate::{
    db::{self, Store},
    environment::{self, git},
    ipc::{Owner, Server},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, backup::Backup};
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
    Ok(crate::kernel::sandbox::temporary_root()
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

// 只在副本内新建独立仓库。先走一次实际工作树的提交、快进和回收，成功后才允许握手。
fn check_worktree(root: &Path, version: &str) -> Result<()> {
    let trial = tempfile::tempdir_in(root)?;
    let actual = git(trial.path(), &["--version"])?;
    ensure!(
        actual
            .strip_prefix("git version ")
            .and_then(|v| v.split_whitespace().next())
            == Some(version),
        "同包 Git 的实际版本不符"
    );
    let repo = trial.path().join("shared");
    let work = trial.path().join("复核 工作树");
    let path = work.to_str().context("试运行工作树路径无效")?;
    let branch = "trial/probe";
    environment::init(&repo)?;
    git(
        &repo,
        &["worktree", "add", "-q", "-b", branch, path, "HEAD"],
    )?;
    fs::write(work.join("result"), b"e0")?;
    git(&work, &["add", "-A"])?;
    git(&work, &["commit", "-q", "-m", "核对候选工作树"])?;
    let commit = git(&work, &["rev-parse", "HEAD"])?;
    git(&repo, &["merge", "-q", "--ff-only", "--no-edit", &commit])?;
    ensure!(
        git(&repo, &["rev-parse", "HEAD"])? == commit && fs::read(repo.join("result"))? == b"e0",
        "候选工作树合并失败"
    );
    git(&repo, &["worktree", "remove", path])?;
    git(&repo, &["branch", "-d", branch])?;
    ensure!(
        !work.try_exists()? && git(&repo, &["branch", "--list", branch])?.is_empty(),
        "候选工作树未完整回收"
    );
    trial.close()?;
    Ok(())
}

fn rehearse(root: &Path) -> Result<Value> {
    // 预演早于排空。迁移会停止旧任务并追加回执，只有正式接手才能提交这些变化。
    let mut db = db::open(root)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    db::migrate(&tx)?;
    ensure!(
        tx.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? == "ok"
            && !tx.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "试运行副本一致性检查失败"
    );
    tx.rollback()?;
    position(&db)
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
        manifest["data_format"] == 1 && crate::record::supports(format),
        "候选程序不兼容当前数据格式"
    );
    let original = position(&db)?;
    drop(db);
    private(root, inode)?;
    if let Some(version) = manifest["git_version"].as_str() {
        check_worktree(root, version).context("候选程序无法使用同包 Git")?;
        private(root, inode)?;
    }
    let point = rehearse(root)?;
    ensure!(point == original, "试运行更改了交接位置");
    let store = Store::attach(owner.root.clone(), db::required(&point, "dataset")?.into())?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn old_store(root: &Path) -> Result<Store> {
        let store = Store::create(root)?;
        store.write(|db| {
            crate::ensemble::init(db, &store.root)?;
            crate::problems::ensure_self_goal(db)?;
            db.execute_batch(include_str!("../../../tests/fixtures/repairs-schema.sql"))?;
            db.execute_batch(include_str!("../../../tests/fixtures/repairs-v8.sql"))?;
            let job = crate::queue::claim(db, "old-job", false)?;
            crate::queue::begin(db, "old-job", db::required(&job, "attempt_id")?)
        })?;
        Ok(store)
    }

    #[test]
    fn migration_preserves_pending_proposal_and_running_job_position() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = old_store(&dir.path().join("source"))?;
        let before = source.read(position)?;
        assert_eq!(before["running"], 1);
        assert_eq!(before["attempts"], 1);
        assert_eq!(db::field(&before, "hash").len(), 64);
        let copy = dir.path().join("copy");
        fs::create_dir(&copy)?;
        readonly(&source.root)?.backup("main", copy.join("e0.sqlite"), None)?;
        assert_eq!(frontier(&copy)?, before);
        let state = |db: &Connection| {
            db::one(
                db,
                "SELECT user_version,p.state proposal,j.state job
                 FROM pragma_user_version,proposals p,jobs j WHERE p.id='pending' AND j.id='old-job'",
                [],
            )
        };
        assert_eq!(rehearse(&copy)?, before);
        assert_eq!(frontier(&copy)?, before);
        assert_eq!(
            state(&readonly(&copy)?)?,
            json!({"user_version":8,"proposal":"pending","job":"running"})
        );

        let migrated = Store::create(&copy)?;
        assert_eq!(
            migrated.read(state)?,
            json!({"user_version":9,"proposal":"invalidated","job":"stopped"})
        );
        let after = migrated.read(position)?;
        assert_eq!(after["running"], 0);
        assert_ne!(after["hash"], before["hash"]);
        assert_eq!(source.read(position)?, before);
        Ok(())
    }

    #[test]
    fn migration_checks_foreign_keys_before_rollback() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let copy = old_store(dir.path())?;
        // 仅在预演撤回旧提议时制造延迟外键错误，回滚后再查就看不到了。
        copy.write(|db| {
            db.execute_batch("CREATE TABLE broken(id TEXT REFERENCES proposals(id) DEFERRABLE INITIALLY DEFERRED);
                CREATE TRIGGER break_retirement AFTER UPDATE ON proposals
                WHEN NEW.id='pending' AND NEW.state='invalidated'
                BEGIN INSERT INTO broken VALUES('missing'); END;")?;
            Ok(())
        })?;
        let before = copy.read(position)?;
        assert_eq!(
            rehearse(&copy.root).unwrap_err().to_string(),
            "试运行副本一致性检查失败"
        );
        assert_eq!(frontier(&copy.root)?, before);
        Ok(())
    }

    #[test]
    fn git_probe_uses_an_isolated_worktree_and_removes_it_even_on_error() -> Result<()> {
        let root = tempfile::tempdir()?;
        let root = root.path().canonicalize()?;
        let actual = git(&root, &["--version"])?;
        let version = actual.split_whitespace().nth(2).context("缺少 Git 版本")?;
        check_worktree(&root, version)?;
        ensure!(fs::read_dir(&root)?.next().is_none(), "试运行遗留文件");
        assert!(check_worktree(&root, "错误版本").is_err());
        ensure!(fs::read_dir(&root)?.next().is_none(), "失败后遗留文件");
        Ok(())
    }
}
