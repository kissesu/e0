//! 跨群授权沿创建关系收窄。配置描述角色，宿主始终用实际身份和目标校验。
use super::*;
use crate::control;

pub(super) fn recipient(db: &Connection, goal: &str, group: &str) -> Result<String> {
    db.query_row(
        "SELECT m.id FROM groups g JOIN members m ON m.group_id=g.id
         LEFT JOIN group_lifecycle l ON l.group_id=g.id
         WHERE g.id=?1 AND (g.id='core' OR g.goal_id=?2) AND m.role='co' AND m.status='active' AND (g.id<>'core' OR m.id=(SELECT coordinator FROM goals WHERE id=?2))
         AND EXISTS(SELECT 1 FROM goals p WHERE p.id=?2 AND p.state='active')
         AND coalesce(l.close_requested,0)=0 AND ((g.status='active' AND coalesce(l.stage,'ready')='ready')
           OR (g.status='paused' AND l.stage='preparing'))",
        params![group,goal], |r|r.get(0)).context("接收群不属于该目标或已停止接收工作")
}

fn dirs(grant: &Value) -> impl Iterator<Item = &Path> {
    grant["roots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(Path::new)
}

pub fn scope(db: &Connection, goal: &str, group: &str) -> Result<Value> {
    let mut current = control::grants(db, goal)?;
    current["board_read"] = json!(true);
    current["board_write"] = json!(true);
    let mut at = group.to_owned();
    let mut visited = std::collections::HashSet::new();
    while at != CORE {
        ensure!(visited.insert(at.clone()), "群创建关系出现循环");
        let row = one(
            db,
            "SELECT creator,scope FROM groups WHERE id=? AND goal_id=? AND goal_id<>''",
            params![at, goal],
        )?;
        let limits = parsed(field(&row, "scope"));
        let mut allowed = Vec::new();
        for root in dirs(&current) {
            for cap in dirs(&limits) {
                if root.starts_with(cap) || cap.starts_with(root) {
                    let smaller = if root.starts_with(cap) { root } else { cap };
                    if !allowed.contains(&smaller) {
                        allowed.push(smaller)
                    }
                }
            }
        }
        current["roots"] = json!(allowed);
        for key in ["board_read", "board_write"] {
            current[key] = json!(
                current[key] == true && limits[key].as_bool().unwrap_or(key.starts_with("board_"))
            );
        }
        at = field(&row, "creator").to_owned();
    }
    Ok(current)
}

pub fn effective_grant(db: &Connection, goal: &str, group: &str) -> Result<Value> {
    if group == CORE {
        return control::grants(db, goal);
    }
    let limits = scope(db, goal, group)?;
    let mut grant = json!({"roots":limits["roots"]});
    // 运行环境按目标授权。工作群只继承同一目标的当前决定，创建群时不能自行打开。
    if limits.get("runtimes").is_some() {
        grant["runtimes"] = limits["runtimes"].clone();
    }
    Ok(grant)
}

fn restrict(db: &Connection, root: &Path, a: &Actor, request: &Value) -> Result<Value> {
    let parent = scope(db, &a.goal, &a.group)?;
    let mut next = parent.clone();
    if let Some(fields) = request.as_object() {
        for (key, value) in fields {
            if !matches!(key.as_str(), "roots" | "board_read" | "board_write") {
                continue;
            }
            if value == true {
                ensure!(parent[key] == true, "授权不能超出创建群的范围")
            }
            next[key] = value.clone();
        }
    }
    let grant = control::check_scope(root, &next)?;
    ensure!(
        dirs(&grant).all(|path| dirs(&parent).any(|cap| path.starts_with(cap))),
        "不能扩大目录授权"
    );
    next["roots"] = grant["roots"].clone();
    Ok(next)
}

pub(super) fn create(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    recipient(db, &a.goal, &a.group)?;
    ensure!(args.get("signal").is_none(), "工作群不能订阅跨目标信号");
    for key in ["name", "mission", "work_scope", "exit_when"] {
        crate::db::required(args, key)?;
    }
    let name = field(args, "name");
    ensure!(!name.chars().any(char::is_control), "群名只能包含单行文字");
    let temporary = args["temporary"].as_bool().unwrap_or(true);
    ensure!(
        temporary || !field(args, "reason").trim().is_empty(),
        "长期工作群必须登记理由"
    );
    let exit = field(args, "exit_when");
    ensure!(!exit.trim().is_empty(), "工作群须明确完成条件");
    let grant = restrict(db, root, a, &args["scope"])?;
    let group = id("G");
    let workspace = root.join("work").join(&group);
    let at = now();
    db.execute("INSERT INTO groups(id,name,goal_id,creator,status,temporary,mission,exit_when,scope,workspace,created_at)
        VALUES(?,?,?,?,'paused',?,?,?,?,?,?)",
        params![group,name,a.goal,a.group,temporary,field(args,"mission"),exit,grant.to_string(),workspace.to_string_lossy(),at])?;
    db.execute("INSERT INTO group_lifecycle(group_id,stage,task_id,author_id,reason,work_scope,steward,updated_at)
        VALUES(?,'preparing',?,?,?,?,?,?)",params![group,a.task,a.member,field(args,"reason"),field(args,"work_scope"),a.group,at])?;
    a.record(db,"group.created",json!({"group_id":group,"name":name,"kind":"work","creator":a.group,"temporary":temporary,
        "mission":args["mission"],"exit_when":exit,"scope":grant,"work_scope":args["work_scope"],"reason":args["reason"],
        "workspace":workspace,"stage":"preparing"}))?;
    roster::seed_group(db, root, &group, a)?;
    let members = query(
        db,
        "SELECT id,role,name,checks FROM members WHERE group_id=? ORDER BY rowid",
        [&group],
    )?;
    Ok(json!({"id":group,"group_id":group,"stage":"preparing","members":members,"scope":grant}))
}

pub fn prepared(db: &Connection, root: &Path, group: &str) -> Result<()> {
    let row = one(
        db,
        "SELECT g.workspace,g.creator,l.task_id,l.stage FROM groups g JOIN group_lifecycle l ON l.group_id=g.id WHERE g.id=?",
        [group],
    )?;
    if row["stage"] != "preparing" {
        return Ok(());
    }
    let path = root.join("work").join(group);
    ensure!(
        path == Path::new(field(&row, "workspace")) && path.symlink_metadata()?.is_dir(),
        "工作环境尚未就绪"
    );
    db.execute("UPDATE group_lifecycle SET stage=CASE WHEN close_requested THEN 'closing' ELSE 'ready' END,updated_at=? WHERE group_id=?",params![now(),group])?;
    db.execute(
        "UPDATE groups SET status='active',rev=rev+1 WHERE id=?",
        [group],
    )?;
    event(
        db,
        "group.prepared",
        field(&row, "task_id"),
        "host",
        json!({"group_id":group,"creator":row["creator"],"workspace":path}),
    )?;
    Ok(())
}

fn manages(db: &Connection, a: &Actor, group: &str) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM group_lifecycle l JOIN groups g ON l.group_id=g.id
        WHERE g.id=? AND g.goal_id=? AND g.id<>'core' AND l.stage IN ('preparing','ready') AND l.close_requested=0 AND (l.steward=? OR ?='core'))",
        params![group,a.goal,a.group,a.group],|r|r.get(0))?)
}

pub(super) fn configure(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let group = field(args, "group");
    if group == CORE && a.group == CORE && a.role == "co" {
        return config::team_config(db, root, a, args);
    }
    ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM group_lifecycle l JOIN groups g ON l.group_id=g.id
        LEFT JOIN members m ON m.group_id=g.id AND m.id=?4 WHERE g.id=?1 AND g.goal_id=?2 AND l.steward=?3
        AND g.id<>'core' AND l.stage IN ('preparing','ready') AND (?4='' OR m.status<>'disabled'))",
        params![group,a.goal,a.group,field(args,"member")], |r|r.get::<_,bool>(0))?,
        "仅创建或接管该群的团队可配置它和它的成员");
    config::team_config(db, root, a, args)
}

pub(super) fn can_handoff(db: &Connection, a: &Actor, group: &str) -> Result<bool> {
    Ok(a.group == group || manages(db, a, group)?)
}

pub(super) fn release(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let group = field(args, "group");
    ensure!(
        group != CORE && can_handoff(db, a, group)?,
        "不能解散核心群或其他团队名下的群"
    );
    let tools = args["tools"].as_array().cloned().unwrap_or_default();
    for item in &tools {
        ensure!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM artifacts a JOIN tasks t ON t.id=a.task_id
            WHERE a.id=? AND t.group_id=? AND a.goal_id=?)",
                params![item.as_str(), group, a.goal],
                |r| r.get::<_, bool>(0)
            )?,
            "移交的工具必须是该群的真实成果"
        );
    }
    let nested=query(db,"WITH RECURSIVE children(id) AS (
        SELECT ?1 UNION SELECT g.id FROM groups g JOIN group_lifecycle l ON l.group_id=g.id JOIN children p ON l.steward=p.id
        WHERE g.temporary AND l.stage IN ('ready','preparing') AND l.close_requested=0)
        SELECT id FROM children", [group])?;
    for row in &nested {
        let key = field(row, "id");
        let keep = if key == group {
            json!(tools)
        } else {
            json!([])
        };
        let n=db.execute("UPDATE group_lifecycle SET stage=CASE WHEN stage='preparing' THEN stage ELSE 'closing' END,
            close_requested=1,reason=?,retention=?,updated_at=?
            WHERE group_id=? AND stage IN ('ready','preparing') AND close_requested=0",
            params![field(args,"reason"),keep.to_string(),now(),key])?;
        ensure!(n == 1, "已有解散登记");
        a.record(
            db,
            "group.closing",
            json!({"group_id":key,"root":group,"reason":args["reason"],"tools":keep}),
        )?;
    }
    Ok(json!({"id":group,"stage":"closing","groups":nested}))
}

// 子群与创建者一起解散时，沿托管关系找到仍会保留工作环境的接收群。
fn receiver(db: &Connection, row: &Value) -> Result<Value> {
    one(db,"WITH RECURSIVE owners(id) AS (
          SELECT ?1 UNION SELECT l.steward FROM owners o JOIN group_lifecycle l ON l.group_id=o.id WHERE l.close_requested=1)
        SELECT g.id,g.workspace,m.id member FROM owners o JOIN groups g ON g.id=o.id
          JOIN members m ON m.group_id=g.id AND m.role='co' AND m.status='active' AND (g.id<>'core' OR m.id=(SELECT coordinator FROM goals WHERE id=?2))
          LEFT JOIN group_lifecycle l ON l.group_id=g.id
        WHERE (g.id='core' OR g.goal_id=?2) AND g.status='active' AND coalesce(l.close_requested,0)=0",
        params![field(row,"steward"),field(row,"goal_id")]).context("未找到本目标内可保留成果的接收群")
}

fn deliver(db: &Connection, row: &Value, owner: &Value, retained: &[Value]) -> Result<String> {
    if retained.is_empty() {
        return Ok(String::new());
    }
    let group = field(row, "group_id");
    let task = field(row, "task_id");
    let recipient = field(owner, "member");
    let key = id("GM");
    // 不另起回合。宿主核对清理完毕后，创建群在本目标下一次工作时取得材料定位。
    let note = json!({"from_group":group,"to_group":owner["id"],"message_id":key,"kind":"group_retention",
        "text":"已交接的成果和复用工具","artifacts":retained});
    db.execute(
        "INSERT INTO handoffs(id,task_id,goal_id,sender,recipient,text,created_at,kind,source_job)
        VALUES(?,?,?,?,?,?,?,'group_retention','')",
        params![
            key,
            task,
            field(row, "goal_id"),
            group,
            recipient,
            note.to_string(),
            now()
        ],
    )?;
    let mut record = note;
    record["group_id"] = group.into();
    event(db, "group.message", task, "host", record)?;
    Ok(key)
}

// 工作树收拢与进程停用由宿主在事务外进行。最后一次提交保存归属与可重放的证据，
// 只在没有可运行的工作、没有待接手任务时才允许回收该群目录。
pub(super) fn settle(db: &Connection) -> Result<()> {
    let ready = query(
        db,
        "SELECT l.*,g.creator,g.goal_id FROM group_lifecycle l JOIN groups g ON g.id=l.group_id
        WHERE l.stage='closing'
        AND NOT EXISTS(SELECT 1 FROM tasks t WHERE t.group_id=l.group_id AND t.public=0 AND
            (t.state IN ('queued','running','waiting') OR (t.cleaned=0 AND t.build<>'')))
        AND NOT EXISTS(SELECT 1 FROM group_lifecycle c JOIN groups h ON h.id=c.group_id
            WHERE (c.steward=l.group_id OR h.creator=l.group_id) AND h.temporary=1 AND c.stage!='released')
        AND NOT EXISTS(SELECT 1 FROM group_delegations d WHERE d.returned_at IS NULL
            AND (d.from_group=l.group_id OR d.to_group=l.group_id))",
        [],
    )?;
    for row in ready {
        let group = field(&row, "group_id");
        let task = field(&row, "task_id");
        let owner = receiver(db, &row)?;
        let steward = field(&owner, "id");
        let candidates=query(db,"SELECT a.id artifact,a.task_id,a.name,a.path,a.hash,a.status,a.evidence,a.member_id FROM artifacts a
            JOIN tasks t ON t.id=a.task_id WHERE t.group_id=? ORDER BY a.rowid",[group])?;
        let requested = parsed(field(&row, "retention"));
        let mut retained = Vec::new();
        let mut restricted = Vec::new();
        for mut item in candidates {
            if let Err(error) = board::check_transfer(db, field(&item, "task_id"), group, steward) {
                restricted.push(json!({"artifact":item["artifact"],"reason":error.to_string()}));
                continue;
            }
            item["tool"] = json!(
                requested
                    .as_array()
                    .is_some_and(|items| items.contains(&item["artifact"]))
            );
            if item["tool"] == true {
                let file = Path::new(field(&item, "path"))
                    .file_name()
                    .context("缺少工具文件名")?;
                item["tool_path"] = json!(
                    Path::new(field(&owner, "workspace"))
                        .join("tools")
                        .join(field(&item, "artifact"))
                        .join(file)
                );
            }
            retained.push(item);
        }
        let work = query(
            db,
            "SELECT t.id,t.state,t.rev,t.worktree,t.cleaned FROM tasks t WHERE t.group_id=? ORDER BY t.rowid",
            [group],
        )?;
        let records=query(db,"SELECT e.id,e.kind,e.task_id FROM events e WHERE e.group_id=? AND e.kind IN
            ('verification.submitted','result.submitted','board.posted','memory.written','resources.cleaned') ORDER BY e.seq",[group])?;
        let message = deliver(db, &row, &owner, &retained)?;
        let data = json!({"group_id":group,"creator":row["creator"],"steward":steward,"reason":row["reason"],"retention":retained,
            "restricted":restricted,"message_id":message,"tasks":work,"evidence":records});
        event(db, "group.delivered", task, "host", data.clone())?;
        db.execute("UPDATE group_lifecycle SET steward=?,updated_at=? WHERE steward=? AND stage IN ('ready','preparing') AND
            group_id IN (SELECT id FROM groups WHERE temporary=0)",params![steward,now(),group])?;
        event(db, "group.retained", task, "host", data.clone())?;
        board::release(db, group)?;
        db.execute("UPDATE members SET status='disabled',rev=rev+1 WHERE group_id=? AND status<>'disabled'",[group])?;
        db.execute(
            "UPDATE groups SET status='paused',rev=rev+1 WHERE id=?",
            [group],
        )?;
        db.execute("UPDATE group_lifecycle SET stage='releasing',steward=?,retention=?,updated_at=? WHERE group_id=?",
            params![steward,json!(retained).to_string(),now(),group])?;
        event(db, "group.releasing", task, "host", data)?;
    }
    Ok(())
}

pub(crate) enum Improvement<'a> {
    Fix,
    Replay,
    Rollback { hash: &'a str, merge: &'a str },
}

/// 预设目标的固定委派复用核心群已有的建群、署名和资源交接。信号不能指定成员、授权或命令。
pub(crate) fn improvement_group(
    db: &Connection,
    root: &Path,
    task: &str,
    issue: &str,
    kind: Improvement<'_>,
) -> Result<(String, String)> {
    let goal = "e0-self";
    let owner = recipient(db, goal, CORE)?;
    let row = one(
        db,
        "SELECT snapshot,rev FROM tasks WHERE id=? AND goal_id='e0-self' AND origin='improvement' AND group_id='core'",
        [task],
    )?;
    let actor = Actor {
        job: String::new(),
        attempt: String::new(),
        kind: "improvement".into(),
        group: CORE.into(),
        member: owner,
        goal: goal.into(),
        role: "co".into(),
        task: task.into(),
        rev: row["rev"].as_i64().context("任务修订不存在")?,
        snapshot: field(&row, "snapshot").into(),
        tree: None,
    };
    let (title, mission, work, exit, worker) = match kind {
        Improvement::Replay => (
            "复跑",
            "核对冻结的候选是否解决原问题并保持已有行为",
            "独立副本及无业务数据的临时环境",
            "交回原例、正常样本、历史回放的真实命令回执",
            "ve-1",
        ),
        Improvement::Rollback { .. } => (
            "回退",
            "独立核对宿主生成的撤销提交",
            "只读候选，在草稿区复测",
            "确认只撤销指定修复并保留其余主线改动",
            "ve-1",
        ),
        Improvement::Fix => (
            "修复",
            "用最小改动修复已登记问题",
            "只写已授权源码的独立工作副本",
            "交回可重建的改动并移交独立验证",
            "en-1",
        ),
    };
    let problem = one(
        db,
        "SELECT code,reproduce FROM problems WHERE id=?",
        [issue],
    )?;
    let summary = crate::problems::issue_title(&problem);
    let request = json!({"name":format!("{title}：{summary}"),"mission":mission,"work_scope":work,"exit_when":exit,"reason":format!("「改进 e0」自动处理{summary}"),
        "temporary":true,"scope":{"roots":[],"board_read":false,"board_write":false}});
    let created = create(db, root, &actor, &request)?;
    let group = field(&created, "id");
    let member = format!("{group}-{worker}");
    db.execute(
        "UPDATE tasks SET group_id=?,member_id=?,progress=? WHERE id=?",
        params![group, member, mission, task],
    )?;
    config::capture(db, root, task)?;
    if let Improvement::Rollback { hash, merge } = kind {
        let host = Actor {
            group: group.into(),
            member: "host".into(),
            tree: Some((task.into(), Ok(hash.into()))),
            ..actor
        };
        let prompt = format!("回退：{summary}。{exit}。原合并提交 {merge}，以第一父提交为主线。");
        delivery::verify(db, root, &host, &member, &prompt, "")?;
    }
    Ok((group.into(), member))
}
