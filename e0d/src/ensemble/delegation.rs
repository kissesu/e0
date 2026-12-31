//! 指定委派先投递，再由收件群接手。重组沿用原委派号，保存每一轮任务作者和动作。
use super::*;

fn detail(row: &Value) -> Value {
    json!({"id":row["id"],"delegation":row["id"],"mode":row["mode"],"source_task":row["source_task"],
        "target_task":row["target_task"],"from_group":row["from_group"],"to_group":row["to_group"],
        "rev":row["rev"],"state":row["state"]})
}

fn find(db: &Connection, key: &str) -> Result<Value> {
    one(db, "SELECT * FROM group_delegations WHERE id=?", [key])
}

// 只回溯已接手的重组。不能借 parent_id 读出上游人类会话或另一支委派。
const HISTORY: &str = "WITH RECURSIVE history(id) AS (
    SELECT ?1 UNION SELECT d.source_task FROM history h JOIN group_delegations d ON d.target_task=h.id
    WHERE d.goal_id=?2 AND d.mode<>'delegate' AND d.state='claimed' AND d.returned_at IS NOT NULL)";

fn require_owner(db: &Connection, task: &str) -> Result<()> {
    // 待接收的交接任务还没有执行权，组织它的上级也不能提前再次移交。
    ensure!(
        !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM group_delegations
             WHERE target_task=? AND mode<>'delegate' AND returned_at IS NULL)",
            [task],
            |r| r.get::<_, bool>(0)
        )?,
        "尚未完成上一次交接，请按现有归属安排工作"
    );
    Ok(())
}

fn handoff_text(db: &Connection, task: &str, goal: &str, reason: &str) -> Result<String> {
    // 普通委派的编号和正文始终跟随当前接手任务。自主任务沿已完成的移交找最初的标题。
    let basis = one(
        db,
        &format!(
            "{HISTORY}
          SELECT coalesce(d.text,t.title) body,t.post_id,
            (t.goal_rev<>c.goal_rev OR c.rev>1 OR coalesce(d.source_rev<>s.rev,0)) AS superseded
          FROM history h JOIN tasks t ON t.id=h.id JOIN tasks c ON c.id=?1
          LEFT JOIN group_delegations d ON d.target_task=c.id AND d.to_group=c.group_id
             AND d.goal_id=?2 AND d.mode='delegate'
          LEFT JOIN tasks s ON s.id=d.source_task
          WHERE t.goal_id=?2 ORDER BY t.rowid LIMIT 1"
        ),
        params![task, goal],
    )?;
    let mut text = String::new();
    if basis["superseded"] == 1 {
        text.push_str("历史委派，依据已变更，请按当前目标重新核对。\n");
    }
    text.push_str(field(&basis, "body"));
    let post = field(&basis, "post_id");
    if !post.is_empty() {
        text.push_str(&format!("\n原帖：{post}"));
    }
    Ok(format!("{text}\n交接依据：{reason}"))
}

// 发送与接手之间权限可能收窄。旧收件项本身不能用来证明仍有权取得其内容。
pub(super) fn check_inbox(db: &Connection, a: &Actor) -> Result<()> {
    let sources=query(db,"WITH incoming AS (
        SELECT source_task,from_group,materials FROM group_delegations WHERE target_task=?1 AND to_group=?2
          AND (returned_at IS NULL OR (mode<>'delegate' AND state='claimed')))
        SELECT source_task AS task,from_group AS owner FROM incoming
        UNION SELECT t.id,t.group_id FROM incoming d JOIN json_each(d.materials) m
          JOIN artifacts v ON v.id=json_extract(m.value,'$.id') JOIN tasks t ON t.id=v.task_id",
        params![a.task,a.group])?;
    if !sources.is_empty() {
        board::check_transfer(db, &a.task, &a.group, &a.group)?;
    }
    for source in sources {
        board::check_transfer(
            db,
            field(&source, "task"),
            field(&source, "owner"),
            &a.group,
        )?;
    }
    Ok(())
}

// 消息正文与定位信息一起留在宿主。回到发起群的内容只投给当次委派者。
fn notify(db: &Connection, row: &Value, kind: &str, text: &str, payload: Value) -> Result<String> {
    let forward = kind == "request";
    let (from, to, author, recipient, task, job, target) = if forward {
        (
            "from_group",
            "to_group",
            "sender",
            "recipient",
            "source_task",
            "source_job",
            "target_job",
        )
    } else {
        (
            "to_group",
            "from_group",
            "recipient",
            "sender",
            "target_task",
            "target_job",
            "return_job",
        )
    };
    let key = id("GM");
    let issuer = if forward {
        one(
            db,
            "SELECT j.member_id,t.group_id,j.task_id FROM jobs j JOIN tasks t ON j.task_id=t.id WHERE j.id=?",
            [field(row, job)],
        )?
    } else {
        json!({"member_id":row[author],"group_id":row[from],"task_id":row[task]})
    };
    let mut data = json!({"message_id":key,"kind":kind,"from_group":issuer["group_id"],"to_group":row[to],
        "delegation":row["id"],"rev":row["rev"],"text":text,"sender":issuer["member_id"],"recipient":row[recipient]});
    if let Some(extra) = payload.as_object() {
        for (k, v) in extra {
            data[k] = v.clone()
        }
    }
    let body = data.to_string();
    db.execute("INSERT INTO handoffs(id,task_id,goal_id,sender,recipient,text,created_at,kind,source_job,target_job)
        VALUES(?,?,?,?,?,?,?,?,?,?)",params![key,field(row,task),field(row,"goal_id"),field(&issuer,"member_id"),
        field(row,recipient),body,now(),kind,field(row,job),field(row,target)])?;
    data.as_object_mut().unwrap().remove("text");
    data["sha256"] = hash(text).into();
    event(
        db,
        "group.message",
        field(&issuer, "task_id"),
        field(&issuer, "member_id"),
        data,
    )?;
    Ok(key)
}

fn materials(db: &Connection, group: &str, a: &Actor, args: &Value) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    let goal = &a.goal;
    let receiver = field(args, "group");
    for v in args["materials"].as_array().into_iter().flatten() {
        let item=one(db,"SELECT a.id,a.name,a.hash,a.task_id,a.status FROM artifacts a JOIN tasks t ON t.id=a.task_id
            WHERE a.id=? AND a.goal_id=? AND t.group_id=?",params![v.as_str(),goal,group])
            .context("只能移交本群在当前目标已登记的成果")?;
        board::check_transfer(db, field(&item, "task_id"), group, receiver)?;
        if a.group != group {
            board::check_transfer(db, field(&item, "task_id"), group, &a.group)?;
        }
        if !items.contains(&item) {
            items.push(item)
        }
    }
    if let Some(task) = args["task"].as_str() {
        // 明确移交原任务时，第一轮就能读到原始材料。沿用原件的摘要，不重新取得最新同名文件。
        let inherited = query(
            db,
            "SELECT m.value item,t.group_id FROM group_delegations d JOIN json_each(d.materials) m
            JOIN artifacts a ON a.id=json_extract(m.value,'$.id') JOIN tasks t ON a.task_id=t.id
            WHERE d.target_task=? AND d.to_group=? AND d.goal_id=? AND a.goal_id=d.goal_id
              AND (d.returned_at IS NULL OR (d.mode<>'delegate' AND d.state='claimed'))",
            params![task, group, goal],
        )?;
        for row in inherited {
            let item = parsed(field(&row, "item"));
            board::check_transfer(
                db,
                field(&item, "task_id"),
                field(&row, "group_id"),
                receiver,
            )?;
            if !items.contains(&item) {
                items.push(item)
            }
        }
    }
    Ok(items)
}

pub(super) fn send(
    db: &Connection,
    root: &Path,
    a: &Actor,
    args: &Value,
    handoff: bool,
) -> Result<Value> {
    ensure!(
        args.get("member").is_none(),
        "委派对象只能指定一个成员或一个群"
    );
    let group = field(args, "group");
    let source = if handoff {
        field(args, "task")
    } else {
        &a.task
    };
    let row = one(
        db,
        "SELECT t.group_id,t.rev,t.dependencies FROM tasks t JOIN goals p ON t.goal_id=p.id
        WHERE t.id=? AND t.goal_id=? AND t.goal_rev=p.goal_rev AND t.public=0
            AND t.state IN ('queued','running','waiting')",
        params![source, a.goal],
    )
    .context("只能委派或移交本目标尚未结束的任务")?;
    let from = field(&row, "group_id");
    ensure!(
        from != group && organization::can_handoff(db, a, from)?,
        "只能将团队名下的任务交给其他群"
    );
    ensure!(
        args["rev"] == row["rev"],
        "任务修订已变化，请按当前修订重新判断"
    );
    let mode = if handoff {
        field(args, "mode")
    } else {
        "delegate"
    };
    let sender = if a.group == from {
        a.member.clone()
    } else {
        organization::recipient(db, &a.goal, from)?
    };
    let recipient = organization::recipient(db, &a.goal, group)?;
    board::check_transfer(db, source, from, group)?;
    if handoff {
        require_owner(db, source)?;
        if a.group != from {
            // 组织者会留有发件原文，管理权限本身不能扩大定向帖的读权。
            board::check_transfer(db, source, from, &a.group)?;
        }
        if a.task != source {
            board::check_transfer(db, &a.task, &a.group, group)?;
        }
        ensure!(
            from != CORE,
            "核心群对话任务保留在核心群，请用委派交出其中的工作"
        );
        ensure!(!db.query_row("SELECT EXISTS(SELECT 1 FROM group_delegations WHERE source_task=? AND returned_at IS NULL)",
            [source],|r|r.get::<_,bool>(0))?,"任务已有待交接的工作，先核对下游职责");
    }
    let dependencies = if handoff {
        parsed(field(&row, "dependencies"))
    } else {
        json!(repair::related(db, a, &args["dependencies"])?)
    };
    ensure!(
        !db.query_row(
            "WITH RECURSIVE deps(id) AS (SELECT value FROM json_each(?1) UNION
        SELECT d.value FROM deps q JOIN tasks t ON t.id=q.id JOIN json_each(t.dependencies) d)
        SELECT EXISTS(SELECT 1 FROM deps WHERE id=?2)",
            params![dependencies.to_string(), source],
            |r| r.get::<_, bool>(0)
        )?,
        "委派不能等待本身"
    );
    for dependency in dependencies.as_array().into_iter().flatten() {
        let task = dependency.as_str().context("缺少依赖任务编号")?;
        let owner: String = db.query_row(
            "SELECT group_id FROM tasks WHERE id=? AND goal_id=?",
            params![task, a.goal],
            |r| r.get(0),
        )?;
        board::check_transfer(db, task, &owner, group)?;
    }
    let materials = materials(db, from, a, args)?;
    let description;
    let text = if handoff {
        description = handoff_text(db, source, &a.goal, field(args, "reason"))?;
        &description
    } else {
        field(args, "text")
    };
    let key = id("DG");
    let kind = if handoff {
        "group_handoff"
    } else {
        "group_delegate"
    };
    let (task, job) = route(db, root, source, group, kind, text)?;
    if handoff {
        // 接手确认前只能读取原候选，接手后另起可写回合。
        db.execute("UPDATE tasks SET worktree=(SELECT worktree FROM tasks WHERE id=?1)
            WHERE id=?2 AND EXISTS(SELECT 1 FROM work_items WHERE target_task=?1 AND section='do' AND completed_at IS NULL)",
            params![source,task])?;
    }
    let reply = {
        let wait = enqueue(
            db,
            source,
            &sender,
            "group_result",
            "核对返回的成果、验证依据和未决事项，再判断本项工作。",
        )?;
        db.execute("UPDATE jobs SET state='waiting' WHERE id=?", [&wait])?;
        wait
    };
    db.execute(
        "UPDATE tasks SET dependencies=? WHERE id=?",
        params![dependencies.to_string(), task],
    )?;
    db.execute("UPDATE jobs SET prompt=? WHERE id=?",params![format!("核对委派 {key} 与材料。愿意接手时先用 e0_task_claim 提交 delegation 和委派修订 1，不能接手则说明阻塞理由。移交时先对账未决动作，不能重复执行效果未知的外部操作。"),job])?;
    let at = now();
    db.execute("INSERT INTO group_delegations(id,goal_id,source_task,target_task,from_group,to_group,sender,recipient,
        mode,state,source_rev,text,materials,dependencies,source_job,target_job,return_job,created_at,updated_at)
        VALUES(?,?,?,?,?,?,?,?,?,'pending',?,?,?,?,?,?,?,?,?)",
        params![key,a.goal,source,task,from,group,sender,recipient,mode,row["rev"].as_i64(),text,
            json!(materials).to_string(),dependencies.to_string(),a.job,job,reply,at,at])?;
    let record = find(db, &key)?;
    let mut data = detail(&record);
    data["message_id"] = notify(
        db,
        &record,
        "request",
        text,
        json!({"mode":mode,"source_task":source,"target_task":task,
        "source_rev":row["rev"],"materials":materials,"dependencies":dependencies}),
    )?
    .into();
    data["source_rev"] = row["rev"].clone();
    data["job_id"] = job.into();
    data["reason"] = if handoff {
        args["reason"].clone()
    } else {
        text.into()
    };
    if handoff
        && source == a.task
        && db.query_row(
            "SELECT worktree LIKE 'W-%' FROM tasks WHERE id=?",
            [source],
            |r| r.get::<_, bool>(0),
        )?
    {
        data["end_turn"] = json!(true);
    }
    a.record(
        db,
        if handoff {
            "task.handoff"
        } else {
            "task.delegated"
        },
        data.clone(),
    )?;
    Ok(data)
}

fn addressed(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let row = find(db, field(args, "delegation"))?;
    ensure!(
        row["target_task"] == a.task
            && row["to_group"] == a.group
            && row["goal_id"] == a.goal
            && row["recipient"] == a.member
            && row["returned_at"].is_null(),
        "仅接收群可处理该委派"
    );
    ensure!(row["rev"] == args["rev"], "委派已有新修订");
    Ok(row)
}

pub(super) fn claim(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let row = addressed(db, a, args)?;
    check_inbox(db, a)?;
    ensure!(row["state"] == "pending", "委派已接手");
    let source = field(&row, "source_task");
    ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE id=? AND rev=? AND state IN ('running','queued','waiting'))",
        params![source,row["source_rev"].as_i64()], |r|r.get::<_,bool>(0))?,"原任务已停止或修订发生变化");
    let key = field(&row, "id");
    db.execute(
        "UPDATE group_delegations SET state='claimed',rev=rev+1,updated_at=? WHERE id=?",
        params![now(), key],
    )?;
    let current = find(db, key)?;
    let mut data = detail(&current);
    data["message_id"] = notify(db, &current, "claimed", "已接手。", Value::Null)?.into();
    a.record(db, "task.accepted", data.clone())?;
    if row["mode"] != "delegate" {
        transfer(db, a, &current, &mut data)?;
    }
    Ok(data)
}

fn transfer(db: &Connection, a: &Actor, row: &Value, data: &mut Value) -> Result<()> {
    let old = field(row, "source_task");
    let from = field(row, "from_group");
    require_owner(db, old)?;
    let assignment = query(
        db,
        "SELECT i.id,w.source_job FROM work_items i JOIN work_turns w ON w.job_id=i.job_id
        WHERE i.target_task=? AND i.section='do' AND i.owner=? AND i.completed_at IS NULL",
        params![old, from],
    )?
    .pop();
    // 工作重新归属前先保存实际在途回合。新方只能先对账，不能把未决动作当成未执行。
    let actions = query(
        db,
        &format!(
            "{HISTORY}
        SELECT a.id attempt_id,a.state,a.job_id,a.member_id,a.rev,a.task_id FROM attempts a
        JOIN history h ON h.id=a.task_id
        WHERE a.state IN ('prepared','sent','accepted','answered','unknown') ORDER BY a.rowid"
        ),
        params![old, a.goal],
    )?;
    board::transfer(db, old, &a.task, from, &a.group)?;
    crate::queue::finish_task(
        db,
        old,
        crate::queue::TaskState::Stopped,
        "已移交",
        &a.member,
        json!({"target_task":a.task}),
    )?;
    db.execute("UPDATE jobs SET state='stopped' WHERE task_id=? AND state IN ('running','queued','claimed','waiting')",[old])?;
    db.execute(
        "UPDATE group_delegations SET returned_at=? WHERE id=?",
        params![now(), field(row, "id")],
    )?;
    db.execute("UPDATE group_delegations SET target_task=?,target_job=?,recipient=?,to_group=?,rev=rev+1,updated_at=?,
        state=CASE WHEN state='pending' THEN 'claimed' ELSE state END
        WHERE target_task=? AND mode='delegate' AND returned_at IS NULL",
        params![a.task,a.job,a.member,a.group,now(),old])?;
    db.execute("UPDATE tasks SET dependencies=(SELECT json_group_array(CASE WHEN value=?1 THEN ?2 ELSE value END)
          FROM json_each(tasks.dependencies)) WHERE goal_id=?3 AND state IN ('running','queued','waiting')
          AND EXISTS(SELECT 1 FROM json_each(tasks.dependencies) WHERE value=?1)",params![old,a.task,a.goal])?;
    let workspace = one(
        db,
        "SELECT (SELECT workspace FROM groups WHERE id=?1) AS old,(SELECT workspace FROM groups WHERE id=?2) AS new",
        params![from, a.group],
    )?;
    data["actions"] = json!(actions);
    data["pending_actions"]=json!(query(db,&format!("{HISTORY}
        SELECT e.id,e.task_id,e.action_id,e.attempt_id,e.member_id,json_extract(e.data,'$.item.type') type
        FROM events e JOIN history h ON h.id=e.task_id WHERE e.kind='receipt' AND json_extract(e.data,'$.stage')='started'
        AND NOT EXISTS(SELECT 1 FROM events r WHERE r.attempt_id=e.attempt_id AND r.action_id=e.action_id
            AND r.task_id=e.task_id AND r.seq>e.seq AND r.kind='receipt' AND json_extract(r.data,'$.stage')='completed') ORDER BY e.seq"),params![old,a.goal])?);
    data["continuing"] = json!(query(
        db,
        "SELECT id,rev,from_group,state FROM group_delegations
        WHERE target_task=? AND mode='delegate' AND returned_at IS NULL",
        [&a.task]
    )?);
    data["effects"] = json!(board::registered_effects(db, &a.task)?);
    if let Some(item) = assignment {
        let id = field(&item, "id");
        db.execute(
            "UPDATE work_items SET owner=?,target_task=?,job_id=? WHERE id=?",
            params![a.group, a.task, a.job, id],
        )?;
        let next = enqueue(
            db,
            &a.task,
            &a.member,
            "work_resume",
            &format!("接手清单项 {id}。先核对已交回的凭证和仍待核对的操作，再继续工作。\n{data}"),
        )?;
        for job in [&a.job, &next] {
            db.execute(
                "INSERT INTO work_turns(job_id,item_id,source_job) VALUES(?,?,?)",
                params![job, id, field(&item, "source_job")],
            )?;
        }
        data["item_id"] = item["id"].clone();
        data["end_turn"] = json!(true);
    }
    data["workspace"] = workspace;
    data["member"] = a.member.clone().into();
    a.record(db, "task.transferred", data.clone())?;
    Ok(())
}

pub(super) fn progress(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let row = addressed(db, a, args)?;
    ensure!(
        matches!(field(&row, "state"), "claimed" | "progress" | "blocked"),
        "委派尚未接手"
    );
    let key = field(&row, "id");
    db.execute(
        "UPDATE group_delegations SET state=?,rev=rev+1,updated_at=? WHERE id=?",
        params![field(args, "state"), now(), key],
    )?;
    let row = find(db, key)?;
    let mut data = detail(&row);
    data["message_id"] = notify(
        db,
        &row,
        field(args, "state"),
        field(args, "text"),
        Value::Null,
    )?
    .into();
    data["text"] = args["text"].clone();
    a.record(db, "task.progress", data.clone())?;
    Ok(data)
}

pub(super) fn settle(db: &Connection) -> Result<()> {
    let ready=query(db,"SELECT d.*,t.state target_state,t.rev target_rev,s.state source_state,s.rev current_rev
        FROM group_delegations d JOIN tasks t ON d.target_task=t.id JOIN tasks s ON d.source_task=s.id
        WHERE d.returned_at IS NULL AND t.state IN ('done','failed','stopped','unknown')
          AND NOT (t.state='done' AND t.worktree<>'' AND t.cleaned=0)",[])?;
    for row in ready {
        let task = field(&row, "target_task");
        let key = field(&row, "id");
        let state = match field(&row, "target_state") {
            "done" if matches!(field(&row, "state"), "pending" | "blocked") => "blocked",
            end => end,
        };
        let at = now();
        db.execute("UPDATE group_delegations SET state=?,rev=rev+1,updated_at=?,returned_at=? WHERE id=? AND returned_at IS NULL",
            params![state,at,at,key])?;
        let current = find(db, key)?;
        let mut data = detail(&current);
        let artifacts = query(
            db,
            "SELECT id,name,hash,status,evidence FROM artifacts a WHERE task_id=? AND status<>'需要修正'
             AND NOT EXISTS(SELECT 1 FROM artifacts b WHERE b.supersedes=a.id) ORDER BY a.rowid",
            [task],
        )?;
        db.execute(
            "UPDATE group_delegations SET artifacts=? WHERE id=?",
            params![json!(artifacts).to_string(), key],
        )?;
        let evidence=query(db,"SELECT id,kind,member_id,json_extract(data,'$.evidence') evidence,
            json_extract(data,'$.verdict') verdict FROM events WHERE task_id=? AND kind IN ('result.submitted','verification.submitted')
            ORDER BY seq",[task])?;
        let last=db.query_row("SELECT j.result FROM jobs j JOIN members m ON j.member_id=m.id
            WHERE j.task_id=? AND j.rev=? AND m.role IN ('co','re','en') AND j.result<>'' AND j.state='done'
            ORDER BY j.rowid DESC LIMIT 1",params![task,row["target_rev"].as_i64()],|r|r.get::<_,String>(0)).optional()?;
        let text = last.as_deref().unwrap_or("接收群未交付可核对的结果。");
        data["message_id"] = notify(
            db,
            &current,
            "result",
            text,
            json!({"state":state,"artifacts":artifacts,"evidence":evidence}),
        )?
        .into();
        data["artifacts"] = json!(artifacts);
        data["evidence"] = json!(evidence);
        if row["source_rev"] == row["current_rev"]
            && matches!(
                field(&row, "source_state"),
                "running" | "queued" | "waiting"
            )
        {
            let job = field(&row, "return_job");
            checklist::group_returned(db, task, state, field(&data, "message_id"), job)?;
            let n = db.execute(
                "UPDATE jobs SET state='queued' WHERE id=? AND state='waiting'",
                [job],
            )?;
            if n == 1 {
                db.execute("UPDATE tasks SET state='queued',updated_at=?,progress='已收到委派结果' WHERE id=? AND state='waiting'",
                    params![at,field(&row,"source_task")])?;
            }
        } else {
            db.execute(
                "UPDATE jobs SET state='stopped' WHERE id=? AND state='waiting'",
                [field(&row, "return_job")],
            )?;
        }
        event(db, "task.returned", task, field(&row, "recipient"), data)?;
    }
    Ok(())
}
