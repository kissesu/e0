use super::*;

fn eligible(db: &Connection, a: &Actor, key: &str) -> Result<Value> {
    require(db, a, "board_read")?;
    ensure!(
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM attempts WHERE id=? AND job_id=?
        AND state IN ('sent','accepted'))",
            params![a.attempt, a.job],
            |r| r.get::<_, bool>(0)
        )?,
        "只能在已发出的当前回合核对外部操作"
    );
    let public = claims::public(db, a, key)?;
    ensure!(
        db.query_row(
            "WITH RECURSIVE lineage(id) AS (
        SELECT ?1 UNION SELECT t.parent_id FROM tasks t JOIN lineage l ON t.id=l.id
        WHERE t.parent_id<>'' AND t.group_id=?2 AND t.goal_id=?3)
        SELECT EXISTS(SELECT 1 FROM board_claims c JOIN lineage l ON l.id=c.task_id
           WHERE c.public_task=?4 AND c.group_id=?2 AND c.active=1)",
            params![a.task, a.group, a.goal, key],
            |r| r.get::<_, bool>(0)
        )?,
        "操作须关联本群已接手的公开任务"
    );
    Ok(public)
}

fn existing(db: &Connection, a: &Actor, intent: &str) -> Result<Value> {
    one(db,"SELECT id,public_task,purpose,state,receipt,attempt_id,task_id,claim_event FROM effect_intents
        WHERE id=? AND goal_id=?",params![intent,a.goal]).context("本目标没有这项意图")
}

fn response(row: &Value, execute: bool) -> Value {
    json!({"id":row["id"],"intent":row["id"],"purpose":row["purpose"],"public_task":row["public_task"],
        "state":row["state"],"execute":execute,"receipt":row["receipt"],"claim_event":row["claim_event"]})
}

pub(super) fn recover(db: &Connection, a: &Actor, saved: &Value) -> Result<Value> {
    let row = existing(db, a, field(saved, "intent"))?;
    eligible(db, a, field(&row, "public_task"))?;
    Ok(response(&row, false))
}

pub(super) fn claim(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let public = field(args, "public_task");
    let item = eligible(db, a, public)?;
    let purpose = field(args, "purpose")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    ensure!(!purpose.is_empty(), "外部操作需有明确目的");
    let prior = query(
        db,
        "SELECT * FROM effect_intents WHERE goal_id=? AND public_task=? AND purpose=?",
        params![a.goal, public, purpose],
    )?
    .pop();
    let key = match prior {
        Some(row) if row["state"] == "not_applied" => field(&row, "id").to_owned(),
        Some(row) => {
            a.record(
                db,
                "effect.inherited",
                json!({"intent":row["id"],"public_task":public,"post_id":item["post_id"],
                "state":row["state"],"cause":row["claim_event"]}),
            )?;
            return Ok(response(&row, false));
        }
        None => id("INT"),
    };
    let entry = a.record(
        db,
        "effect.claimed",
        json!({"intent":key,"public_task":public,"post_id":item["post_id"],
        "action_id":key,"state":"unknown","purpose":purpose}),
    )?;
    let changed=db.execute("INSERT INTO effect_intents(id,goal_id,public_task,purpose,task_id,group_id,member_id,attempt_id,claim_event,state,updated_at)
        VALUES(?,?,?,?,?,?,?,?,?,'unknown',?)
        ON CONFLICT(id) DO UPDATE SET task_id=excluded.task_id,group_id=excluded.group_id,member_id=excluded.member_id,
           attempt_id=excluded.attempt_id,claim_event=excluded.claim_event,state='unknown',receipt='',updated_at=excluded.updated_at
        WHERE effect_intents.state='not_applied'",
        params![key,a.goal,public,purpose,a.task,a.group,a.member,a.attempt,entry,now()])?;
    ensure!(changed == 1, "该项操作尚待对账，不能重新执行");
    Ok(response(&existing(db, a, &key)?, true))
}

// 只解释实际输出中的对账对象，命令参数和成员声明不能用作生效证据。
fn observed(value: &Value, key: &str, outcome: &mut Option<bool>) -> Result<()> {
    match value {
        Value::Object(_) if value["intent"] == key => {
            let applied = value["applied"]
                .as_bool()
                .context("对账结果未指明是否生效")?;
            ensure!(
                outcome.is_none_or(|prior| prior == applied),
                "对账结果相互矛盾，仍待核对"
            );
            *outcome = Some(applied);
        }
        Value::Object(_) if value["truncated"] != true => {
            for k in ["structuredContent", "content", "text", "output"] {
                observed(&value[k], key, outcome)?;
            }
        }
        Value::Array(v) => {
            for item in v {
                observed(item, key, outcome)?
            }
        }
        Value::String(text) => {
            for line in text.lines() {
                if let Ok(record) = serde_json::from_str::<Value>(line)
                    && record.is_object()
                    && record["intent"] == key
                {
                    observed(&record, key, outcome)?;
                }
            }
        }
        _ => (),
    }
    Ok(())
}

pub(super) fn resolve(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let key = field(args, "intent");
    let receipt = field(args, "receipt");
    let row = existing(db, a, key)?;
    let public = field(&row, "public_task");
    let item = eligible(db, a, public)?;
    if row["state"] != "unknown" {
        ensure!(row["receipt"] == receipt, "该操作已经对账");
        return Ok(response(&row, false));
    }
    let raw = one(
        db,
        "SELECT e.data,e.action_id FROM events e JOIN events c ON c.id=? AND c.seq<e.seq
        WHERE e.kind='receipt' AND e.id=? AND e.goal_id=? AND e.group_id=? AND e.task_id=?
          AND e.member_id=? AND e.attempt_id=? AND e.attempt_id<>''",
        params![
            field(&row, "claim_event"),
            receipt,
            a.goal,
            a.group,
            a.task,
            a.member,
            a.attempt
        ],
    )
    .context("需提供本次尝试在意图登记后的原生工具回执")?;
    let data = parsed(field(&raw, "data"));
    let applied = outcome(&data, key)?;
    let applied = applied.context("工具回执无法确认该意图的实际效果")?;
    if !applied && row["attempt_id"] != a.attempt {
        let live=db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE attempt_id=? AND state IN ('claimed','running'))",
            [field(&row,"attempt_id")],|r|r.get::<_,bool>(0))?;
        ensure!(!live, "原执行者仍持有在途回合，不能判定未生效");
    }
    let state = settle(db, key, receipt, applied)?;
    a.record(db,"effect.resolved",json!({"intent":key,"public_task":public,"post_id":item["post_id"],
        "state":state,"receipt":receipt,"cause":row["claim_event"],"action_id":key,"native_action":raw["action_id"]}))?;
    Ok(response(&existing(db, a, key)?, false))
}

fn outcome(data: &Value, key: &str) -> Result<Option<bool>> {
    let tool = &data["item"];
    ensure!(
        receipt_success(data) && matches!(field(tool, "type"), "commandExecution" | "mcpToolCall"),
        "操作尚无成功的原生工具回执"
    );
    let mut applied = None;
    for key_name in ["aggregatedOutput", "stdout", "result", "output"] {
        observed(&tool[key_name], key, &mut applied)?;
    }
    Ok(applied)
}

fn settle(db: &Connection, key: &str, receipt: &str, applied: bool) -> Result<&'static str> {
    let state = if applied { "applied" } else { "not_applied" };
    let changed = db.execute(
        "INSERT OR IGNORE INTO effect_receipts(receipt,intent) VALUES(?,?)",
        params![receipt, key],
    )?;
    ensure!(changed == 1, "此回执已用于对账");
    db.execute(
        "UPDATE effect_intents SET state=?,receipt=?,updated_at=? WHERE id=? AND state='unknown'",
        params![state, receipt, now(), key],
    )?;
    Ok(state)
}

// 失联后只信同一意图、同一尝试、登记之后的成功回执。没有证据或互相矛盾时保持未知。
pub(crate) fn reconcile(db: &Connection, attempt: &str) -> Result<()> {
    for intent in query(
        db,
        "SELECT * FROM effect_intents WHERE state='unknown' AND attempt_id=?",
        [attempt],
    )? {
        let key = field(&intent, "id");
        let receipts = query(
            db,
            "SELECT e.id,e.action_id,e.data FROM events e JOIN events c ON c.id=?1
            WHERE e.kind='receipt' AND e.seq>c.seq AND e.attempt_id=?2 AND e.task_id=c.task_id
              AND e.member_id=c.member_id AND e.group_id=c.group_id AND e.goal_id=c.goal_id
              AND NOT EXISTS(SELECT 1 FROM effect_receipts WHERE receipt=e.id) ORDER BY e.seq",
            params![field(&intent, "claim_event"), attempt],
        )?;
        let mut observed = None;
        let mut receipt = None;
        for row in &receipts {
            let data = parsed(field(row, "data"));
            if !receipt_success(&data)
                || !matches!(
                    field(&data["item"], "type"),
                    "commandExecution" | "mcpToolCall"
                )
            {
                continue;
            }
            match outcome(&data, key) {
                Ok(Some(applied)) if observed.is_none_or(|prior| prior == applied) => {
                    observed = Some(applied);
                    receipt = Some(row);
                }
                Ok(None) => {}
                _ => {
                    receipt = None;
                    break;
                }
            }
        }
        if let (Some(applied), Some(row)) = (observed, receipt) {
            let state = settle(db, key, field(row, "id"), applied)?;
            event(
                db,
                "effect.resolved",
                field(&intent, "task_id"),
                "host",
                json!({"intent":key,
                "public_task":intent["public_task"],"state":state,"receipt":row["id"],"cause":intent["claim_event"],
                "action_id":key,"native_action":row["action_id"],"attempt_id":attempt}),
            )?;
        }
    }
    Ok(())
}
