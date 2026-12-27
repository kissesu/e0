use super::*;

pub(super) fn summary(row: &Value) -> Value {
    let details = &row["details"];
    json!({"id":row["id"],"family":row["family"],"name":row["name"],"rev":row["rev"],"kind":details["kind"],
        "input":details["input"],"output":details["output"],"runner":details["runner"],"requirements":details["requirements"],
        "scope":details["scope"],"limits":details["limits"],"network":details["network"]==true})
}

pub(super) fn search(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let query = field(args, "query").to_lowercase();
    let rows: Vec<_> = access::catalog(db, root, a)?
        .iter()
        .map(summary)
        .filter(|row| {
            row.as_object().is_some_and(|m| {
                m.values().any(|v| {
                    v.as_str()
                        .is_some_and(|text| text.to_lowercase().contains(&query))
                })
            })
        })
        .collect();
    let hits: Vec<_> = rows.iter().map(|v| field(v, "id")).collect();
    let event = a.record(
        db,
        "capability.search",
        json!({"query":args["query"],"hits":hits}),
    )?;
    Ok(json!({"id":event,"abilities":rows}))
}

fn quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "'\\''"))
}

pub(super) fn select(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let key = field(args, "id");
    let row = access::load(db, root, a, key)?;
    let discovery = field(args, "discovery");
    if !discovery.is_empty() {
        ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM events e WHERE e.id=?1 AND e.member_id=?2 AND e.task_id=?3
            AND ((e.kind='capability.search' AND ?4 IN (SELECT value FROM json_each(e.data,'$.hits')))
              OR (e.kind='board.read' AND EXISTS(SELECT 1 FROM board_posts p JOIN json_each(p.refs) j
                 WHERE p.id=e.read_of AND json_extract(j.value,'$.kind')='capability' AND json_extract(j.value,'$.id')=?4))))",
            params![discovery,a.member,a.task,key],|r|r.get::<_,bool>(0))?,"发现记录未包含所选修订");
    }
    let call = id("USE");
    let path = field(&row, "path");
    let runner = field(&row["details"], "runner");
    // Node 默认解析入口的所有父目录。沙箱只准读取该成果目录，保留核实过的绝对入口。
    let runner = if runner == "node" {
        "node --preserve-symlinks-main"
    } else {
        runner
    };
    let mut command = format!("E0_ABILITY_CALL={call} {runner} {}", quote(path));
    for arg in args["args"].as_array().into_iter().flatten() {
        command.push(' ');
        command.push_str(&quote(arg.as_str().context("缺少输入")?));
    }
    let source = args["choice"].as_str().unwrap_or("unknown");
    let event = a.record(
        db,
        "capability.selected",
        json!({"id":key,"call":call,"action_id":call,"reason":args["reason"],
        "choice":source,"discovery":discovery,"hash":row["hash"],"cause":discovery}),
    )?;
    db.execute("INSERT INTO ability_calls(id,ability_id,project_id,group_id,task_id,member_id,attempt_id,selection,discovery,command,created_at)
        VALUES(?,?,?,?,?,?,?,?,?,?,?)",params![call,key,a.project,a.group,a.task,a.member,a.attempt,event,discovery,command,now()])?;
    Ok(
        json!({"id":key,"call":call,"selection":event,"command":command,
        "instruction":"请在本回合的原生命令工具中单独执行这一整行。选中不代表已经调用。"}),
    )
}

pub fn ability_receipt(db: &Connection, root: &Path, receipt: &str) -> Result<()> {
    let Some(raw) = query(
        db,
        "SELECT e.seq,e.data,e.action_id,e.task_id,e.member_id,e.attempt_id FROM events e
        WHERE e.id=? AND e.kind='receipt' AND EXISTS(SELECT 1 FROM ability_calls c
            WHERE c.attempt_id=e.attempt_id AND c.state='pending')",
        [receipt],
    )?
    .pop() else {
        return Ok(());
    };
    let data = parsed(field(&raw, "data"));
    let item = &data["item"];
    if data["stage"] != "completed" || data["late"] == true || item["type"] != "commandExecution" {
        return Ok(());
    }
    let command = proof::command(field(item, "command"));
    let Some(call)=query(db,"SELECT c.*,j.id job_id FROM ability_calls c
        JOIN events s ON s.id=c.selection JOIN jobs j ON j.attempt_id=c.attempt_id
        WHERE c.attempt_id=? AND c.task_id=? AND c.member_id=? AND c.command=? AND s.seq<?
          AND c.state='pending' AND c.receipt='' AND j.state IN ('claimed','running') AND j.rev=(SELECT rev FROM tasks WHERE id=c.task_id)",
        params![field(&raw,"attempt_id"),field(&raw,"task_id"),field(&raw,"member_id"),command,raw["seq"].as_i64()])?.pop()
        else{return Ok(())};
    let actor = Actor::resolve(db, field(&call, "job_id"))?;
    let key = field(&call, "ability_id");
    let checked = access::load(db, root, &actor, key);
    let state = if checked.is_err() {
        "unknown"
    } else if receipt_success(&data) {
        "completed"
    } else if item["exitCode"].as_i64().is_some_and(|code| code != 0)
        || item["success"] == false
        || item["status"] == "failed"
    {
        "failed"
    } else {
        "unknown"
    };
    let output = &item["aggregatedOutput"];
    let text = output
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| output.to_string());
    let result = checked
        .as_ref()
        .map(|row| row["hash"].clone())
        .unwrap_or(Value::Null);
    let issue = checked.err().map(|e| e.to_string());
    db.execute("UPDATE ability_calls SET state=?,receipt=?,output=?,ended_at=? WHERE id=? AND state='pending'",
        params![state,receipt,text,now(),field(&call,"id")])?;
    actor.record(
        db,
        "capability.called",
        json!({"id":key,"call":call["id"],"selection":call["selection"],
        "discovery":call["discovery"],"receipt":receipt,"state":state,"hash":result,"issue":issue,
        "action_id":raw["action_id"],"cause":receipt}),
    )?;
    Ok(())
}

pub(super) fn evidence(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let call = one(
        db,
        "SELECT c.*,e.seq FROM ability_calls c JOIN events e ON e.id=c.receipt AND e.kind='receipt'
        JOIN attempts x ON x.id=c.attempt_id JOIN tasks t ON t.id=c.task_id AND t.rev=x.rev
        WHERE c.id=? AND c.project_id=? AND c.group_id=? AND c.state IN ('completed','failed')",
        params![field(args, "call"), a.project, a.group],
    )
    .context("缺少本群实际调用回执")?;
    let key = field(&call, "ability_id");
    let task = field(&call, "task_id");
    board::check_transfer(db, task, &a.group, &a.group)?;
    let row = access::item(db, key)?;
    access::available(db, &row, &a.project, &a.group)?;
    proof::stable(root, &row)?;
    let verification = field(args, "verification");
    let mut verdict = "unknown".to_owned();
    let mut artifact = Value::Null;
    if !verification.is_empty() {
        let proof = proof::verification(db, verification, task)?;
        ensure!(
            proof["member_id"] != call["member_id"]
                && proof["request_seq"].as_i64() > call["seq"].as_i64(),
            "需要在调用之后由其他成员独立复核"
        );
        let observed = field(args, "observed").trim();
        let records = query(
            db,
            "SELECT e.data FROM events e JOIN json_each(?1,'$.receipts') r
            ON e.id=json_extract(r.value,'$.id') WHERE e.kind='receipt' AND e.task_id=?2
            AND e.member_id=?3 AND e.attempt_id=?4 AND e.seq>?5 AND e.seq<?6",
            params![
                proof["data"].to_string(),
                task,
                field(&proof, "member_id"),
                field(&proof, "attempt_id"),
                proof["request_seq"].as_i64(),
                proof["seq"].as_i64()
            ],
        )?;
        let covers = |s: &str| s.trim() == observed || s.lines().any(|v| v.trim() == observed);
        let rerun = records.iter().any(|r| {
            let data = parsed(field(r, "data"));
            receipt_success(&data) && covers(&proof::output(&data["item"]))
        });
        ensure!(rerun, "请摘录实际独立复核的原始输出");
        match field(&proof["data"], "verdict") {
            "supported" if call["state"] == "completed" && covers(field(&call, "output")) => {
                verdict = "supported".to_owned()
            }
            "contradicted" => verdict = "contradicted".to_owned(),
            _ => (),
        }
        let candidate = &proof["data"]["candidate"];
        if !field(candidate, "id").is_empty() {
            let result=one(db,"SELECT v.id artifact,v.path,v.hash FROM artifacts v JOIN events e ON e.task_id=v.task_id
                WHERE e.kind='artifact.created' AND json_extract(e.data,'$.artifact_id')=v.id
                AND v.task_id=? AND v.id=? AND v.hash=? AND e.seq>? AND e.seq<?",
                params![task,field(candidate,"id"),field(candidate,"hash"),call["seq"].as_i64(),proof["request_seq"].as_i64()])
                .context("复核的成果没有在本次消费后形成")?;
            proof::stable(root, &result)?;
            artifact = result["artifact"].clone();
        }
    }
    let corrected = field(args, "corrects");
    if !corrected.is_empty() {
        ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE id=? AND group_id=? AND kind='capability.evidence'
            AND json_extract(data,'$.call')=?)",params![corrected,a.group,field(&call,"id")],|r|r.get::<_,bool>(0))?,
            "只能更正本次使用的反馈");
    }
    let data = json!({"id":key,"call":call["id"],"receipt":call["receipt"],"observed":args["observed"],
        "limits":args["limits"],"verification":verification,"verdict":verdict,"independent":!verification.is_empty(),
        "artifact":artifact,"corrects":corrected,"cause":call["receipt"],"action_id":call["id"]});
    let event = a.record(db, "capability.evidence", data.clone())?;
    Ok(
        json!({"id":event,"call":call["id"],"verdict":verdict,"independent":!verification.is_empty()}),
    )
}
