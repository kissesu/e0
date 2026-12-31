use crate::{db::*, native::Runtimes};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;

pub(crate) const SYSTEM_DIALOG_RULE: &str = "## 共同规范 · 系统授权

不弹框能办成的事就不弹。需要{{称呼}}操作管理员密码、系统 Touch ID、隐私权限（文件夹、辅助功能、屏幕录制、自动化等）或钥匙串弹窗时，先在对话中说清会弹什么框、为什么需要、只查看还是会改动什么、该点哪个及取消会怎样。
核心群用 e0_human_request 的 system 类型发送，说明送达{{称呼}}后才触发。非核心群沿原委派交核心群转达，无直接对话权限的成员交协调者转达，等转达回执。
{{称呼}}不在 Mac 前（锁屏、闲置 3m 或没有桌面窗口）时，宿主改发提问，回执 wait_for_reply 为真，必须等{{称呼}}答复同意后再触发。未送达、取消或拒绝时不触发。说明和答复均不扩大授权。";

pub fn grants(db: &Connection, goal: &str) -> Result<Value> {
    let text: String = if goal.is_empty() {
        db.query_row("SELECT default_grant FROM settings", [], |r| r.get(0))?
    } else {
        db.query_row("SELECT grant_json FROM goals WHERE id=?", [goal], |r| {
            r.get(0)
        })?
    };
    Ok(serde_json::from_str(&text)?)
}

pub fn check_scope(root: &Path, grant: &Value) -> Result<Value> {
    let mut paths = Vec::new();
    let root = root.canonicalize()?;
    let current = std::env::current_exe()?.canonicalize()?;
    let program = current
        .ancestors()
        .find(|p| p.extension().is_some_and(|x| x == "app"))
        .unwrap_or(current.as_path());
    for entry in grant["roots"].as_array().context("缺少可写目录")? {
        let path = Path::new(entry.as_str().context("无效目录")?);
        ensure!(path.is_absolute() && path.is_dir(), "找不到授权目录");
        let canonical = path.canonicalize()?;
        ensure!(
            ![root.as_path(), program]
                .iter()
                .any(|protected| canonical.starts_with(protected)
                    || protected.starts_with(&canonical)),
            "授权不能覆盖宿主数据或当前运行版本"
        );
        if !paths.contains(&canonical) {
            paths.push(canonical)
        }
    }
    super::sandbox::check_grants(&paths)?;
    let mut checked = json!({"roots":paths});
    if grant.get("runtimes").is_some() {
        checked["runtimes"] = json!(Runtimes::read(grant)?);
    }
    Ok(checked)
}

fn revision(
    db: &Connection,
    goal: &str,
    kind: &str,
    rev: i64,
    text: &str,
    message: &str,
    member: &str,
) -> Result<()> {
    db.execute(
        "INSERT INTO revisions(goal_id,kind,rev,text,created_at,message_id,member_id,previous)
        VALUES(?1,?2,?3,?4,?5,?6,?7,(SELECT max(seq) FROM revisions WHERE goal_id=?1 AND kind=?2))",
        params![goal, kind, rev, text, now(), message, member],
    )?;
    Ok(())
}

pub fn create_goal(
    db: &Connection,
    task: &str,
    member: &str,
    name: &str,
    goal: &str,
) -> Result<String> {
    let source = one(
        db,
        "SELECT t.source,t.group_id,t.goal_id,m.role,m.text,m.intent FROM tasks t JOIN messages m ON m.id=t.source WHERE t.id=?",
        [task],
    )?;
    ensure!(
        field(&source, "group_id") == "core" && field(&source, "role") == "human",
        "此操作仅限直接委托的工作"
    );
    ensure!(field(&source, "goal_id").is_empty(), "该工作已有目标");
    let start = field(&source, "source");
    let key = register_goal(db, name, goal, start, field(&source, "intent"), "")?;
    db.execute("UPDATE tasks SET goal_id=?,goal_rev=1 WHERE snapshot=(SELECT snapshot FROM tasks WHERE id=?) AND goal_id=''",params![key,task])?;
    record_goal(db, &key, task, member, false)?;
    Ok(key)
}

// 人类直接建立与协调者从总对话提炼目标，共用原始意图、默认授权与初始版本。
pub(super) fn register_goal(
    db: &Connection,
    name: &str,
    goal: &str,
    start: &str,
    intent: &str,
    author: &str,
) -> Result<String> {
    ensure!(
        !goal.trim().is_empty() && !name.trim().is_empty(),
        "目标名称与目标不能为空"
    );
    let key = id("GOAL");
    let mut grant = grants(db, "")?;
    grant["runtimes"] = json!(Runtimes::default());
    let grant = grant.to_string();
    db.execute(
        "INSERT INTO goals(id,name,goal,grant_json,origin_id,intent,created_at,updated_at)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?7)",
        params![key, name, goal, grant, start, intent, now()],
    )?;
    revision(db, &key, "goal", 1, goal, start, author)?;
    revision(db, &key, "grant", 1, &grant, start, author)?;
    Ok(key)
}

pub(super) fn record_goal(
    db: &Connection,
    key: &str,
    task: &str,
    member: &str,
    needs_name: bool,
) -> Result<()> {
    let g = one(
        db,
        "SELECT name,origin_id,grant_json,coordinator FROM goals WHERE id=?",
        [key],
    )?;
    event(
        db,
        "goal.created",
        task,
        member,
        json!({"goal_id":key,"name":g["name"],"goal_rev":1,"origin_id":g["origin_id"],
        "coordinator":g["coordinator"],"grant":parsed(field(&g,"grant_json")),"needs_name":needs_name}),
    )?;
    Ok(())
}

pub(crate) struct InitialGoal {
    pub origin: String,
    pub submitted: bool,
    pub needs_name: bool,
}

// 一起处理会替换任务的当前来源。创建回执保留原任务与首条消息的关系，只有这次派发需要首交。
pub(crate) fn initial_goal(
    db: &Connection,
    task: &str,
    kind: &str,
    member: &str,
) -> Result<Option<InitialGoal>> {
    if !matches!(kind, "human" | "reconsider" | "goal_understanding") {
        return Ok(None);
    }
    let initial = db
        .query_row(
            "SELECT g.id,g.origin_id,EXISTS(SELECT 1 FROM events u WHERE u.goal_id=g.id AND u.task_id=t.id
            AND u.kind='goal.understood' AND u.member_id=?2 AND json_extract(u.data,'$.goal_rev')=1)
         FROM tasks t JOIN goals g ON t.goal_id=g.id
         WHERE t.id=?1 AND t.group_id='core' AND t.goal_rev=1 AND g.goal_rev=1
           AND EXISTS(SELECT 1 FROM events e WHERE e.task_id=t.id AND e.goal_id=g.id
                AND e.kind='goal.created' AND e.member_id='human' AND json_extract(e.data,'$.origin_id')=g.origin_id)",
            params![task, member],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)),
        )
        .optional()?;
    let Some((goal, origin, submitted)) = initial else {
        return Ok(None);
    };
    if submitted && kind == "reconsider" {
        return Ok(None);
    }
    Ok(Some(InitialGoal {
        origin,
        submitted,
        needs_name: needs_name(db, &goal)?,
    }))
}

// 仅未命名的人类新目标由分管协调者拟名一次。人类后来改过的名称永不被迟到的理解覆盖。
pub(crate) fn needs_name(db: &Connection, goal: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM events WHERE goal_id=?1 AND kind='goal.created'
        AND member_id='human' AND json_extract(data,'$.needs_name')=1)
        AND NOT EXISTS(SELECT 1 FROM events WHERE goal_id=?1 AND kind='goal.rename')",
        [goal],
        |r| r.get(0),
    )?)
}
pub(crate) fn suggest_name(db: &Connection, goal: &str, member: &str, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || !needs_name(db, goal)? {
        return Ok(());
    }
    ensure!(
        crate::goals::coordinator(db, goal)? == member,
        "仅分管协调者可拟定名称"
    );
    let name = name.chars().take(120).collect::<String>();
    let n = db.execute(
        "UPDATE goals SET name=?,updated_at=? WHERE id=? AND state='active'",
        params![name, now(), goal],
    )?;
    // 目标可能在工具回执前暂停。保留整份待补交状态，不能只落理解却漏掉拟名。
    ensure!(n == 1, "当前目标已暂停或结束，未登记拟名和理解");
    event(
        db,
        "goal.rename",
        "",
        member,
        json!({"goal_id":goal,"name":name}),
    )?;
    Ok(())
}

pub fn understand(db: &Connection, task: &str, member: &str, text: &str) -> Result<()> {
    let (p, r, src): (String, i64, String) = db.query_row(
        "SELECT goal_id,goal_rev,source FROM tasks WHERE id=?",
        [task],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    ensure!(!p.is_empty(), "工作尚未关联目标");
    revision(db, &p, "understanding", r, &redact(text), &src, member)?;
    event(
        db,
        "goal.understood",
        task,
        member,
        json!({"goal_rev":r,"message_id":src,"text":text}),
    )?;
    Ok(())
}

pub fn propose(db: &Connection, task: &str, member: &str, mut card: Value) -> Result<String> {
    let (goal,rev):(String,i64)=db.query_row("SELECT t.goal_id,coalesce(p.rev,s.default_rev) FROM tasks t LEFT JOIN goals p ON p.id=t.goal_id CROSS JOIN settings s WHERE t.id=?",[task],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let key = id("DR");
    let kind = required(&card, "kind")?.to_owned();
    ensure!(
        matches!(kind.as_str(), "question" | "proposal" | "idea"),
        "未知决定类型"
    );
    if kind == "proposal" {
        ensure!(
            card["grant"].is_object()
                || !field(&card, "goal").is_empty()
                || card["watch"].is_object()
                || card["share_ability"].is_object(),
            "请写明变更范围"
        );
        if card["share_ability"].is_object() {
            ensure!(
                card["grant"].is_null() && card["goal"].is_null() && card["watch"].is_null(),
                "跨目标分享须指明单独的能力修订"
            );
        }
        let mut changes = vec![];
        if let Some(description) = card["goal"].as_str() {
            ensure!(!goal.is_empty(), "尚无目标");
            let old: String =
                db.query_row("SELECT goal FROM goals WHERE id=?", [&goal], |r| r.get(0))?;
            changes.push(json!({"label":"目标","before":old,"after":description}));
        }
        if card["grant"].is_object() {
            let before = grants(db, &goal)?;
            ensure!(card["grant"]["roots"].is_array(), "缺少可写目录");
            let old = Runtimes::read(&before)?;
            let new = Runtimes::for_goal(&goal, &card["grant"])?;
            if old != new {
                changes.push(json!({"label":"运行环境","before":old.label(),"after":new.label()}));
            }
            if before["roots"] != card["grant"]["roots"] {
                let label = |v: &Value| {
                    let paths = v
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("、");
                    if paths.is_empty() {
                        "无".to_owned()
                    } else {
                        paths
                    }
                };
                changes.push(json!({"label":"可写目录","before":label(&before["roots"]),"after":label(&card["grant"]["roots"])}));
            }
        }
        if !changes.is_empty() {
            card["changes"] = json!(changes);
        }
    }
    card["id"] = json!(key);
    let msg = message(
        db,
        task,
        member,
        "decision",
        required(&card, "text")?,
        card.clone(),
    )?;
    db.execute("INSERT INTO decisions(id,goal_id,task_id,message_id,kind,card,created_at,goal_rev) VALUES(?,?,?,?,?,?,?,?)",
        params![key,goal,task,msg,kind,clean(card).to_string(),now(),rev])?;
    event(
        db,
        "decision.requested",
        task,
        member,
        json!({"decision_id":key,"message_id":msg,"kind":kind}),
    )?;
    Ok(key)
}

pub fn check_rev(input: &Value, rev: i64) -> Result<()> {
    ensure!(
        input["rev"].as_i64() == Some(rev),
        "内容已变更，当前修订为 {rev}，请核对后再提交"
    );
    Ok(())
}

pub fn stop(db: &Connection, task: &str, why: &str) -> Result<()> {
    stop_by(db, task, why, "human")
}

pub(crate) fn stop_by(db: &Connection, task: &str, why: &str, actor: &str) -> Result<()> {
    // 结果未知的任务一并停下，原回执照旧保留。
    let affected=query(db,"WITH RECURSIVE tree(id) AS (SELECT id FROM tasks WHERE id=? UNION SELECT t.id FROM tasks t JOIN tree ON t.parent_id=tree.id)
        SELECT id,group_id FROM tasks WHERE id IN tree AND state IN ('queued','running','waiting','unknown')",[task])?;
    for t in &affected {
        let key = field(t, "id");
        db.execute("UPDATE jobs SET state='stopped' WHERE task_id=? AND state IN ('running','queued','claimed','waiting')",[key])?;
        db.execute("UPDATE follows SET state='paused',rev=rev+1,pending='',observed='',error='复核已停止' WHERE pending=? AND state='active'",[key])?;
        crate::queue::finish_task(
            db,
            key,
            crate::queue::TaskState::Stopped,
            why,
            actor,
            json!({"why":why,"root":task}),
        )?;
    }
    // 停下的工作不会再有协调者来解散它的临时群。群里没有别的在办工作时，由宿主安排解散。
    for t in &affected {
        let group = field(t, "group_id");
        let idle: bool = db.query_row(
            "SELECT temporary=1 AND NOT EXISTS(SELECT 1 FROM tasks WHERE group_id=?1
                AND state IN ('queued','running','waiting','unknown')) FROM groups WHERE id=?1",
            [group],
            |r| r.get(0),
        )?;
        if idle {
            super::improve::close_group(db, group, why)?;
        }
    }
    Ok(())
}

pub fn reopen(db: &Connection, task: &str, member: &str, reason: &str) -> Result<()> {
    let row = one(
        db,
        "SELECT t.*,p.state goal_state FROM tasks t LEFT JOIN goals p ON p.id=t.goal_id WHERE t.id=?",
        [task],
    )?;
    ensure!(
        !matches!(field(&row, "goal_state"), "terminated" | "done"),
        "目标已结束"
    );
    ensure!(
        matches!(field(&row, "state"), "done" | "failed"),
        "只能重新打开已完成或已确认失败的任务"
    );
    ensure!(row["origin"] != "watch", "持续关注只能按原委托重新核对");
    crate::checklist::revise(db, task)?;
    let corrects: String = db.query_row(
        "SELECT id FROM events WHERE task_id=? ORDER BY seq DESC LIMIT 1",
        [task],
        |r| r.get(0),
    )?;
    // 在清理前重开时，当前候选、分支和基线由新修订接管。旧修订的清理不能再删除它们。
    db.execute("UPDATE tasks SET state='queued',rev=rev+1,updated_at=?,progress=?,cleaned=0,
        worktree=CASE WHEN cleaned=1 THEN '' ELSE worktree END,
        goal_rev=coalesce((SELECT goal_rev FROM goals WHERE goals.id=tasks.goal_id),goal_rev) WHERE id=?",
        params![now(),reason,task])?;
    db.execute(
        "UPDATE artifacts SET status='需要修正' WHERE task_id=?",
        [task],
    )?;
    event(
        db,
        "task.reopened",
        task,
        member,
        json!({"reason":reason,"corrects":corrects}),
    )?;
    let owner:String=db.query_row("SELECT m.id FROM members m LEFT JOIN jobs j ON j.member_id=m.id AND j.task_id=?1
        WHERE m.group_id=?2 AND m.status='active' AND m.role IN ('co','re','en') AND (j.id IS NOT NULL OR m.role='co')
        ORDER BY (j.id IS NOT NULL) DESC,j.rowid DESC LIMIT 1",params![task,field(&row,"group_id")], |r|r.get(0))?;
    db.execute(
        "UPDATE tasks SET member_id=? WHERE id=?",
        params![owner, task],
    )?;
    enqueue(
        db,
        task,
        &owner,
        "repair",
        &format!("根据反例重开。核实根因、受影响成果与反向用例，在原条件下重验。\n{reason}"),
    )?;
    Ok(())
}

// 修订使旧交付失效。保留旧动作和未知效果，新尝试从核对开始。
pub fn invalidate(db: &Connection, task: &str, reason: &str, source: &str) -> Result<()> {
    invalidate_by(db, task, reason, source, "human")
}
pub fn invalidate_by(
    db: &Connection,
    task: &str,
    reason: &str,
    source: &str,
    actor: &str,
) -> Result<()> {
    invalidate_task(db, task, reason, source, actor, None)
}
fn invalidate_task(
    db: &Connection,
    task: &str,
    reason: &str,
    source: &str,
    actor: &str,
    affected_worker: Option<&str>,
) -> Result<()> {
    let t = one(
        db,
        "SELECT state,member_id,rev,group_id,origin FROM tasks WHERE id=?",
        [task],
    )?;
    if !matches!(field(&t, "state"), "running" | "queued" | "waiting")
        || crate::checklist::retiring(db, task)?
    {
        return Ok(());
    }
    if t["origin"] == "improvement" {
        return super::improve::revoke_task(db, task, reason);
    }
    let last: String = db
        .query_row(
            "SELECT id FROM events WHERE task_id=? ORDER BY seq DESC LIMIT 1",
            [task],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default();
    db.execute("UPDATE jobs SET state='stopped' WHERE task_id=? AND state IN ('running','queued','claimed','waiting')",[task])?;
    if t["origin"] == "watch" {
        // 新一轮必须由跟进调度器取得有效对象、最新目标和原有基线。
        crate::follow::invalidate(db, task, reason, actor)?;
        return Ok(());
    }
    crate::checklist::revise(db, task)?;
    db.execute("UPDATE tasks SET rev=rev+1,updated_at=?,state='queued',goal_rev=coalesce((SELECT goal_rev FROM goals WHERE goals.id=tasks.goal_id),goal_rev),
        progress='待重新判断',source=CASE WHEN ?='' THEN source ELSE ? END WHERE id=?",params![now(),source,source,task])?;
    db.execute(
        "UPDATE artifacts SET status='需要修正' WHERE task_id=?",
        [task],
    )?;
    event(
        db,
        "basis.invalidated",
        task,
        actor,
        json!({"corrects":last,"reason":reason,"message_id":source}),
    )?;
    let member = if field(&t, "group_id") == "core" {
        &crate::goals::owner(db, task)?
    } else {
        // 任务上的最后领取人可能只是并发检查者。收窄后交还实际持有旧权限的成员。
        affected_worker.unwrap_or_else(|| field(&t, "member_id"))
    };
    let next = enqueue(
        db,
        task,
        member,
        "reconsider",
        &format!(
            "先核对已有回执和未确认的效果，不重复已发出的操作。根据最新材料重新判断并重验。\n{reason}"
        ),
    )?;
    crate::checklist::reconsider(db, task, &next)?;
    Ok(())
}

fn goal_control(
    db: &Connection,
    root: &Path,
    key: &str,
    action: &str,
    input: &Value,
    source: &str,
) -> Result<()> {
    let p = if key.is_empty() {
        one(
            db,
            "SELECT default_rev AS rev,'active' AS state FROM settings",
            [],
        )?
    } else {
        one(db, "SELECT * FROM goals WHERE id=?", [key])?
    };
    let rev = p["rev"].as_i64().unwrap() + 1;
    ensure!(
        !matches!(field(&p, "state"), "terminated" | "done"),
        "目标已结束"
    );
    ensure!(!key.is_empty() || action == "grant", "请选择目标");
    let active = || {
        query(
            db,
            "SELECT id,public FROM tasks WHERE goal_id=? AND state IN('queued','running','waiting')",
            [key],
        )
    };
    let mut record = json!({"goal_id":key,"rev":rev,"message_id":source});
    match action {
        "pause" | "resume" | "terminate" => {
            let state = match action {
                "pause" => {
                    ensure!(field(&p, "state") == "active", "目标未在推进");
                    "paused"
                }
                "resume" => {
                    ensure!(field(&p, "state") == "paused", "目标未暂停");
                    "active"
                }
                _ => "terminated",
            };
            db.execute(
                "UPDATE goals SET state=?,rev=?,updated_at=? WHERE id=?",
                params![state, rev, now(), key],
            )?;
            if state == "terminated" {
                for row in active()? {
                    stop(db, field(&row, "id"), "目标已终止")?;
                }
                db.execute("UPDATE follows SET state='revoked',rev=rev+1,baseline='',observed='',pending='' WHERE goal_id=?",[key])?;
            }
            record["reason"] = input["reason"].clone();
        }
        "rename" => {
            ensure!(key != "e0-self", "预设目标名称不可修改");
            let name = required(input, "text")?.trim();
            db.execute(
                "UPDATE goals SET name=?,rev=?,updated_at=? WHERE id=?",
                params![name, rev, now(), key],
            )?;
            record["name"] = json!(name);
        }
        "goal" | "withdraw" => {
            let text = if action == "goal" {
                required(input, "text")?.to_owned()
            } else {
                db.query_row("SELECT text FROM revisions WHERE goal_id=? AND kind='goal' AND withdrawn=0 ORDER BY seq DESC LIMIT 1 OFFSET 1",[key],|r|r.get::<_,String>(0)).context("没有可恢复的上一版目标")?
            };
            let goal_rev = p["goal_rev"].as_i64().unwrap() + 1;
            db.execute(
                "UPDATE goals SET goal=?,goal_rev=?,rev=?,updated_at=? WHERE id=?",
                params![text, goal_rev, rev, now(), key],
            )?;
            if action == "withdraw" {
                db.execute(
                    "UPDATE revisions SET withdrawn=1 WHERE goal_id=? AND kind='goal' AND rev=?",
                    params![key, goal_rev - 1],
                )?;
            }
            revision(db, key, "goal", goal_rev, &text, source, "")?;
            for row in active()? {
                if row["public"] == 1 {
                    let public = field(&row, "id");
                    db.execute("UPDATE tasks SET goal_rev=?,rev=rev+1,updated_at=?,progress='目标已变更，待重新核对' WHERE id=?",
                        params![goal_rev,now(),public])?;
                    event(
                        db,
                        "basis.invalidated",
                        public,
                        "human",
                        json!({"goal_rev":goal_rev,"reason":"公开工作的目标已修订"}),
                    )?;
                } else {
                    invalidate(db, field(&row, "id"), &format!("目标已修订为 {text}"), "")?;
                }
            }
            crate::ensemble::refresh_claims(db, key)?;
            record["goal_rev"] = json!(goal_rev);
            record["text"] = json!(text);
        }
        "grant" => {
            let old = grants(db, key)?;
            let new = check_scope(root, &input["grant"])?;
            let body = new.to_string();
            if key.is_empty() {
                db.execute(
                    "UPDATE settings SET default_grant=?,default_rev=?",
                    params![body, rev],
                )?;
            } else {
                db.execute(
                    "UPDATE goals SET grant_json=?,rev=?,updated_at=? WHERE id=?",
                    params![body, rev, now(), key],
                )?;
            }
            revision(db, key, "grant", rev, &body, source, "")?;
            let narrowed = Runtimes::read(&old)?.expands(Runtimes::read(&new)?)
                || old["roots"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|p| !new["roots"].as_array().unwrap().contains(p));
            if narrowed {
                let jobs = query(
                    db,
                    "SELECT t.id,t.group_id,j.grants,j.member_id worker FROM jobs j JOIN tasks t ON t.id=j.task_id
                    WHERE t.goal_id=? AND j.state IN ('claimed','running') ORDER BY j.rowid",
                    [key],
                )?;
                let mut interrupted = std::collections::HashSet::new();
                for t in &jobs {
                    let snapshot = parsed(field(t, "grants"));
                    // 缺少完整回合快照时，以调整前已允许的最大范围核对旧回合。
                    let held = if snapshot["roots"].is_array() {
                        &snapshot
                    } else {
                        &old
                    };
                    let current = crate::ensemble::effective_grant(db, key, field(t, "group_id"))?;
                    let changed = Runtimes::read(held)?.expands(Runtimes::read(&current)?)
                        || held["roots"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .any(|root| {
                                !current["roots"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(Value::as_str)
                                    .any(|cap| Path::new(root).starts_with(cap))
                            });
                    if changed && interrupted.insert(field(t, "id")) {
                        invalidate_task(
                            db,
                            field(t, "id"),
                            "授权已收窄，按当前范围接续",
                            "",
                            "human",
                            Some(field(t, "worker")),
                        )?;
                    }
                }
            }
            record["grant"] = new;
        }
        _ => bail!("不支持的目标操作"),
    }
    if matches!(action, "pause" | "resume" | "rename") {
        // 调度状态和显示名称不改变目标或授权范围。只衔接原本有效的待决提议。
        db.execute(
            "UPDATE decisions SET goal_rev=? WHERE goal_id=? AND goal_rev=? AND state='pending'",
            params![rev, key, rev - 1],
        )?;
    }
    event(db, &format!("goal.{action}"), "", "human", record)?;
    Ok(())
}

pub fn apply(db: &Connection, root: &Path, input: &Value) -> Result<Value> {
    if let Some(pending) = crate::approval::control_request(db, root, input)? {
        return Ok(pending);
    }
    execute(db, root, input)
}

pub(crate) fn execute(db: &Connection, root: &Path, input: &Value) -> Result<Value> {
    let action = required(input, "action")?;
    let key = field(input, "id");
    match action {
        "profile" => {
            let name = required(input, "name")?.trim();
            ensure!(
                !name.is_empty()
                    && name.chars().count() <= 12
                    && !name.chars().any(char::is_control),
                "称呼须为 1 至 12 个字，不能包含控制字符"
            );
            if db.execute(
                "INSERT INTO human_profile VALUES(1,?) ON CONFLICT(id)
                 DO UPDATE SET name=excluded.name WHERE NOT ? AND name<>excluded.name",
                params![name, input["initial"] == true],
            )? != 0
            {
                event(db, "profile.changed", "", "human", json!({}))?;
            }
            return Ok(json!({"name":person(db)?}));
        }
        "check_add" | "check_remove" | "check_rule" => {
            return crate::checklist::edit(db, key, input);
        }
        "require_work" => return crate::checklist::require_work(db, key),
        "stop" => {
            let t = one(db, "SELECT state,rev FROM tasks WHERE id=?", [key])?;
            check_rev(input, t["rev"].as_i64().unwrap())?;
            stop(db, key, "手动停止")?;
            return one(db, "SELECT id,state,rev FROM tasks WHERE id=?", [key]);
        }
        "approve" | "reject" => {
            let request = one(db, "SELECT * FROM decisions WHERE id=?", [key])?;
            check_rev(input, request["rev"].as_i64().unwrap())?;
            ensure!(
                field(&request, "state") == "pending" && field(&request, "kind") == "proposal",
                "此项决定已处理"
            );
            let goal = field(&request, "goal_id");
            let task = field(&request, "task_id");
            let message_id = field(&request, "message_id");
            let mut card = parsed(field(&request, "card"));
            if action == "approve" {
                let rev: i64 = if goal.is_empty() {
                    db.query_row("SELECT default_rev FROM settings", [], |r| r.get(0))?
                } else {
                    db.query_row("SELECT rev FROM goals WHERE id=?", [goal], |r| r.get(0))?
                };
                ensure!(
                    request["goal_rev"] == rev,
                    "提议依据已变更，请让核心群重新核对"
                );
                if card["share_ability"].is_object() {
                    ensure!(
                        input["goal"].is_null() && input["grant"].is_null(),
                        "不能同时变更其他目标或授权"
                    );
                }
                if input["goal"].is_string() {
                    card["goal"] = input["goal"].clone();
                }
                if input["grant"].is_object() {
                    card["grant"] = input["grant"].clone();
                }
                if let Some(description) = card["goal"].as_str() {
                    goal_control(
                        db,
                        root,
                        goal,
                        "goal",
                        &json!({"text":description}),
                        message_id,
                    )?;
                }
                if card["grant"].is_object() {
                    goal_control(db, root, goal, "grant", &card, message_id)?;
                }
                if card["watch"].is_object() {
                    crate::follow::create(
                        db,
                        task,
                        &crate::goals::owner(db, task)?,
                        &card["watch"],
                    )?;
                }
            }
            let state = if action == "approve" {
                "approved"
            } else {
                "rejected"
            };
            db.execute(
                "UPDATE decisions SET state=?,rev=rev+1,answer=? WHERE id=?",
                params![
                    state,
                    if action == "approve" {
                        "已批准"
                    } else {
                        "已拒绝"
                    },
                    key
                ],
            )?;
            event(
                db,
                "decision.resolved",
                task,
                "human",
                json!({"decision_id":key,"state":state,"message_id":message_id}),
            )?;
            if card["watch"].is_null() && action == "approve" {
                let done: bool =
                    db.query_row("SELECT state='done' FROM tasks WHERE id=?", [task], |r| {
                        r.get(0)
                    })?;
                if done {
                    reopen(
                        db,
                        task,
                        "human",
                        &format!("{}已批准提议，请核对最新范围后继续", person(db)?),
                    )?;
                }
            }
        }
        "follow.pause" | "follow.resume" | "follow.revoke" => crate::follow::control(db, input)?,
        "grant" | "pause" | "resume" | "terminate" | "goal" | "rename" | "withdraw" => {
            let rev: i64 = if key.is_empty() {
                db.query_row("SELECT default_rev FROM settings", [], |r| r.get(0))?
            } else {
                db.query_row("SELECT rev FROM goals WHERE id=?", [key], |r| r.get(0))?
            };
            check_rev(input, rev)?;
            goal_control(db, root, key, action, input, "")?;
            let revision = rev + 1;
            return Ok(json!({"id":key,"rev":revision}));
        }
        _ => bail!("未知的控制操作"),
    }
    Ok(json!({"id":key,"action":action}))
}
