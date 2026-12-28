use crate::db::*;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;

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
    let network = grant["network"].as_bool().context("缺少联网选项")?;
    let overage = grant["overage"].as_bool().unwrap_or(false);
    Ok(json!({"roots":paths,"network":network,"overage":overage}))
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
        "需要人类发起的工作"
    );
    ensure!(field(&source, "goal_id").is_empty(), "该工作已有目标");
    ensure!(
        !goal.trim().is_empty() && !name.trim().is_empty(),
        "目标名称与目标不能为空"
    );
    let key = id("GOAL");
    let at = now();
    let grant = grants(db, "")?.to_string();
    let start = field(&source, "source");
    db.execute(
        "INSERT INTO goals(id,name,goal,grant_json,origin_id,intent,created_at,updated_at)
        VALUES(?,?,?,?,?,?,?,?)",
        params![
            key,
            name,
            goal,
            grant,
            start,
            field(&source, "intent"),
            at,
            at
        ],
    )?;
    db.execute("UPDATE tasks SET goal_id=?,goal_rev=1 WHERE snapshot=(SELECT snapshot FROM tasks WHERE id=?) AND goal_id=''",params![key,task])?;
    revision(db, &key, "goal", 1, goal, start, "")?;
    revision(db, &key, "grant", 1, &grant, start, "")?;
    event(
        db,
        "goal.created",
        task,
        member,
        json!({"goal_id":key,"name":name,"goal_rev":1,"origin_id":start,"grant":parsed(&grant)}),
    )?;
    Ok(key)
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
            for (key, name) in [
                ("roots", "可写目录"),
                ("network", "联网"),
                ("overage", "付费超额"),
            ] {
                let after = &card["grant"][key];
                if &before[key] != after {
                    let label = |v: &Value| {
                        if let Some(b) = v.as_bool() {
                            if b {
                                "允许".to_string()
                            } else {
                                "不允许".to_string()
                            }
                        } else {
                            let paths = v
                                .as_array()
                                .map(|list| {
                                    list.iter()
                                        .filter_map(Value::as_str)
                                        .collect::<Vec<_>>()
                                        .join("、")
                                })
                                .unwrap_or_default();
                            if paths.is_empty() {
                                "无".into()
                            } else {
                                paths
                            }
                        }
                    };
                    changes.push(
                        json!({"label":name,"before":label(&before[key]),"after":label(after)}),
                    );
                }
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
    let affected=query(db,"WITH RECURSIVE tree(id) AS (SELECT id FROM tasks WHERE id=? UNION SELECT t.id FROM tasks t JOIN tree ON t.parent_id=tree.id)
        SELECT id FROM tasks WHERE id IN tree AND state IN ('queued','running','waiting','claimed')",[task])?;
    for t in affected {
        let key = field(&t, "id");
        db.execute(
            "UPDATE tasks SET state='stopped',rev=rev+1,updated_at=?,progress=? WHERE id=?",
            params![now(), why, key],
        )?;
        db.execute("UPDATE jobs SET state='stopped' WHERE task_id=? AND state IN ('running','queued','claimed','waiting')",[key])?;
        db.execute("UPDATE follows SET state='paused',rev=rev+1,pending='',observed='',error='复核已停止' WHERE pending=? AND state='active'",[key])?;
        event(
            db,
            "task.stopped",
            key,
            actor,
            json!({"why":why,"root":task}),
        )?;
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
    let t = one(
        db,
        "SELECT state,member_id,rev,group_id,origin FROM tasks WHERE id=?",
        [task],
    )?;
    if !matches!(
        field(&t, "state"),
        "running" | "queued" | "waiting" | "claimed"
    ) {
        return Ok(());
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
        field(&t, "member_id")
    };
    enqueue(
        db,
        task,
        member,
        "reconsider",
        &format!(
            "先核对已有回执和未确认的效果，不重复已发出的操作。根据最新材料重新判断并重验。\n{reason}"
        ),
    )?;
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
            "SELECT id,public FROM tasks WHERE goal_id=? AND state IN('queued','running','waiting','claimed')",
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
            if matches!(action, "pause" | "resume") {
                // 只改变调度状态，不改变目标或范围。已经失效的提议仍然失效。
                db.execute("UPDATE decisions SET goal_rev=? WHERE goal_id=? AND goal_rev=? AND state='pending'",
                    params![rev,key,rev-1])?;
            }
            if state == "terminated" {
                for row in active()? {
                    stop(db, field(&row, "id"), "目标已终止")?;
                }
                db.execute("UPDATE follows SET state='revoked',rev=rev+1,baseline='',observed='',pending='' WHERE goal_id=?",[key])?;
            }
            record["reason"] = input["reason"].clone();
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
            let narrowed = ["network", "overage"]
                .iter()
                .any(|k| old[k] == true && new[k] != true)
                || old["roots"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|p| !new["roots"].as_array().unwrap().contains(p));
            if narrowed {
                let jobs = query(
                    db,
                    "SELECT t.id,t.group_id,j.grants FROM jobs j JOIN tasks t ON t.id=j.task_id
                    WHERE t.goal_id=? AND j.state IN ('claimed','running')",
                    [key],
                )?;
                let mut interrupted = std::collections::HashSet::new();
                for t in &jobs {
                    let snapshot = parsed(field(t, "grants"));
                    // 缺少完整回合快照时，以调整前已允许的最大范围核对旧回合。
                    let held = if snapshot["network"].is_boolean()
                        && snapshot["roots"].is_array()
                        && snapshot["overage"].is_boolean()
                    {
                        &snapshot
                    } else {
                        &old
                    };
                    let current = crate::ensemble::effective_grant(db, key, field(t, "group_id"))?;
                    let changed = ["network", "overage"]
                        .iter()
                        .any(|k| held[k] == true && current[k] != true)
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
                        invalidate(db, field(t, "id"), "授权已收窄，按当前范围接续", "")?;
                    }
                }
            }
            if old["overage"] != true && new["overage"] == true {
                crate::queue::retry::overage_granted(db, key)?;
            }
            record["grant"] = new;
        }
        _ => bail!("不支持的目标操作"),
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
                    reopen(db, task, "human", "人类已批准提议，请核对最新范围后继续")?;
                }
            }
        }
        "follow.pause" | "follow.resume" | "follow.revoke" => crate::follow::control(db, input)?,
        "grant" | "pause" | "resume" | "terminate" | "goal" | "withdraw" => {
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
