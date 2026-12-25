use super::*;
use rusqlite::{OpenFlags, ffi};

// 业务库的当前格式。隐私库和草稿库仍是格式 1。
pub const VERSION: i64 = 7;

const BASE: &str = concat!(
    include_str!("../schema/main.sql"),
    include_str!("../schema/runtime.sql")
);
const LEGACY: &str = concat!(
    include_str!("../schema/dependencies.sql"),
    include_str!("../schema/pending.sql"),
    include_str!("../schema/board.sql"),
    "CREATE TABLE schema_history(version INTEGER PRIMARY KEY, digest TEXT NOT NULL) STRICT;"
);
const QUESTIONS: &str = include_str!("../schema/project_questions.sql");
const SETTINGS: &str = include_str!("../schema/settings.sql");
const EXPERIENCE: &str = include_str!("../schema/experience.sql");
const DISCUSSION: &str = include_str!("../schema/discussion.sql");
const CHECKS: &str = include_str!("../schema/checks.sql");
fn upgrade_sql() -> String {
    format!("{LEGACY}{EXPERIENCE}")
}
const PRIVACY: &str = include_str!("../schema/privacy.sql");
const DRAFTS: &str = include_str!("../schema/drafts.sql");

pub(crate) fn configure(db: &Db) -> Result<()> {
    // 磁盘繁忙时一次同步提交可能超过 200 毫秒。等待上限低于窗口请求的 5 秒超时。
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch("pragma foreign_keys=on;pragma recursive_triggers=on;pragma synchronous=full;pragma trusted_schema=off;")?;
    Ok(())
}

fn file(path: &Path, sql: &str, new: bool, versions: &[i64]) -> Result<Db> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    if new {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let db = Db::open_with_flags(path, flags)?;
    configure(&db)?;
    if new {
        db.execute_batch(sql)?;
    }
    let version = version(&db)?;
    let journal: String = db.query_row("pragma journal_mode", [], |r| r.get(0))?;
    if !versions.contains(&version) || journal != "wal" {
        return Err("数据库版本或日志模式不匹配，请核对预览版".into());
    }
    check(&db)?;
    Ok(db)
}

pub(crate) fn check(db: &Db) -> Result<()> {
    let status: String = db.query_row("pragma integrity_check", [], |r| r.get(0))?;
    if status != "ok" || db.prepare("pragma foreign_key_check")?.exists([])? {
        return Err("数据库完整性或外键检查失败".into());
    }
    Ok(())
}

pub fn version(db: &Db) -> Result<i64> {
    Ok(db.query_row("pragma user_version", [], |r| r.get(0))?)
}
pub fn size(db: &Db) -> Result<i64> {
    Ok(db.query_row(
        "select page_count*page_size from pragma_page_count,pragma_page_size",
        [],
        |r| r.get(0),
    )?)
}
// 核对一份隐私库的结构和完整性。
pub fn ledger(db: &Db) -> Result<()> {
    verify(db, PRIVACY, "")?;
    check(db)
}
// 没有可信遗忘记录时的占位隐私库。世代与业务库不同，不能冒充原记录，记忆因此一直隔离。
pub fn hold(path: &Path, instance: &str) -> Result<()> {
    let db = file(path, PRIVACY, true, &[1])?;
    db.execute(
        "insert into privacy_root values(?1,1,?2)",
        params![instance, format!("{}{}", memory::HELD, id())],
    )?;
    db.close().map_err(|(_, e)| e)?;
    Ok(())
}

fn schema(db: &Db) -> Result<String> {
    let sql: String = db.query_row(
        "select json_group_array(sql order by type,name) from sqlite_schema
         where name not glob 'sqlite_*' and sql is not null",
        [],
        |r| r.get(0),
    )?;
    Ok(hash(sql))
}

fn verify(db: &Db, base: &str, extra: &str) -> Result<()> {
    let expected = Db::open_in_memory()?;
    expected.execute_batch(base)?;
    expected.execute_batch(extra)?;
    if schema(db)? != schema(&expected)? {
        return Err("数据库结构与预览版本不符".into());
    }
    Ok(())
}

fn current(db: &Db) -> Result<()> {
    verify(
        db,
        BASE,
        &format!("{}{SETTINGS}{QUESTIONS}{DISCUSSION}{CHECKS}", upgrade_sql()),
    )?;
    let digest: String = db.query_row(
        "select digest from schema_history where version=7",
        [],
        |r| r.get(0),
    )?;
    if digest != hash(CHECKS) {
        return Err("项目验证迁移摘要不匹配".into());
    }
    discussion_digest(db)
}
fn discussion_digest(db: &Db) -> Result<()> {
    let digest: String = db.query_row(
        "select digest from schema_history where version=6",
        [],
        |r| r.get(0),
    )?;
    if digest != hash(DISCUSSION) {
        return Err("项目讨论迁移摘要不匹配".into());
    }
    questions_digest(db)
}
fn questions_digest(db: &Db) -> Result<()> {
    let digest: String = db.query_row(
        "select digest from schema_history where version=5",
        [],
        |r| r.get(0),
    )?;
    if digest != hash(QUESTIONS) {
        return Err("项目提问迁移摘要不匹配".into());
    }
    settings_digest(db)
}
fn settings_digest(db: &Db) -> Result<()> {
    let v4: String = db.query_row(
        "select digest from schema_history where version=4",
        [],
        |r| r.get(0),
    )?;
    if v4 != hash(SETTINGS) {
        return Err("设置迁移摘要不匹配".into());
    }
    previous_digest(db)
}
fn previous_digest(db: &Db) -> Result<()> {
    let digest: String = db.query_row(
        "select digest from schema_history where version=3",
        [],
        |r| r.get(0),
    )?;
    if digest != hash(upgrade_sql()) {
        return Err("迁移摘要不匹配".into());
    }
    Ok(())
}

fn upgrade(db: &mut Db) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version = version(&tx)?;
    if version == 6 {
        verify(
            &tx,
            BASE,
            &format!("{}{SETTINGS}{QUESTIONS}{DISCUSSION}", upgrade_sql()),
        )?;
        discussion_digest(&tx)?;
    } else if version == 5 {
        verify(
            &tx,
            BASE,
            &format!("{}{SETTINGS}{QUESTIONS}", upgrade_sql()),
        )?;
        questions_digest(&tx)?;
    } else if version == 4 {
        verify(&tx, BASE, &format!("{}{SETTINGS}", upgrade_sql()))?;
        settings_digest(&tx)?;
    } else {
        if version == 2 {
            tx.execute_batch(&upgrade_sql())?;
            tx.execute(
                "insert into schema_history values(3,?)",
                [hash(upgrade_sql())],
            )?;
        } else if !tx.table_exists(None, "lesson")? {
            verify(&tx, BASE, LEGACY)?;
            tx.execute_batch(EXPERIENCE)?;
            if tx.execute(
                "update schema_history set digest=? where version=3 and digest=?",
                params![hash(upgrade_sql()), hash(LEGACY)],
            )? != 1
            {
                return Err("迁移摘要不匹配".into());
            }
        }
        previous_digest(&tx)?;
        verify(&tx, BASE, &upgrade_sql())?;
        tx.execute_batch(SETTINGS)?;
        tx.execute("insert into schema_history values(4,?)", [hash(SETTINGS)])?;
    }
    if version < 5 {
        tx.execute_batch(QUESTIONS)?;
        tx.execute("insert into schema_history values(5,?)", [hash(QUESTIONS)])?;
    }
    if version < 6 {
        tx.execute_batch(DISCUSSION)?;
        tx.execute("insert into schema_history values(6,?)", [hash(DISCUSSION)])?;
    }
    tx.execute_batch(CHECKS)?;
    tx.execute("insert into schema_history values(7,?)", [hash(CHECKS)])?;
    tx.execute_batch("pragma user_version=7")?;
    current(&tx)?;
    check(&tx)?;
    backup::halt("upgrade");
    tx.commit()?;
    backup::halt("upgraded");
    Ok(())
}

// 整库复制，包含尚未写回主文件的 WAL 内容。
pub fn duplicate(from: &Db, to: &mut Db) -> Result<()> {
    // 两个独立连接在复制结束前保持存活，成功初始化后恰好释放一次。
    unsafe {
        let copy = ffi::sqlite3_backup_init(
            to.handle(),
            c"main".as_ptr(),
            from.handle(),
            c"main".as_ptr(),
        );
        if copy.is_null() {
            return Err("无法创建数据库副本".into());
        }
        let step = ffi::sqlite3_backup_step(copy, -1);
        let finish = ffi::sqlite3_backup_finish(copy);
        if step != ffi::SQLITE_DONE || finish != ffi::SQLITE_OK {
            return Err("数据库副本不完整".into());
        }
    }
    Ok(())
}

// 先在内存副本中完整走一遍升级和遗忘重放，不成功就不碰原库。
fn rehearse(db: &Db, root: &Path, privacy: &Db, instance: &str) -> Result<()> {
    let size = size(db)?;
    if size > 256 * 1024 * 1024 {
        return Err("业务库超出 256 MiB 预览升级预算".into());
    }
    if workspace::free(root)? < 2 * size + 16 * 1024 * 1024 {
        return Err("磁盘可用空间不足，无法安全升级".into());
    }
    let mut copy = Db::open_in_memory()?;
    duplicate(db, &mut copy)?;
    configure(&copy)?;
    upgrade(&mut copy)?;
    memory::recover(&mut copy, privacy, instance)?;
    check(&copy)
}

pub fn open(root: &Path) -> Result<(Db, Db, Db, bool)> {
    opened(root, true)
}
// 在恢复目录中完成升级和遗忘重放。来源备份仍在，不再另存恢复点。
pub fn restore(dir: &Path) -> Result<()> {
    for name in ["business.db", "privacy.db", "drafts.db"] {
        let db = Db::open_with_flags(
            dir.join(name),
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        let mode: String = db.query_row("pragma journal_mode=wal", [], |r| r.get(0))?;
        if mode != "wal" {
            return Err("无法设置数据库日志模式".into());
        }
    }
    let (mut db, privacy, drafts, _) = opened(dir, false)?;
    let instance: String = db.query_row("select instance_id from root", [], |r| r.get(0))?;
    memory::recover(&mut db, &privacy, &instance)?;
    let tx = db.transaction()?;
    // 技能授权的撤销不进隐私库，备份之后可能已撤销，一律收回，需要时重新授权。
    tx.execute(
        "update [grant] set revoked_at=? where revoked_at is null",
        [now()],
    )?;
    // 供应商会话可能已经走到备份之后，下一条消息另开会话并带上备份中的记录。
    tx.execute("delete from discussion_thread", [])?;
    tx.commit()?;
    check(&db)?;
    for db in [db, privacy, drafts] {
        db.close().map_err(|(_, e)| e)?;
    }
    Ok(())
}
fn opened(root: &Path, recoverable: bool) -> Result<(Db, Db, Db, bool)> {
    let new = fs::read_dir(root)?.next().is_none();
    if !new {
        for name in ["business.db", "privacy.db", "drafts.db"] {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                match root.join(format!("{name}{suffix}")).symlink_metadata() {
                    Ok(m)
                        if m.is_file()
                            && m.nlink() == 1
                            && m.uid() == unsafe { libc::geteuid() } => {}
                    Err(e) if !suffix.is_empty() && e.kind() == std::io::ErrorKind::NotFound => (),
                    _ => return Err("数据文件缺失或非独占，已隔离".into()),
                }
            }
        }
    }
    let mut db = file(&root.join("business.db"), BASE, new, &[2, 3, 4, 5, 6, 7])?;
    let privacy = file(&root.join("privacy.db"), PRIVACY, new, &[1])?;
    let drafts = file(&root.join("drafts.db"), DRAFTS, new, &[1])?;
    verify(&privacy, PRIVACY, "")?;
    verify(&drafts, DRAFTS, "")?;
    let version = version(&db)?;
    if new {
        upgrade(&mut db)?;
    } else {
        let (instance, lineage): (String, String) =
            db.query_row("select instance_id,lineage from root", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        if !privacy
            .prepare("select 1 from privacy_root where instance_id=? and lineage=?")?
            .exists(params![instance, lineage])?
            && !memory::held(&privacy, &instance)?
        {
            return Err("隐私记录世代不匹配".into());
        }
        if version < VERSION {
            rehearse(&db, root, &privacy, &instance)?;
            if recoverable {
                backup::before_upgrade(root)?;
                backup::halt("recoverable");
            }
            upgrade(&mut db)?;
        } else {
            current(&db)?;
        }
    }
    Ok((db, privacy, drafts, new))
}

#[cfg(test)]
fn fixture_v6(db: &Db) -> Result<()> {
    db.execute_batch("drop table check_step;drop table check_run;drop table project_check;delete from schema_history where version=7;pragma user_version=6")?;
    Ok(())
}
#[cfg(test)]
fn fixture_v5(db: &Db) -> Result<()> {
    fixture_v6(db)?;
    db.execute_batch("drop table discussion_task;drop table discussion_usage;drop table discussion_import;drop table discussion_message;drop table discussion_thread;drop table discussion;delete from schema_history where version=6;pragma user_version=5")?;
    Ok(())
}
#[cfg(test)]
fn fixture_v4(db: &Db) -> Result<()> {
    fixture_v5(db)?;
    let original = BASE
        .split_once("CREATE TABLE analysis_run(")
        .unwrap()
        .1
        .split_once("CREATE INDEX queued_analysis")
        .unwrap()
        .0;
    db.execute_batch(&format!("alter table analysis_run rename to previous_analysis; CREATE TABLE analysis_run({original} insert into analysis_run select * from previous_analysis; drop table previous_analysis; CREATE INDEX queued_analysis ON analysis_run(status,created); delete from schema_history where version=5;pragma user_version=4"))?;
    Ok(())
}
#[cfg(test)]
pub fn fixture_v3(db: &Db) -> Result<()> {
    fixture_v4(db)?;
    db.execute_batch("drop trigger relation_identity;drop trigger relation_removed;drop trigger relation_added;drop table relation_history;drop table run_settings;drop table model_meter;drop table setting_change;delete from schema_history where version=4;pragma user_version=3")?;
    Ok(())
}
// 还原成指定格式的旧库。格式 2 只留初版的表、视图和触发器，并核对结构与初版一致。
#[cfg(test)]
pub fn fixture(db: &Db, version: i64) -> Result<()> {
    match version {
        7 => return Ok(()),
        6 => return fixture_v6(db),
        5 => return fixture_v5(db),
        4 => return fixture_v4(db),
        _ => fixture_v3(db)?,
    }
    if version == 3 {
        return Ok(());
    }
    let base = Db::open_in_memory()?;
    base.execute_batch(BASE)?;
    let mut added = db.prepare(
        "select type,name from main.sqlite_schema where name not glob 'sqlite_*' and sql is not null order by type='table'",
    )?;
    let added = added
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    for (kind, name) in added {
        if !base
            .prepare("select 1 from sqlite_schema where name=?")?
            .exists([&name])?
        {
            db.execute_batch(&format!("drop {kind} main.[{name}]"))?;
        }
    }
    db.execute_batch("pragma user_version=2")?;
    verify(db, BASE, "")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lesson_upgrade() -> Result<()> {
        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                for dir in [&self.0, &backup::store(&self.0)] {
                    let _ = fs::remove_dir_all(dir);
                }
            }
        }
        let root = Fixture(test_dir().join(format!("e0-upgrade-{}", id())));
        fs::create_dir(&root.0)?;
        let app = App::open(root.0.clone())?;
        fixture_v3(&app.db)?;
        app.db.execute_batch("drop view live_move; drop view live_lesson; drop table lesson_schedule; drop table lesson_export; drop table lesson_move; drop table lesson;")?;
        app.db.execute(
            "update schema_history set digest=? where version=3",
            [hash(LEGACY)],
        )?;
        drop(app);
        let app = App::open(root.0.clone())?;
        current(&app.db)?;
        assert!(app.db.table_exists(None, "lesson")?);
        Ok(())
    }
    #[test]
    fn rollback_after_version_write() -> Result<()> {
        let mut db = Db::open_in_memory()?;
        configure(&db)?;
        db.execute_batch(BASE)?;
        db.execute_batch("create table unexpected(x int)")?;
        let before = schema(&db)?;
        assert!(upgrade(&mut db).unwrap_err().to_string().contains("结构"));
        assert_eq!(schema(&db)?, before);
        assert_eq!(
            db.query_row("pragma user_version", [], |r| r.get::<_, i64>(0))?,
            2
        );
        db.execute_batch("drop table unexpected")?;
        upgrade(&mut db)?;
        current(&db)
    }
}
