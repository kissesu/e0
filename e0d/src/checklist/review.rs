//! 同一清单的候选复核分开收件、一次结算。草案讨论没有候选，仍回原请求者。
use super::*;

pub(crate) fn register(
    db: &Connection,
    task: &str,
    request: &str,
    job: &str,
    member: &str,
    kind: &str,
    hash: Option<&str>,
) -> Result<()> {
    let Some(row) = query(
        db,
        "SELECT l.task_id,l.candidate,json_extract(e.data,'$.tree_hash') tree_hash
        FROM tasks t JOIN work_lists l ON t.worktree=l.space AND t.flow_id=l.flow_id
        JOIN events e ON e.task_id=l.task_id AND e.kind='work.candidate'
        WHERE t.id=? AND l.candidate<>'' AND json_extract(e.data,'$.space')=l.space
        AND json_extract(e.data,'$.rev')=(SELECT rev FROM tasks WHERE id=l.task_id)
        AND NOT EXISTS(SELECT 1 FROM handoffs h JOIN work_turns w ON w.job_id=h.source_job
            WHERE h.id=? AND w.source_job<>w.job_id)
        AND json_extract(e.data,'$.commit')=l.candidate ORDER BY e.seq DESC LIMIT 1",
        [task, request],
    )?
    .pop() else {
        return Ok(());
    };
    let list = field(&row, "task_id");
    let tree = hash.context("复核缺少本次工作树依据")?;
    ensure!(row["tree_hash"] == tree, "候选已变更，请重新交回再复核");
    let title = if kind == "check" {
        "检查意见"
    } else {
        "独立复核"
    };
    db.execute("INSERT INTO work_items(id,list_id,section,kind,title,reason,resource,job_id,target_task,owner,created_at)
        VALUES(?,?,'check','review',?,'核对本版候选',?,?,?,?,?)",
        params![id("WI"),list,title,request,job,task,member,now()])?;
    db.execute(
        "INSERT INTO work_reviews(request,list_id,tree_hash) VALUES(?,?,?)",
        params![request, list, tree],
    )?;
    db.execute("UPDATE work_items SET completed_at=NULL,proof='' WHERE list_id=? AND (kind='checks' OR (kind='independent' AND ?='verify'))",params![list,kind])?;
    Ok(())
}

pub(crate) fn returned(
    db: &Connection,
    request: &str,
    job: &str,
    attempt: &str,
    text: &str,
    correction: bool,
) -> Result<bool> {
    let Some(row)=query(db,"SELECT r.*,h.task_id,h.sender,h.recipient FROM work_reviews r JOIN handoffs h ON h.id=r.request WHERE request=? AND h.target_job=?",params![request,job])?.pop() else{return Ok(false)};
    if row["summary"] != "" {
        return Ok(true);
    }
    let report=query(db,"SELECT id,data FROM events WHERE attempt_id=? AND kind IN ('check.submitted','verification.submitted')
        AND json_extract(data,'$.request')=? ORDER BY (json_extract(data,'$.verdict')='contradicted') DESC,seq DESC LIMIT 1",params![attempt,request])?.pop().unwrap_or_default();
    let data = parsed(field(&report, "data"));
    let verdict = if correction {
        "contradicted"
    } else if data["stale"] == true || data["tree_hash"] != row["tree_hash"] {
        "unknown"
    } else {
        field(&data, "verdict")
    };
    let proof = event(
        db,
        "review.returned",
        field(&row, "task_id"),
        field(&row, "recipient"),
        json!({"attempt_id":attempt,"job_id":job,"request":request,"recipient":row["sender"],"verdict":verdict,
            "report":report["id"],"correction":correction,"evidence":data["evidence"],"text":text}),
    )?;
    db.execute(
        "UPDATE work_reviews SET verdict=?,receipt=? WHERE request=?",
        params![verdict, proof, request],
    )?;
    Ok(true)
}

pub(super) fn discard(db: &Connection, list: &str) -> Result<()> {
    db.execute(
        "UPDATE work_reviews SET summary='expired' WHERE list_id=? AND summary=''",
        [list],
    )?;
    db.execute(
        "DELETE FROM work_items WHERE list_id=? AND kind='review'",
        [list],
    )?;
    Ok(())
}

// 先交回的可能是验证者，也可能是发起人。两条路径在同一份交付事务里检查同一批次。
pub(crate) fn settle(db: &Connection, job: &str) -> Result<()> {
    let Some(row)=query(db,"SELECT l.task_id,l.mode,l.candidate,t.goal_id,t.rev,r.tree_hash FROM work_reviews r
        JOIN handoffs h ON h.id=r.request JOIN work_lists l ON l.task_id=r.list_id JOIN tasks t ON l.task_id=t.id
        WHERE (h.source_job=?1 OR h.target_job=?1) AND r.summary='' AND t.state IN ('running','waiting','queued') LIMIT 1",[job])?.pop()
    else {return Ok(())};
    let list = field(&row, "task_id");
    let results=query(db,"SELECT r.request,r.receipt,r.verdict,r.tree_hash,h.kind,h.source_job,h.sender,h.recipient,
        j.state source_state,j.result,j.task_id,v.state,json_extract(e.data,'$.evidence') evidence,
        json_extract(e.data,'$.text') text FROM work_reviews r JOIN handoffs h ON h.id=r.request
        JOIN jobs j ON j.id=h.source_job JOIN jobs v ON v.id=h.target_job LEFT JOIN events e ON e.id=r.receipt
        WHERE r.list_id=? AND r.summary='' ORDER BY h.rowid",[list])?;
    if results
        .iter()
        .any(|r| r["source_state"] != "done" || r["state"] != "done" || r["receipt"] == "")
    {
        return Ok(());
    }
    let verify = results.iter().any(|r| r["kind"] == "verify");
    // 每个附加项必须出现在本轮通过的独立复测中，不由文字结论代勾。
    if verify {
        for r in results.iter().filter(|r| {
            r["kind"] == "verify"
                && r["verdict"] == "supported"
                && r["tree_hash"] == row["tree_hash"]
        }) {
            db.execute("UPDATE work_items SET completed_at=?1,proof=(SELECT json_extract(data,'$.report') FROM events WHERE id=?2)
             WHERE list_id=?3 AND kind='custom' AND completed_at IS NULL AND id IN (
                SELECT json_extract(c.value,'$.item_id') FROM events e JOIN events v ON v.id=json_extract(e.data,'$.report'),
                json_each(v.data,'$.checks') c WHERE e.id=?2 AND v.kind='verification.submitted')",params![now(),field(r,"receipt"),list])?;
        }
    }
    let missing = if verify {
        check::missing(db, list, field(&row, "tree_hash"))?
    } else {
        vec![]
    };
    let supported = results
        .iter()
        .all(|r| r["verdict"] == "supported" && r["tree_hash"] == row["tree_hash"]);
    let ok = missing.is_empty() && supported;
    let proofs: Vec<_> = results.iter().map(|r| &r["receipt"]).collect();
    let summary = event(
        db,
        "work.reviewed",
        list,
        "host",
        json!({"commit":row["candidate"],"tree_hash":row["tree_hash"],
        "receipts":proofs,"passed":ok,"missing":missing,"rev":row["rev"]}),
    )?;
    db.execute(
        "UPDATE work_reviews SET summary=? WHERE list_id=? AND summary=''",
        params![summary, list],
    )?;
    // 报告已提交、整批尚未结算时新加的检查只需补验，保留已经交回的候选。
    let supplement_only = supported && !ok && missing.iter().all(|i| i["kind"] == "custom");
    if !ok && !supplement_only {
        let mut feedback = results
            .iter()
            .filter(|r| r["verdict"] != "supported")
            .map(|r| {
                format!(
                    "{}（{}）{}\n{}",
                    field(r, "recipient"),
                    field(r, "receipt"),
                    field(r, "evidence"),
                    field(r, "text")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !missing.is_empty() {
            feedback.push_str(&format!("\n缺少宿主通过凭证。{}", json!(missing)));
        }
        return reject(db, list, &summary, &feedback);
    }
    db.execute("UPDATE work_items SET completed_at=?,proof=(SELECT receipt FROM work_reviews WHERE request=resource)
        WHERE list_id=? AND kind='review' AND resource IN (SELECT request FROM work_reviews WHERE summary=?)",params![now(),list,summary])?;
    if supplement_only {
        supplement(db, list, field(&row, "goal_id"))?;
        return Ok(());
    }
    if verify {
        complete(db, list, "independent", &summary)?;
    }
    checks(db, list)?;
    // 资料交付只采用统筹本回合留下的正式答复，不能拿验证者的文字回复。
    if row["mode"] == "material"
        && let Some(source) = results
            .iter()
            .rev()
            .find(|r| r["task_id"] == row["task_id"] && !field(r, "result").trim().is_empty())
    {
        let member = field(source, "sender");
        if db.query_row("SELECT EXISTS(SELECT 1 FROM members WHERE id=?1 AND role='co' AND group_id='core' AND status='active')
            AND NOT EXISTS(SELECT 1 FROM work_items WHERE list_id=?2 AND section IN ('do','check') AND completed_at IS NULL)
            AND EXISTS(SELECT 1 FROM work_items WHERE list_id=?2 AND kind='reply' AND completed_at IS NULL)
            AND NOT EXISTS(SELECT 1 FROM events WHERE kind='human.requested' AND task_id=?2 AND json_extract(data,'$.job_id')=?3)",
            params![member,list,field(source,"source_job")],|r|r.get::<_,bool>(0))? {
            let id=message(db,list,member,"answer",field(source,"result"),json!({}))?;
            db.execute("UPDATE artifacts SET message_id=? WHERE task_id=? AND message_id=''",params![id,list])?;
        }
    }
    Ok(())
}

pub(super) fn supplement(db: &Connection, list: &str, goal: &str) -> Result<String> {
    let recipient: String = db
        .query_row(
            "SELECT CASE WHEN i.owner='host' THEN (SELECT id FROM members
                WHERE group_id=t.group_id AND role='en' AND status='active' ORDER BY rowid LIMIT 1)
                ELSE i.owner END FROM work_items i JOIN tasks t ON t.id=i.list_id
        WHERE t.id=? AND t.origin='improvement' AND i.section='do'",
            [list],
            |r| r.get(0),
        )
        .optional()?
        .map_or_else(|| crate::goals::coordinator(db, goal), Ok)?;
    enqueue(
        db,
        list,
        &recipient,
        "feedback",
        "清单增加了检查，保留本版候选，发起 e0_verify_request 逐项补验。",
    )
}

pub(crate) fn reject(db: &Connection, list: &str, proof: &str, feedback: &str) -> Result<()> {
    let row=one(db,"SELECT t.goal_id,t.origin,json_extract(e.data,'$.item_id') item FROM tasks t JOIN events e ON e.task_id=t.id
        WHERE t.id=? AND e.kind='work.candidate' AND json_extract(e.data,'$.space')=t.worktree ORDER BY e.seq DESC LIMIT 1",[list])?;
    let item = field(&row, "item");
    let owner = one(
        db,
        "SELECT owner,(SELECT id FROM groups WHERE id=i.owner AND status='active') responsible
        FROM work_items i WHERE i.list_id=? AND i.id=?",
        params![list, item],
    )?;
    if owner["owner"] == "host" {
        // 退回的撤销提交不能交给成员改写。原问题已经重开。
        return queue::finish_task(
            db,
            list,
            queue::TaskState::Failed,
            &format!("回退未通过，已停止合并。{feedback}"),
            "host",
            json!({"receipt":proof}),
        );
    }
    db.execute("DELETE FROM work_turns WHERE item_id=?", [item])?;
    db.execute("UPDATE work_items SET completed_at=NULL,proof='',owner='',reserved_group=?,job_id='',target_task=''
        WHERE list_id=? AND id=? AND section='do'",params![field(&owner,"responsible"),list,item])?;
    invalidate_candidate(db, list)?;
    db.execute("UPDATE work_lists SET candidate='' WHERE task_id=?", [list])?;
    let next = if row["origin"] == "improvement" {
        let prompt =
            format!("清单项 {item} 已退回，按以下意见修正后重新交回。凭证 {proof}。\n{feedback}");
        crate::improve::assign(db, list, item, field(&owner, "owner"), &prompt)?
    } else {
        let co = crate::goals::coordinator(db, field(&row, "goal_id"))?;
        let prompt = format!(
            "清单项 {item} 已退回，请按汇总意见重新派给原产出方 {}。凭证 {proof}。\n{feedback}",
            field(&owner, "owner")
        );
        enqueue(db, list, &co, "feedback", &prompt)?
    };
    event(
        db,
        "work.rejected",
        list,
        "host",
        json!({"job_id":next,"item_id":item,"owner":owner["owner"],"receipt":proof}),
    )?;
    Ok(())
}
