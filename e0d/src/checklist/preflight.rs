//! 在正式检查所用的隔离目录和权限中探测。仅宿主能生成或解除环境阻塞。
use super::*;
use crate::kernel::sandbox::{self, Sandbox};
use std::{
    os::unix::process::CommandExt,
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(crate) fn workspace() -> Result<TempDir> {
    // 不继承客户端或宿主进程原先不可写的 TMPDIR。给 Unix 套接字留足路径长度。
    workspace_in(sandbox::temporary_root())
}

fn workspace_in(root: &Path) -> Result<TempDir> {
    Ok(tempfile::Builder::new()
        .prefix("e0-check-")
        .tempdir_in(root)?)
}

pub(crate) fn probe(store: &Store, window: bool) -> Option<&'static str> {
    probe_in(store, window, sandbox::temporary_root())
}

pub(super) fn probe_in(store: &Store, window: bool, root: &Path) -> Option<&'static str> {
    let Ok(work) = workspace_in(root) else {
        return Some("temporary");
    };
    if tempfile::NamedTempFile::new_in(work.path())
        .and_then(|f| f.close())
        .is_err()
    {
        return Some("temporary");
    }
    if window && window_ready(store, work.path()).is_err() {
        return Some("window");
    }
    None
}

fn window_ready(store: &Store, dir: &Path) -> Result<()> {
    let helper = sandbox::launcher()?;
    let sandbox = Sandbox::replay(dir, dir, &store.root, std::slice::from_ref(&helper))?;
    let mut child = sandbox
        .command()
        .arg(format!("HOME={}", dir.display()))
        .arg(format!("TMPDIR={}", dir.display()))
        .arg(helper)
        .arg("--window")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "窗口探测未通过");
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(10) {
            // SAFETY: 未回收的独立启动器是组长，窗口探针在同一组内。
            unsafe {
                libc::killpg(child.id() as i32, libc::SIGKILL);
            }
            child.wait()?;
            anyhow::bail!("窗口启动超时")
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

pub(crate) fn action(code: &str) -> &'static str {
    match code {
        "temporary" => {
            "请检查磁盘剩余空间和系统临时目录 /private/tmp 的写入权限，恢复可写后宿主会自动继续。"
        }
        "window" => "请登录这台 Mac 的图形桌面并保持会话开启，宿主会自动复查窗口能否启动。",
        "dependencies" => {
            "请在已授权项目的 package-lock.json 所在目录按锁文件安装依赖，宿主会自动核对后继续。"
        }
        _ => "请检查已授权仓库的 origin、main 和推送权限，恢复后宿主会自动继续。",
    }
}

pub(crate) fn block(db: &Connection, list: &str, code: &str) -> Result<()> {
    let state = query(
        db,
        "SELECT code,pending FROM work_blocks WHERE list_id=?",
        [list],
    )?
    .pop()
    .unwrap_or_default();
    if state["code"] == code {
        db.execute(
            "UPDATE work_blocks SET retry_at=? WHERE list_id=?",
            params![now() + 30000, list],
        )?;
        return Ok(());
    }
    clear(db, list)?;
    let reason = format!("环境阻塞。{}", action(code));
    let receipt = event(
        db,
        "work.blocked",
        list,
        "host",
        json!({"code":code,"action":action(code)}),
    )?;
    let failure = match code {
        "temporary" => "临时目录无法写入",
        "window" => "窗口程序无法启动",
        "dependencies" => "离线依赖与候选不一致",
        _ => "项目主线无法同步",
    };
    let cluster = format!("environment/{code}");
    let issue = if let Some(issue) = query(
        db,
        "SELECT id FROM problems WHERE cluster=? AND state='blocked'",
        [&cluster],
    )?
    .pop()
    {
        field(&issue, "id").to_owned()
    } else {
        crate::problems::ensure_self_goal(db)?;
        let signal = id("SIG");
        db.execute(
            "INSERT INTO problem_signals VALUES(?,'environment',?,1,?,?,?)",
            params![signal, receipt, failure, cluster, now()],
        )?;
        db.execute("INSERT INTO problems VALUES(?,?,'environment',?,?,?,1,3,'blocked','e0-self',?,?)
            ON CONFLICT(cluster) DO UPDATE SET last_signal=excluded.last_signal,state='blocked',frequency=frequency+1,updated_at=excluded.updated_at",
            params![id("ISS"),cluster,failure,signal,signal,now(),now()])?;
        let key: String =
            db.query_row("SELECT id FROM problems WHERE cluster=?", [&cluster], |r| {
                r.get(0)
            })?;
        event(
            db,
            "problem.blocked",
            "",
            "host",
            json!({"goal_id":"e0-self","issue":key,"signal":signal,"action":action(code)}),
        )?;
        key
    };
    db.execute(
        "INSERT INTO work_blocks VALUES(?,?,?,?,?,?)",
        params![
            list,
            code,
            issue,
            reason,
            now() + 30000,
            field(&state, "pending")
        ],
    )?;
    db.execute("UPDATE work_items SET completed_at=NULL,proof='',reason=? WHERE list_id=? AND kind='environment'",params![reason,list])?;
    db.execute(
        "UPDATE work_items SET completed_at=NULL,proof='' WHERE list_id=? AND kind='checks'",
        [list],
    )?;
    db.execute(
        "UPDATE tasks SET progress=? WHERE id=?",
        params![reason, list],
    )?;
    Ok(())
}

pub(crate) fn clear(db: &Connection, list: &str) -> Result<()> {
    if db.execute("DELETE FROM work_blocks WHERE list_id=?", [list])? > 0 {
        db.execute("UPDATE problems SET state='resolved',updated_at=? WHERE code='environment' AND state='blocked'
            AND NOT EXISTS (SELECT 1 FROM work_blocks b WHERE b.issue=problems.id)",[now()])?;
    }
    Ok(())
}

pub(crate) fn waiting(db: &Connection, task: &str) -> Result<bool> {
    Ok(db.execute("UPDATE tasks SET state='waiting',progress=(SELECT reason FROM work_blocks b JOIN work_lists l ON b.list_id=l.task_id WHERE l.flow_id=tasks.flow_id),updated_at=?
        WHERE id=? AND state IN ('queued','waiting','running') AND flow_id IN (SELECT flow_id FROM work_lists l JOIN work_blocks b ON b.list_id=l.task_id)",params![now(),task])?>0)
}

const DUE: &str = "FROM work_blocks b JOIN work_lists l ON l.task_id=b.list_id
    JOIN tasks t ON t.id=l.task_id LEFT JOIN goals g ON g.id=t.goal_id
    WHERE b.retry_at<=? AND coalesce(g.state,'active')='active'
    AND (t.origin<>'improvement' OR NOT EXISTS(SELECT 1 FROM foreground_waiting))";

pub(crate) fn due(store: &Store) -> Result<bool> {
    store.read(|db| {
        Ok(
            db.query_row(&format!("SELECT EXISTS(SELECT 1 {DUE})"), [now()], |r| {
                r.get(0)
            })?,
        )
    })
}

pub(crate) fn resume(store: &Store, stop: &AtomicBool) -> Result<bool> {
    retry(store, stop, |row| {
        let dir = store
            .root
            .join("trees")
            .join(field(row, "space"))
            .join("work");
        let pending = parsed(field(row, "pending"));
        let desktop = check::needs_desktop(&pending["args"]);
        if let Some(code) = probe(store, desktop || dir.join("desktop/package.json").is_file()) {
            return Some(code);
        }
        let code = field(row, "code");
        if desktop || matches!(code, "dependencies" | "repository") {
            let Ok(source) = store.read(|db| check::source(db, field(row, "list_id"))) else {
                return Some("repository");
            };
            if desktop || code == "dependencies" {
                let subdir = if desktop {
                    "desktop"
                } else {
                    check::node_directory(&dir).unwrap_or("desktop")
                };
                if check::node_dependencies(&source, &dir, subdir).is_err() {
                    return Some("dependencies");
                }
            }
            if code == "repository"
                && crate::kernel::merge::repository_ready(store, &source).is_err()
            {
                return Some("repository");
            }
        }
        None
    })
}

pub(super) fn retry(
    store: &Store,
    stop: &AtomicBool,
    probe: impl Fn(&Value) -> Option<&'static str>,
) -> Result<bool> {
    let due = store.read(|db| query(db, &format!("SELECT b.*,l.space,t.state {DUE}"), [now()]))?;
    let mut changed = false;
    for row in due {
        let list = field(&row, "list_id");
        if !matches!(field(&row, "state"), "running" | "waiting" | "queued") {
            store.write(|db| clear(db, list))?;
            continue;
        }
        if stop.load(Ordering::Acquire) {
            break;
        }
        // 补跑本身失败也不能在每次维护时重复启动同一条命令。
        if !store.write(|db| {
            Ok(db.execute(
                "UPDATE work_blocks SET retry_at=? WHERE list_id=? AND issue=? AND retry_at<=?",
                params![now() + 30000, list, field(&row, "issue"), now()],
            )? > 0)
        })? {
            continue;
        }
        let failure = probe(&row);
        if failure.is_none() && !field(&row, "pending").is_empty() {
            check::resume(store, &row, stop)?;
        }
        changed|=store.write(|db|{
            if !db.query_row("SELECT EXISTS(SELECT 1 FROM work_blocks b JOIN work_lists l ON b.list_id=l.task_id
                JOIN tasks t ON t.id=l.task_id LEFT JOIN goals g ON g.id=t.goal_id WHERE coalesce(g.state,'active')='active' AND b.list_id=? AND l.space=? AND b.issue=? AND t.state IN ('running','queued','waiting'))",
                params![list,field(&row,"space"),field(&row,"issue")],|r|r.get::<_,bool>(0))?{return Ok(false)}
            if let Some(code)=failure{
                block(db,list,code)?;
                return Ok(false)
            }
            let current=one(db,"SELECT l.candidate,t.rev,(SELECT json_extract(e.data,'$.tree_hash') FROM events e
                WHERE e.task_id=l.task_id AND e.kind='work.candidate' AND json_extract(e.data,'$.space')=l.space
                ORDER BY seq DESC LIMIT 1) tree_hash FROM work_lists l JOIN tasks t ON t.id=l.task_id WHERE l.task_id=?",[list])?;
            let receipt=event(db,"work.ready",list,"host",json!({"issue":row["issue"],"commit":current["candidate"],
                "rev":current["rev"],"tree_hash":current["tree_hash"]}))?;
            clear(db,list)?;
            db.execute("UPDATE work_items SET reason='每件都查' WHERE list_id=? AND kind='environment'",[list])?;
            complete(db,list,"environment",&receipt)?;
            checks(db,list)?;
            db.execute("UPDATE tasks SET progress='环境已恢复，继续验证',updated_at=? WHERE id=?",params![now(),list])?;
            Ok(true)
        })?;
    }
    Ok(changed)
}

#[cfg(all(test, target_os = "macos", not(e0_replay_tests)))]
#[test]
fn host_can_open_an_offscreen_window() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::create(&dir.path().join("host"))?;
    let work = workspace()?;
    window_ready(&store, work.path())
}
