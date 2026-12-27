use super::*;

pub(super) fn publish(
    db: &Connection,
    root: &Path,
    a: &Actor,
    args: &Value,
    reply: bool,
) -> Result<Value> {
    let forward = !field(args, "source_id").is_empty();
    let origin = if reply || forward {
        require(db, a, "board_read")?;
        Some(entity(
            db,
            a,
            true,
            field(args, if reply { "post" } else { "source_id" }),
        )?)
    } else {
        None
    };
    let original = origin.as_ref().unwrap_or(&Value::Null);
    if forward {
        ensure!(
            args.get("type").is_none() && args.get("text").is_none() && args.get("refs").is_none(),
            "转发保留原作者和原文，补充内容请另发回复"
        );
    }
    let content = if forward { original } else { args };
    let text = field(content, "text");
    ensure!(!text.is_empty(), "新帖需填写正文");
    let task = task_scope(db, a, &a.task)?;
    let limit = intersection(a, origin.iter().chain(task.iter()))?;
    let groups = audience(db, a, args, limit.as_ref(), true)?;
    let refs = if forward {
        original["refs"].clone()
    } else {
        references(db, a, args, &groups)?
    };
    let key = id("P");
    let source = if forward {
        field(original, "source_id")
    } else {
        &key
    };
    let thread = if reply || forward {
        field(original, "root_post")
    } else {
        &key
    };
    let parent = if reply { field(original, "id") } else { "" };
    let corrects = if args["corrects"] == true { parent } else { "" };
    let artifact = field(content, "artifact");
    let proof = field(content, "verification");
    let is_result = !artifact.is_empty() || !proof.is_empty();
    let kind = if reply {
        if is_result { "result" } else { "discovery" }
    } else {
        field(content, "type")
    };
    ensure!(!kind.is_empty(), "新帖需填写类型");
    let open = kind == "work" && !forward && !reply;
    let public = if open {
        claims::publish(db, a, &key)?
    } else {
        field(original, "public_task").to_owned()
    };
    let mut verified = false;
    if reply && is_result {
        verified = memory::result(db, root, a, &public, artifact, proof, &groups)?;
    }
    db.execute(
        "INSERT INTO board_posts(id,project_id,group_id,member_id,task_id,type,text,groups,refs,
        root_post,source_id,reply_to,corrects,public_task,artifact,verification,created_at)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            key,
            a.project,
            a.group,
            a.member,
            a.task,
            kind,
            text,
            groups.to_string(),
            refs.to_string(),
            thread,
            source,
            parent,
            corrects,
            public,
            artifact,
            proof,
            now()
        ],
    )?;
    if open {
        db.execute(
            "INSERT INTO board_public(public_task,post_id) VALUES(?,?)",
            params![public, key],
        )?;
    }
    if reply && is_result && !public.is_empty() {
        db.execute(
            "UPDATE board_public SET state=CASE WHEN ?1 OR state='verified' THEN 'verified'
            ELSE 'result' END,rev=rev+1 WHERE public_task=?2",
            params![verified, public],
        )?;
    }
    let post = entity(db, a, true, &key)?;
    let entry = a.record(
        db,
        "board.posted",
        json!({"post_id":key,"type":kind,"sha256":hash(text),"groups":groups,
        "refs":refs,"root_post":thread,"source_id":source,"reply_to":parent,"corrects":corrects,
        "author_group":a.group,"author_member":a.member,"public_task":public,"state":post["state"],
        "artifact":artifact,"verification":proof,"rev":post["rev"]}),
    )?;
    if reply && is_result && !public.is_empty() {
        a.record(
            db,
            "board.result",
            json!({"post_id":thread,"public_task":public,"reply_id":key,"artifact":artifact,
            "verification":proof,"rev":post["rev"],"state":if verified{"verified"}else{"result"},
            "public_state":post["state"],"cause":entry}),
        )?;
    }
    let deliveries = inbox::notify(db, root, a, &post)?;
    Ok(
        json!({"id":key,"event":entry,"public_task":public,"rev":post["rev"],"state":post["state"],
        "root_post":thread,"source_id":source,"deliveries":deliveries}),
    )
}

pub(super) fn read(db: &Connection, a: &Actor, key: &str) -> Result<Value> {
    let mut result = entity(db, a, true, key)?;
    let replies = query(
        db,
        "SELECT id FROM board_posts
        WHERE project_id=?1 AND (reply_to=?2 OR (root_post=?2 AND reply_to<>'')) AND
        (group_id=?3 OR json_array_length(groups)=0 OR ?3 IN (SELECT value FROM json_each(groups)))
        ORDER BY rowid",
        params![a.project, key, a.group],
    )?;
    let mut rows = Vec::new();
    for reply in replies {
        rows.push(entity(db, a, true, field(&reply, "id"))?);
    }
    for row in std::iter::once(&result).chain(rows.iter()) {
        a.record(
            db,
            "board.read",
            json!({"read_of":row["id"],"post_id":row["id"],"root_post":row["root_post"],"via":key}),
        )?;
    }
    result["replies"] = json!(rows);
    let public = field(&result, "public_task");
    if !public.is_empty() {
        let claims = query(
            db,
            "SELECT id,task_id,group_id,member_id,created_at FROM board_claims WHERE public_task=? AND active=1 ORDER BY rowid",
            [public],
        )?;
        result["claims"] = json!(claims);
    }
    Ok(result)
}
