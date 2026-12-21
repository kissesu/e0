// 一轮任务分析只收到用户核对过的文字，不授予任务修改权。
use super::*;
use std::{
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    time::Instant,
};
pub struct Runner {
    key: String,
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
    let t = field(b, "id", 64)?;
    let question = field(b, "question", 6000)?;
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
    db.execute("insert into analysis_run(id,project,task_id,question,status,created,revision) values(?1,?2,?3,?4,'queued',?5,?6)",params![key,p,t,question,now(),rev])?;
    board::emit(
        db,
        p,
        "analysis",
        t,
        &format!("{provider} · 已入队，尚未发送"),
    )?;
    Ok(json!({"id":key,"receipt":r}))
}
pub fn history(db: &Db, p: &str, t: &str) -> Result<V> {
    rows(
        db,
        "select json_object('messageRev',(select revision from message where message_id=a.id),'id',a.id,'status',status,'question',question,'answer',answer,'requested',requested,'provider',provider,'actual',actual,'rev',revision) from analysis_run a join model on id=binding_id where project=?1 and task_id=?2 order by created desc limit 12",
        params![p, t],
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
    board::emit(db, &p, "analysis", &t, why)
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
fn start(root: &Path, key: String, provider: &str, model: &str, question: &str) -> Result<Runner> {
    let path = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or("找不到适配器")?
        .join("dist/adapter.js");
    if !path.is_file() {
        return Err("缺少适配器，请重新构建".into());
    }
    let dir = root.join(format!("session-{key}"));
    fs::create_dir(&dir)?;
    let mut command = Command::new("node");
    command
        .env_clear()
        .env("HOME", &dir)
        .env("CODEX_HOME", &dir)
        .env("CLAUDE_CONFIG_DIR", &dir)
        .env("PATH", env::var("PATH")?);
    let credential = if provider == "codex" {
        "OPENAI_API_KEY"
    } else {
        "ANTHROPIC_API_KEY"
    };
    let api =
        env::var(credential).map_err(|_| format!("缺少隔离环境的 {credential}，尚未调用模型"))?;
    command.env(credential, api);
    if provider == "codex" {
        fs::write(
            dir.join("config.toml"),
            "model_provider = 'openai'\n[features]\nshell_tool = false\nhooks = false\n",
        )?;
    }
    let mut child = command
        .process_group(0)
        .current_dir(&dir)
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let out = child.stdout.take().ok_or("适配器没有输出通道")?;
    let (tx, stream) = mpsc::sync_channel(128);
    thread::spawn(move || {
        let mut reader = BufReader::new(out);
        loop {
            let mut line = String::new();
            if !matches!((&mut reader).take(524289).read_line(&mut line),Ok(n) if n>0&&n<=524288) {
                break;
            }
            let Ok(v) = serde_json::from_str(&line) else {
                break;
            };
            if tx.send(v).is_err() {
                break;
            }
        }
    });
    let mut runner = Runner {
        key,
        child,
        stream,
        start: Instant::now(),
    };
    writeln!(
        runner.child.stdin.as_mut().unwrap(),
        "{}",
        json!({"provider":provider,"model":model,"prompt":question})
    )?;
    Ok(runner)
}
fn ingest(db: &Db, key: &str, msg: &V) -> Result<bool> {
    let (stage,model,p,t):(String,String,String,String)=db.query_row("select status,requested,project,task_id from analysis_run join model on id=binding_id where id=?",[key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    match msg["kind"].as_str() {
        Some("accepted") if stage == "sending" && msg["model"] == model => {
            db.execute(
                "update model set actual=?1 where binding_id=?2",
                params![model, key],
            )?;
            db.execute(
                "update turn set provider_turn=?1 where turn_id=?2",
                params![field(msg, "turn", 200)?, key],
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
            board::emit(db, &p, "delta", &t, &excerpt)?;
        }
        Some("final") if stage == "accepted" => {
            let text = field(msg, "text", 120000)?;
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
        if let Some(r) = &self.runner {
            let status: String = self.db.query_row(
                "select status from analysis_run where id=?",
                [&r.key],
                |s| s.get(0),
            )?;
            if status == "cancelled" {
                self.runner = None;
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
                if ingest(&tx, &r.key, &msg)? {
                    finished = true;
                    break;
                }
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
                mark(&tx, &key, "sending", "正在连接独立适配器")?;
                tx.commit()?;
                match start(&self.root, key.clone(), &provider, &model, &q) {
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
    if !["claude", "codex"].contains(&provider)
        || !model
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x))
    {
        return Err("供应商或模型名称不合法".into());
    }
    Ok((provider, model))
}

pub fn revise(db: &Db, p: &str, b: &V) -> Result<()> {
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
    let blob = id();
    db.execute(
        "insert into blob values(?1,?2,'local',?3,?4,'prompt',1)",
        params![blob, p, hash(text), text.len()],
    )?;
    if db.execute("update message set revision=revision+1,body_ref=?1 where message_id=?2 and revision=?3 and delivery_state='queued'",params![blob,key,rev])?!=1{
     return Err("排队内容已更新，请重新核对".into());
 }
    db.execute(
        "update analysis_run set question=?1 where id=?2",
        params![text, key],
    )?;
    board::emit(
        db,
        p,
        "analysis",
        &task,
        "排队问题已修改，发送位置和模型保持不变",
    )
}
