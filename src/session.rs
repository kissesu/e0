// 临时实例的受管会话协议。交接与供应商事实分开提交，不从目录推断会话。
use super::*;
use std::os::unix::fs::OpenOptionsExt;

pub fn handles(cmd: &str) -> bool {
    matches!(
        cmd,
        "openSession"
            | "stagePart"
            | "queueMessage"
            | "editMessage"
            | "cancelMessage"
            | "dispatchMessage"
            | "sessionEvent"
            | "sessionHistory"
            | "messageReceipt"
            | "readPart"
            | "turnEvents"
            | "sessions"
    )
}

pub(crate) fn binding(db: &Db, p: &str, s: &str) -> Result<(String, String, bool)> {
    Ok(db.query_row("select controller,requested,exists(select 1 from task where project_id=?1 and controller in ('fixture:'||task_id||':'||head_rev,'managed:'||task_id||':'||head_rev))
        from session join model using(binding_id) where project_id=?1 and session_id=?2 and ((controller like 'fixture:%' and role='simulation') or (controller like 'managed:%' and role='executor'))",params![p,s],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?)
}

fn stage(db: &Db, root: &Path, p: &str, s: &str, b: &V) -> Result<V> {
    let kind = field(b, "kind", 12)?;
    let data = b["data"].as_str().ok_or("缺少内容")?;
    if data.is_empty() || data.len() > 60000 || data.contains(char::REPLACEMENT_CHARACTER) {
        return Err("内容无效或超出演练上限".into());
    }
    let bytes = match kind {
        "text" if !data.contains('\0') => data.as_bytes().to_vec(),
        "image" | "audio" | "video"
            if data.len().is_multiple_of(2) && data.bytes().all(|x| x.is_ascii_hexdigit()) =>
        {
            (0..data.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&data[i..i + 2], 16))
                .collect::<std::result::Result<Vec<_>, _>>()?
        }
        _ => return Err("不支持的片段或编码".into()),
    };
    let key = id();
    let path = root.join(format!("part-{key}"));
    let temp = path.with_extension("pending");
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    f.write_all(&bytes)?;
    f.sync_all()?;
    fs::rename(temp, path)?;
    fs::File::open(root)?.sync_all()?;
    let expires = now() + 86400000;
    db.execute(
        "insert into blob values(?1,?2,?3,?4,?5,?6,0)",
        params![
            key,
            p,
            format!("{s}:{expires}"),
            hash(&bytes),
            bytes.len(),
            kind
        ],
    )?;
    Ok(json!({"id":key,"kind":kind,"expires":expires,"size":bytes.len()}))
}
pub(crate) fn part(db: &Db, root: &Path, p: &str, s: &str, key: &str) -> Result<V> {
    let key = uuid::Uuid::parse_str(key)?.to_string();
    let (kind, digest, size, owner, refs): (String, String, u64, String, i64) = db.query_row(
        "select kind,digest,size,owner_ref,ref_count from blob where project_id=?1 and blob_id=?2",
        params![p, key],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let expires = owner
        .strip_prefix(&format!("{s}:"))
        .ok_or("片段归属错误")?
        .parse::<i64>()?;
    if refs == 0 && expires <= now() {
        return Err("暂存已过期".into());
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join(format!("part-{key}")))?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() != size || size > 60000 {
        return Err("片段文件已变化".into());
    }
    let mut bytes = Vec::new();
    file.take(size + 1).read_to_end(&mut bytes)?;
    if hash(&bytes) != digest {
        return Err("片段校验失败".into());
    }
    let data = if kind == "text" {
        String::from_utf8(bytes)?
    } else {
        use std::fmt::Write;
        let mut out = String::new();
        for byte in bytes {
            write!(out, "{byte:02x}")?;
        }
        out
    };
    Ok(json!({"id":key,"kind":kind,"data":data,"digest":digest}))
}

pub(crate) fn parts(db: &Db, p: &str, m: &str, rev: i64) -> Result<V> {
    let ids = rows(
        db,
        "select json_quote(blob_id) from message_part where project_id=?1 and message_id=?2 and revision=?3 order by ordinal",
        params![p, m, rev],
    )?;
    if ids.as_array().is_none_or(Vec::is_empty) {
        return Err("消息修订不存在".into());
    }
    Ok(ids)
}

pub(crate) fn load_parts(
    db: &Db,
    root: &Path,
    p: &str,
    s: &str,
    m: &str,
    rev: i64,
) -> Result<Vec<V>> {
    parts(db, p, m, rev)?
        .as_array()
        .ok_or("缺少片段")?
        .iter()
        .map(|k| part(db, root, p, s, k.as_str().ok_or("缺片段编号")?))
        .collect()
}

// 供应商只接收确认过的文字，媒体原件留在本机。
pub(crate) fn prompt(parts: &[V]) -> Result<String> {
    let mut text = String::new();
    for part in parts {
        match part["kind"].as_str() {
            Some("text") => text.push_str(part["data"].as_str().ok_or("缺文字")?),
            Some(k @ ("image" | "audio" | "video")) => {
                text.push_str(&format!("【{k} 仅本地保留】"))
            }
            _ => return Err("无效附件".into()),
        }
    }
    if text.is_empty() || text.len() > 60000 {
        return Err("正文为空或过长".into());
    }
    Ok(text)
}

pub fn read(db: &Db, root: &Path, p: &str, cmd: &str, b: &V) -> Result<Option<V>> {
    if cmd == "sessions" {
        return Ok(Some(rows(
            db,
            "select json_object('session',session_id,'provider',provider,'model',requested,'target',controller) from session join model using(binding_id) where project_id=?1 and role in ('simulation','executor') and (?2 is null or controller=?2) order by session.rowid desc limit 100",
            params![p, b["target"].as_str()],
        )?));
    }
    if !matches!(
        cmd,
        "messageReceipt" | "sessionHistory" | "turnEvents" | "readPart"
    ) {
        return Ok(None);
    }
    let s = field(b, "session", 64)?;
    binding(db, p, s)?;
    let before = b["before"].as_i64().unwrap_or(i64::MAX);
    let view = match cmd {
        "readPart"=>part(db,root,p,s,field(b,"id",64)?)?,
        "sessionHistory"=>{
            let mut list=rows(db,"select json_object('proof',negative_proof,'ordinal',ordinal,'id',message_id,'request',request_id,'revision',revision,'state',delivery_state,'phase',state,'turn',provider_turn,'final',final_id)
        from turn t join message m on m.message_id=t.turn_id where session_id=?1 and m.project_id=?2 and ordinal<?3 order by ordinal desc limit 50",params![s,p,before])?;
            for row in list.as_array_mut().ok_or("会话列表无效")? {
                let proof=row.as_object_mut().ok_or("回合无效")?.remove("proof");
                if let Some(reset)=proof.as_ref().and_then(V::as_str).and_then(accounts::dispatch::reset_at) {
                    row["resetAt"]=json!(reset);
                }
            }
            list
        },
        "turnEvents"=>rows(db,"select json_object('seq',seq,'event',json(content_ref),'ref',
        (select case when json_extract(content_ref,'$.state')='started' then args_ref else result_ref end
         from tool where tool.turn_id=c.turn_id and json_extract(content_ref,'$.kind')='tool'
         and call_id=json_extract(content_ref,'$.call'))) from chunk c join turn using(turn_id)
        where project_id=?1 and session_id=?2 and turn_id=?3 and stream_id='facts' and seq>?4 order by seq limit 40",params![p,s,field(b,"id",64)?,b["after"].as_i64().unwrap_or(0)])?,
        _=>{
            let raw:String=db.query_row("select json_object('id',message_id,'receipt',receipt_id,'revision',revision,'state',delivery_state,'phase',state,'turn',provider_turn,'final',final_id,
            'intent',(select intent_id from intent where action in ('sendFixture','sendManaged','sendDirect') and target=m.message_id order by rowid desc limit 1),
            'tools',(select count(*) from tool where turn_id=m.turn_id),
            'results',(select count(result_ref) from tool where turn_id=m.turn_id),
            'events',(select count(*) from chunk where turn_id=m.turn_id and stream_id='facts'),
            'answer',(select json_extract(content_ref,'$.text') from chunk where turn_id=m.turn_id and stream_id='facts' order by seq desc limit 1) )
            from message m join turn using(turn_id) where m.project_id=?1 and target_id=?2 and request_id=?3 and message_id=m.turn_id",params![p,s,field(b,"request",80)?],|r|r.get(0))?;
            let mut v:V=serde_json::from_str(&raw)?;
            if v["state"]!="completed"{v["answer"]=V::Null}
            if v["state"]=="cancelled" || v["state"]=="queued" {
                let reason:Option<String>=db.query_row("select negative_proof from message where message_id=?",[field(&v,"id",64)?],|r|r.get(0))?;
                if let Some(reason)=reason.filter(|s|accounts::dispatch::blocked(s)){v["resetAt"]=json!(accounts::dispatch::reset_at(&reason));v["blockedReason"]=json!(reason);}
            }
            let rev=b["revision"].as_i64().or(v["revision"].as_i64()).ok_or("缺少修订")?;
            v["parts"]=parts(db,p,field(&v,"id",64)?,rev)?;
            v["partsRevision"]=json!(rev);
            if v["state"]=="queued" {
                let blocked:Option<String>=db.query_row(
                    "select result_ref from request where scope=?1 and actor_id='local' and target='dispatchMessage'
                     and json_extract(result_ref,'$.id')=?2 and json_extract(result_ref,'$.revision')=?3
                     and json_extract(result_ref,'$.blocked')=1 order by rowid desc limit 1",
                    params![p,field(&v,"id",64)?,rev],|r|r.get(0)).optional()?;
                if let Some(result)=blocked {v["preflight"]=serde_json::from_str(&result)?;}
            }
            v
        }
    };
    Ok(Some(view))
}

pub fn write(db: &Db, root: &Path, p: &str, cmd: &str, b: &V, r: &str, request: &str) -> Result<V> {
    if cmd == "openSession" {
        let t = field(b, "id", 64)?;
        let rev = b["rev"].as_i64().ok_or("缺任务修订")?;
        let (provider, model) = analysis::selection(b)?;
        let s = id();
        db.execute(
            "insert into model values(?1,'simulation',?2,null,?3,null)",
            params![s, model, provider],
        )?;
        db.execute(
            "insert into session values(?1,?2,null,null,null,?3,?4,?1,1)",
            params![s, p, format!("fixture:{t}:{rev}"), provider],
        )?;
        if !binding(db, p, &s)?.2 || board::control(db, p)?.2 {
            return Err("任务已变化或暂停".into());
        }
        return Ok(json!({"session":s}));
    }
    let s = field(b, "session", 64)?;
    if db
        .prepare("select 1 from session where session_id=? and attempt_id is not null")?
        .exists([s])?
    {
        return Err("受管会话不接受手工操作".into());
    }
    let (controller, model, current) = binding(db, p, s)?;
    let task = controller.split(':').nth(1).ok_or("缺少任务")?;
    if cmd != "cancelMessage" && (!current || board::control(db, p)?.2) {
        return Err("目标失效或已暂停，保留原内容".into());
    }
    if cmd == "stagePart" {
        return stage(db, root, p, s, b);
    }
    let (m, rev, state) = if cmd == "queueMessage" {
        let m = id();
        db.execute("insert into turn select ?1,?2,?3,coalesce(max(ordinal),0)+1,null,'queued',null from turn where session_id=?3",params![m,p,s])?;
        settings::snapshot(db, p, &m)?;
        db.execute(
            "insert into message values(?1,?2,?3,?4,?5,null,?1,1,null,'queued','skip',1)",
            params![m, p, s, request, r],
        )?;
        (m, 1, "queued".to_owned())
    } else {
        let m = field(b, "id", 64)?.to_owned();
        let rev = b["revision"].as_i64().ok_or("缺消息修订")?;
        let state:String=db.query_row("select delivery_state from message where project_id=?1 and target_id=?2 and message_id=?3 and turn_id=message_id and revision=?4",params![p,s,m,rev],|r|r.get(0))?;
        (m, rev, state)
    };
    if cmd == "sessionEvent" {
        return event(db, task, &model, &m, &state, b, "sendFixture");
    }
    if state != "queued" {
        return Err("消息已离队，先核对回执".into());
    }
    let mut result = json!({"id":m,"receipt":r,"revision":rev});
    let summary = match cmd {
        "queueMessage" | "editMessage" => {
            let next = rev + i64::from(cmd == "editMessage");
            let list = b["parts"]
                .as_array()
                .filter(|a| !a.is_empty() && a.len() <= 32)
                .ok_or("片段数量无效")?;
            db.execute(
                "update message set revision=?1,negative_proof=null where message_id=?2",
                params![next, m],
            )?;
            for (i, k) in list.iter().enumerate() {
                let key = k.as_str().ok_or("片段编号无效")?;
                let checked = part(db, root, p, s, key)?;
                db.execute(
                    "insert into message_part values(?1,?2,?3,?4,?5,?6)",
                    params![p, m, next, i, checked["kind"].as_str(), key],
                )?;
                db.execute(
                    "update blob set ref_count=ref_count+1 where blob_id=?",
                    [key],
                )?;
            }
            result["revision"] = json!(next);
            "已持久入队"
        }
        "cancelMessage" => {
            transition(db, &m, "cancelled")?;
            "已取消排队"
        }
        "dispatchMessage" => {
            let head:String=db.query_row("select message_id from turn t join message m on m.message_id=t.turn_id where session_id=? and delivery_state not in ('completed','cancelled') order by ordinal limit 1",[s],|r|r.get(0))?;
            if head != m {
                return Err("前一回合尚未结清".into());
            }
            let list = parts(db, p, &m, rev)?;
            for k in list.as_array().ok_or("缺少片段")? {
                part(db, root, p, s, k.as_str().ok_or("片段无效")?)?;
            }
            let provider: String = db.query_row(
                "select recipient from session where session_id=?",
                [s],
                |row| row.get(0),
            )?;
            if let Some(reason) = e3::blocked(db, root, &provider, &model, &m)? {
                board::emit_turn(db, p, "analysis", task, &reason, Some(&m))?;
                return Ok(
                    json!({"id":m,"receipt":r,"revision":rev,"provider":provider,"blocked":true,"reason":reason}),
                );
            }
            let intent = id();
            db.execute(
                "insert into intent values(?1,?2,'sendFixture',?3,?4,'pending')",
                params![intent, r, m, rev.to_string()],
            )?;
            transition(db, &m, "sending")?;
            result["intent"] = json!(intent);
            result["model"] = json!(model);
            result["provider"] = json!(provider);
            result["request"] = json!(db.query_row(
                "select request_id from message where message_id=?",
                [&m],
                |row| row.get::<_, String>(0)
            )?);
            result["parts"] = list;
            "正在交接"
        }
        _ => return Err("无效会话操作".into()),
    };
    let label = if db
        .prepare("select 1 from request where receipt_id=? and target='executeTask'")?
        .exists([r])?
    {
        "受管执行"
    } else {
        "会话演练"
    };
    board::emit_turn(
        db,
        p,
        "analysis",
        task,
        &format!("{label} · {summary}"),
        Some(&m),
    )?;
    Ok(result)
}

fn transition(db: &Db, m: &str, state: &str) -> Result<()> {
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
             where attempt_id=? and action='sendFixture' and outcome='pending' and turn.state='sending'",
            [attempt],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(m) = pending {
        db.execute(
            "update intent set outcome='failed' where action='sendFixture' and target=? and outcome='pending'",
            [&m],
        )?;
        unsent(db, &m, reason)?;
        transition(db, &m, "cancelled")?;
    }
    Ok(())
}
pub(crate) fn unknown(db: &Db, m: &str) -> Result<()> {
    transition(db, m, "unknown")?;
    db.execute("update intent set outcome='unknown' where action in ('sendFixture','sendManaged','sendDirect') and target=? and outcome='pending'",[m])?;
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

// 按交接来源隔离受管事实与手工演练。相同调用的开始和终态分别计数，冲突回放不得覆盖。
pub(crate) fn event(
    db: &Db,
    task: &str,
    model: &str,
    m: &str,
    state: &str,
    b: &V,
    action: &str,
) -> Result<V> {
    let intent = field(b, "intent", 64)?;
    let (p,turn,outcome):(String,Option<String>,String)=db.query_row("select t.project_id,provider_turn,outcome from turn t join intent i on target=t.turn_id where turn_id=?1 and action=?4 and intent_id=?2 and expected_state=cast(?3 as text)",params![m,intent,b["revision"].as_i64(),action],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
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
        _ => json!([intent, kind]),
    }
    .to_string();
    let raw = b.to_string();
    let managed = action == "sendManaged";
    if raw.len()
        > if managed && kind == "final" {
            130000
        } else {
            16000
        }
    {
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
    let seq: i64 = db.query_row(
        "select coalesce(max(seq),0)+1 from chunk where turn_id=? and stream_id='facts'",
        [m],
        |r| r.get(0),
    )?;
    let mut channel = "analysis";
    let summary = match kind {
        "blocked"
            if matches!(action, "sendManaged" | "sendDirect")
                && state == "sending"
                && outcome == "pending" =>
        {
            let reason = field(b, "reason", 2000)?;
            db.execute(
                "update intent set outcome='failed' where intent_id=?",
                [intent],
            )?;
            unsent(db, m, reason)?;
            if action != "sendDirect" || accounts::dispatch::reset_at(reason).is_none() {
                transition(db, m, "cancelled")?;
            } else {
                transition(db, m, "queued")?;
            }
            reason.to_owned()
        }
        "unknown" if state == "sending" && outcome == "pending" => {
            db.execute(
                "update intent set outcome='unknown' where intent_id=?",
                [intent],
            )?;
            transition(db, m, "unknown")?;
            match b["reason"].as_str() {
                Some(reason) if managed => format!("正在核对，禁止重发 · {reason}"),
                _ => "正在核对，禁止重发".to_owned(),
            }
        }
        "notDelivered" if state == "unknown" && outcome == "unknown" => {
            let proof = field(b, "proof", 256)?;
            db.execute(
                "update message set delivery_state='queued',negative_proof=?1 where message_id=?2",
                params![proof, m],
            )?;
            db.execute(
                "update intent set outcome='failed' where intent_id=?",
                [intent],
            )?;
            transition(db, m, "queued")?;
            "已核实未送达，等待手动交接".to_owned()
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
            db.execute("update model set actual=?1 where binding_id=(select session_id from turn where turn_id=?2)",params![model,m])?;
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
                Some(reason) if managed => format!("回合中断 · {reason}"),
                _ => "接收中断，已有回执待核对".to_owned(),
            }
        }
        // 供应商或 macOS 自身的限制，不是 e0 的许可步骤。
        "limit" if managed => {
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
        "tool" => {
            let call = field(b, "call", 128)?;
            let tool = field(b, "tool", 128)?;
            let status = field(b, "state", 16)?;
            // 引用指向本事务提交的完整事件，未报告的工具参数或输出不补造。
            let evidence = id();
            db.execute(
                "insert into blob values(?1,?2,?3,?4,?5,'tool-event',1)",
                params![
                    evidence,
                    p,
                    format!("{m}:facts:{seq}"),
                    hash(&raw),
                    raw.len()
                ],
            )?;
            match status {
                "started" => {
                    if db.execute(
                        "insert or ignore into tool values(?1,?2,?3,null,?4,?5,null,'started')",
                        params![m, call, p, tool, evidence],
                    )? != 1
                    {
                        return Err("工具调用编号重复".into());
                    }
                }
                "completed" | "failed" | "denied" => {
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
                .prepare(
                    "select 1 from tool where turn_id=?1 and (status='started' or ?2=0 and status<>'completed')",
                )?
                .exists(params![m, managed])?
            {
                return Err("存在失败或未结清工具".into());
            }
            field(b, "text", if managed { 60000 } else { 15000 })?;
            settings::meter(db, m, &b["usage"])?;
            let answer = b["text"].as_str().ok_or("缺终稿")?;
            let mid = id();
            db.execute(
                "insert into blob values(?1,?2,?3,?4,?5,'answer',1)",
                params![mid, p, m, hash(answer), answer.len()],
            )?;
            db.execute("insert into message select ?1,project_id,target_id,?1,receipt_id,null,turn_id,1,?1,'completed','skip',context_rev from message where message_id=?2",params![mid,m])?;
            db.execute(
                "update turn set final_id=?1 where turn_id=?2",
                params![mid, m],
            )?;
            transition(db, m, "completed")?;
            "终稿已提交".to_owned()
        }
        _ => return Err("不支持的会话事件".into()),
    };
    db.execute(
        "insert into chunk values(?1,'facts',?2,?3,?4,0,?5)",
        params![m, seq, key, raw, now()],
    )?;
    let label = if action == "sendManaged" {
        db.execute("update progress set detail=?1,changed=?2 where project=?3 and task_id=?4 and stage='executing' and exists(select 1 from operation o join session s using(attempt_id) join turn t using(session_id) where o.task=?4 and o.stage='executing' and t.turn_id=?5)",params![format!("受管执行 · {summary}"),now(),p,task,m])?;
        "受管执行"
    } else {
        "会话演练"
    };
    board::emit_turn(
        db,
        &p,
        channel,
        task,
        &format!("{label} · {summary}"),
        Some(m),
    )?;
    Ok(json!({"duplicate":false}))
}
