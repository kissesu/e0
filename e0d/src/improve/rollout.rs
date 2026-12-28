//! 只有新进程写入确认回执才算换版。旧包随交接清理，退步时按原提交重新构建。
use super::*;
use std::{
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};

fn measure(db: &Connection, row: &Value, after: i64) -> Result<Value> {
    let step = field(row, "reproduce");
    let result = if step.starts_with("reminder.") {
        one(db,"SELECT count(*) total,coalesce(sum(json_extract(data,'$.matched')),0) succeeded FROM events
            WHERE seq>? AND kind='local.reminder' AND json_extract(data,'$.recipe')=?",
            params![after,step])?
    } else {
        // 按原失败任务类别和实际完成状态计数，不读任务原文。
        one(db,"SELECT count(*) total,coalesce(sum(t.state='done'),0) succeeded FROM tasks t
          WHERE t.state IN('done','failed','unknown') AND t.origin=(SELECT src.origin FROM events e JOIN tasks src ON src.id=e.task_id
           JOIN problem_signals s ON s.receipt=e.id WHERE s.id=?) AND t.origin<>'improvement'
           AND EXISTS(SELECT 1 FROM events a WHERE a.task_id=t.id AND a.kind='task.claimed' AND a.seq>?)",params![field(row,"first_signal"),after])?
    };
    let signals=one(db,"SELECT count(*) n,min(e.seq) first_seq FROM problem_signals s JOIN events e ON e.kind='problem.report'
        AND json_extract(e.data,'$.id')=s.id WHERE s.cluster=? AND e.seq>?",params![field(row,"cluster"),after])?;
    Ok(
        json!({"total":result["total"],"succeeded":result["succeeded"],"recurrences":signals["n"],"first_seq":signals["first_seq"]}),
    )
}

pub(crate) fn loaded(db: &Connection, manifest: &Value, phase: &str, receipt: &str) -> Result<()> {
    let cursor: i64 = db.query_row("SELECT seq FROM events WHERE id=?", [receipt], |r| r.get(0))?;
    for item in query(
        db,
        "SELECT id FROM improvement_runs WHERE stage IN ('installing','restoring')",
        [],
    )? {
        let row = load(db, field(&item, "id"))?;
        let restoring = row["stage"] == "restoring";
        let expected = parsed(field(
            &row,
            if restoring {
                "restoration"
            } else {
                "candidate"
            },
        ));
        if phase == "reverted" {
            invalidate(db, &row, "failed", "候选启动失败，已由换版流程恢复原程序")?;
            continue;
        }
        if *manifest != expected {
            continue;
        }
        let stage = if restoring { "reverted" } else { "observing" };
        let baseline = if restoring {
            parsed(field(&row, "baseline"))
        } else {
            measure(db, &row, 0)?
        };
        db.execute("UPDATE improvement_runs SET stage=?,baseline=?,since=?,adopted_cursor=?,updated_at=?,cleaned=0 WHERE id=?",
            params![stage,baseline.to_string(),cursor,cursor,now(),field(&row,"id")])?;
        db.execute(
            "UPDATE problems SET state=?,updated_at=? WHERE id=?",
            params![stage, now(), field(&row, "issue")],
        )?;
        event(
            db,
            if restoring {
                "improvement.reverted"
            } else {
                "improvement.adopted"
            },
            field(&row, "check_task"),
            "host",
            json!({"run":row["id"],"version_receipt":receipt,"baseline":baseline,"build":manifest["build"],"source_hash":manifest["source_hash"]}),
        )?;
    }
    Ok(())
}

pub(super) fn clean(store: &Store) -> Result<()> {
    let items=store.read(|db|query(db,"SELECT id FROM improvement_runs WHERE cleaned=0 AND stage IN ('observing','superseded','failed','cancelled','reverted')",[]))?;
    for item in items {
        let dir = check::location(&store.root, &item)?;
        if dir.try_exists()? {
            fs::remove_dir_all(&dir)?;
        }
        store.write(|db| {
            db.execute(
                "UPDATE improvement_runs SET cleaned=1 WHERE id=?",
                [field(&item, "id")],
            )?;
            Ok(())
        })?;
    }
    Ok(())
}

pub(super) fn observe(db: &Connection) -> Result<()> {
    let cursor: i64 = db.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?;
    for item in query(
        db,
        "SELECT id FROM improvement_runs WHERE stage='observing' AND since<?",
        [cursor],
    )? {
        let row = load(db, field(&item, "id"))?;
        let id = field(&row, "id");
        let before = parsed(field(&row, "baseline"));
        let after = measure(
            db,
            &row,
            row["adopted_cursor"].as_i64().context("缺少换版位置")?,
        )?;
        let adopted = parsed(field(&row, "candidate"));
        let active = adopted == supervise::manifest()?;
        let count = |v: &Value, col: &str| v[col].as_u64().unwrap_or_default();
        let worse = count(&after, "recurrences") > 0
            || (count(&after, "total") >= 3
                && count(&before, "total") > 0
                && count(&after, "succeeded") * count(&before, "total")
                    < count(&before, "succeeded") * count(&after, "total"));
        let stage = if !active {
            "superseded"
        } else if worse {
            "rebuilding"
        } else {
            "observing"
        };
        if after != parsed(field(&row, "comparison")) || stage != "observing" {
            event(
                db,
                "improvement.compared",
                field(&row, "check_task"),
                "host",
                json!({"run":id,"before":before,"after":after,
                "build":adopted["build"],"stage":stage,"regressed":worse,"sufficient":count(&after,"total")>0}),
            )?;
        }
        db.execute(
            "UPDATE improvement_runs SET comparison=?,since=?,stage=?,updated_at=? WHERE id=?",
            params![after.to_string(), cursor, stage, now(), id],
        )?;
        if stage != "observing" {
            db.execute(
                "UPDATE problems SET state=? WHERE id=?",
                params![stage, field(&row, "issue")],
            )?;
        }
        if stage == "rebuilding" {
            let impact=query(db,"SELECT t.id,t.state FROM tasks t JOIN task_releases b ON t.id=b.task_id JOIN releases r ON b.release_id=r.id
                WHERE json_extract(r.manifest,'$.build')=? AND EXISTS(SELECT 1 FROM events e WHERE e.task_id=t.id AND e.seq>?)",
                params![adopted["build"].as_str(),row["adopted_cursor"].as_i64()])?;
            event(
                db,
                "improvement.regressed",
                field(&row, "check_task"),
                "host",
                json!({"run":id,"first_seq":after["first_seq"],"affected":impact,
                "build":adopted["build"],"decision":"按原提交重建回退"}),
            )?;
        }
    }
    Ok(())
}

pub(super) fn rebuild(store: &Store, row: &Value, stop: &AtomicBool) -> Result<bool> {
    ensure!(
        parsed(field(row, "candidate")) == supervise::manifest()?,
        "发生退步的版本已经换下"
    );
    let previous = check::rebuild(store, row, stop)?;
    store.write(|db|{
        current(db,row)?;
        approval::permit(db,&previous,field(row,"id"))?;
        db.execute("UPDATE improvement_runs SET stage='rollback',restoration=?,updated_at=?,cleaned=0 WHERE id=?",
            params![previous.to_string(),now(),field(row,"id")])?;
        event(db,"improvement.rebuilt",field(row,"check_task"),"host",json!({"run":row["id"],"commit":row["initial_commit"],"build":previous["build"]}))?;
        Ok(true)
    })
}

pub(super) fn transfer(store: &Store, row: &Value) -> Result<bool> {
    let key = field(row, "id");
    if row["stage"] == "awaiting" {
        match field(row, "decision") {
            "pending" => return Ok(false),
            "applied" => (),
            _ => bail!("受保护的改动未获签名或提议已失效"),
        }
    }
    if matches!(field(row, "stage"), "installing" | "restoring") {
        if store.root.join("upgrade.json").exists()
            || now() - row["updated_at"].as_i64().unwrap_or_default() < 60000
        {
            return Ok(false);
        }
        bail!("未取得交接回执，保留当前版");
    }
    let exe = std::env::current_exe()?;
    let app = supervise::packaged(&exe).context("缺少已安装的应用")?;
    if supervise::can_exchange(app).is_err() {
        return Ok(false);
    }
    let rollback = row["stage"] == "rollback";
    let manifest = parsed(field(
        row,
        if rollback { "restoration" } else { "candidate" },
    ));
    let candidate = check::location(&store.root, row)?.join(check::APP);
    ensure!(
        supervise::inspect_candidate(&candidate)? == manifest,
        "复跑通过后的程序发生变化"
    );
    source::authorized(store, row)?;
    let previous = supervise::manifest()?;
    store.write(|db| {
        current(db, row)?;
        approval::check_release(db, &previous, &manifest)?;
        db.execute(
            "UPDATE improvement_runs SET stage=?,updated_at=? WHERE id=?",
            params![
                if rollback { "restoring" } else { "installing" },
                now(),
                key
            ],
        )?;
        event(
            db,
            "improvement.handoff",
            field(row, "check_task"),
            "host",
            json!({"run":key,"rollback":rollback,"build":manifest["build"]}),
        )?;
        Ok(())
    })?;
    // 沿用独立升级进程。它会等待全部在途工作收束，不能在被交接的后台同步等待这个进程。
    let mut child = Command::new(&exe)
        .args(["upgrade", "--data"])
        .arg(&store.root)
        .arg("--app")
        .arg(app)
        .arg("--candidate")
        .arg(&candidate)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(true)
}
