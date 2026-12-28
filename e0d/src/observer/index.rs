//! 主库以 SQLite mode=ro 附加，每批在独立事务里读取。这里只落对象索引与摘要，不复制业务正文。
use super::*;
use rusqlite::{ErrorCode, OpenFlags};
use std::{fs, os::unix::fs::MetadataExt, path::Path};

const BATCH: i64 = 2048;
const INDEX:&str="
CREATE TABLE IF NOT EXISTS state(dataset TEXT PRIMARY KEY,cursor INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS timeline(
 seq INTEGER PRIMARY KEY,id TEXT NOT NULL UNIQUE,at INTEGER NOT NULL,kind TEXT NOT NULL,
 goal_id TEXT NOT NULL,flow_id TEXT NOT NULL,task_id TEXT NOT NULL,group_id TEXT NOT NULL,member_id TEXT NOT NULL,
 action_id TEXT NOT NULL,attempt_id TEXT NOT NULL,category TEXT,phase TEXT,message_id TEXT,
 sender TEXT,recipient TEXT
);
CREATE INDEX IF NOT EXISTS by_flow ON timeline(flow_id,seq) WHERE flow_id<>'';
CREATE INDEX IF NOT EXISTS by_task ON timeline(task_id,seq) WHERE task_id<>'';
CREATE INDEX IF NOT EXISTS by_group ON timeline(group_id,seq);
CREATE INDEX IF NOT EXISTS by_goal ON timeline(goal_id,seq);
CREATE INDEX IF NOT EXISTS by_action ON timeline(action_id,attempt_id,seq) WHERE action_id<>'';
CREATE INDEX IF NOT EXISTS by_category ON timeline(category,seq) WHERE category IS NOT NULL;
CREATE INDEX IF NOT EXISTS by_time ON timeline(at);
CREATE INDEX IF NOT EXISTS by_usage_time ON timeline(at,seq) WHERE kind IN ('identity','limits','usage');
CREATE TABLE IF NOT EXISTS links(goal_id TEXT,source TEXT,target TEXT,count INTEGER,last_seq INTEGER,
    PRIMARY KEY(goal_id,source,target)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS gaps(from_seq INTEGER,to_seq INTEGER,from_at INTEGER,to_at INTEGER,
    recovered INTEGER NOT NULL DEFAULT 0,unknown INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(from_seq,to_seq,unknown));
";
const ARCHIVE:&str="
CREATE TABLE IF NOT EXISTS archive.dataset(id TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS archive.batches(first INTEGER PRIMARY KEY,last INTEGER NOT NULL,count INTEGER NOT NULL,digest TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS archive.proofs(seq INTEGER PRIMARY KEY,id TEXT NOT NULL,hash TEXT NOT NULL,batch INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS archive.refs(seq INTEGER PRIMARY KEY,objects TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS archive.notes(seq INTEGER PRIMARY KEY,id TEXT NOT NULL UNIQUE,
  request_id TEXT NOT NULL UNIQUE,fingerprint TEXT NOT NULL,event_id TEXT NOT NULL,kind TEXT NOT NULL,text TEXT NOT NULL,at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS archive.notes_event ON notes(event_id,seq);
";

fn flags() -> OpenFlags {
    OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW
}
fn uri(path: &Path, mode: &str) -> Result<String> {
    let path = path
        .to_str()
        .context("监控目录不是 UTF-8")?
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23");
    Ok(format!("file:{path}?mode={mode}"))
}
fn check_file(p: &Path) -> Result<()> {
    if let Ok(info) = p.symlink_metadata() {
        ensure!(
            info.is_file() && info.nlink() == 1,
            "监控索引必须为独立普通文件"
        );
    }
    Ok(())
}

fn index_file(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        flags() | OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;",
    )?;
    if db.table_exists(None, "timeline")? && db.prepare("SELECT goal_id FROM timeline").is_err() {
        // 只重建可派生的索引，保留独立归档和人工标注。
        db.execute_batch("BEGIN IMMEDIATE; DROP TABLE IF EXISTS timeline; DROP TABLE IF EXISTS links; DROP TABLE IF EXISTS state; DROP TABLE IF EXISTS gaps; COMMIT;")?;
    }
    db.execute_batch(INDEX)?;
    Ok(db)
}

pub(super) fn open(store: &Store) -> Result<Connection> {
    let folder = store.root.join("observer");
    fs::create_dir_all(&folder)?;
    ensure!(folder.symlink_metadata()?.is_dir(), "监控目录无效");
    let path = folder.join("index.sqlite");
    let archive = folder.join("archive.sqlite");
    check_file(&path)?;
    check_file(&archive)?;
    let db = match index_file(&path) {
        Ok(db) => db,
        Err(e)
            if matches!(
                e.sqlite_error_code(),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            ) =>
        {
            // 只有派生索引可丢弃。独立摘要和监控侧说明始终留在另一个文件中。
            for file in ["index.sqlite", "index.sqlite-wal", "index.sqlite-shm"] {
                let p = folder.join(file);
                if p.try_exists()? {
                    fs::remove_file(p)?;
                }
            }
            index_file(&path)?
        }
        Err(error) => return Err(error.into()),
    };
    let attached = db
        .execute("ATTACH DATABASE ? AS archive", [uri(&archive, "rwc")?])
        .and_then(|_| db.execute_batch("PRAGMA archive.journal_mode=WAL;"));
    if let Err(err) = attached {
        if !matches!(
            err.sqlite_error_code(),
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
        ) {
            return Err(err.into());
        }
        // 损坏的独立副本不覆盖、不重新签收旧记录。只读查看仍可继续。
        if db.is_readonly("archive").is_ok() {
            db.execute_batch("DETACH DATABASE archive")?;
        }
        db.execute_batch("ATTACH DATABASE ':memory:' AS archive")?;
    }
    db.execute_batch(ARCHIVE)?;
    db.execute(
        "ATTACH DATABASE ? AS host",
        [uri(&store.root.join("e0.sqlite"), "ro")?],
    )?;
    ensure!(db.is_readonly("host")?, "监控读取器只能只读连接宿主");
    if !db.query_row("SELECT EXISTS(SELECT 1 FROM state)", [], |r| {
        r.get::<_, bool>(0)
    })? {
        db.execute("INSERT INTO state(dataset) VALUES(?)", [&store.dataset])?;
    }
    if !db.query_row("SELECT EXISTS(SELECT 1 FROM archive.dataset)", [], |r| {
        r.get::<_, bool>(0)
    })? {
        db.execute("INSERT INTO archive.dataset VALUES(?)", [&store.dataset])?;
    }
    Ok(db)
}

pub(super) fn changed(store: &Store, head: &Value) -> Result<bool> {
    let open = |path| Connection::open_with_flags(path, flags() | OpenFlags::SQLITE_OPEN_READ_ONLY);
    let db = open(store.root.join("e0.sqlite"))?;
    let max: i64 = db.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?;
    if max > head["cursor"].as_i64().unwrap_or_default() {
        return Ok(true);
    }
    if head["archive_available"] == false {
        return Ok(false);
    }
    let notes = open(store.root.join("observer/archive.sqlite"))?;
    Ok(
        notes.query_row("SELECT coalesce(max(seq),0) FROM notes", [], |r| {
            r.get::<_, i64>(0)
        })? != head["note_cursor"],
    )
}

fn archived_on_disk(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT file<>'' FROM pragma_database_list WHERE name='archive'",
        [],
        |r| r.get(0),
    )?)
}

fn copy_batch(db: &Connection, after: i64, end: i64) -> Result<()> {
    let count=db.execute("INSERT INTO timeline
      SELECT seq,id,at,CASE WHEN kind LIKE 'project.%' THEN 'goal.'||substr(kind,9) ELSE kind END,goal_id,flow_id,task_id,group_id,member_id,action_id,attempt_id,
        CASE
          WHEN kind IN ('member.added','member.state','group.created','group.prepared','group.released','group.retained','group.delivered','group.closing',
          'group.releasing','group.io_failed','group.merged','group.handoff','group.reorganized','task.delegated','task.accepted','task.handoff','task.transferred','task.returned') THEN '组织'
          WHEN kind IN ('task.created','plan.submitted','goal.created','goal.understood','decision.requested','decision.resolved','human.requested','task.reopened') OR kind LIKE 'goal.%' OR kind LIKE 'project.%' THEN '计划'
          WHEN kind LIKE 'capability.%' THEN '能力'
          WHEN kind IN ('result.correction','repair.submitted','correction.propagated','correction.verified','basis.invalidated','verification.unavailable')
            OR (kind='verification.submitted' AND json_extract(data,'$.verdict')<>'supported') THEN '纠错'
          WHEN kind IN ('result.submitted','artifact.created','verification.submitted','worktree.merged') OR kind LIKE 'version.%' THEN '成果'
        END,CASE WHEN kind='receipt' THEN json_extract(data,'$.stage') END,
        CASE WHEN kind IN ('message.received','message.delivered','personal.message','decision.answered','human.linked')
             THEN coalesce(json_extract(data,'$.trigger'),json_extract(data,'$.message_id')) END,
        CASE WHEN kind='group.message' THEN json_extract(data,'$.from_group') END,
        CASE WHEN kind='group.message' THEN json_extract(data,'$.to_group') END
      FROM host.events WHERE seq>? AND seq<=? ORDER BY seq",params![after,end])? as i64;
    if count != end - after {
        let mut cursor = after;
        for seq in db
            .prepare("SELECT seq FROM timeline WHERE seq>? AND seq<=? ORDER BY seq")?
            .query_map(params![after, end], |r| r.get::<_, i64>(0))?
        {
            let next = seq?;
            if next > cursor + 1 {
                missing(db, cursor + 1, next - 1)?;
            }
            cursor = next;
        }
        if cursor < end {
            missing(db, cursor + 1, end)?;
        }
        // 重建索引时，已缺失正文的旧记录只能沿当时留存的对象标识显示为未知。
        db.execute("INSERT OR IGNORE INTO timeline(seq,id,at,kind,goal_id,flow_id,task_id,group_id,member_id,action_id,attempt_id)
          SELECT p.seq,p.id,json_extract(objects,'$[0]'),json_extract(objects,'$[1]'),json_extract(objects,'$[2]'),
           json_extract(objects,'$[3]'),json_extract(objects,'$[4]'),json_extract(objects,'$[5]'),
           json_extract(objects,'$[6]'),json_extract(objects,'$[7]'),json_extract(objects,'$[8]')
          FROM archive.proofs p JOIN archive.refs r ON p.seq=r.seq WHERE p.seq>? AND p.seq<=?",params![after,end])?;
    }
    db.execute("INSERT INTO links SELECT goal_id,min(sender,recipient),max(sender,recipient),count(*),max(seq)
        FROM timeline WHERE seq>? AND seq<=? AND sender<>'' AND recipient<>'' AND sender<>recipient
        GROUP BY 1,2,3 ON CONFLICT(goal_id,source,target) DO UPDATE SET count=count+excluded.count,last_seq=excluded.last_seq",
        params![after,end])?;
    // 若索引损坏，重建时禁止用现有正文覆盖旧批次的独立摘要。
    let archived: i64 = db.query_row(
        "SELECT coalesce(max(last),0) FROM archive.batches",
        [],
        |r| r.get(0),
    )?;
    let start = archived.max(after) + 1;
    if start <= end && archived_on_disk(db)? {
        let n=db.execute("INSERT INTO archive.proofs SELECT seq,id,hash,?1 FROM host.events WHERE seq BETWEEN ?1 AND ?2 ORDER BY seq",
          params![start,end])?;
        db.execute("INSERT INTO archive.refs SELECT seq,json_array(at,kind,goal_id,flow_id,task_id,group_id,member_id,action_id,attempt_id)
           FROM timeline WHERE seq BETWEEN ? AND ?",params![start,end])?;
        let digest = proof::digest(db, start, end)?;
        db.execute(
            "INSERT INTO archive.batches VALUES(?,?,?,?)",
            params![start, end, n, digest],
        )?;
    }
    db.execute("UPDATE state SET cursor=?", [end])?;
    Ok(())
}

fn missing(db: &Connection, start: i64, end: i64) -> Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO gaps(from_seq,to_seq,from_at,to_at,unknown)
        SELECT ?1,?2,(SELECT at FROM timeline WHERE seq<?1 ORDER BY seq DESC LIMIT 1),
            (SELECT at FROM timeline WHERE seq>?2 ORDER BY seq LIMIT 1),?2-?1+1",
        params![start, end],
    )?;
    Ok(())
}

pub(super) fn advance(
    db: &Connection,
    store: &Store,
    input: &Value,
    target: &mut Option<i64>,
) -> Result<Option<Value>> {
    let (after,latest):(i64,i64)=db.query_row("SELECT cursor,max(coalesce((SELECT max(seq) FROM host.events),0),
       coalesce((SELECT seq FROM host.sqlite_sequence WHERE name='events'),0))
       FROM state WHERE dataset=?1 AND (SELECT id FROM archive.dataset)=?1 AND (SELECT dataset FROM host.settings)=?1",
       [&store.dataset],|r|Ok((r.get(0)?,r.get(1)?))).context("监控数据集与宿主不一致")?;
    // 前几批各自提交。进入最后一个读事务时固定最终上界，让对象快照、事件和游标同版。
    // 该事务开始后的写入不在这次快照内，持续写入不会导致查询一直追赶。
    let high = *target.get_or_insert(latest);
    let mut cursor = after;
    while cursor < latest {
        let end = if latest - cursor > BATCH {
            db.query_row(
                "SELECT seq FROM host.events WHERE seq>? AND seq<=? ORDER BY seq LIMIT 1 OFFSET ?",
                params![cursor, latest, BATCH - 1],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(latest)
        } else {
            latest
        };
        copy_batch(db, cursor, end)?;
        cursor = end;
        if end < high {
            return Ok(None);
        }
    }
    let at = now();
    if let Some(since) = input["disconnected_since"].as_i64()
        && let Some(last) = input["cursor"].as_i64()
        && input["dataset"] == store.dataset
        && last >= 0
        && last < cursor
        && since <= at
    {
        let n: i64 = db.query_row(
            "SELECT count(*) FROM host.events WHERE seq>? AND seq<=?",
            params![last, cursor],
            |r| r.get(0),
        )?;
        db.execute(
            "INSERT OR IGNORE INTO gaps VALUES(?,?,?,?,?,?)",
            params![last + 1, cursor, since, at, n, cursor - last - n],
        )?;
    }
    let gaps = rows(db, "SELECT * FROM gaps ORDER BY from_seq", [])?;
    let note_cursor: i64 =
        db.query_row("SELECT coalesce(max(seq),0) FROM archive.notes", [], |r| {
            r.get(0)
        })?;
    Ok(Some(
        json!({"dataset":store.dataset,"cursor":cursor,"synced_at":at,"backlog":(latest-cursor).max(0),
        "archive_available":archived_on_disk(db)?,"note_cursor":note_cursor,"gaps":gaps}),
    ))
}

#[test]
fn final_batch_and_live_objects_have_the_same_cutoff() -> Result<()> {
    use crate::db::event;
    let dir = tempfile::tempdir()?;
    let store = Store::create(dir.path())?;
    let mut db = open(&store)?;
    let mut target = None;
    store.write(|host| {
        for _ in 0..=BATCH {
            event(host, "plan.submitted", "", "worker", json!({}))?;
        }
        Ok(())
    })?;
    let tx = db.transaction()?;
    assert!(advance(&tx, &store, &Value::Null, &mut target)?.is_none());
    tx.commit()?;
    store.write(|host| event(host, "member.state", "", "worker", json!({})))?;
    let tx = db.transaction()?;
    let head = advance(&tx, &store, &Value::Null, &mut target)?.unwrap();
    assert_eq!(head["cursor"], BATCH + 2);
    assert_eq!(head["backlog"], 0);
    let counts: (i64, i64) = tx.query_row(
        "SELECT (SELECT max(seq) FROM host.events),(SELECT max(seq) FROM timeline)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(counts, (BATCH + 2, BATCH + 2));
    tx.commit()?;
    Ok(())
}
