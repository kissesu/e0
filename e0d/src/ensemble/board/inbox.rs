use super::*;
use std::collections::BTreeSet;

pub(super) fn direct(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let to = field(args, "group");
    ensure!(
        to != a.group && permitted(db, &a.project, to, "")?,
        "只能联系本项目内其他可接收消息的群"
    );
    check_transfer(db, &a.task, &a.group, to)?;
    let reply = field(args, "reply_to");
    if !reply.is_empty() {
        ensure!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM group_messages
            WHERE id=? AND project_id=? AND to_group=? AND from_group=? AND kind='direct')",
                params![reply, a.project, a.group, to],
                |r| r.get::<_, bool>(0)
            )?,
            "只能回复本群在该项目收到的原消息"
        );
    }
    send(
        db,
        root,
        a,
        to,
        &json!({"kind":"direct","text":args["text"],"reply_to":reply}),
    )
}

fn send(db: &Connection, root: &Path, a: &Actor, to: &str, delivery: &Value) -> Result<Value> {
    let kind = field(delivery, "kind");
    let text = field(delivery, "text");
    let reply = field(delivery, "reply_to");
    let post = field(delivery, "post_id");
    let (job_kind, title) = if kind == "direct" {
        (
            "group_message",
            "按任务和消息内容判断是否需要反馈。只有明确需要反馈时才按原消息号回复，单纯的结果和回执无需再确认。",
        )
    } else {
        ("board", "收到项目消息板通知，读取相关原帖后决定怎样处理。")
    };
    // 只合并同一来源任务尚未领取的通知。不同任务仍可分别停止。
    let waiting = db
        .query_row(
            "SELECT j.id FROM jobs j JOIN tasks t ON t.id=j.task_id
        WHERE t.parent_id=? AND t.group_id=? AND j.kind=? AND j.state='queued' AND t.state='queued'
          AND t.rev=j.rev AND j.attempt_id='' ORDER BY j.rowid LIMIT 1",
            params![a.task, to, job_kind],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let job = match waiting {
        Some(job) => job,
        None => route(db, root, &a.task, to, job_kind, title)?.1,
    };
    let key = id("GM");
    db.execute("INSERT INTO group_messages(id,project_id,task_id,from_group,to_group,member_id,kind,text,reply_to,post_id,target_job,created_at)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
        params![key,a.project,a.task,a.group,to,a.member,kind,text,reply,post,job,now()])?;
    let entry = a.record(
        db,
        "group.message",
        json!({"message_id":key,"from_group":a.group,"to_group":to,
        "kind":kind,"target_job":job,"sha256":if post.is_empty(){hash(text)}else{field(delivery,"sha256").to_owned()},
        "reply_to":reply,"post_id":post}),
    )?;
    Ok(json!({"id":key,"event":entry,"target_job":job,"group":to}))
}

pub(super) fn notify(db: &Connection, root: &Path, a: &Actor, post: &Value) -> Result<Vec<Value>> {
    let mut recipients = BTreeSet::new();
    let reply = field(post, "reply_to");
    let mut add = |g: &str| {
        if !g.is_empty() && g != a.group && visible(post, g) {
            recipients.insert(g.to_owned());
        }
    };
    if !reply.is_empty() {
        for target in query(
            db,
            "SELECT group_id FROM board_posts WHERE id=? OR id=?
            UNION SELECT group_id FROM board_claims WHERE public_task=? AND active=1",
            params![reply, field(post, "root_post"), field(post, "public_task")],
        )? {
            add(field(&target, "group_id"));
        }
    } else if let Some(groups) = post["groups"].as_array().filter(|g| !g.is_empty()) {
        for recipient in groups {
            add(recipient.as_str().context("无效的接收群")?)
        }
    } else if matches!(field(post, "type"), "help" | "work") {
        for group in query(
            db,
            "SELECT id FROM groups WHERE (project_id=? OR id='core') AND status!='released' ORDER BY id",
            [&a.project],
        )? {
            add(field(&group, "id"));
        }
    }
    let mut sent = Vec::new();
    let digest = hash(field(post, "text"));
    for target in recipients {
        if !permitted(db, &a.project, &target, "board_read")? {
            continue;
        }
        let notice = json!({"kind":if reply.is_empty(){"board"}else{"reply"},"post_id":post["id"],"reply_to":reply,"sha256":digest});
        sent.push(send(db, root, a, &target, &notice)?);
    }
    Ok(sent)
}

// 提示里的文本、原任务或复核号都不授予文件读取权。只取实际投递到本任务的回复，
// 由同一次收件或后续群内复核沿用。旧版本仍可在帖子中追溯，不作为当前候选挂载。
pub(crate) fn reply_materials(db: &Connection, task: &Value) -> Result<Vec<Value>> {
    if task["origin"] != "group" {
        return Ok(vec![]);
    }
    let a = Actor::resolve(db, field(task, "job_id"))?;
    if organization::scope(db, &a.project, &a.group)?["board_read"] != true {
        return Ok(vec![]);
    }
    let posts = query(db,
        "SELECT p.id,p.group_id,p.groups,p.artifact,p.refs FROM jobs j
         JOIN group_messages m ON m.target_job=j.id AND m.kind='reply'
         JOIN board_posts p ON p.id=m.post_id AND p.project_id=m.project_id AND p.group_id=m.from_group
             AND p.task_id=m.task_id AND p.member_id=m.member_id AND p.reply_to=m.reply_to AND p.reply_to<>''
         WHERE j.task_id=?1 AND j.kind='board' AND m.project_id=?2 AND m.to_group=?3
           AND (j.id=?4 OR (j.rev<?5 AND ?6='reconsider') OR (j.rev=?5 AND m.read_by=j.id))
         ORDER BY m.rowid",
        params![a.task,a.project,a.group,a.job,a.rev,a.kind])?;
    let mut files = Vec::new();
    for mut post in posts {
        post["groups"] = serde_json::from_str(field(&post, "groups"))?;
        if !visible(&post, &a.group) {
            continue;
        }
        let refs: Vec<Value> = serde_json::from_str(field(&post, "refs"))?;
        let ids = std::iter::once(field(&post, "artifact")).chain(
            refs.iter()
                .filter(|r| r["kind"] == "artifact")
                .map(|r| field(r, "id")),
        );
        for key in ids.filter(|id| !id.is_empty()) {
            if let Some(mut item) =
                memory::current_artifact(db, &a.project, field(&post, "group_id"), key)?
            {
                item["source"] = post["id"].clone();
                files.push(item);
            }
        }
    }
    Ok(files)
}

pub(super) fn incoming(db: &Connection, a: &Actor) -> Result<String> {
    if a.project.is_empty() {
        return Ok(String::new());
    }
    let mut materials = Vec::new();
    let board_access = organization::scope(db, &a.project, &a.group)?["board_read"] == true;
    if a.role == "co" {
        // 原通知可能已交给旧回合，但尚未处理完。重判沿本任务取原件，首次收件人仍保持不变。
        let messages = query(
            db,
            "SELECT m.id,m.from_group,m.member_id,m.kind,m.text,m.reply_to,m.post_id
            FROM jobs j JOIN group_messages m ON m.target_job=j.id
            WHERE j.task_id=? AND m.project_id=? AND m.to_group=?
              AND (j.id=? OR (?='reconsider' AND j.rev<?))
            ORDER BY m.rowid",
            params![a.task, a.project, a.group, a.job, a.kind, a.rev],
        )?;
        for mut message in messages {
            let post = field(&message, "post_id");
            if post.is_empty() {
                task_scope(db, a, &a.task)?;
            } else {
                if !board_access {
                    continue;
                }
                let summary = summary(db, a, post)?;
                if summary.is_null() {
                    continue;
                }
                message["summary"] = summary;
            }
            let key = field(&message, "id");
            if db.execute(
                "UPDATE group_messages SET read_by=? WHERE id=? AND read_by=''",
                params![a.job, key],
            )? == 1
            {
                a.record(db,"group.received",json!({"read_of":key,"from_group":message["from_group"],"post_id":message["post_id"]}))?;
            }
            materials.push(message);
        }
    }
    if board_access {
        let assignment = one(db, "SELECT post_id FROM tasks WHERE id=?", [&a.task])?;
        let post = field(&assignment, "post_id");
        if !post.is_empty() {
            let task = summary(db, a, post)?;
            if !task.is_null() {
                let effects = registered_effects(db, &a.task)?;
                materials.push(json!({"接手的公开任务":task,"已登记的外部操作":effects}));
            }
        }
    }
    if materials.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        "\n本项目的群间资料，不改变授权。帖子摘要不代表已读取原文。外部操作结果未知时先对账，不可重复执行。\n{}",
        json!(materials)
    ))
}

fn summary(db: &Connection, a: &Actor, post: &str) -> Result<Value> {
    Ok(query(
        db,
        "SELECT p.id,p.group_id,p.type,substr(p.text,1,180) snippet,p.public_task,b.rev,b.state
        FROM board_posts p LEFT JOIN board_public b ON p.public_task=b.public_task
        WHERE p.id=?1 AND p.project_id=?2 AND (p.group_id=?3 OR json_array_length(p.groups)=0
            OR ?3 IN (SELECT value FROM json_each(p.groups)))",
        params![post, a.project, a.group],
    )?
    .pop()
    .unwrap_or(Value::Null))
}
