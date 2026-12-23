// 已确认的文字直发复用只读适配器。手工演练事件不能写入 sendDirect。
use super::*;

pub struct Direct {
    project: String,
    task: String,
    body: V,
    intent: String,
    model: String,
    provider: String,
    control: i64,
    turn: Option<String>,
    seq: i64,
}

pub fn content(db: &Db, root: &Path, p: &str, b: &V) -> Result<(String, String, String, String)> {
    policy::require(db)?;
    let s = field(b, "session", 64)?;
    let key = field(b, "id", 64)?;
    let rev = b["revision"].as_i64().ok_or("缺少修订")?;
    let (controller, model, current) = session::binding(db, p, s)?;
    let provider:String=db.query_row("select s.recipient from message m join session s on target_id=session_id
        where message_id=? and target_id=? and m.revision=? and s.recipient in ('codex','claude') and s.attempt_id is null",params![key,s,rev],|r|r.get(0))?;
    if !current || board::control(db, p)?.2 {
        return Err("直发目标已变化".into());
    }
    let prompt = session::prompt(&session::load_parts(db, root, p, s, key, rev)?)?;
    Ok((
        controller.split(':').nth(1).ok_or("缺少任务")?.into(),
        model,
        prompt,
        provider,
    ))
}

// 直发票仅用一次。耗尽后只允许本人重新确认原消息，禁止降为手工演练。
pub fn check_retry(db: &Db, p: &str, key: &str, confirmed: bool) -> Result<()> {
    if !db
        .prepare("select 1 from intent where action='sendDirect' and target=?")?
        .exists([key])?
    {
        return Ok(());
    }
    if !confirmed || !db.prepare("select 1 from message m join session s on s.session_id=m.target_id
        join model b using(binding_id) join intent i on i.target=m.message_id join request q on q.receipt_id=i.receipt_id
        where m.message_id=?1 and m.project_id=?2 and m.delivery_state='queued' and i.action='sendDirect'
        and i.outcome='failed' and json_extract(q.result_ref,'$.request')=m.request_id
        and json_extract(q.result_ref,'$.provider')=s.recipient and json_extract(q.result_ref,'$.model')=b.requested
        and (s.recipient='codex' or ?3)")?.exists(params![key,p,accounts::claude::enabled()])? {
        return Err("直发恢复须重新确认原账号、模型和消息".into());
    }
    Ok(())
}

pub fn launch(db: &Db, root: &Path, p: &str, b: &V, result: &V) -> Result<Option<Runner>> {
    let (task, model, prompt, provider) = content(db, root, p, b)?;
    let key = field(b, "id", 64)?;
    let intent = field(result, "intent", 64)?;
    if db.execute("update intent set action='sendDirect' where intent_id=? and target=? and action='sendFixture' and outcome='pending'",params![intent,key])?!=1 {
        return Err("交接已消费".into());
    }
    let mut direct = Direct {
        project: p.into(),
        task,
        body: b.clone(),
        intent: intent.into(),
        model: model.clone(),
        provider: provider.clone(),
        control: board::control(db, p)?.0,
        turn: None,
        seq: 0,
    };
    let dir = session_dir(root, key);
    let child = spawn(
        (db, key),
        &dir,
        &provider,
        &model,
        provider::Mode::Analysis,
        || policy::require(db),
    );
    let runner = child.and_then(|pair| {
        connect(
            pair,
            dir,
            key.into(),
            hash(&prompt),
            &provider,
            &model,
            &prompt,
        )
    });
    match runner {
        Ok(mut r) => {
            r.direct = Some(direct);
            Ok(Some(r))
        }
        Err(error) => {
            let reason = error.to_string();
            let reason = if accounts::dispatch::blocked(&reason) {
                reason.as_str()
            } else if provider == "claude" {
                accounts::claude::SDK
            } else {
                accounts::dispatch::LOGIN
            };
            direct.record(db, json!({"kind":"blocked","reason":reason}))?;
            Ok(None)
        }
    }
}

impl Direct {
    fn record(&mut self, db: &Db, mut event: V) -> Result<()> {
        let state = if self.turn.is_some() {
            "accepted"
        } else {
            "sending"
        };
        if event["kind"] == "accepted" {
            self.turn = Some(field(&event, "turn", 200)?.into());
        }
        if event["kind"] == "delta" {
            self.seq += 1;
            event["seq"] = json!(self.seq);
        }
        event["turn"] = json!(self.turn);
        event["intent"] = json!(self.intent);
        event["revision"] = self.body["revision"].clone();
        session::event(
            db,
            &self.task,
            &self.model,
            field(&self.body, "id", 64)?,
            state,
            &event,
            "sendDirect",
        )?;
        Ok(())
    }
}

pub(super) fn poll(r: &mut Runner, db: &Db, root: &Path) -> Result<bool> {
    let d = r.direct.as_mut().ok_or("缺少直发授权")?;
    let (rev, _, paused) = board::control(db, &d.project)?;
    let valid = !paused
        && rev == d.control
        && r.start.elapsed() < Duration::from_secs(150)
        && policy::intact(db)?
        && session::binding(db, &d.project, field(&d.body, "session", 64)?)?.2;
    for _ in 0..48 {
        let event = if valid {
            match r.stream.try_recv() {
                Ok(e) => e,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => V::Null,
            }
        } else {
            V::Null
        };
        if event["kind"] == "handoff" && !r.handed {
            let same = content(db, root, &d.project, &d.body).is_ok_and(
                |(task, model, prompt, provider)| {
                    provider == d.provider
                        && task == d.task
                        && model == d.model
                        && hash(prompt) == r.digest
                },
            );
            let pending=db.prepare("select 1 from intent where intent_id=? and target=? and action='sendDirect' and outcome='pending'")?
                .exists(params![d.intent,r.key])?;
            if same && pending && r.grant.try_send(()).is_ok() {
                r.handed = true;
                continue;
            }
        }
        match event["kind"].as_str() {
            Some("blocked") => {
                d.record(db, event)?;
                return Ok(true);
            }
            Some("accepted" | "delta" | "final") if r.handed => {
                let done = event["kind"] == "final";
                d.record(db, event)?;
                if done {
                    return Ok(true);
                }
            }
            _ => {
                let kind = if d.turn.is_some() {
                    "interrupted"
                } else {
                    "unknown"
                };
                d.record(db, json!({"kind":kind}))?;
                return Ok(true);
            }
        }
    }
    Ok(false)
}
