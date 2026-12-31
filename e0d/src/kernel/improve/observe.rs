//! 观察跟随已生效的清单。统计窗口固定在换版回执，唤醒游标只用于跳过看过的事件。
use super::*;
use crate::kernel::merge;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn measure(db: &Connection, row: &Value, after: i64) -> Result<Value> {
    // 按原失败任务类别和实际完成状态计数，不读任务原文。
    let result = one(db,"SELECT count(*) total,coalesce(sum(t.state='done'),0) succeeded FROM tasks t
      WHERE t.state IN('done','failed','unknown') AND t.origin=(SELECT src.origin FROM events e JOIN tasks src ON src.id=e.task_id
       JOIN problem_signals s ON s.receipt=e.id WHERE s.id=?) AND t.origin<>'improvement'
       AND EXISTS(SELECT 1 FROM events a WHERE a.task_id=t.id AND a.kind='task.claimed' AND a.seq>?)",params![field(row,"first_signal"),after])?;
    let signals=one(db,"SELECT count(*) n,min(e.seq) first_seq FROM problem_signals s JOIN events e ON e.kind='problem.report'
        AND json_extract(e.data,'$.id')=s.id WHERE s.cluster=? AND e.seq>?",params![field(row,"cluster"),after])?;
    Ok(
        json!({"total":result["total"],"succeeded":result["succeeded"],"recurrences":signals["n"],"first_seq":signals["first_seq"]}),
    )
}

pub(super) fn regressed(before: &Value, after: &Value) -> bool {
    let count = |v: &Value, col: &str| v[col].as_u64().unwrap_or_default();
    count(after, "recurrences") > 0
        || (count(after, "total") >= 3
            && count(before, "total") > 0
            && count(after, "succeeded") * count(before, "total")
                < count(before, "succeeded") * count(after, "total"))
}

pub(super) fn affected(db: &Connection, build: &str, after: i64) -> Result<Vec<Value>> {
    query(db, "SELECT t.id,t.state FROM tasks t JOIN task_releases b ON t.id=b.task_id JOIN releases r ON b.release_id=r.id
        WHERE json_extract(r.manifest,'$.build')=? AND EXISTS(SELECT 1 FROM events e WHERE e.task_id=t.id AND e.seq>?)",
        params![build,after])
}

pub(crate) fn adopted(
    db: &Connection,
    item: &Value,
    manifest: &Value,
    receipt: &str,
) -> Result<()> {
    let list = field(item, "list_id");
    let issue = field(item, "source");
    if item["mode"] == "code" {
        event(
            db,
            "improvement.reverted",
            list,
            "host",
            json!({"issue":issue,"version_receipt":receipt,"commit":manifest["commit"]}),
        )?;
        return Ok(());
    }
    // 和立项时选中的那次失败比较。观察期间 last_signal 还会推进。
    let row = one(
        db,
        "SELECT p.cluster,json_extract(a.data,'$.signal') first_signal,v.seq
        FROM problems p JOIN events a ON a.task_id=? AND a.kind='improvement.assigned'
        JOIN events v ON v.id=? AND v.kind='version.loaded' WHERE p.id=?",
        params![list, receipt, issue],
    )?;
    let baseline = measure(db, &row, 0)?;
    db.execute(
        "INSERT INTO work_observations(issue,list_id,signal,adopted,since,baseline)
        VALUES(?1,?2,?3,?4,?4,?5)",
        params![
            issue,
            list,
            field(&row, "first_signal"),
            row["seq"].as_i64(),
            baseline.to_string()
        ],
    )?;
    db.execute(
        "UPDATE problems SET state='observing',updated_at=? WHERE id=?",
        params![now(), issue],
    )?;
    event(
        db,
        "improvement.adopted",
        list,
        "host",
        json!({"issue":issue,"version_receipt":receipt,"baseline":baseline,"build":manifest["build"],"commit":manifest["commit"]}),
    )?;
    Ok(())
}

const DUE: &str = "FROM work_observations o JOIN problems p ON p.id=o.issue
    WHERE p.state='observing' AND EXISTS(SELECT 1 FROM events e WHERE e.seq>o.since
        AND e.kind IN ('problem.report','task.completed','task.failed','task.unknown','version.loaded'))";

pub(super) fn needed(db: &Connection) -> Result<bool> {
    Ok(db.query_row(&format!("SELECT EXISTS(SELECT 1 {DUE})"), [], |r| r.get(0))?)
}

// 撤掉合并记录或更换源码授权后，旧版的信号不能再发起撤销。
pub(crate) fn end_observation(db: &Connection, list: Option<&str>) -> Result<()> {
    for row in query(
        db,
        "DELETE FROM work_observations WHERE ?1 IS NULL OR list_id=?1 RETURNING issue",
        [list],
    )? {
        db.execute(
            "UPDATE problems SET state='superseded',updated_at=? WHERE id=? AND state='observing'",
            params![now(), field(&row, "issue")],
        )?;
    }
    Ok(())
}

pub(super) fn advance(db: &Connection) -> Result<()> {
    let cursor: i64 = db.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?;
    for row in query(
        db,
        &format!("SELECT o.*,o.signal first_signal,p.cluster {DUE}"),
        [],
    )? {
        let list = field(&row, "list_id");
        let issue = field(&row, "issue");
        // version.loaded 由版本登记核对实际运行程序后写入。同版重启不截断观察。
        let version = one(
            db,
            "SELECT json_extract(r.manifest,'$.build') build,
            EXISTS(SELECT 1 FROM events e WHERE e.seq>? AND e.kind='version.loaded'
                AND json_extract(e.data,'$.manifest')<>r.manifest) superseded
            FROM work_merges m JOIN work_releases r ON r.commit_id=m.merged WHERE m.list_id=?",
            params![row["since"].as_i64(), list],
        )?;
        let before = parsed(field(&row, "baseline"));
        let adopted = row["adopted"].as_i64().context("缺少换版位置")?;
        let after = measure(db, &row, adopted)?;
        let stage = if version["superseded"] == 1 {
            "superseded"
        } else if regressed(&before, &after) {
            "open"
        } else {
            "observing"
        };
        if stage != "observing" || after != parsed(field(&row, "comparison")) {
            event(
                db,
                "improvement.compared",
                list,
                "host",
                json!({"issue":issue,"before":before,"after":after,"build":version["build"],
                    "stage":stage,"regressed":stage=="open","sufficient":after["total"]!=0}),
            )?;
        }
        if stage == "superseded" {
            end_observation(db, Some(list))?;
            continue;
        }
        db.execute(
            "UPDATE work_observations SET comparison=?,since=? WHERE issue=?",
            params![after.to_string(), cursor, issue],
        )?;
        if stage == "open" {
            db.execute(
                "UPDATE problems SET state='open',updated_at=? WHERE id=?",
                params![now(), issue],
            )?;
            let impact = affected(db, field(&version, "build"), adopted)?;
            event(
                db,
                "improvement.regressed",
                list,
                "host",
                json!({"issue":issue,"first_seq":after["first_seq"],"affected":impact,
                    "build":version["build"],"decision":"在主线上撤销这份清单的合并"}),
            )?;
        }
    }
    Ok(())
}

// 合批结果是整批的最后一个提交。沿第一父链找第二父等于原候选的那一次合并。
fn prepare(
    store: &Store,
    backend: &mut dyn merge::Backend,
    problem: &Value,
    title: &str,
) -> Result<(checklist::Start, checklist::Candidate, String)> {
    let tip = required(problem, "merged")?;
    let work = checklist::Start::from_main(
        store,
        required(problem, "directory")?.into(),
        problem["source_rev"].as_i64().unwrap(),
        |source, dir| {
            let repo = dir.join("repo");
            environment::init(&repo)?;
            let (head, remote) = backend.main(Path::new(source), &repo)?;
            ensure!(remote == problem["remote"], "原修复推送的远端已改变");
            environment::git(&repo, &["merge-base", "--is-ancestor", tip, &head])
                .context("最新主线不包含原修复")?;
            environment::git(&repo, &["update-ref", "refs/heads/main", &head])?;
            Ok(head)
        },
    )?;
    let range = format!("{}..{tip}", required(problem, "batch_base")?);
    let commits = environment::git(
        &work.dir.path().join("repo"),
        &["log", "--first-parent", "--format=%H %P", &range],
    )?;
    let candidate = required(problem, "candidate")?;
    let merge = commits
        .lines()
        .find_map(|line| {
            let mut ids = line.split_whitespace();
            let commit = ids.next()?;
            (ids.nth(1)? == candidate).then_some(commit)
        })
        .context("原批次中没有对应这份候选的合并提交")?;
    let reverted = work.revert(merge, title)?;
    Ok((work, reverted, merge.into()))
}

pub(super) fn rollback(
    store: &Store,
    stop: &AtomicBool,
    backend: &mut dyn merge::Backend,
    problem: &Value,
) -> Result<bool> {
    let title = format!("回退：{}", crate::problems::issue_title(problem));
    let prepared = prepare(store, backend, problem, &title);
    let registered = store.write(|db| {
        if stop.load(Ordering::Acquire) || issue(db)?.as_ref() != Some(problem) {
            return Ok(false);
        }
        let key = field(problem, "id");
        let task = ingress::new_task(db, GOAL, "improvement", key, &title)?;
        db.execute("DELETE FROM work_observations WHERE issue=?", [key])?;
        match &prepared {
            Ok((work, candidate, merge)) => {
                let list = work.register(db, &task, "host", &json!({"project":GOAL,"items":[title]}))?;
                let item = field(&list["items"][0], "item_id");
                let hash = candidate.hand_back(db, &task, item)?;
                let (group, _) = ensemble::improvement_group(db, &store.root, &task, key,
                    ensemble::Improvement::Rollback { hash, merge })?;
                if list["blocked"].is_string() {
                    checklist::preflight::waiting(db, &task)?;
                }
                event(db, "improvement.rollback", &task, "host",
                    json!({"issue":key,"repair":problem["repair"],"merge":merge,"group_id":group,"item_id":item}))?;
            }
            Err(err) => {
                // 主线冲突或远端变化时不猜解法，也不反复创建同一份回退。
                checklist::create(db, &task)?;
                db.execute("UPDATE work_lists SET mode='code',project='e0-self' WHERE task_id=?", [&task])?;
                let item = checklist::add(db, &task, "do", "work", &title, "宿主立项")?;
                db.execute("UPDATE work_items SET owner='host' WHERE id=?", [item])?;
                crate::queue::finish_task(db, &task, crate::queue::TaskState::Failed,
                    &redact(&format!("无法生成撤销提交。{err:#}")), "host", json!({"repair":problem["repair"]}))?;
            }
        }
        Ok(true)
    })?;
    if registered && let Ok((work, _, _)) = prepared {
        let _ = work.dir.keep();
    }
    Ok(registered)
}
