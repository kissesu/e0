use super::*;

fn select(
    db: &Connection,
    a: &Actor,
    row: &Value,
    state: &str,
    reason: &str,
    cause: &str,
) -> Result<Value> {
    let key = field(row, "id");
    let family = field(row, "family");
    let latest = query(
        db,
        "SELECT ability_id,state FROM ability_selections WHERE family=? ORDER BY seq DESC LIMIT 1",
        [family],
    )?
    .pop();
    if let Some(last) = &latest {
        ensure!(
            state == "active" || last["ability_id"] == key,
            "只能暂停或弃用当前选择的修订"
        );
        ensure!(
            last["ability_id"] != key || last["state"] != state,
            "该修订已处于此状态"
        );
    }
    let mut impact = Vec::new();
    if state != "active" {
        impact = query(
            db,
            "SELECT DISTINCT c.task_id,json_extract(e.data,'$.artifact') artifact,c.receipt FROM ability_calls c
            LEFT JOIN events e ON e.action_id=c.id AND e.kind='capability.evidence'
              AND json_extract(e.data,'$.independent')=1
              AND NOT EXISTS(SELECT 1 FROM events later WHERE later.action_id=c.id
                AND later.kind='capability.evidence' AND later.corrects=e.id)
            WHERE c.ability_id=? AND c.state='completed' AND c.receipt<>'' ORDER BY c.task_id,artifact",
            [key],
        )?;
    }
    let mut data = json!({"id":key,"family":family,"rev":row["rev"],"name":row["name"],
        "state":state,"reason":reason,"previous":latest,"cause":cause,"affected":impact});
    let event = a.record(db, "capability.version", data.clone())?;
    db.execute("INSERT INTO ability_selections(id,family,ability_id,state,reason,task_id,member_id,created_at)
        VALUES(?,?,?,?,?,?,?,?)",params![event,family,key,state,reason,a.task,a.member,now()])?;
    let version = crate::versions::changed(db, &a.task, &a.member, &event, reason)?;
    data["event"] = json!(event);
    data["version"] = json!(version);
    // 影响索引留给人类和宿主。其他项目消费方的任务不能随调用结果回传。
    data["affected"] = json!(impact.len());
    Ok(data)
}

pub(super) fn register(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let runner = field(args, "runner");
    ensure!(
        matches!(
            runner,
            "node" | "python3" | "sh" | "bash" | "zsh" | "ruby" | "perl" | "bun" | "deno"
        ),
        "请提供经过复测的原生脚本解释器名称"
    );
    let origin = proof::certify(db, root, a, args)?;
    let original = field(&origin, "task");
    let kind = args["kind"].as_str().unwrap_or("tool");
    match kind {
        "model" => ensure!(
            ["hypothesis", "prediction", "difference"]
                .iter()
                .all(|k| args[k].is_string()),
            "模型须保留假设、预测和实测差异"
        ),
        "organization" => ensure!(
            args["before"].is_string() && args["after"].is_string(),
            "分工调整须给出调整前后的分工"
        ),
        _ => (),
    }
    let family = if let Some(family) = args["family"].as_str() {
        let previous = one(
            db,
            "SELECT * FROM abilities WHERE family=? ORDER BY rev DESC LIMIT 1",
            [family],
        )?;
        access::owner(db, a, &previous)?;
        ensure!(
            previous["group_id"] == a.group && previous["name"] == args["name"],
            "只能修订本群的同一能力"
        );
        ensure!(
            previous["hash"] != origin["hash"],
            "该成果已登记，恢复请用原修订号"
        );
        family.to_owned()
    } else {
        ensure!(!db.query_row("SELECT EXISTS(SELECT 1 FROM abilities WHERE project_id=? AND group_id=? AND (name=? OR artifact=?))",
            params![a.project,a.group,field(args,"name"),field(args,"artifact")],|r|r.get::<_,bool>(0))?,
            "该能力已有修订，请提供对应的 family");
        id("CAP")
    };
    let rev: i64 = db.query_row(
        "SELECT coalesce(max(rev),0)+1 FROM abilities WHERE family=?",
        [&family],
        |r| r.get(0),
    )?;
    let key = id("AB");
    let mut details = args.clone();
    details["proof"] = origin.clone();
    details["kind"] = json!(kind);
    details["origin"] = json!(args["origin"].as_str().unwrap_or("unknown"));
    let visibility = if board::source_restricted(db, original, &a.project)?
        || board::source_restricted(db, &a.task, &a.project)?
    {
        "restricted"
    } else {
        "project"
    };
    db.execute("INSERT INTO abilities(id,family,rev,name,project_id,group_id,task_id,member_id,origin_task,artifact,hash,verification,details,visibility,created_at)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",params![key,family,rev,field(args,"name"),a.project,a.group,a.task,a.member,original,
            field(args,"artifact"),field(&origin,"hash"),field(args,"verification"),details.to_string(),visibility,now()])?;
    let row = access::item(db, &key)?;
    let registered=a.record(db,"capability.registered",json!({"id":key,"family":family,"rev":rev,"name":args["name"],
        "artifact":args["artifact"],"hash":origin["hash"],"verification":args["verification"],"origin_task":original,
        "gap":args["gap"],"failure":args["failure"],"limits":args["limits"],"scope":args["scope"],
        "visibility":visibility,"proof":origin,"cause":args["verification"]}))?;
    select(db, a, &row, "active", field(args, "gap"), &registered)
}

pub(super) fn change(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let row = access::item(db, field(args, "id"))?;
    access::owner(db, a, &row)?;
    let state = field(args, "state");
    if state == "active" {
        proof::stable(root, &row)?;
        let check =
            proof::verification(db, field(&row, "verification"), field(&row, "origin_task"))?;
        ensure!(
            row["status"] == "已验证"
                && check["data"]["verdict"] == "supported"
                && check["data"]["candidate"]["hash"] == row["hash"],
            "旧修订的复测证据已失效"
        );
    }
    let issue = field(args, "incident");
    if !issue.is_empty() {
        ensure!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM events WHERE id=? AND project_id=? AND group_id=?)",
                params![issue, a.project, a.group],
                |r| r.get::<_, bool>(0)
            )?,
            "请提供本群可追溯的事件号"
        );
    }
    select(db, a, &row, state, field(args, "reason"), issue)
}
