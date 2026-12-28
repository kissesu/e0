use crate::{
    db::{field, one},
    ipc,
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::BufReader,
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt},
        net::UnixStream,
    },
    path::Path,
    thread,
    time::{Duration, Instant},
};

pub(super) const PENDING: &str = "upgrade.json";
pub(super) const GUARD: &str = "guard.lock";
pub(super) const UPDATE: &str = "upgrade.lock";

pub(super) fn lock(root: &Path, name: &str) -> Result<Option<File>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join(name))?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.nlink() == 1 && meta.uid() == unsafe { libc::geteuid() },
        "本机锁文件无效"
    );
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

pub(super) fn write(path: &Path, data: &impl serde::Serialize) -> Result<()> {
    let dir = path.parent().context("缺少记录目录")?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut temp, data)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    File::open(dir)?.sync_all()?;
    Ok(())
}

pub(super) fn read(path: &Path) -> Result<Value> {
    ensure!(path.symlink_metadata()?.is_file(), "本机登记文件无效");
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

pub(super) fn position(db: &Connection) -> Result<Value> {
    one(
        db,
        "SELECT dataset, (SELECT coalesce(max(seq),0) FROM events) cursor,
        coalesce((SELECT hash FROM events ORDER BY seq DESC LIMIT 1),'') hash,
        (SELECT count(*) FROM requests) requests,(SELECT count(*) FROM messages) messages,
        (SELECT count(*) FROM jobs) jobs,(SELECT count(*) FROM attempts) attempts,
        (SELECT count(*) FROM jobs WHERE state IN ('claimed','running')) running
        FROM settings",
        [],
    )
}

pub(super) fn readonly(root: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        root.join("e0.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    Ok(db)
}

pub(super) fn frontier(root: &Path) -> Result<Value> {
    position(&readonly(root)?)
}

/// 使用即将接手程序的签名清单校验握手，不拿升级器自身的摘要替代对方。
pub(super) fn rpc(
    root: &Path,
    manifest: &Value,
    dataset: &str,
    method: &str,
    params: Value,
) -> Result<Value> {
    let info = read(&root.join("instance.json"))?;
    ensure!(
        info["version"] == 1
            && info["directory"] == root.to_str().unwrap_or_default()
            && info["build"] == manifest["build"]
            && info["dataset"] == dataset
            && !field(&info, "instance").is_empty(),
        "待连接的程序、数据集或协议不符"
    );
    let mut socket = UnixStream::connect(root.join("e0.sock"))?;
    socket.set_read_timeout(Some(Duration::from_secs(15)))?;
    socket.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(socket.try_clone()?);
    ipc::send(&mut socket, &json!({"id":1,"method":"hello","params":info}))?;
    ensure!(
        ipc::receive(&mut reader)?.context("握手中断")?["result"] == info,
        "接手实例握手不符"
    );
    ipc::send(
        &mut socket,
        &json!({"id":2,"method":method,"params":params}),
    )?;
    let reply = ipc::receive(&mut reader)?.context("换版操作未返回")?;
    if let Some(err) = reply["error"].as_str() {
        bail!("{err}")
    }
    ensure!(reply["id"] == 2, "换版应答不属于当前请求");
    Ok(reply["result"].clone())
}

pub(super) fn wait<T>(
    mut check: impl FnMut() -> Result<Option<T>>,
    description: &str,
) -> Result<T> {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        if let Some(value) = check()? {
            return Ok(value);
        }
        ensure!(Instant::now() < deadline, "等待{description}超时");
        thread::sleep(Duration::from_millis(60));
    }
}
