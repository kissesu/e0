//! 更正保留原结论。诉求变化、对原要求的澄清和团队误判分别记载。
use super::*;
use crate::control;

pub fn human_input(db: &Connection, task_ref: &str, msg: &str, intent: &str) -> Result<()> {
    let category = match intent {
        "new_requirement" | "clarification" | "team_error" => intent,
        _ => "unclassified",
    };
    let original = one(
        db,
        "SELECT t.source,t.rev,t.goal_rev,m.task_id trigger_task FROM tasks t JOIN messages m
        ON m.id=?2 AND m.role='human' AND m.project_id=t.project_id WHERE t.id=?1",
        params![task_ref, msg],
    )?;
    event(
        db,
        "human.linked",
        task_ref,
        "human",
        json!({"source":original["source"],"trigger":msg,
        "category":category,"trigger_task":original["trigger_task"],"rev":original["rev"],"goal_rev":original["goal_rev"]}),
    )?;
    Ok(())
}

/// 单个依赖只能引用同一项目和群的任务。新建任务时引用已有记录，不产生环。
pub(super) fn related(db: &Connection, a: &Actor, ids: &Value) -> Result<Vec<String>> {
    let mut tasks = Vec::new();
    for id in ids.as_array().into_iter().flatten() {
        let id = id.as_str().context("缺少关联任务号")?;
        ensure!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=? AND group_id=? AND project_id=?)",
                params![id, a.group, a.project],
                |r| r.get::<_, bool>(0)
            )?,
            "只能引用本群同项目的任务"
        );
        if !tasks.iter().any(|t| t == id) {
            tasks.push(id.to_owned());
        }
    }
    Ok(tasks)
}

// 仅按明确依赖、成果引用和成员指出的使用关系传播。父任务下的其他工作不会随之重开。
fn affected(
    db: &Connection,
    a: &Actor,
    task: &str,
    artifact: &str,
    ids: &Value,
) -> Result<Vec<String>> {
    let explicit = related(db, a, ids)?;
    let rows=query(db,"WITH RECURSIVE impacted(id) AS (
        SELECT ?1 UNION SELECT value FROM json_each(?2)
        UNION SELECT t.id FROM tasks t JOIN messages m ON m.id=t.source
            WHERE t.group_id=?3 AND t.project_id=?4 AND ?5<>'' AND m.reference=?5
        UNION SELECT t.id FROM impacted i JOIN tasks t JOIN json_each(t.dependencies) d ON d.value=i.id
            WHERE t.group_id=?3 AND t.project_id=?4)
        SELECT id FROM impacted WHERE id<>?1 AND id<>?6 ORDER BY id",
        params![task,json!(explicit).to_string(),a.group,a.project,artifact,a.task])?;
    Ok(rows.iter().map(|r| field(r, "id").to_owned()).collect())
}

fn conclusion(
    db: &Connection,
    a: &Actor,
    task: &str,
    args: &Value,
    category: &str,
) -> Result<Value> {
    // 交接时固定结论号，避免后发的检查把另一份同任务结论误标为错误。
    let request = if matches!(a.kind.as_str(), "verify" | "review" | "check") {
        ensure!(task == a.task, "只能纠正当前送检任务");
        one(db,"SELECT id,artifact,CASE WHEN json_valid(text) THEN json_extract(text,'$.conclusion') END conclusion
                FROM handoffs WHERE target_job=? AND recipient=? AND task_id=?", params![a.job,a.member,task])?
    } else {
        Value::Null
    };
    let original = args["corrects"]
        .as_str()
        .unwrap_or_else(|| field(&request, "conclusion"));
    let artifact = args["artifact"]
        .as_str()
        .unwrap_or_else(|| field(&request, "artifact"));
    ensure!(
        field(&request, "artifact").is_empty() || request["artifact"] == artifact,
        "成果与送检对象不符"
    );
    let row=one(db,"SELECT e.id,e.kind,e.seq,coalesce(json_extract(e.data,'$.artifact'),json_extract(e.data,'$.candidate.id'),'') artifact
         FROM events e WHERE task_id=?1 AND (?2='' OR e.id=?2)
           AND (?3='' OR coalesce(json_extract(e.data,'$.artifact'),json_extract(e.data,'$.candidate.id'))=?3)
           AND (kind IN ('plan.submitted','result.submitted','repair.submitted','verification.submitted')
             OR (kind='result.correction' AND ?2<>'')
             OR (kind='message.delivered' AND member_id<>'')
             OR (kind='member.handoff' AND json_extract(data,'$.id')=?4)
             OR (kind='message.received' AND ?5<>'team_error'))
         ORDER BY (kind='message.received'),(kind='member.handoff'),(kind='message.delivered'),seq DESC LIMIT 1",
         params![task,original,artifact,field(&request,"id"),category]).context("需要有可追溯的原结论或原要求")?;
    Ok(row)
}

pub(super) fn declare(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let task = args["task"].as_str().unwrap_or(&a.task);
    let target=one(db,"SELECT t.id,t.state,t.rev,t.goal_rev,
        coalesce((SELECT json_extract(data,'$.message_id') FROM events WHERE task_id=t.id
            AND kind='message.received' AND coalesce(json_extract(data,'$.task_ref'),'')='' ORDER BY seq LIMIT 1),
            (SELECT json_extract(data,'$.source') FROM events WHERE task_id=t.id AND kind='human.linked' ORDER BY seq LIMIT 1),t.source) source
        FROM tasks t WHERE t.id=? AND t.group_id=? AND t.project_id=? AND
          (?='co' OR EXISTS(SELECT 1 FROM jobs j WHERE j.task_id=t.id AND j.member_id=?))",
        params![task,a.group,a.project,a.role,a.member]).context("只能纠正本群同项目内有权处理的任务")?;
    let link = query(db,"SELECT json_extract(data,'$.trigger') trigger,json_extract(data,'$.category') category
        FROM events WHERE task_id=?1 AND kind='human.linked' AND json_extract(data,'$.trigger_task')=?2
          AND (?3='' OR json_extract(data,'$.trigger')=?3)
          AND NOT EXISTS(SELECT 1 FROM events c WHERE c.kind='result.correction' AND c.task_id=events.task_id
                         AND json_extract(c.data,'$.trigger')=json_extract(events.data,'$.trigger'))
          ORDER BY seq DESC LIMIT 1",
        params![task,a.task,field(args,"trigger")])?.pop().unwrap_or_default();
    let mut trigger = field(&link, "trigger").to_owned();
    let explicit = field(&link, "category");
    let category = if matches!(explicit, "team_error" | "clarification" | "new_requirement") {
        ensure!(
            args.get("category").is_none() || args["category"] == explicit,
            "分类与人类明确标记不符"
        );
        explicit
    } else {
        args["category"].as_str().unwrap_or("team_error")
    };
    if trigger.is_empty() && (args.get("trigger").is_some() || category != "team_error") {
        trigger = db
            .query_row(
                "SELECT m.id FROM tasks t JOIN messages m ON m.id=t.source AND m.role='human'
            WHERE t.id=?1 AND (?2='' OR m.id=?2) AND (m.id<>?3 OR ?4='new_requirement')",
                params![
                    a.task,
                    field(args, "trigger"),
                    field(&target, "source"),
                    category
                ],
                |r| r.get(0),
            )
            .context("澄清或新需求必须有对应的人类原文")?;
    }
    let original = conclusion(db, a, task, args, category)?;
    let artifact = field(&original, "artifact");
    let previous = field(args, "previous");
    if !previous.is_empty() {
        ensure!(
            category == "team_error"
                && db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM events WHERE id=? AND group_id=? AND project_id=?
           AND kind='result.correction' AND json_extract(data,'$.category')='team_error')",
                    params![previous, a.group, a.project],
                    |r| r.get::<_, bool>(0)
                )?,
            "未找到同类误判的前次记录"
        );
    }
    let impacted = if category == "team_error" {
        affected(db, a, task, artifact, &args["affected_tasks"])?
    } else {
        vec![]
    };
    let artifacts=query(db,"SELECT id FROM artifacts a WHERE (id=?1 AND task_id=?2)
            OR (task_id IN (SELECT value FROM json_each(?3)) AND NOT EXISTS(SELECT 1 FROM artifacts b WHERE b.supersedes=a.id)) ORDER BY rowid",
        params![artifact,task,json!(impacted).to_string()])?.into_iter().map(|v|v["id"].clone()).collect::<Vec<_>>();
    let receipts = native_records(db, a, 0)?;
    let data = json!({"category":category,"text":args["text"],"evidence":args["evidence"],
        "corrects":original["id"],"source":target["source"],"trigger":trigger,"trigger_task":a.task,
        "artifact":artifact,"affected_tasks":impacted,"affected_artifacts":artifacts,"previous":previous,
        "rev":target["rev"],"goal_rev":target["goal_rev"],"attempt_id":a.attempt,"job_id":a.job,
        "receipts":if task==a.task {receipts.clone()}else{vec![]},"trigger_receipts":receipts});
    let id = event(db, "result.correction", task, &a.member, data.clone())?;
    if category == "team_error" {
        if !artifact.is_empty() {
            db.execute(
                "UPDATE artifacts SET status='需要修正' WHERE task_id=? AND id=?",
                params![task, artifact],
            )?;
        }
        if task != a.task {
            reconsider(db, a, task, &id, field(args, "text"))?;
        }
        propagate(db, a, &id, &data, "")?;
    }
    Ok(
        json!({"id":id,"task":task,"corrects":original["id"],"category":category,"artifact":artifact,"affected_tasks":impacted}),
    )
}

fn reconsider(db: &Connection, a: &Actor, task: &str, correction: &str, note: &str) -> Result<()> {
    let state: String = db.query_row("SELECT state FROM tasks WHERE id=?", [task], |r| r.get(0))?;
    let reason = format!("纠正 {correction}。{note}");
    match state.as_str() {
        "done" | "failed" => control::reopen(db, task, &a.member, &reason),
        "queued" | "claimed" | "running" | "waiting" => {
            control::invalidate_by(db, task, &reason, "", &a.member)
        }
        // 未知的外部效果及人类停止的工作只保留通知，绝不自动重发。
        _ => Ok(()),
    }
}

// 在结论被质疑时即通知使用者，旧结果不得抢在复测前交付。
// 验证后追加同一纠正号的回执，已排队的下游从原任务完成时继续。
fn propagate(db: &Connection, a: &Actor, id: &str, data: &Value, verification: &str) -> Result<()> {
    let upstream: String =
        db.query_row("SELECT task_id FROM events WHERE id=?", [id], |r| r.get(0))?;
    for value in data["affected_tasks"].as_array().into_iter().flatten() {
        let task = value.as_str().context("缺少受影响的任务号")?;
        if verification.is_empty() {
            // 隐式使用关系（如引用成果）只有在不形成环时才成为调度依赖。
            db.execute("WITH RECURSIVE parents(id) AS (
                  SELECT ?2 UNION SELECT d.value FROM parents p JOIN tasks t ON t.id=p.id JOIN json_each(t.dependencies) d)
                UPDATE tasks SET dependencies=json_insert(dependencies,'$[#]',?2) WHERE id=?1 AND state NOT IN ('unknown','stopped')
                AND NOT EXISTS(SELECT 1 FROM json_each(dependencies) WHERE value=?2)
                AND NOT EXISTS(SELECT 1 FROM parents WHERE id=?1) AND (SELECT state FROM tasks WHERE id=?2) NOT IN ('unknown','stopped')",
                params![task,upstream])?;
            reconsider(
                db,
                a,
                task,
                id,
                "使用过的上游依据受到质疑，请核对最新结果。",
            )?;
        }
        event(
            db,
            "correction.propagated",
            task,
            &a.member,
            json!({"cause":if verification.is_empty(){id}else{verification},
          "upstream":upstream,"correction":id,"corrects":data["corrects"],"artifact":data["artifact"],
          "text":data["text"],"verification":verification,"phase":if verification.is_empty(){"discovered"}else{"verified"}}),
        )?;
    }
    Ok(())
}

pub(super) fn context(db: &Connection, a: &Actor) -> Result<String> {
    let mut notes = Vec::new();
    let links=query(db,"SELECT id,task_id,data FROM events e WHERE kind='human.linked' AND json_extract(data,'$.trigger_task')=?1
          AND NOT EXISTS(SELECT 1 FROM events c WHERE c.task_id=e.task_id AND c.kind='result.correction'
              AND json_extract(c.data,'$.trigger')=json_extract(e.data,'$.trigger')) ORDER BY seq",
          [&a.task])?;
    for link in links {
        let data = parsed(field(&link, "data"));
        notes.push(format!("人类关联任务 {}。原文 {}，补充 {}，分类 {}。按需用 e0_record_read 取回消息，区分新需求、澄清与团队误判。发现矛盾时用 e0_correction 提供原任务号及依据。",
            field(&link,"task_id"),field(&data,"source"),field(&data,"trigger"),field(&data,"category")));
    }
    for row in query(db,"SELECT id,kind,data FROM events e WHERE task_id=? AND
       ((kind='result.correction' AND json_extract(data,'$.category')='team_error'
           AND NOT EXISTS(SELECT 1 FROM events s WHERE s.task_id=e.task_id AND s.kind IN ('correction.verified','result.correction')
            AND (json_extract(s.data,'$.correction')=e.id OR s.corrects=e.id)))
        OR (kind='correction.propagated' AND NOT EXISTS(SELECT 1 FROM events p WHERE p.task_id=e.task_id AND p.kind=e.kind
            AND json_extract(p.data,'$.correction')=json_extract(e.data,'$.correction') AND p.seq>e.seq)))
       ORDER BY seq",[&a.task])? {
        let data=parsed(field(&row,"data"));
        if row["kind"]=="result.correction" {
            notes.push(format!("待复核的纠正 {}，原结论 {}，原要求 {}，触发消息 {}，成果 {}。{}\n依据 {}。修复时用 e0_result_submit 的 repair 关联纠正并安排原失败条件及反向用例。",
                field(&row,"id"),field(&data,"corrects"),field(&data,"source"),field(&data,"trigger"),field(&data,"artifact"),
                field(&data,"text"),field(&data,"evidence")));
        }else{
            notes.push(format!("曾引用的任务 {} 有纠正 {}，复测记录 {}。{}\n请重新判断适用性。",
                field(&data,"upstream"),field(&data,"correction"),field(&data,"verification"),field(&data,"text")));
        }
    }
    Ok(notes.join("\n"))
}

fn native_records(db: &Connection, a: &Actor, after: i64) -> Result<Vec<Value>> {
    query(db,"SELECT id FROM events WHERE task_id=?1 AND member_id=?2 AND attempt_id=?3 AND attempt_id<>'' AND seq>?4
        AND kind='receipt' AND json_extract(data,'$.stage')='completed' AND coalesce(json_extract(data,'$.late'),0)=0
        AND json_extract(data,'$.item.type') IN ('commandExecution','fileChange','mcpToolCall','webSearch')
        AND lower(coalesce(json_extract(data,'$.item.server'),'')) NOT LIKE 'e0%'
        AND lower(coalesce(json_extract(data,'$.item.tool'),'')) NOT LIKE 'e0%'
        AND lower(coalesce(json_extract(data,'$.item.tool'),'')) NOT GLOB 'mcp__e0*' ORDER BY seq",
        params![a.task,a.member,a.attempt,after])
}

pub(super) fn validate(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let proposal = &args["repair"];
    let correction = field(proposal, "correction");
    let row=one(db,"SELECT e.seq,e.data,t.goal_rev FROM events e JOIN tasks t ON t.id=e.task_id
       WHERE e.id=?1 AND e.task_id=?2 AND e.kind='result.correction' AND json_extract(e.data,'$.category')='team_error'
       AND NOT EXISTS(SELECT 1 FROM events s WHERE s.task_id=e.task_id AND s.seq>e.seq AND
             ((s.kind='correction.verified' AND json_extract(s.data,'$.correction')=e.id) OR (s.kind='result.correction' AND s.corrects=e.id)))",
       params![correction,a.task]).context("修复须指向本任务内仍需处理的误判")?;
    ensure!(
        field(proposal, "failure_case").trim() != field(proposal, "regression_case").trim(),
        "请分别提供原失败条件和应维持的行为"
    );
    let mut data = proposal.clone();
    let prior = parsed(field(&row, "data"));
    data["previous_artifact"] = prior["artifact"].clone();
    if !field(&prior, "artifact").is_empty() {
        ensure!(
            args.get("path").is_some(),
            "修复文件成果须提交重新核对的文件"
        );
        // 同一个问题可能连续修几次。即使文件字节未变，旧复测也不能替新的候选签收。
        let latest:String=db.query_row("WITH RECURSIVE versions(id) AS (
              SELECT ?1 UNION SELECT a.id FROM versions v JOIN artifacts a ON a.supersedes=v.id WHERE a.task_id=?2)
            SELECT id FROM artifacts WHERE task_id=?2 AND id IN versions ORDER BY rowid DESC LIMIT 1",
            params![field(&prior,"artifact"),a.task],|r|r.get(0))?;
        data["previous_artifact"] = latest.into();
    }
    data["source"] = prior["source"].clone();
    data["corrects"] = prior["corrects"].clone();
    data["rev"] = a.rev.into();
    data["goal_rev"] = row["goal_rev"].clone();
    data["receipts"] =
        native_records(db, a, row["seq"].as_i64().context("缺少原结论顺序")?)?.into();
    data["text"] = args["text"].clone();
    data["evidence"] = args["evidence"].clone();
    Ok(data)
}

pub(super) fn verified(db: &Connection, a: &Actor, result: &Value, entry: &str) -> Result<()> {
    let id = field(result, "correction");
    let Some(data)=db.query_row("SELECT data FROM events e WHERE task_id=? AND id=? AND kind='result.correction'
          AND NOT EXISTS(SELECT 1 FROM events v WHERE v.task_id=e.task_id AND v.kind='correction.verified' AND json_extract(v.data,'$.correction')=e.id)",
        params![a.task,id],|r| r.get::<_,String>(0)).optional()? else{return Ok(())};
    let data = parsed(&data);
    a.record(db,"correction.verified",json!({"correction":id,"repair":result["repair"],"verification":entry,
        "artifact":result["artifact"],"cause":entry,"previous":data["previous"],"affected_tasks":data["affected_tasks"]}))?;
    propagate(db, a, id, &data, entry)
}
