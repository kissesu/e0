// 点击后直接提交，服务端仍核对来源窗口、项目和目标修订。请求号去重由 App::call 完成。
use super::*;

pub const SOURCE: &str = "来源窗口无效，请回到 e0 窗口重新操作";
const STALE: &str = "任务修订已变化，请刷新后重试";

// 这些命令会派发模型、登记或运行本机命令、改动仓库绑定或撤回记录，只接受主进程持有的来源凭证。
pub fn required(cmd: &str, b: &V) -> bool {
    match cmd {
        "reviewTask" | "executeTask" | "bindRepository" | "unbindRepository" | "prepareTask"
        | "retryCleanup" | "reopen" | "forget" | "lesson" | "correct" | "ask"
        | "reviseQuestion" | "discuss" | "discussionTask" | "saveCheck" | "removeCheck"
        | "runCheck" => true,
        "pause" => b["enabled"] == false,
        _ => false,
    }
}

// 由单写者按当前业务记录核对。绑定仓库时返回重新读取的仓库信息，页面不能指定。
pub fn check(db: &Db, root: &Path, p: &str, cmd: &str, b: &V) -> Result<Option<V>> {
    let (rev, paused) = board::control(db, p)?;
    match cmd {
        "pause" => {
            if b["rev"] != rev {
                return Err("控制状态已变化，请刷新后重试".into());
            }
            return Ok(None);
        }
        "bindRepository" => {
            policy::require(db)?;
            let mut target = workspace::repository::inspect(root, field(b, "path", 1024)?)?;
            if paused {
                return Err("项目已暂停，恢复后再绑定仓库".into());
            }
            if workspace::repository::binding(db, p)?.is_some() {
                workspace::repository::idle(db, p)?;
            }
            workspace::repository::available(db, p, field(&target, "key", 64)?)?;
            let notes = workspace::repository::survey(field(&target, "path", 1024)?)?;
            for name in ["changes", "ignored", "notes", "checked"] {
                target[name] = notes[name].clone();
            }
            return Ok(Some(target));
        }
        "unbindRepository" => {
            workspace::repository::binding(db, p)?.ok_or("项目未绑定仓库")?;
            workspace::repository::idle(db, p)?;
            return Ok(None);
        }
        // 讨论、转为任务和验证命令由各自的登记过程核对。
        "discuss" | "discussionTask" | "saveCheck" | "removeCheck" | "runCheck" => {
            return Ok(None);
        }
        "lesson" => return experience::check(db, p, b).map(|()| None),
        "forget" | "correct" => return memory::check(db, p, cmd, b).map(|()| None),
        _ => {}
    }
    let key = field(b, "id", 64)?;
    let task: String = if cmd == "reviseQuestion" {
        db.query_row(
            "select coalesce(task_id,project) from analysis_run where project=? and id=? and status='queued'",
            params![p, key],
            |r| r.get(0),
        )
        .optional()?
        .ok_or("消息已离开队列，原内容保持不变")?
    } else {
        key.to_owned()
    };
    if task == p && matches!(cmd, "ask" | "reviseQuestion") {
        if paused || (cmd == "ask" && b["rev"] != 0) {
            return Err("项目已暂停或提问范围已变化".into());
        }
        return Ok(None);
    }
    let (head, stage): (i64, String) = db
        .query_row(
            "select head_rev,stage from task t join progress g on g.task_id=t.task_id where t.project_id=? and t.task_id=?",
            params![p, task],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or("未找到任务")?;
    if cmd != "reviseQuestion" && !b["rev"].is_null() && b["rev"] != head {
        return Err(STALE.into());
    }
    if cmd == "prepareTask" {
        let bound = workspace::repository::binding(db, p)?.ok_or("请先绑定仓库")?;
        if b["rev"] != head {
            return Err(STALE.into());
        }
        if paused || stage != "ready" {
            return Err("任务未就绪或已暂停".into());
        }
        // 本人可能已在真实仓库提交过。登记尝试之前说明，不占用返工次数。
        if !workspace::repository::isolated(root)? {
            workspace::repository::latest(root, &bound)?;
        }
    }
    if cmd == "retryCleanup" {
        let candidate: String = db
            .query_row(
                "select coalesce(candidate,'') from operation where project=? and task=? and attempt_id=? and stage='held'",
                params![p, task, field(b, "attempt", 64)?],
                |r| r.get(0),
            )
            .optional()?
            .ok_or("回收记录已变化，请刷新后重试")?;
        if paused || !b["candidate"].is_null() && b["candidate"] != candidate {
            return Err("候选已变化或项目已暂停".into());
        }
        workspace::repository::binding(db, p)?.ok_or("缺少仓库")?;
    }
    Ok(None)
}
