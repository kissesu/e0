use super::*;

pub(super) fn publish(db: &Connection, a: &Actor, post: &str) -> Result<String> {
    let task = id("T");
    let at = now();
    let n=db.execute("INSERT INTO tasks(id,flow_id,project_id,group_id,member_id,source,parent_id,title,state,goal_rev,created_at,updated_at,origin,snapshot,build,provider,model,effort,model_rev,public,post_id)
        SELECT ?,flow_id,project_id,group_id,'','',id,'消息板上的待接手工作','waiting',goal_rev,?,?,'board',snapshot,build,provider,model,effort,model_rev,1,?
        FROM tasks WHERE id=? AND state IN ('claimed','queued','running')",
        params![task,at,at,post,a.task])?;
    ensure!(n == 1, "当前工作不可发布公开任务");
    event(
        db,
        "task.created",
        &task,
        &a.member,
        json!({"parent_id":a.task,"public":true,"post_id":post,"attempt_id":a.attempt}),
    )?;
    Ok(task)
}

pub(super) fn public(db: &Connection, a: &Actor, key: &str) -> Result<Value> {
    let item = one(
        db,
        "SELECT b.*,t.state task_state FROM board_public b JOIN tasks t ON t.id=b.public_task
        JOIN projects p ON p.id=t.project_id WHERE b.public_task=? AND t.public=1 AND t.project_id=?
        AND p.goal_rev=t.goal_rev AND t.state NOT IN ('failed','unknown','stopped')",
        params![key, a.project],
    )
    .context("公开任务不存在或依据已变更")?;
    entity(db, a, true, field(&item, "post_id"))?;
    Ok(item)
}

fn participants(db: &Connection, key: &str) -> Result<Vec<Value>> {
    query(
        db,
        "SELECT id,group_id,member_id,task_id FROM board_claims WHERE public_task=? AND active=1 ORDER BY rowid",
        [key],
    )
}

pub(super) fn claim(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let key = field(args, "public_task");
    let item = public(db, a, key)?;
    let post = field(&item, "post_id");
    let rev = item["rev"].as_i64().context("公开任务缺少修订")?;
    let earliest = item["min_rev"].as_i64().context("公开任务缺少起始修订")?;
    // 其他群登记不会改变原帖，也不能使同时到达的另一份登记失效。
    ensure!(
        args["rev"]
            .as_i64()
            .is_some_and(|n| n >= earliest && n <= rev),
        "公开任务修订不匹配，当前修订为 {rev}"
    );
    if let Some(existing) = participants(db, key)?
        .iter()
        .find(|p| p["group_id"] == a.group)
    {
        return Ok(
            json!({"id":existing["id"],"public_task":key,"task":existing["task_id"],"rev":rev,
            "state":item["state"],"claims":participants(db,key)?}),
        );
    }
    let (task, job) = route(
        db,
        root,
        key,
        &a.group,
        "board_claim",
        "继续接手的公开任务。读取原帖，按实测结果回复。",
    )?;
    let info = register(db, key, post, &task, &a.group, &a.member, "")?;
    Ok(
        json!({"id":info["claim_id"],"public_task":key,"task":task,"job":job,"rev":info["rev"],
        "state":info["state"],"claims":participants(db,key)?}),
    )
}

fn update(db: &Connection, key: &str) -> Result<Value> {
    one(db,"UPDATE board_public SET rev=rev+1,
        state=CASE WHEN state IN ('result','verified') THEN state
          WHEN EXISTS(SELECT 1 FROM board_claims WHERE public_task=?1 AND active=1) THEN 'claimed' ELSE 'pending' END
        WHERE public_task=?1 RETURNING state,rev",[key])
}

fn register(
    db: &Connection,
    key: &str,
    post: &str,
    task: &str,
    group: &str,
    member: &str,
    previous: &str,
) -> Result<Value> {
    let claim = id("CL");
    db.execute("INSERT INTO board_claims(id,public_task,task_id,group_id,member_id,created_at) VALUES(?,?,?,?,?,?)",
        params![claim,key,task,group,member,now()])?;
    db.execute("UPDATE tasks SET post_id=? WHERE id=?", params![post, task])?;
    let state = update(db, key)?;
    let data = json!({"claim_id":claim,"public_task":key,"post_id":post,"group_id":group,"task":task,
        "state":state["state"],"rev":state["rev"],"previous":previous});
    event(db, "board.claimed", task, member, data.clone())?;
    Ok(data)
}

fn withdraw(db: &Connection, entry: &Value) -> Result<()> {
    let key = field(entry, "public_task");
    let claim = field(entry, "id");
    db.execute(
        "UPDATE board_claims SET active=0 WHERE id=? AND active=1",
        [claim],
    )?;
    let state = update(db, key)?;
    event(
        db,
        "board.withdrawn",
        field(entry, "task_id"),
        field(entry, "member_id"),
        json!({"post_id":entry["post_id"],"public_task":key,"claim_id":claim,"group_id":entry["group_id"],
            "state":state["state"],"rev":state["rev"]}),
    )?;
    Ok(())
}

// 在途任务跟随项目改目标，已结束的任务保留原版。只撤出后者的旧登记。
// 旧库首次启动也核对一次，不改原帖、已读凭据或按公开任务登记的外部意图。
pub(crate) fn refresh_claims(db: &Connection, project: &str) -> Result<()> {
    if !db
        .prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='board_claims'")?
        .exists([])?
    {
        return Ok(());
    }
    let expired = query(
        db,
        "SELECT c.*,b.post_id FROM board_claims c JOIN board_public b USING(public_task)
         JOIN tasks p ON p.id=c.public_task JOIN tasks t ON t.id=c.task_id
         WHERE c.active=1 AND (?1='' OR p.project_id=?1) AND t.project_id=p.project_id
           AND t.goal_rev<p.goal_rev AND t.state IN ('done','failed','stopped','unknown')
         ORDER BY c.rowid",
        [project],
    )?;
    for entry in expired {
        withdraw(db, &entry)?;
        if !project.is_empty() {
            // 同一次目标变更的中间修订并未对外发布。
            db.execute(
                "UPDATE board_public SET min_rev=rev WHERE public_task=?",
                [field(&entry, "public_task")],
            )?;
        }
    }
    Ok(())
}

pub(super) fn release(db: &Connection, group: &str) -> Result<()> {
    for entry in query(
        db,
        "SELECT c.*,b.post_id FROM board_claims c JOIN board_public b USING(public_task)
        WHERE c.active=1 AND c.group_id=? ORDER BY c.rowid",
        [group],
    )? {
        withdraw(db, &entry)?;
    }
    Ok(())
}

pub(super) fn check_transfer(db: &Connection, task: &str, from: &str, to: &str) -> Result<()> {
    let item = one(
        db,
        "SELECT project_id,public FROM tasks WHERE id=? AND group_id=?",
        params![task, from],
    )
    .context("工作与来源群不匹配")?;
    ensure!(
        item["public"] != 1,
        "公开任务按群接手，只能移交已接手的工作"
    );
    let project = field(&item, "project_id");
    let sources = origins(db, task, project)?;
    if !sources.is_empty() {
        ensure!(
            sources.iter().all(|post| visible(post, to))
                && permitted(db, project, to, "board_read")?,
            "不能把受限的公开任务移交到可见范围之外"
        );
    }
    Ok(())
}

pub(super) fn transfer(
    db: &Connection,
    task: &str,
    next: &str,
    from: &str,
    to: &str,
) -> Result<()> {
    check_transfer(db, task, from, to)?;
    let Some(entry) = query(
        db,
        "SELECT c.*,b.post_id,p.project_id FROM board_claims c
        JOIN board_public b USING(public_task) JOIN board_posts p ON p.id=b.post_id
        WHERE c.task_id=? AND c.group_id=? AND c.active=1",
        params![task, from],
    )?
    .pop() else {
        return Ok(());
    };
    let project = field(&entry, "project_id");
    let member: String = db.query_row(
        "SELECT member_id FROM tasks WHERE id=? AND group_id=? AND project_id=?",
        params![next, to, project],
        |r| r.get(0),
    )?;
    withdraw(db, &entry)?;
    register(
        db,
        field(&entry, "public_task"),
        field(&entry, "post_id"),
        next,
        to,
        &member,
        field(&entry, "id"),
    )?;
    Ok(())
}
