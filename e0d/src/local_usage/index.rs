//! 游标、匿名去重键和按小时汇总在同一事务提交。删除或移动客户端文件不会删去历史数字。
use super::{Counts, Key, Sample, Summary, Totals, hour, parse::Cursor};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    fs,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::Duration,
};

const INDEX: &str = "local-usage.sqlite";

pub(super) fn open(root: &Path) -> Result<Connection> {
    let path = root.join(INDEX);
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)?;
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.nlink() == 1, "用量索引不是独立文件");
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.execute_batch("PRAGMA journal_mode=WAL;
        PRAGMA synchronous=NORMAL;
        BEGIN;
        CREATE TABLE IF NOT EXISTS files(
            id BLOB PRIMARY KEY, size INTEGER NOT NULL, modified INTEGER NOT NULL,
            position INTEGER NOT NULL, cursor TEXT NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS covered(session BLOB PRIMARY KEY) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS forks(session BLOB PRIMARY KEY, parent BLOB NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS samples(
            id BLOB PRIMARY KEY, session BLOB, signature BLOB, at INTEGER NOT NULL, hour INTEGER NOT NULL,
            provider TEXT NOT NULL, model TEXT NOT NULL, input INTEGER NOT NULL, cached INTEGER NOT NULL, output INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS children ON forks(parent);
        CREATE INDEX IF NOT EXISTS copies ON samples(session,signature) WHERE signature IS NOT NULL;
        CREATE INDEX IF NOT EXISTS recent ON samples(at);
        CREATE INDEX IF NOT EXISTS claude_sessions ON samples(session) WHERE provider='claude';
        CREATE TABLE IF NOT EXISTS hours(
            hour INTEGER,provider TEXT,model TEXT,requests INTEGER,input INTEGER,cached INTEGER,output INTEGER,
            PRIMARY KEY(hour,provider,model)) WITHOUT ROWID;
        CREATE TRIGGER IF NOT EXISTS add_sample AFTER INSERT ON samples BEGIN
            INSERT INTO hours VALUES(new.hour,new.provider,new.model,1,new.input,new.cached,new.output)
            ON CONFLICT(hour,provider,model) DO UPDATE SET requests=requests+1,
                input=input+new.input,cached=cached+new.cached,output=output+new.output;
        END;
        CREATE TRIGGER IF NOT EXISTS uncount_copy AFTER DELETE ON samples BEGIN
            UPDATE hours SET requests=requests-1,input=input-old.input,cached=cached-old.cached,output=output-old.output
            WHERE hour=old.hour AND provider=old.provider AND model=old.model;
            DELETE FROM hours WHERE hour=old.hour AND provider=old.provider AND model=old.model AND requests=0;
        END;
        COMMIT;")?;
    Ok(db)
}

// 父会话的历史会被重放在分叉开头，时间戳也可能随之更改。只有累计和增量都相同，
// 且两者确有继承关系时才合并。最近修改的子文件先入库时，晚到的原件校正归属小时。
// 每批只查一次祖先和后代。无亲缘关系的会话即便逐笔用量相同，也互不比较。
fn relatives(db: &Connection, session: Key) -> Result<Vec<(Key, bool)>> {
    Ok(db
        .prepare_cached(
            "WITH RECURSIVE ancestors(id) AS (
            SELECT parent FROM forks WHERE session=?1 UNION
            SELECT f.parent FROM forks f JOIN ancestors a ON f.session=a.id),
        descendants(id) AS (
            SELECT session FROM forks WHERE parent=?1 UNION
            SELECT f.session FROM forks f JOIN descendants d ON f.parent=d.id)
        SELECT id,1 FROM ancestors WHERE id<>?1
        UNION ALL SELECT id,0 FROM descendants WHERE id<>?1",
        )?
        .query_map([session], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

fn save(db: &Connection, sample: &Sample, family: &[(Key, bool)]) -> Result<bool> {
    let Some(bucket) = hour(sample.at) else {
        return Ok(false);
    };
    let c = sample.counts;
    let provider = if let Some(signature) = sample.signature {
        let mut covered = false;
        let mut removed = false;
        for &(session, ancestor) in family {
            if ancestor {
                covered |= db
                    .prepare_cached(
                        "SELECT EXISTS(SELECT 1 FROM samples WHERE session=? AND signature=?)",
                    )?
                    .query_row(params![session, signature], |r| r.get::<_, bool>(0))?;
            } else {
                // 即使中间一代自己已被覆盖，仍须移除后代的副本。
                removed |= db
                    .prepare_cached("DELETE FROM samples WHERE session=? AND signature=?")?
                    .execute(params![session, signature])?
                    > 0;
            }
        }
        if covered {
            return Ok(removed);
        }
        "codex"
    } else {
        if let Some(session) = sample.session
            && db
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM covered WHERE session=?)")?
                .query_row([session], |r| r.get::<_, bool>(0))?
        {
            return Ok(false);
        }
        // 同一回复的多条内容块可能先报部分用量，再补齐输出。只采用一份完整读数。
        if let Some((input, output)) = db
            .prepare_cached("SELECT input,output FROM samples WHERE id=?")?
            .query_row([sample.id], |r| {
                Ok((r.get::<_, u64>(0)?, r.get::<_, u64>(1)?))
            })
            .optional()?
        {
            if input > c.input || output > c.output || (input, output) == (c.input, c.output) {
                return Ok(false);
            }
            db.prepare_cached("DELETE FROM samples WHERE id=?")?
                .execute([sample.id])?;
        }
        "claude"
    };
    Ok(db
        .prepare_cached("INSERT OR IGNORE INTO samples VALUES(?,?,?,?,?,?,?,?,?,?)")?
        .execute(params![
            sample.id,
            sample.session,
            sample.signature,
            sample.at,
            bucket,
            provider,
            sample.model,
            c.input,
            c.cached,
            c.output
        ])?
        == 1)
}

pub(super) struct Progress {
    pub id: Key,
    pub size: u64,
    pub modified: i64,
    pub position: u64,
    pub cursor: Cursor,
}
impl Progress {
    pub fn resume(db: &Connection, id: Key, size: u64, modified: i64) -> Result<Option<Self>> {
        let mut current = Self {
            id,
            size,
            modified,
            position: 0,
            cursor: Cursor::default(),
        };
        let mut query =
            db.prepare_cached("SELECT size,modified,position,cursor FROM files WHERE id=?")?;
        let mut rows = query.query([id])?;
        if let Some(row) = rows.next()? {
            let old: u64 = row.get(0)?;
            let at: i64 = row.get(1)?;
            if old == size && at == modified {
                return Ok(None);
            }
            if size > old {
                current.position = row.get(2)?;
                current.cursor = serde_json::from_str(row.get_ref(3)?.as_str()?)?;
            }
        }
        Ok(Some(current))
    }

    pub fn commit(
        &self,
        db: &mut Connection,
        samples: &[Sample],
        complete: bool,
        compressed: bool,
    ) -> Result<bool> {
        let tx = db.transaction()?;
        if let (Some(id), Some(parent)) = (self.cursor.session, self.cursor.parent) {
            tx.prepare_cached("INSERT OR IGNORE INTO forks VALUES(?,?)")?
                .execute(params![id, parent])?;
        }
        let mut changed = false;
        if self.cursor.excluded
            && let Some(session) = self.cursor.session
        {
            // 子代理可能没有 cwd，等到主会话证实它在数据目录下，归回成员回执计量。
            if tx
                .prepare_cached("INSERT OR IGNORE INTO covered VALUES(?)")?
                .execute([session])?
                > 0
            {
                changed = tx
                    .prepare_cached("DELETE FROM samples WHERE provider='claude' AND session=?")?
                    .execute([session])?
                    > 0;
            }
        } else {
            let mut previous = None;
            let mut family = Vec::new();
            for sample in samples {
                if sample.signature.is_some() && sample.session != previous {
                    if let Some(session) = sample.session {
                        family = relatives(&tx, session)?;
                    }
                    previous = sample.session;
                }
                changed |= save(&tx, sample, &family)?;
            }
        }
        // 压缩偏移必须落在帧边界，压缩文件读完后才推进。中途重启由去重键兜住。
        if complete || !compressed {
            tx.prepare_cached("INSERT OR REPLACE INTO files VALUES(?,?,?,?,?)")?
                .execute(params![
                    self.id,
                    if complete { self.size } else { self.position },
                    self.modified,
                    self.position,
                    serde_json::to_string(&self.cursor)?
                ])?;
        }
        tx.commit()?;
        Ok(changed)
    }
}

fn summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<Summary> {
    Ok(Summary {
        hour: r.get(0)?,
        provider: r.get(1)?,
        model: r.get(2)?,
        requests: r.get(3)?,
        counts: Counts {
            input: r.get(4)?,
            cached: r.get(5)?,
            output: r.get(6)?,
        },
    })
}

// 面板只读小时表。近一小时曲线和昨天同一时刻的比较，需要索引覆盖的小段精确时间。
pub(crate) fn read(root: &Path, from: i64, at: i64, prior: Option<(i64, i64)>) -> Result<Totals> {
    let path = root.join(INDEX);
    if !path.try_exists()? {
        return Ok(Totals::default());
    }
    let mut db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_millis(100))?;
    let tx = db.transaction()?;
    // 新库的文件在建表事务提交前就能被看到，期间先显示已有的成员回执。
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='hours')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(Totals::default());
    }
    let hours = tx
        .prepare("SELECT * FROM hours WHERE hour BETWEEN ? AND ?")?
        .query_map(params![from, at], summary)?
        .collect::<rusqlite::Result<_>>()?;
    let older = tx
        .prepare(
            "SELECT min(hour),provider,model,sum(requests),sum(input),sum(cached),sum(output)
        FROM hours WHERE hour<? GROUP BY provider,model,CASE WHEN model='codex-auto-review' THEN hour/86400000 END",
        )?
        .query_map([from], summary)?
        .collect::<rusqlite::Result<_>>()?;
    let minutes = tx
        .prepare(
            "SELECT (?1-at)/60000 age,sum(input+output) FROM samples
        WHERE at>?1-3600000 AND at<=?1 GROUP BY age",
        )?
        .query_map([at], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut yesterday = Vec::new();
    if let Some((start, end)) = prior {
        let last = hour(end)
            .filter(|_| hour(start) == Some(start))
            .unwrap_or(start)
            .max(start);
        yesterday = tx
            .prepare(
                "SELECT min(hour),provider,model,sum(requests),sum(input),sum(cached),sum(output)
            FROM hours WHERE hour>=?1 AND hour<?2 GROUP BY provider,model,CASE WHEN model='codex-auto-review' THEN hour/86400000 END
            UNION ALL SELECT min(at),provider,model,count(*),sum(input),sum(cached),sum(output)
            FROM samples WHERE at BETWEEN ?2 AND ?3 GROUP BY provider,model",
            )?
            .query_map(params![start, last, end], summary)?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(Totals {
        hours,
        older,
        yesterday,
        minutes,
    })
}
