// 一轮任务分析只收到用户核对过的文字，不授予任务修改权。
use super::*;
use std::{
    os::unix::process::CommandExt,
    process::{Child, Stdio},
    time::Instant,
};
pub struct Runner {
    key: String,
    digest: String,
    handed: bool,
    grant: mpsc::SyncSender<()>,
    child: Child,
    stream: mpsc::Receiver<V>,
    start: Instant,
}
impl Drop for Runner {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            unsafe {
                libc::kill(-(self.child.id() as i32), libc::SIGTERM);
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
pub fn enqueue(db: &Db, p: &str, b: &V, r: &str) -> Result<V> {
    enqueue_text(db, p, b, r, 6000)
}
pub(super) fn enqueue_text(db: &Db, p: &str, b: &V, r: &str, limit: usize) -> Result<V> {
    let t = field(b, "id", 64)?;
    let question = field(b, "question", limit)?;
    let (provider, model) = selection(b)?;
    let rev = b["rev"].as_i64().ok_or("缺任务版本")?;
    if !db.query_row(
        "select exists(select 1 from task where project_id=? and task_id=? and head_rev=?)",
        params![p, t, rev],
        |r| r.get::<_, bool>(0),
    )? || board::control(db, p)?.2
    {
        return Err("任务已改变或项目已暂停".into());
    }
    let n: i64 = db.query_row(
        "select count(*) from analysis_run where status in ('queued','sending','accepted')",
        [],
        |r| r.get(0),
    )?;
    if n >= 8 {
        return Err("队列已满，问题已保留，请稍后再试".into());
    }
    let key = id();
    db.execute(
        "insert into model values(?1,'analysis',?2,null,?3,null)",
        params![key, model, provider],
    )?;
    db.execute(
        "insert into session values(?1,?2,null,null,null,'local',?3,?1,1)",
        params![key, p, provider],
    )?;
    db.execute(
        "insert into turn values(?1,?2,?1,1,null,'queued',null)",
        params![key, p],
    )?;
    db.execute(
        "insert into blob values(?1,?2,'local',?3,?4,'prompt',1)",
        params![key, p, hash(question), question.len()],
    )?;
    db.execute(
        "insert into message values(?1,?2,?1,?3,?3,null,?1,1,?1,'queued','skip',1)",
        params![key, p, r],
    )?;
    db.execute(
        "insert into message_part values(?1,?2,1,0,'text',?2)",
        params![p, key],
    )?;
    db.execute(
        "insert into chunk values(?1,'question',1,?2,?3,0,?4)",
        params![key, r, question, now()],
    )?;
    db.execute("insert into analysis_run(id,project,task_id,question,status,created,revision) values(?1,?2,?3,?4,'queued',?5,?6)",params![key,p,t,question,now(),rev])?;
    settings::snapshot(db, p, &key)?;
    policy::authorize(db, &key, r)?;
    board::emit_turn(
        db,
        p,
        "analysis",
        t,
        &format!("{provider} · 已入队，尚未发送"),
        Some(&key),
    )?;
    Ok(json!({"id":key,"receipt":r}))
}
pub fn history(db: &Db, p: &str, t: &str, filter: &V) -> Result<V> {
    let before = filter
        .get("before")
        .map(|_| field(filter, "before", 64))
        .transpose()?;
    let request = filter
        .get("request")
        .map(|_| field(filter, "request", 80))
        .transpose()?;
    if filter.get("messageRev").is_some() {
        let rev = filter["messageRev"].as_i64().ok_or("修订无效")?;
        return rows(db,"select json_object('id',a.id,'messageRev',c.seq,'question',c.content_ref,'receipt',c.source)
          from analysis_run a join chunk c on c.turn_id=a.id join message m on m.message_id=a.id join request q on q.receipt_id=m.receipt_id
          where a.project=?1 and a.task_id=?2 and q.request_id=?3 and c.stream_id='question' and c.seq=?4",params![p,t,request.ok_or("缺请求号")?,rev]);
    }
    rows(
        db,
        "select json_object('review',q.target='reviewTask','delivery',m.delivery_state,'receipt',m.receipt_id,'request',q.request_id,'turn',u.provider_turn,'messageRev',m.revision,'id',a.id,'status',status,'question',question,'answer',answer,'requested',requested,'provider',provider,'actual',actual,'rev',a.revision) from analysis_run a join model on id=binding_id join message m on m.message_id=a.id join turn u on u.turn_id=a.id join request q on q.receipt_id=m.receipt_id where project=?1 and task_id=?2 and (?3 is null or (created,a.rowid)<(select created,rowid from analysis_run where project=?1 and task_id=?2 and id=?3)) and (?4 is null or q.request_id=?4) order by created desc,a.rowid desc limit 12",
        params![p, t, before, request],
    )
}
fn mark(db: &Db, key: &str, status: &str, why: &str) -> Result<()> {
    let (p, t, old): (String, String, String) = db.query_row(
        "select project,task_id,status from analysis_run where id=?",
        [key],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if !matches!(old.as_str(), "queued" | "sending" | "accepted") {
        return Err("该轮已结束".into());
    }
    db.execute(
        "update analysis_run set status=?1 where id=?2",
        params![status, key],
    )?;
    db.execute(
        "update turn set state=?1 where turn_id=?2",
        params![status, key],
    )?;
    if !matches!(status, "sending" | "accepted") {
        policy::revoke(db, key)?;
    }
    let delivery = match (old.as_str(), status) {
        ("queued", "cancelled") => "cancelled",
        ("sending", "interrupted" | "cancelled") => "unknown",
        ("accepted", "interrupted" | "cancelled") => "accepted",
        _ => status,
    };
    db.execute(
        "update message set delivery_state=?1 where message_id=?2",
        params![delivery, key],
    )?;
    board::emit_turn(db, &p, "analysis", &t, why, Some(key))
}
pub fn cancel(db: &Db, p: &str, b: &V) -> Result<()> {
    let k = field(b, "id", 64)?;
    if !db.query_row(
        "select exists(select 1 from analysis_run where id=?1 and project=?2)",
        params![k, p],
        |r| r.get::<_, bool>(0),
    )? {
        return Err("项目范围无效".into());
    }
    mark(db, k, "cancelled", "已取消本地处理，不自动重发")
}
pub fn recover(db: &Db) -> Result<()> {
    let ids = db
        .prepare("select id from analysis_run where status in ('queued','sending','accepted')")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for key in ids {
        let queued: bool = db.query_row(
            "select status='queued' from analysis_run where id=?",
            [&key],
            |r| r.get(0),
        )?;
        if queued {
            mark(db, &key, "cancelled", "重启前尚未发送，请核对后重新提交")?
        } else {
            mark(
                db,
                &key,
                "interrupted",
                "已中断，保留已接收内容，禁止自动重发",
            )?
        }
    }
    Ok(())
}
pub(crate) fn spawn(
    dir: &Path,
    provider: &str,
    model: &str,
    mode: &str,
    check: impl Fn() -> Result<()>,
) -> Result<Child> {
    if e3::isolated(dir.parent().ok_or("缺少运行目录")?) {
        return Err("E3 离线实例禁止启动模型，未发送".into());
    }
    if let Some(reason) = accounts::subscription_block(provider) {
        return Err(reason.into());
    }
    let credential = if provider == "codex" {
        "OPENAI_API_KEY"
    } else {
        "ANTHROPIC_API_KEY"
    };
    let api = env::var(credential)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("缺少隔离环境的 {credential}，尚未调用模型"))?;
    let mut command = provider::command(provider, model, mode)?;
    fs::create_dir(dir)?;
    command
        .env_clear()
        .env("HOME", dir)
        .env("CODEX_HOME", dir)
        .env("CLAUDE_CONFIG_DIR", dir)
        .env("PATH", env::var("PATH")?);
    command.env(credential, api);
    if provider == "claude" {
        command.env("ELECTRON_RUN_AS_NODE", "1");
    }
    if provider == "codex" {
        check()?;
        fs::write(
            dir.join("config.toml"),
            "model_provider = 'openai'\n[features]\nshell_tool = false\nhooks = false\n",
        )?;
    }
    check()?;
    Ok(command
        .process_group(0)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?)
}

fn start(
    db: &Db,
    digest: String,
    root: &Path,
    key: String,
    provider: &str,
    model: &str,
    question: &str,
) -> Result<Runner> {
    let check = || policy::check(db, &key, "sending", Some(&digest));
    check()?;
    let dir = root.join(format!("session-{key}"));
    let mut child = spawn(&dir, provider, model, "analysis", || check().map(drop))?;
    let out = child.stdout.take().ok_or("供应商没有输出通道")?;
    let input = child.stdin.take().ok_or("供应商没有输入通道")?;
    let (tx, stream) = mpsc::sync_channel(128);
    let (grant, permission) = mpsc::sync_channel(1);
    let codex = provider == "codex";
    let model = model.to_owned();
    let prompt = question.to_owned();
    thread::spawn(move || {
        let handoff = || -> Result<()> {
            tx.send(json!({"kind":"handoff"}))?;
            permission.recv_timeout(Duration::from_secs(120))?;
            Ok(())
        };
        let send = |v| -> Result<()> {
            tx.send(v)?;
            Ok(())
        };
        let req = provider::Request {
            managed: false,
            ordinary: false,
            model: &model,
            prompt: &prompt,
            dir: &dir,
        };
        let reader = BufReader::new(out);
        let result = if codex {
            provider::codex(req, reader, input, handoff, send)
        } else {
            provider::claude(req, reader, input, handoff, send)
        };
        if result.is_err() {
            let _ = tx.send(V::Null);
        }
    });
    Ok(Runner {
        digest,
        handed: false,
        grant,
        key,
        child,
        stream,
        start: Instant::now(),
    })
}
fn ingest(db: &Db, key: &str, msg: &V) -> Result<bool> {
    let (stage,model,p,t):(String,String,String,String)=db.query_row("select status,requested,project,task_id from analysis_run join model on id=binding_id where id=?",[key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    match msg["kind"].as_str() {
        Some("accepted") if stage == "sending" && msg["model"] == model => {
            let turn = field(msg, "turn", 200)?;
            db.execute(
                "update model set actual=?1 where binding_id=?2",
                params![model, key],
            )?;
            db.execute(
                "update turn set provider_turn=?1 where turn_id=?2",
                params![turn, key],
            )?;
            mark(db, key, "accepted", &format!("{model} · 已收到回合凭据"))?;
        }
        Some("delta") if stage == "accepted" => {
            let text = msg["text"].as_str().ok_or("片段无效")?;
            if !db.query_row(
                "select length(answer)+?1<=120000 from analysis_run where id=?2",
                params![text.len(), key],
                |r| r.get::<_, bool>(0),
            )? {
                return Err("单轮正文超过限制".into());
            }
            db.execute("insert into chunk select ?1,'text',coalesce(max(seq),0)+1,'adapter',?2,0,?3 from chunk where turn_id=?1",params![key,text,now()])?;
            db.execute(
                "update analysis_run set answer=answer||?1 where id=?2",
                params![text, key],
            )?;
            let excerpt: String = db.query_row(
                "select substr(answer,-240) from analysis_run where id=?",
                [key],
                |r| r.get(0),
            )?;
            board::emit_turn(db, &p, "delta", &t, &excerpt, Some(key))?;
        }
        Some("final") if stage == "accepted" => {
            let text = field(msg, "text", 120000)?;
            settings::meter(db, key, &msg["usage"])?;
            let mid = id();
            db.execute(
                "update analysis_run set answer=?1 where id=?2",
                params![text, key],
            )?;
            db.execute(
                "insert into blob values(?1,?2,'adapter',?3,?4,'answer',1)",
                params![mid, p, hash(text), text.len()],
            )?;
            db.execute("insert into message select ?1,project_id,target_id,?1,receipt_id,null,turn_id,1,?1,'completed','skip',1 from message where message_id=?2",params![mid,key])?;
            db.execute(
                "update turn set final_id=?1 where turn_id=?2",
                params![mid, key],
            )?;
            mark(
                db,
                key,
                "completed",
                &format!("分析完成 · {}", text.chars().take(200).collect::<String>()),
            )?;
            return Ok(true);
        }
        _ => {
            mark(
                db,
                key,
                "interrupted",
                "未返回可核实结果，请核对模型、凭据和网络。不会自动重发",
            )?;
            return Ok(true);
        }
    }
    Ok(false)
}
impl App {
    pub fn pump(&mut self) -> Result<()> {
        if let Some(r) = &mut self.runner {
            let status: String = self.db.query_row(
                "select status from analysis_run where id=?",
                [&r.key],
                |s| s.get(0),
            )?;
            if status == "cancelled" {
                self.runner = None;
                return Ok(());
            }
            if let Err(e) = policy::check(&self.db, &r.key, &status, Some(&r.digest)) {
                let key = r.key.clone();
                self.runner = None;
                let tx = self.db.transaction()?;
                mark(&tx, &key, "interrupted", &e.to_string())?;
                tx.commit()?;
                return Ok(());
            }
            let mut events = Vec::new();
            for _ in 0..48 {
                match r.stream.try_recv() {
                    Ok(msg) => events.push(msg),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        events.push(V::Null);
                        break;
                    }
                }
            }
            if r.start.elapsed() > Duration::from_secs(150) {
                events.push(V::Null)
            }
            let tx = self.db.transaction()?;
            let mut finished = false;
            for msg in events {
                if msg["kind"] == "handoff"
                    && !r.handed
                    && status == "sending"
                    && policy::check(&tx, &r.key, "sending", Some(&r.digest)).is_ok()
                    && flow::review::handoff(&tx, &self.root, &r.key).is_ok()
                    && r.grant.try_send(()).is_ok()
                {
                    r.handed = true;
                    continue;
                }
                let result = if r.handed {
                    ingest(&tx, &r.key, &msg)
                } else {
                    Err("缺少交接许可".into())
                };
                match result {
                    Ok(false) => continue,
                    Ok(true) => {}
                    Err(_) => mark(
                        &tx,
                        &r.key,
                        "interrupted",
                        "模型或回合缺证，请核对后取回问题，不自动重发",
                    )?,
                }
                finished = true;
                break;
            }
            tx.commit()?;
            if finished {
                self.runner = None
            }
        } else {
            let next=self.db.query_row("select id,provider,requested,question,a.revision=t.head_rev from analysis_run a join task t on a.project=t.project_id and a.task_id=t.task_id join model on id=binding_id join control c on c.project_id=a.project where a.status='queued' and c.control_rev=(select max(control_rev) from control where project_id=a.project) and c.paused=0 order by created limit 1",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,bool>(4)?))).optional()?;
            if let Some((key, provider, model, q, valid)) = next {
                let tx = self.db.transaction()?;
                if !valid {
                    mark(&tx, &key, "cancelled", "原任务修订已变，未发送")?;
                    tx.commit()?;
                    return Ok(());
                }
                let digest = match policy::check(&tx, &key, "queued", None) {
                    Ok(value) => value,
                    Err(e) => {
                        mark(&tx, &key, "cancelled", &e.to_string())?;
                        tx.commit()?;
                        return Ok(());
                    }
                };
                if let Some(reason) = e3::blocked(&tx, &self.root, &provider, &model, &key)? {
                    mark(&tx, &key, "cancelled", &reason)?;
                    tx.commit()?;
                    return Ok(());
                }
                mark(&tx, &key, "sending", "正在连接模型程序")?;
                tx.commit()?;
                match start(
                    &self.db,
                    digest,
                    &self.root,
                    key.clone(),
                    &provider,
                    &model,
                    &q,
                ) {
                    Ok(r) => self.runner = Some(r),
                    Err(e) => {
                        let tx = self.db.transaction()?;
                        mark(&tx, &key, "interrupted", &e.to_string())?;
                        tx.commit()?
                    }
                }
            }
        }
        Ok(())
    }
}

pub fn selection(b: &V) -> Result<(&str, &str)> {
    let provider = field(b, "provider", 20)?;
    let model = field(b, "model", 120)?;
    if model.starts_with('-')
        || !["claude", "codex"].contains(&provider)
        || !model
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x))
    {
        return Err("供应商或模型名称不合法".into());
    }
    Ok((provider, model))
}

pub fn revise(db: &Db, p: &str, b: &V, receipt: &str) -> Result<()> {
    if db
        .prepare("select 1 from review where binding_id=?")?
        .exists([field(b, "id", 64)?])?
    {
        return Err("复核正文不可修改".into());
    }
    let key = field(b, "id", 64)?;
    let text = field(b, "question", 6000)?;
    let rev = b["messageRev"].as_i64().ok_or("缺少消息修订")?;
    let task: String = db
        .query_row(
            "select task_id from analysis_run where project=?1 and id=?2 and status='queued'",
            params![p, key],
            |r| r.get(0),
        )
        .optional()?
        .ok_or("消息已离开队列，原内容保持不变")?;
    policy::require(db)?;
    let blob = id();
    db.execute(
        "insert into blob values(?1,?2,'local',?3,?4,'prompt',1)",
        params![blob, p, hash(text), text.len()],
    )?;
    if db.execute("update message set revision=revision+1,body_ref=?1 where message_id=?2 and revision=?3 and delivery_state='queued'",params![blob,key,rev])?!=1{
     return Err("排队内容已更新，请重新核对".into());
 }
    db.execute(
        "insert into message_part values(?1,?2,?3,0,'text',?4)",
        params![p, key, rev + 1, blob],
    )?;
    db.execute(
        "insert into chunk values(?1,'question',?2,?3,?4,0,?5)",
        params![key, rev + 1, receipt, text, now()],
    )?;
    db.execute(
        "update analysis_run set question=?1 where id=?2",
        params![text, key],
    )?;
    policy::revoke(db, key)?;
    policy::authorize(db, key, receipt)?;
    board::emit_turn(
        db,
        p,
        "analysis",
        &task,
        "排队问题已修改，发送位置和模型保持不变",
        Some(key),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn both_providers_require_policy() -> Result<()> {
        let root = Temp(env::temp_dir().join(id()));
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"演练"},"request":id()}),
        )?["id"]
            .clone();
        let task =
            app.call(&json!({"project":p,"cmd":"create","body":{"title":"问题"},"request":id()}))?
                ["id"]
                .clone();
        let ask = |app: &mut App, provider: &str| -> Result<V> {
            let mut v = json!({"project":p,"cmd":"ask","body":{"id":task,"rev":1,"question":"合成","provider":provider,"model":"fixture"},"request":id(),"preview":app.owner});
            let ticket = app.call(&v)?["ticket"].clone();
            v.as_object_mut().unwrap().remove("preview");
            v["ticket"] = ticket;
            app.call(&v)
        };
        for provider in ["claude", "codex"] {
            for change in [
                "revoked_at=1",
                "expires_at=0",
                "scope='write'",
                "subject_actor='audit'",
            ] {
                let entry = ask(&mut app, provider)?;
                let key = entry["id"].as_str().unwrap();
                let digest = policy::check(&app.db, key, "queued", None)?;
                assert!(policy::check(&app.db, key, "queued", None).is_err());
                mark(&app.db, key, "sending", "模拟交接")?;
                policy::check(&app.db, key, "sending", Some(&digest))?;
                app.db.execute(
                    &format!("update [grant] set {change} where target=?"),
                    [key],
                )?;
                assert!(policy::check(&app.db, key, "sending", Some(&digest)).is_err());
                mark(&app.db, key, "interrupted", "拒绝交接")?;
            }
            let entry = ask(&mut app, provider)?;
            let key = entry["id"].as_str().unwrap();
            let digest = policy::check(&app.db, key, "queued", None)?;
            mark(&app.db, key, "sending", "模拟交接")?;
            assert!(ingest(
                &app.db,
                key,
                &json!({"kind":"accepted","model":"other","turn":"t"})
            )?);
            assert!(policy::check(&app.db, key, "sending", Some(&digest)).is_err());
            let entry = ask(&mut app, provider)?;
            let key = entry["id"].as_str().unwrap();
            app.call(&json!({"project":p,"cmd":"interrupt","body":{"id":key},"request":id()}))?;
            assert!(policy::check(&app.db, key, "queued", None).is_err());
            let entry = ask(&mut app, provider)?;
            let key = entry["id"].as_str().unwrap();
            app.db.execute("update policy set enabled=0", [])?;
            app.pump()?;
            assert!(app.runner.is_none());
            let entries = history(
                &app.db,
                p.as_str().unwrap(),
                task.as_str().unwrap(),
                &V::Null,
            )?;
            assert!(
                entries.as_array().unwrap().iter().any(|e| e["id"] == key
                    && e["status"] == "cancelled"
                    && e["question"] == "合成")
            );
            app.db.execute("update policy set enabled=1", [])?;
        }
        app.db.execute("delete from policy", [])?;
        for provider in ["claude", "codex"] {
            assert!(
                ask(&mut app, provider).is_err(),
                "缺策略仍允许 {provider} 入队"
            );
        }
        Ok(())
    }
}
