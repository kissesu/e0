// 日常数据的备份、导出与恢复。备份放在数据目录旁边，只收三库、讨论文件和交付凭证，不碰账号目录。
// 恢复先在新目录中校验和升级，切换时两个目录原子交换，原目录整个保留。
use super::*;
use rusqlite::{OpenFlags, types::ValueRef};
use std::{
    collections::BTreeMap,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
};
#[cfg(all(test, feature = "native-acceptance"))]
mod native;
mod service;
#[cfg(test)]
mod tests;
pub use service::{COMMANDS, Vault, serve};

const FORMAT: i64 = 1;
const DATABASES: [&str; 3] = ["business.db", "privacy.db", "drafts.db"];
// 自动和手动备份合计的上限。最新一份始终保留，单份超过容量时只留它。
const KEEP: usize = 10;
const CAPACITY: u64 = 2 << 30;
const SPARE: u64 = 16 << 20;
const MANIFEST: &str = "manifest.json";
// 恢复出的目录带有这份来源记录。记录中的名称与所在目录同名时，说明还没有切换。
const ORIGIN: &str = "restored.json";
const PARTIAL: &str = ".e0-partial-";
const NEWER: &str = "备份来自更新版本的 e0，请先更新 e0 再恢复";
const SPACE: &str = "磁盘可用空间不足，没有写入，原数据不变。请清理空间后重试";

// 仅测试程序依次经过指定的各步后强制结束自己，用来核对中断后的状态。
#[cfg(test)]
pub fn halt(step: &str) {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    static PASSED: AtomicUsize = AtomicUsize::new(0);
    let plan = env::var("E0_HALT").unwrap_or_default();
    let steps: Vec<_> = plan.split_whitespace().collect();
    if steps.get(PASSED.load(SeqCst)) == Some(&step)
        && PASSED.fetch_add(1, SeqCst) + 1 == steps.len()
    {
        unsafe { libc::kill(libc::getpid(), libc::SIGKILL) };
        thread::sleep(Duration::from_secs(60));
    }
}
#[cfg(not(test))]
pub fn halt(_: &str) {}
#[cfg(test)]
thread_local! {
    static FREE: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}
fn free(dir: &Path) -> Result<i64> {
    #[cfg(test)]
    if let Some(free) = FREE.get() {
        return Ok(free);
    }
    workspace::free(dir)
}
fn room(dir: &Path, bytes: u64) -> Result<()> {
    if u64::try_from(free(dir)?).unwrap_or(0) < bytes.saturating_add(SPARE) {
        return Err(SPACE.into());
    }
    Ok(())
}

pub fn store(root: &Path) -> PathBuf {
    let mut name = root.file_name().unwrap_or_default().to_owned();
    name.push("-Backups");
    root.with_file_name(name)
}
fn private(dir: &Path) -> Result<()> {
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(dir)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(e.into());
    }
    let m = dir.symlink_metadata()?;
    if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } || m.permissions().mode() & 0o077 != 0 {
        return Err("备份目录必须为本人独占".into());
    }
    Ok(())
}
fn stamp() -> String {
    let at: libc::time_t = now() / 1000;
    let mut t = std::mem::MaybeUninit::<libc::tm>::zeroed();
    let t = unsafe {
        libc::localtime_r(&at, t.as_mut_ptr());
        t.assume_init()
    };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-{:.8}",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec,
        id()
    )
}
fn sync(path: &Path) -> Result<()> {
    Ok(fs::File::open(path)?.sync_all()?)
}

// 写到一半的目录。没有完成就离开时删除，强制结束留下的由下一次操作清理。
struct Partial(PathBuf);
impl Partial {
    fn new(parent: &Path) -> Result<Self> {
        let dir = Self(parent.join(format!("{PARTIAL}{}", id())));
        fs::DirBuilder::new().mode(0o700).create(&dir.0)?;
        Ok(dir)
    }
    fn finish(self, to: &Path) -> Result<()> {
        let mut dirs = vec![self.0.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(&dir)? {
                let path = entry?.path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    sync(&path)?;
                }
            }
            sync(&dir)?;
        }
        if to.symlink_metadata().is_ok() {
            return Err("同名目录已存在，请重试".into());
        }
        fs::rename(&self.0, to)?;
        sync(to.parent().ok_or("目录无效")?)
    }
}
impl Drop for Partial {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
// 先改名再删除，删到一半中断时不会留下看似损坏的备份。
fn remove(dir: &Path) -> Result<()> {
    let gone = dir.with_file_name(format!("{PARTIAL}{}", id()));
    fs::rename(dir, &gone)?;
    Ok(fs::remove_dir_all(gone)?)
}
fn names(dir: &Path) -> Result<Vec<String>> {
    let list = match fs::read_dir(dir) {
        Ok(list) => list,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    list.map(|e| {
        let name = e?.file_name().into_string();
        name.map_err(|_| "文件名不是有效的 UTF-8 文本".into())
    })
    .collect()
}
// 调用者持有数据目录的锁，同一时间只有一项备份或恢复。
fn ready(root: &Path) -> Result<PathBuf> {
    let store = store(root);
    private(&store)?;
    for name in names(&store)? {
        if name.starts_with(PARTIAL) {
            fs::remove_dir_all(store.join(name))?;
        }
    }
    Ok(store)
}

fn read_only(path: &Path) -> Result<Db> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let db = Db::open_with_flags(path, flags)?;
    db.busy_timeout(Duration::from_secs(2))?;
    Ok(db)
}
fn copy_database(from: &Db, path: &Path, journal: &str) -> Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let mut to = Db::open_with_flags(path, flags)?;
    storage::duplicate(from, &mut to)?;
    let sql = format!("pragma journal_mode={journal}");
    let mode: String = to.query_row(&sql, [], |r| r.get(0))?;
    if mode != journal {
        return Err("无法设置数据库日志模式".into());
    }
    to.close().map_err(|(_, e)| e)?;
    Ok(())
}
fn sum(path: &Path) -> Result<(u64, String)> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err("不是普通文件".into());
    }
    let (mut digest, mut size, mut buffer) = (Sha256::new(), 0, vec![0; 1 << 16]);
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok((size, format!("{:x}", digest.finalize())));
        }
        digest.update(&buffer[..n]);
        size += n as u64;
    }
}
// 来源已经不在时返回 false。未登记的附件可能正在被窗口清理。
fn copy_file(from: &Path, to: &Path) -> Result<bool> {
    let done = from.symlink_metadata().and_then(|m| {
        if !m.is_file() {
            return Err(std::io::Error::other("不是普通文件"));
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(to.parent().unwrap_or(to))?;
        fs::copy(from, to)?;
        fs::set_permissions(to, fs::Permissions::from_mode(0o600))
    });
    match done {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("无法复制 {}：{e}", from.display()).into()),
    }
}

// 逐表核对行数和全部内容。
type Tables = BTreeMap<String, (i64, String)>;
fn contents(db: &Db) -> Result<Tables> {
    let tables = db
        .prepare("select name from sqlite_schema where type='table' and name not glob 'sqlite_*'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let mut out = Tables::new();
    for table in tables {
        let mut st = db.prepare(&format!("select * from [{table}] order by rowid"))?;
        let (width, mut count, mut digest) = (st.column_count(), 0, Sha256::new());
        digest.update(st.column_names().join("\n"));
        let mut found = st.query([])?;
        while let Some(row) = found.next()? {
            count += 1;
            for i in 0..width {
                let (kind, raw) = match row.get_ref(i)? {
                    ValueRef::Null => (0, vec![]),
                    ValueRef::Integer(v) => (1, v.to_le_bytes().to_vec()),
                    ValueRef::Real(v) => (2, v.to_bits().to_le_bytes().to_vec()),
                    ValueRef::Text(v) => (3, v.to_vec()),
                    ValueRef::Blob(v) => (4, v.to_vec()),
                };
                digest.update([kind]);
                digest.update((raw.len() as u64).to_le_bytes());
                digest.update(raw);
            }
        }
        out.insert(table, (count, format!("{:x}", digest.finalize())));
    }
    Ok(out)
}
fn tables(databases: &[Db; 3]) -> Result<V> {
    let mut all = serde_json::Map::new();
    for (name, db) in DATABASES.iter().zip(databases) {
        all.insert((*name).into(), json!(contents(db)?));
    }
    Ok(V::Object(all))
}
fn counts(business: &Db, drafts: &Db, root: &Path) -> Result<V> {
    let count = |db: &Db, sql: &str| -> Result<i64> { Ok(db.query_row(sql, [], |r| r.get(0))?) };
    Ok(json!({
        "projects": count(business, "select count(*) from project")?,
        "tasks": count(business, "select count(*) from task")?,
        "dependencies": count(business, "select count(*) from dependency")?,
        "drafts": count(drafts, "select count(*) from draft where text<>'' and not (mode='task' and target_id='options')")?,
        "messages": discussion::total(business, root)?,
    }))
}
fn owner(business: &Db) -> Result<(String, String)> {
    let sql = "select instance_id,lineage from root";
    Ok(business.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?)
}
// 已登记的遗忘与撤权批次。
fn records(privacy: &Db) -> Result<Vec<(i64, String)>> {
    Ok(privacy
        .prepare("select epoch,digest from privacy_epoch order by epoch")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

// 三库在同一时刻的只读视图。取得后可以交给后台线程，期间的新写入不会混进来。
pub struct Source {
    root: PathBuf,
    databases: [Db; 3],
}
impl Source {
    pub fn pin(root: &Path) -> Result<Self> {
        let open = |name: &str| -> Result<Db> {
            let db = read_only(&root.join(name))?;
            db.execute_batch("begin")?;
            db.query_row("select count(*) from sqlite_schema", [], |r| {
                r.get::<_, i64>(0)
            })?;
            Ok(db)
        };
        let [a, b, c] = DATABASES;
        Ok(Self {
            root: root.to_owned(),
            databases: [open(a)?, open(b)?, open(c)?],
        })
    }
    fn size(&self) -> Result<u64> {
        let mut size = 0;
        for db in &self.databases {
            size += storage::size(db)? as u64;
        }
        for file in files(&self.root)? {
            size += self
                .root
                .join(file)
                .symlink_metadata()
                .map_or(0, |m| m.len());
        }
        Ok(size)
    }
}
// 三库以外需要备份的文件，逐类列出，登录目录、工作树和临时输出都不在其中。
fn files(root: &Path) -> Result<Vec<String>> {
    let mut out = vec![];
    let mut dirs = vec!["chat".to_owned()];
    while let Some(dir) = dirs.pop() {
        for name in names(&root.join(&dir))? {
            let path = format!("{dir}/{name}");
            match root.join(&path).symlink_metadata() {
                Ok(m) if m.is_dir() => dirs.push(path),
                Ok(m) if m.is_file() => out.push(path),
                // 链接等不是 e0 写入的内容。
                _ => {}
            }
        }
    }
    let key = |name: &str| uuid::Uuid::parse_str(name).is_ok();
    for name in names(root)? {
        // 已发送的任务正文，以及归属和合入凭证。后继任务准备时要核对前置的凭证。
        let found = if name.strip_prefix("part-").is_some_and(key) {
            vec![name]
        } else if key(&name) {
            ["owner", "completed", "proof"]
                .map(|proof| format!("{name}/{proof}"))
                .to_vec()
        } else {
            vec![]
        };
        out.extend(found.into_iter().filter(|path| {
            root.join(path)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file())
        }));
    }
    out.sort();
    Ok(out)
}

fn write_json(path: &Path, value: &V) -> Result<()> {
    let next = path.with_extension("next");
    let _ = fs::remove_file(&next);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&next)?;
    file.write_all(value.to_string().as_bytes())?;
    file.sync_all()?;
    fs::rename(next, path)?;
    sync(path.parent().ok_or("目录无效")?)
}
fn read_json(path: &Path) -> Result<V> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let mut raw = Vec::new();
    file.take(64 << 20).read_to_end(&mut raw)?;
    Ok(serde_json::from_slice(&raw)?)
}

// 复制并核对后才改成正式名称，能看到的备份都是完整写完的。
fn build(source: &Source, parent: &Path, name: &str, reason: &str) -> Result<V> {
    room(parent, source.size()?)?;
    let dir = Partial::new(parent)?;
    for (name, db) in DATABASES.iter().zip(&source.databases) {
        copy_database(db, &dir.0.join(name), "delete")?;
    }
    halt("snapshot");
    let [business, privacy, drafts] = &source.databases;
    let mut attachments = business
        .prepare("select blob_id,digest from blob where kind='attachment'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<String, String>>>()?;
    let mut list = DATABASES.map(str::to_owned).to_vec();
    for file in files(&source.root)? {
        if copy_file(&source.root.join(&file), &dir.0.join(&file))? {
            list.push(file);
        }
    }
    let (mut found, mut bytes) = (vec![], 0);
    for file in list {
        let (size, digest) = sum(&dir.0.join(&file))?;
        if let Some((_, name)) = file.rsplit_once('/')
            && attachments.get(name) == Some(&digest)
        {
            attachments.remove(name);
        }
        bytes += size;
        found.push(json!({"path":file,"size":size,"digest":digest}));
    }
    let (instance, lineage) = owner(business)?;
    let version = storage::version;
    let body = json!({
        "name": name, "created": now(), "reason": reason, "app": env!("CARGO_PKG_VERSION"),
        "instance": instance, "lineage": lineage, "epoch": records(privacy)?.len(),
        "schema": {"business":version(business)?,"privacy":version(privacy)?,"drafts":version(drafts)?},
        "counts": counts(business, drafts, &dir.0)?,
        "tables": tables(&source.databases)?,
        // 本机已经丢失或被改动的附件，如实标明，不当作备份失败。
        "lost": attachments.len(),
        "files": found, "bytes": bytes,
    });
    let digest = hash(body.to_string());
    let manifest = json!({"format":FORMAT,"digest":digest,"body":body});
    write_json(&dir.0.join(MANIFEST), &manifest)?;
    // 从写好的文件重新读取，与来源逐表比较。
    let saved = inspect(&dir.0)?;
    dir.finish(&parent.join(name))?;
    Ok(saved)
}

fn damaged(why: &str) -> Box<dyn std::error::Error> {
    format!("备份已损坏或不完整，原数据不变 · {why}").into()
}
fn load(dir: &Path) -> Result<V> {
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) || !dir.join(MANIFEST).is_file() {
        return Err("所选目录不是 e0 备份".into());
    }
    let mut manifest = read_json(&dir.join(MANIFEST)).map_err(|e| damaged(&e.to_string()))?;
    if manifest["format"].as_i64().is_some_and(|v| v > FORMAT) {
        return Err(NEWER.into());
    }
    let body = manifest["body"].take();
    if manifest["format"] != FORMAT || manifest["digest"] != hash(body.to_string()) {
        return Err(damaged("清单与摘要不符"));
    }
    let schema = &body["schema"];
    if schema["business"].as_i64().ok_or("缺少格式")? > storage::VERSION
        || schema["privacy"] != 1
        || schema["drafts"] != 1
    {
        return Err(NEWER.into());
    }
    Ok(body)
}
// 文件摘要、数据库完整性、逐表内容和数量全部与清单一致才算可用。
fn inspect(dir: &Path) -> Result<V> {
    let body = load(dir)?;
    check(dir, &body).map_err(|e| damaged(&e.to_string()))?;
    Ok(body)
}
// 清单可能来自其他位置，路径只能落在备份目录内。
fn listed(body: &V) -> Result<Vec<(&str, &V)>> {
    let mut out = vec![];
    for file in body["files"].as_array().ok_or("清单缺少文件")? {
        let path = file["path"].as_str().ok_or("清单中的路径无效")?;
        let inside = |c| matches!(c, std::path::Component::Normal(_));
        if path.is_empty()
            || [MANIFEST, ORIGIN].contains(&path)
            || !Path::new(path).components().all(inside)
        {
            return Err("清单中的路径无效".into());
        }
        out.push((path, file));
    }
    if !DATABASES
        .iter()
        .all(|name| out.iter().any(|(path, _)| path == name))
    {
        return Err("清单缺少数据库".into());
    }
    Ok(out)
}
fn check(dir: &Path, body: &V) -> Result<()> {
    for (path, file) in listed(body)? {
        let (size, digest) = sum(&dir.join(path)).map_err(|e| format!("{path} 无法读取：{e}"))?;
        if file["size"] != size || file["digest"] != digest {
            return Err(format!("{path} 与清单不符").into());
        }
    }
    let [a, b, c] = DATABASES.map(|name| read_only(&dir.join(name)));
    let databases = [a?, b?, c?];
    for db in &databases {
        storage::check(db)?;
    }
    let [business, _, drafts] = &databases;
    if body["schema"]["business"] != storage::version(business)?
        || tables(&databases)? != body["tables"]
        || counts(business, drafts, dir)? != body["counts"]
    {
        return Err("内容或数量与清单不符".into());
    }
    Ok(())
}

struct Kept {
    name: String,
    created: i64,
    bytes: u64,
    body: std::result::Result<V, String>,
}
// 从新到旧。清单损坏的也列出，占用同样的份数。
fn backups(root: &Path) -> Result<Vec<Kept>> {
    let store = store(root);
    let mut list = vec![];
    for name in names(&store)? {
        if !name.starts_with("backup-") {
            continue;
        }
        let dir = store.join(&name);
        let body = load(&dir).map_err(|e| e.to_string());
        let (created, bytes) = match &body {
            Ok(b) => (b["created"].as_i64(), b["bytes"].as_u64()),
            Err(_) => (dir.symlink_metadata().ok().map(|m| m.mtime() * 1000), None),
        };
        list.push(Kept {
            name,
            created: created.unwrap_or_default(),
            bytes: bytes.unwrap_or_default(),
            body,
        });
    }
    list.sort_by(|a, b| (b.created, &b.name).cmp(&(a.created, &a.name)));
    Ok(list)
}
fn prune(root: &Path, count: usize, capacity: u64) -> Result<()> {
    let mut used = 0_u64;
    for (i, kept) in backups(root)?.iter().enumerate() {
        used = used.saturating_add(kept.bytes);
        if i > 0 && (i >= count || used > capacity) {
            remove(&store(root).join(&kept.name))?;
        }
    }
    Ok(())
}
pub fn keep(source: &Source, reason: &str) -> Result<V> {
    let store = ready(&source.root)?;
    let saved = build(source, &store, &format!("backup-{}", stamp()), reason)?;
    prune(&source.root, KEEP, CAPACITY)?;
    Ok(saved)
}
// 迁移前的恢复点。上次升级没有完成而内容未变时沿用原来那份，反复启动不会挤掉其他备份。
pub fn before_upgrade(root: &Path) -> Result<()> {
    let source = Source::pin(root)?;
    if let Some(last) = backups(root)?.into_iter().next()
        && let Ok(body) = &last.body
        && body["reason"] == "upgrade"
        && body["tables"] == tables(&source.databases)?
        && listed(body)?.len() == files(root)?.len() + DATABASES.len()
        && inspect(&store(root).join(&last.name)).is_ok()
    {
        return Ok(());
    }
    keep(&source, "upgrade").map_err(|e| format!("升级前的备份没有完成，数据保持原版本 · {e}"))?;
    Ok(())
}
// 导出到本人选定的目录。磁盘忽略文件所有者时，权限拦不住本机其他用户，须照实说明。
fn export(source: &Source, to: &Path) -> Result<V> {
    let to = to.canonicalize()?;
    let root = source.root.canonicalize()?;
    if to.starts_with(&root) || to.starts_with(store(&root)) {
        return Err("请选择 e0 数据目录以外的位置".into());
    }
    let name = format!("e0-备份-{}", stamp());
    let mut out = summary(&build(source, &to, &name, "export")?);
    let dir = to.join(name);
    let mut st = std::mem::MaybeUninit::<libc::statfs>::zeroed();
    let path = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes())?;
    let unowned = unsafe {
        libc::statfs(path.as_ptr(), st.as_mut_ptr()) != 0
            || st.assume_init().f_flags & libc::MNT_IGNORE_OWNERSHIP as u32 != 0
    };
    out["shared"] = json!(unowned || dir.metadata()?.permissions().mode() & 0o077 != 0);
    out["path"] = json!(dir);
    Ok(out)
}
fn summary(body: &V) -> V {
    let mut out = json!({});
    for key in [
        "name", "created", "reason", "app", "schema", "counts", "bytes", "lost",
    ] {
        out[key] = body[key].clone();
    }
    out
}

// 备份之后的遗忘与撤权只记在当前隐私库，能否用它重放取决于能不能证明它没有缺失或回退。
enum Ledger {
    Complete,
    // 当前业务库读不出来，少了一项依据。只核对过隐私库自身和现有备份，须向本人说明。
    Unverified,
    Missing(String),
}
// 当前业务库登记的重放进度。每次遗忘都会写入，不依赖之后有没有备份。业务库属于其他数据时返回空。
fn applied(root: &Path, instance: &str, lineage: &str) -> Result<Option<i64>> {
    let sql = "select g.applied_epoch from memory_gate g join root r using(instance_id,lineage)
        where g.instance_id=? and g.lineage=?";
    Ok(read_only(&root.join(DATABASES[0]))?
        .query_row(sql, [instance, lineage], |r| r.get(0))
        .optional()?)
}
fn ledger(root: &Path, dir: &Path) -> Result<Ledger> {
    let [business, privacy, _] = DATABASES;
    let (instance, lineage) = owner(&read_only(&dir.join(business))?)?;
    let saved = records(&read_only(&dir.join(privacy))?)?;
    let known = backups(root)?
        .iter()
        .filter_map(|b| b.body.as_ref().ok())
        .filter(|b| b["instance"] == instance && b["lineage"] == lineage)
        .filter_map(|b| b["epoch"].as_u64())
        .max();
    let read = || -> Result<Option<Vec<_>>> {
        let current = read_only(&root.join(privacy))?;
        storage::ledger(&current)?;
        let owned = current
            .prepare("select 1 from privacy_root where instance_id=? and lineage=?")?
            .exists([&instance, &lineage])?;
        Ok(if owned {
            Some(records(&current)?)
        } else {
            None
        })
    };
    let missing = |why: &str| Ok(Ledger::Missing(why.into()));
    let live = match read() {
        Ok(Some(live)) => live,
        Ok(None) => return missing("当前数据中没有这份备份所属的遗忘记录"),
        Err(_) => return missing("当前的隐私库缺失或无法读取"),
    };
    if !live.starts_with(&saved) || known.is_some_and(|n| n > live.len() as u64) {
        return missing("当前的遗忘记录不完整，或与备份不一致");
    }
    match applied(root, &instance, &lineage) {
        Ok(Some(n)) if n > live.len() as i64 => {
            missing("当前的隐私库已回退，少于业务库登记的遗忘记录")
        }
        Ok(Some(_)) => Ok(Ledger::Complete),
        Ok(None) => missing("当前的业务库与隐私库不属于同一份数据，无法核对遗忘记录"),
        Err(_) => Ok(Ledger::Unverified),
    }
}
const NEXT: &str = "privacy.next";
fn replace(dir: &Path) -> Result<()> {
    let name = DATABASES[1];
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(dir.join(format!("{name}{suffix}")));
    }
    Ok(fs::rename(dir.join(NEXT), dir.join(name))?)
}
// 用当前隐私库替换恢复目录里的旧记录。
fn carry(root: &Path, dir: &Path) -> Result<()> {
    let next = dir.join(NEXT);
    let _ = fs::remove_file(&next);
    copy_database(&read_only(&root.join(DATABASES[1]))?, &next, "wal")?;
    replace(dir)
}
// 在恢复目录中升级、重放遗忘记录。原数据只读取，不改动。返回实际采用的核对结果。
fn adopt(root: &Path, dir: &Path) -> Result<Ledger> {
    let why = match ledger(root, dir)? {
        Ledger::Missing(why) => why,
        found => {
            carry(root, dir)?;
            match storage::restore(dir) {
                Ok(()) => return Ok(found),
                Err(e) => e.to_string(),
            }
        }
    };
    let next = dir.join(NEXT);
    let _ = fs::remove_file(&next);
    let (instance, _) = owner(&read_only(&dir.join(DATABASES[0]))?)?;
    storage::hold(&next, &instance)?;
    replace(dir)?;
    storage::restore(dir)?;
    Ok(Ledger::Missing(why))
}

fn origin(dir: &Path) -> Option<V> {
    read_json(&dir.join(ORIGIN)).ok()
}
fn prepared(dir: &Path) -> Option<V> {
    let name = dir.file_name()?.to_str()?;
    origin(dir).filter(|v| v["name"] == name)
}
fn data_dirs(root: &Path) -> Result<Vec<PathBuf>> {
    let store = store(root);
    let mut list = names(&store)?;
    list.retain(|name| name.starts_with("data-"));
    list.sort();
    Ok(list.iter().rev().map(|name| store.join(name)).collect())
}
// 恢复到新目录并校验，等本人选择后再切换。
fn prepare(root: &Path, from: &Path) -> Result<V> {
    let body = load(from)?;
    let list = listed(&body).map_err(|e| damaged(&e.to_string()))?;
    let size = |name: &str| {
        let file = list.iter().find(|(path, _)| *path == name);
        file.and_then(|(_, f)| f["size"].as_u64())
            .unwrap_or_default()
    };
    // 旧格式还要在新目录中升级，业务库另需两倍空间。
    let need = body["bytes"].as_u64().unwrap_or(u64::MAX);
    let parent = root.parent().ok_or("目录无效")?;
    room(
        parent,
        need.saturating_add(size(DATABASES[0]).saturating_mul(2)),
    )?;
    let store = ready(root)?;
    let dir = Partial::new(&store)?;
    for (path, _) in &list {
        if !copy_file(&from.join(path), &dir.0.join(path))? {
            return Err(damaged(&format!("缺少 {path}")));
        }
    }
    check(&dir.0, &body).map_err(|e| damaged(&e.to_string()))?;
    halt("prepare");
    let found = adopt(root, &dir.0)?;
    let unverified = matches!(found, Ledger::Unverified);
    let why = match found {
        Ledger::Missing(why) => Some(why),
        _ => None,
    };
    let name = format!("data-{}", stamp());
    let origin = json!({
        "name": name, "source": summary(&body), "isolated": why.is_some(), "why": why,
        "unverified": unverified, "prepared": now(),
    });
    write_json(&dir.0.join(ORIGIN), &origin)?;
    discard(root)?;
    dir.finish(&store.join(name))?;
    Ok(origin)
}
// 只删除恢复出来但没有切换的目录。切换后留下的原数据从不自动删除。
fn discard(root: &Path) -> Result<()> {
    for dir in data_dirs(root)? {
        if prepared(&dir).is_some() {
            remove(&dir)?;
        }
    }
    Ok(())
}
fn attempts(root: &Path) -> Result<Vec<String>> {
    let mut list = names(root)?;
    list.retain(|name| {
        uuid::Uuid::parse_str(name).is_ok() && root.join(name).join("worker").is_dir()
    });
    Ok(list)
}
// 调用者持有原目录的锁并已关闭数据库。交换之前的任何失败都不改动原数据。
pub fn switch(root: &Path, name: &str) -> Result<()> {
    let next = store(root).join(name);
    let mut origin = data_dirs(root)?
        .contains(&next)
        .then(|| prepared(&next))
        .flatten()
        .ok_or("恢复的数据已不在，请重新恢复")?;
    let _lock = lock(&next)?;
    for attempt in attempts(root)? {
        guard::clear(&attempt)
            .map_err(|_| "原数据中还有执行进程没有确认退出，没有切换，请稍后重试")?;
    }
    // 准备之后可能又有遗忘或撤权，切换前重新取一次。
    if origin["isolated"] != true {
        match ledger(root, &next)? {
            Ledger::Missing(why) => return Err(format!("{why}，没有切换，请重新恢复").into()),
            // 准备时还能核对，现在不能了，须重新说明后由本人决定。
            Ledger::Unverified if origin["unverified"] != true => {
                return Err("当前的业务库无法读取，没有切换，请重新恢复".into());
            }
            _ => {}
        }
        carry(root, &next)?;
        storage::restore(&next)?;
    }
    // 登录沿用当前选择。凭据由官方程序存在钥匙串，这里只有账号摘要。
    let identity = root.join("codex-identity");
    if identity.symlink_metadata().is_ok() {
        copy_file(&identity, &next.join("codex-identity"))?;
        private(&next.join("codex-account"))?;
    }
    origin["switched"] = json!(now());
    write_json(&next.join(ORIGIN), &origin)?;
    halt("switch");
    let path = |p: &Path| std::ffi::CString::new(p.as_os_str().as_encoded_bytes());
    let (a, b) = (path(root)?, path(&next)?);
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
        let why = std::io::Error::last_os_error();
        return Err(format!("无法交换数据目录，原数据不变：{why}").into());
    }
    halt("switched");
    // 已经交换，落盘失败不能再报告为没有切换。
    for dir in [root.parent(), Some(store(root).as_path())]
        .into_iter()
        .flatten()
    {
        if let Err(e) = sync(dir) {
            eprintln!("数据目录已切换，落盘未确认：{e}");
        }
    }
    Ok(())
}
// 切换后首次打开时，把原目录中的工作树重新登记到各自的仓库，否则 Git 会把它们当作已删除。
// 返回当前数据是否来自恢复。
pub fn relink(root: &Path) -> Result<bool> {
    let Some(mut origin) = origin(root) else {
        return Ok(false);
    };
    if origin["unlinked"].is_null() {
        let kept = store(root).join(field(&origin, "name", 64)?);
        let mut failed = 0;
        for attempt in attempts(&kept)? {
            let worker = kept.join(attempt).join("worker");
            if workspace::git(&worker, &["worktree", "repair"]).is_err() {
                failed += 1;
            }
        }
        origin["unlinked"] = json!(failed);
        write_json(&root.join(ORIGIN), &origin)?;
    }
    Ok(true)
}

// 切换在服务退出时完成，失败原因写在备份目录，重新启动后显示。
fn failure(root: &Path) -> PathBuf {
    store(root).join("failed.json")
}
pub fn settle(root: &Path, result: Result<()>) {
    let Err(e) = result else {
        let _ = fs::remove_file(failure(root));
        return;
    };
    eprintln!("没有切换数据：{e}");
    let why = json!({"at":now(),"error":e.to_string()});
    if let Err(e) = write_json(&failure(root), &why) {
        eprintln!("无法保存切换失败的原因：{e}");
    }
}
fn status(root: &Path) -> Result<V> {
    let list = backups(root)?;
    let shown: Vec<_> = list
        .iter()
        .map(|b| match &b.body {
            Ok(body) => summary(body),
            Err(why) => json!({"name":b.name,"created":b.created,"error":why}),
        })
        .collect();
    let (mut waiting, mut kept) = (V::Null, vec![]);
    for dir in data_dirs(root)? {
        match prepared(&dir) {
            Some(origin) => waiting = origin,
            None => kept.push(dir),
        }
    }
    Ok(json!({
        "backups": shown, "used": list.iter().map(|b| b.bytes).sum::<u64>(),
        "limit": {"count":KEEP,"bytes":CAPACITY},
        "prepared": waiting, "kept": kept, "restored": origin(root), "place": store(root),
        "failed": read_json(&failure(root)).ok(),
    }))
}
