// 受管会话协议。交接与供应商事实分开提交，不从目录推断会话。
use super::*;
use std::os::unix::fs::OpenOptionsExt;

pub(crate) const LIMIT: usize = 60000;

pub(crate) fn binding(db: &Db, p: &str, s: &str) -> Result<(String, String, bool)> {
    Ok(db.query_row("select controller,requested,exists(select 1 from task where project_id=?1 and controller in ('fixture:'||task_id||':'||head_rev,'managed:'||task_id||':'||head_rev))
        from session join model using(binding_id) where project_id=?1 and session_id=?2 and ((controller like 'fixture:%' and role='simulation') or (controller like 'managed:%' and role='executor'))",params![p,s],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?)
}

// 正文单独落盘，数据库只存摘要。登记所在的事务回滚后，留下的文件没有引用。
fn stage(db: &Db, root: &Path, p: &str, s: &str, text: &str) -> Result<String> {
    let key = id();
    let path = root.join(format!("part-{key}"));
    let temp = path.with_extension("pending");
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    fs::rename(temp, path)?;
    fs::File::open(root)?.sync_all()?;
    db.execute(
        "insert into blob values(?1,?2,?3,?4,?5,'text',1)",
        params![key, p, s, hash(text), text.len()],
    )?;
    Ok(key)
}

// 领取交接时重读确认过的正文，文件或摘要变化即停止。
pub(crate) fn prompt(db: &Db, root: &Path, p: &str, s: &str, m: &str, rev: i64) -> Result<String> {
    let (key, digest, size): (String, String, u64) = db.query_row(
        "select blob_id,digest,size from message_part join blob using(project_id,blob_id)
         where project_id=?1 and message_id=?2 and revision=?3 and ordinal=0 and owner_ref=?4 and blob.kind='text'",
        params![p, m, rev, s],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join(format!("part-{key}")))?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() != size || size > LIMIT as u64 {
        return Err("正文文件已变化".into());
    }
    let mut text = String::new();
    file.take(size + 1).read_to_string(&mut text)?;
    if hash(&text) != digest {
        return Err("正文校验失败".into());
    }
    Ok(text)
}

// 执行记录按回合分页读取。每条附带对应的工具事件引用。
pub fn events(db: &Db, p: &str, b: &V) -> Result<V> {
    let s = field(b, "session", 64)?;
    if !db
        .prepare(
            "select 1 from session where project_id=? and session_id=? and controller='discussion'",
        )?
        .exists([p, s])?
    {
        binding(db, p, s)?;
    }
    rows(
        db,
        "select json_object('seq',seq,'event',json(content_ref),'ref',
        (select case when json_extract(content_ref,'$.state')='started' then args_ref else result_ref end
         from tool where tool.turn_id=c.turn_id and json_extract(content_ref,'$.kind')='tool'
         and call_id=json_extract(content_ref,'$.call'))) from chunk c join turn using(turn_id)
        where project_id=?1 and session_id=?2 and turn_id=?3 and stream_id='facts' and seq>?4 order by seq limit 40",
        params![p, s, field(b, "id", 64)?, b["after"].as_i64().unwrap_or(0)],
    )
}

pub struct Handoff {
    pub session: String,
    pub message: String,
    pub intent: String,
}

// 会话、正文和交接意图在同一事务登记。写者领取后才会发送。
pub fn open(
    db: &Db,
    root: &Path,
    (p, task, rev): (&str, &str, i64),
    attempt: &str,
    (provider, model): (&str, &str),
    prompt: &str,
    (receipt, request): (&str, &str),
) -> Result<Handoff> {
    let (s, m, intent) = (id(), id(), id());
    db.execute(
        "insert into model values(?1,'executor',?2,null,?3,null)",
        params![s, model, provider],
    )?;
    db.execute(
        "insert into session values(?1,?2,null,null,?3,?4,?5,?1,1)",
        params![s, p, attempt, format!("managed:{task}:{rev}"), provider],
    )?;
    if !binding(db, p, &s)?.2 || board::control(db, p)?.1 {
        return Err("任务已变化或暂停".into());
    }
    let part = stage(db, root, p, &s, prompt)?;
    db.execute(
        "insert into turn values(?1,?2,?3,1,null,'queued',null)",
        params![m, p, s],
    )?;
    settings::snapshot(db, p, &m)?;
    db.execute(
        "insert into message values(?1,?2,?3,?4,?5,null,?1,1,null,'queued','skip',1)",
        params![m, p, s, request, receipt],
    )?;
    db.execute(
        "insert into message_part values(?1,?2,1,0,'text',?3)",
        params![p, m, part],
    )?;
    db.execute(
        "insert into intent values(?1,?2,'handoff',?3,'1','pending')",
        params![intent, receipt, m],
    )?;
    transition(db, &m, "sending")?;
    board::emit_turn(db, p, "analysis", task, "受管执行 · 正在交接", Some(&m))?;
    Ok(Handoff {
        session: s,
        message: m,
        intent,
    })
}

pub(crate) fn transition(db: &Db, m: &str, state: &str) -> Result<()> {
    db.execute(
        "update message set delivery_state=?1,negative_proof=case when ?1='sending' then null else negative_proof end where message_id=?2",
        params![state, m],
    )?;
    db.execute(
        "update turn set state=?1 where turn_id=?2",
        params![state, m],
    )?;
    Ok(())
}

// 同一事务按原消息约束登记确定未写出正文的依据，再由调用者终止回合。
pub(crate) fn unsent(db: &Db, m: &str, reason: &str) -> Result<()> {
    db.execute("update message set delivery_state='unknown' where message_id=? and delivery_state='sending'",[m])?;
    db.execute("update message set delivery_state='queued',negative_proof=? where message_id=? and delivery_state='unknown'",params![reason,m])?;
    Ok(())
}
// 派发前收回交接。正文没有离开本机，可以重新发送。
pub(crate) fn withdraw(db: &Db, attempt: &str, reason: &str) -> Result<()> {
    let pending: Option<String> = db
        .query_row(
            "select turn_id from session join turn using(session_id) join intent on target=turn_id
             where attempt_id=? and action='handoff' and outcome='pending' and turn.state='sending'",
            [attempt],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(m) = pending {
        db.execute(
            "update intent set outcome='failed' where action='handoff' and target=? and outcome='pending'",
            [&m],
        )?;
        unsent(db, &m, reason)?;
        transition(db, &m, "cancelled")?;
    }
    Ok(())
}
fn named(db: &Db, m: &str, actual: Option<&str>) -> Result<()> {
    db.execute(
        "update model set actual=?1 where binding_id=(select session_id from turn where turn_id=?2)",
        params![actual, m],
    )?;
    Ok(())
}
pub(crate) fn unknown(db: &Db, m: &str) -> Result<()> {
    transition(db, m, "unknown")?;
    // 旧版曾用 sendFixture 和 sendDirect 登记交接，升级后的首次对账仍须封存。
    db.execute("update intent set outcome='unknown' where action in ('handoff','sendManaged','sendFixture','sendDirect') and target=? and outcome='pending'",[m])?;
    Ok(())
}

pub fn recover(db: &Db) -> Result<()> {
    db.execute("update turn set state='reconciling' where state='accepted' and session_id in (select session_id from session where controller like 'fixture:%' or controller like 'managed:%')",[])?;
    let pending = rows(
        db,
        "select json_array(message_id,m.project_id,controller) from message m join session s on s.session_id=m.target_id where (controller like 'fixture:%' or controller like 'managed:%') and delivery_state='sending'",
        [],
    )?;
    for row in pending.as_array().ok_or("回执无效")? {
        let m = row[0].as_str().ok_or("缺消息")?;
        unknown(db, m)?;
        board::emit_turn(
            db,
            row[1].as_str().ok_or("缺项目")?,
            "analysis",
            row[2]
                .as_str()
                .and_then(|c| c.split(':').nth(1))
                .ok_or("缺任务")?,
            "会话 · 正在核对，禁止重发",
            Some(m),
        )?;
    }
    Ok(())
}

// 以下四项由受管执行和项目讨论共用，过程、工具和终稿写入同一组表。
pub(crate) fn next(db: &Db, m: &str) -> Result<i64> {
    Ok(db.query_row(
        "select coalesce(max(seq),0)+1 from chunk where turn_id=? and stream_id='facts'",
        [m],
        |r| r.get(0),
    )?)
}
pub(crate) fn fact(db: &Db, m: &str, seq: i64, source: &str, raw: &str) -> Result<()> {
    db.execute(
        "insert into chunk values(?1,'facts',?2,?3,?4,0,?5)",
        params![m, seq, source, raw, now()],
    )?;
    Ok(())
}
pub(crate) fn tool_row(db: &Db, p: &str, m: &str, seq: i64, b: &V, raw: &str) -> Result<()> {
    let call = field(b, "call", 128)?;
    let tool = field(b, "tool", 128)?;
    // 引用指向本事务提交的完整事件，未报告的工具参数或输出不补造。
    let evidence = id();
    db.execute(
        "insert into blob values(?1,?2,?3,?4,?5,'tool-event',1)",
        params![
            evidence,
            p,
            format!("{m}:facts:{seq}"),
            hash(raw),
            raw.len()
        ],
    )?;
    match field(b, "state", 16)? {
        "started" => {
            if db.execute(
                "insert or ignore into tool values(?1,?2,?3,null,?4,?5,null,'started')",
                params![m, call, p, tool, evidence],
            )? != 1
            {
                return Err("工具调用编号重复".into());
            }
        }
        status @ ("completed" | "failed" | "denied") => {
            if db.execute(
                "update tool set status=?1,result_ref=?5
                 where turn_id=?2 and call_id=?3 and tool_kind=?4 and status='started'",
                params![status, m, call, tool, evidence],
            )? != 1
            {
                return Err("工具缺开始记录或已有结果".into());
            }
        }
        _ => return Err("无效工具状态".into()),
    }
    Ok(())
}
pub(crate) fn answer(db: &Db, p: &str, m: &str, text: &str) -> Result<()> {
    let mid = id();
    db.execute(
        "insert into blob values(?1,?2,?3,?4,?5,'answer',1)",
        params![mid, p, m, hash(text), text.len()],
    )?;
    db.execute("insert into message select ?1,project_id,target_id,?1,receipt_id,null,turn_id,1,?1,'completed','skip',context_rev from message where message_id=?2",params![mid,m])?;
    db.execute(
        "update turn set final_id=?1 where turn_id=?2",
        params![mid, m],
    )?;
    Ok(())
}

// 长任务的心跳只更新原卡和动态，不写入回合记录。
pub(crate) fn beat(db: &Db, p: &str, task: &str, m: &str, text: &str) -> Result<()> {
    let text = format!("受管执行 · {text}");
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    tx.execute(
        "update progress set detail=?1,changed=?2 where project=?3 and task_id=?4 and stage='executing'",
        params![text, now(), p, task],
    )?;
    board::emit_turn(&tx, p, "analysis", task, &text, Some(m))?;
    tx.commit()?;
    Ok(())
}

// 相同调用的开始和终态分别计数，冲突回放不得覆盖。
pub(crate) fn event(db: &Db, task: &str, model: &str, m: &str, state: &str, b: &V) -> Result<V> {
    let intent = field(b, "intent", 64)?;
    let (p,turn,outcome):(String,Option<String>,String)=db.query_row("select t.project_id,provider_turn,outcome from turn t join intent i on target=t.turn_id where turn_id=?1 and action='sendManaged' and intent_id=?2 and expected_state=cast(?3 as text)",params![m,intent,b["revision"].as_i64()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    let kind = field(b, "kind", 20)?;
    for name in ["kind", "call", "state", "turn", "intent"] {
        if let Some(value) = b[name].as_str()
            && value.trim() != value
        {
            return Err("回执标识含首尾空白".into());
        }
    }
    let key = match kind {
        "tool" => json!([intent, kind, field(b, "call", 128)?, field(b, "state", 16)?]),
        "delta" => json!([intent, kind, b["seq"].as_u64().ok_or("缺分片序号")?]),
        "limit" => json!([intent, kind, b["n"].as_u64().ok_or("缺限制序号")?]),
        "model" => json!([intent, kind, field(b, "actual", 120)?]),
        _ => json!([intent, kind]),
    }
    .to_string();
    let raw = b.to_string();
    if raw.len() > if kind == "final" { 130000 } else { 16000 } {
        return Err("事件超出记录上限".into());
    }
    if let Some(old) = db
        .query_row(
            "select content_ref from chunk where turn_id=?1 and stream_id='facts' and source=?2",
            params![m, key],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        if old != raw {
            return Err("回执内容冲突".into());
        }
        return Ok(json!({"duplicate":true}));
    }
    let seq = next(db, m)?;
    let mut channel = "analysis";
    let summary = match kind {
        "blocked" if state == "sending" && outcome == "pending" => {
            let reason = field(b, "reason", 2000)?;
            db.execute(
                "update intent set outcome='failed' where intent_id=?",
                [intent],
            )?;
            unsent(db, m, reason)?;
            transition(db, m, "cancelled")?;
            reason.to_owned()
        }
        "unknown" if state == "sending" && outcome == "pending" => {
            db.execute(
                "update intent set outcome='unknown' where intent_id=?",
                [intent],
            )?;
            transition(db, m, "unknown")?;
            match b["reason"].as_str() {
                Some(reason) => format!("正在核对，禁止重发 · {reason}"),
                None => "正在核对，禁止重发".to_owned(),
            }
        }
        "accepted"
            if matches!(state, "sending" | "unknown")
                && matches!(outcome.as_str(), "pending" | "unknown")
                && b["model"] == model =>
        {
            let provider_turn = field(b, "turn", 200)?;
            db.execute(
                "update turn set provider_turn=?1 where turn_id=?2",
                params![provider_turn, m],
            )?;
            // 接收回执只说明按哪个模型发出。供应商报告实际模型之前保持未知。
            named(db, m, b["actual"].as_str())?;
            db.execute(
                "update intent set outcome='done' where intent_id=?",
                [intent],
            )?;
            transition(db, m, "accepted")?;
            format!("{model} 已接收")
        }
        _ if state != "accepted"
            || outcome != "done"
            || turn.as_deref() != Some(field(b, "turn", 200)?) =>
        {
            return Err("回合、交接或模型证据不符".into());
        }
        "interrupted" | "stopped" => {
            db.execute("update turn set state='reconciling' where turn_id=?", [m])?;
            match b["reason"].as_str() {
                Some(reason) => format!("回合中断 · {reason}"),
                None => "接收中断，已有回执待核对".to_owned(),
            }
        }
        // 供应商或 macOS 自身的限制，不是 e0 的许可步骤。
        "limit" => {
            channel = "tool";
            format!(
                "平台限制 · {} · {}",
                field(b, "source", 20)?,
                field(b, "text", 8000)?
                    .chars()
                    .take(200)
                    .collect::<String>()
            )
        }
        "model" => {
            let actual = field(b, "actual", 120)?;
            named(db, m, Some(actual))?;
            format!("实际模型 {actual}")
        }
        "reconciled" => format!(
            "对账 · {}",
            field(b, "text", 4000)?
                .chars()
                .take(200)
                .collect::<String>()
        ),
        "usage" => {
            settings::meter(db, m, &b["usage"])?;
            "回合未完成，已登记本次用量".to_owned()
        }
        "tool" => {
            let call = field(b, "call", 128)?;
            let tool = field(b, "tool", 128)?;
            let status = field(b, "state", 16)?;
            tool_row(db, &p, m, seq, b, &raw)?;
            channel = "tool";
            let target = b["target"].as_str().unwrap_or(call);
            let target: String = target
                .lines()
                .next()
                .unwrap_or(call)
                .chars()
                .take(160)
                .collect();
            format!("{tool} · {target} · {status}")
        }
        "delta" => {
            let seq:i64=db.query_row("select count(*)+1 from chunk where turn_id=? and stream_id='facts' and json_extract(content_ref,'$.kind')='delta'",[m],|r|r.get(0))?;
            if b["seq"] != seq {
                return Err("分片缺口，先补读".into());
            }
            channel = "delta";
            b["text"]
                .as_str()
                .ok_or("分片无效")?
                .chars()
                .take(240)
                .collect()
        }
        "final" => {
            if db
                .prepare("select 1 from tool where turn_id=? and status='started'")?
                .exists([m])?
            {
                return Err("存在未结清工具".into());
            }
            field(b, "text", 60000)?;
            settings::meter(db, m, &b["usage"])?;
            answer(db, &p, m, b["text"].as_str().ok_or("缺终稿")?)?;
            transition(db, m, "completed")?;
            "终稿已提交".to_owned()
        }
        _ => return Err("不支持的会话事件".into()),
    };
    fact(db, m, seq, &key, &raw)?;
    db.execute("update progress set detail=?1,changed=?2 where project=?3 and task_id=?4 and stage='executing' and exists(select 1 from operation o join session s using(attempt_id) join turn t using(session_id) where o.task=?4 and o.stage='executing' and t.turn_id=?5)",params![format!("受管执行 · {summary}"),now(),p,task,m])?;
    board::emit_turn(
        db,
        &p,
        channel,
        task,
        &format!("受管执行 · {summary}"),
        Some(m),
    )?;
    Ok(json!({"duplicate":false}))
}
