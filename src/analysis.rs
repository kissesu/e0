// 一轮任务分析只收到用户核对过的文字，不授予任务修改权。
use super::*;
pub mod direct;
use std::{
    os::unix::process::CommandExt,
    process::{Child, Stdio},
    time::Instant,
};
pub struct Runner {
    direct: Option<direct::Direct>,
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
    let project_question = t == p && rev == 0;
    if (!project_question
        && !db.query_row(
            "select exists(select 1 from task where project_id=? and task_id=? and head_rev=?)",
            params![p, t, rev],
            |r| r.get::<_, bool>(0),
        )?)
        || board::control(db, p)?.2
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
    db.execute("insert into analysis_run(id,project,task_id,question,status,created,revision) values(?1,?2,?3,?4,'queued',?5,?6)",params![key,p,(!project_question).then_some(t),question,now(),rev])?;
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
          where a.project=?1 and coalesce(a.task_id,a.project)=?2 and q.request_id=?3 and c.stream_id='question' and c.seq=?4",params![p,t,request.ok_or("缺请求号")?,rev]);
    }
    rows(
        db,
        "select json_object('review',q.target='reviewTask','delivery',m.delivery_state,'blockedReason',case when a.status='waiting' then '订阅用量窗口已耗尽，尚未发送' else m.negative_proof end,
         'resetAt',case when a.status='waiting' then json_extract(m.negative_proof,'$.reset') end,'receipt',m.receipt_id,'request',q.request_id,'turn',u.provider_turn,'messageRev',m.revision,'id',a.id,'status',status,'question',question,'answer',answer,'requested',requested,'provider',provider,'actual',actual,'rev',a.revision) from analysis_run a join model on id=binding_id join message m on m.message_id=a.id join turn u on u.turn_id=a.id join request q on q.receipt_id=m.receipt_id where project=?1 and coalesce(task_id,project)=?2 and (?3 is null or (created,a.rowid)<(select created,rowid from analysis_run where project=?1 and coalesce(task_id,project)=?2 and id=?3)) and (?4 is null or q.request_id=?4) order by created desc,a.rowid desc limit 12",
        params![p, t, before, request],
    )
}
// 只有适配器明确未交接时才可退回队列。保留原许可消费，不重签或延长。
fn pause_quota(db: &Db, key: &str, digest: &str, reset: i64) -> Result<()> {
    let evidence = json!({"reset":reset,"due":reset.max(now()+30_000),"digest":digest}).to_string();
    session::unsent(db, key, &evidence)?;
    mark(
        db,
        key,
        "waiting",
        "订阅用量窗口已耗尽，尚未发送，可在原任务核验或取消",
    )
}

pub fn check_quota(db: &Db, p: &str, b: &V) -> Result<()> {
    let key = field(b, "id", 64)?;
    let request = field(b, "request", 80)?;
    let reset = b["resetAt"].as_i64().ok_or("缺少原窗口")?;
    if db.execute(
        "update message set negative_proof=json_set(negative_proof,'$.due',0)
        where message_id=?1 and project_id=?2 and delivery_state='queued'
        and exists(select 1 from analysis_run a join request q on q.receipt_id=message.receipt_id
         where a.id=message.message_id and a.status='waiting' and q.request_id=?3)
        and json_extract(negative_proof,'$.reset')=?4 and json_extract(negative_proof,'$.due')>0",
        params![key, p, request, reset],
    )? != 1
    {
        return Err("等待项或原请求已变化，请刷新".into());
    }
    Ok(())
}

fn mark(db: &Db, key: &str, status: &str, why: &str) -> Result<()> {
    let (p, t, old): (String, String, String) = db.query_row(
        "select project,coalesce(task_id,project),status from analysis_run where id=?",
        [key],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if !matches!(old.as_str(), "waiting" | "queued" | "sending" | "accepted") {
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
    if !matches!(status, "waiting" | "sending" | "accepted") {
        policy::revoke(db, key)?;
    }
    let delivery = match (old.as_str(), status) {
        ("sending", "cancelled" | "interrupted") if accounts::dispatch::blocked(why) => {
            session::unsent(db, key, why)?;
            "cancelled"
        }
        ("sending", "waiting") => "queued",
        ("waiting" | "queued", "cancelled") => "cancelled",
        ("sending", "interrupted" | "cancelled") => "unknown",
        ("accepted", "interrupted" | "cancelled") => "accepted",
        _ => status,
    };
    db.execute(
        "update message set delivery_state=?1,negative_proof=case when ?3='waiting' then ?4 else negative_proof end where message_id=?2",
        params![delivery, key,old,(status=="cancelled").then_some(why)],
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
    auth: (&Db, &str),
    dir: &Path,
    provider: &str,
    model: &str,
    mode: provider::Mode<'_>,
    check: impl Fn() -> Result<()>,
) -> Result<(Child, Option<accounts::dispatch::Dispatch>)> {
    if e3::isolated(dir.parent().ok_or("缺少运行目录")?) {
        return Err("E3 离线实例禁止启动模型，未发送".into());
    }
    if let Some(reason) = accounts::subscription_block(provider) {
        return Err(reason.into());
    }
    let (mut command, dispatch) = if provider == "codex" {
        let (dispatch, c) = accounts::dispatch::Dispatch::prepare(
            auth.0,
            dir.parent().ok_or("缺运行目录")?,
            auth.1,
            mode,
        )
        .map_err(|_| accounts::dispatch::LOGIN)?;
        (c, Some(dispatch))
    } else {
        let root = dir.parent().ok_or("缺少运行目录")?;
        let subscription = accounts::claude::enabled();
        if !subscription
            && env::var("ANTHROPIC_API_KEY").as_deref() != Ok("fixture-not-a-credential")
        {
            return Err("缺少隔离环境的 ANTHROPIC_API_KEY，尚未调用模型".into());
        }
        let dispatch = if subscription {
            let account = accounts::claude::prepare(auth.0, root, auth.1, model)?;
            Some(accounts::dispatch::Dispatch::subscription(root, account))
        } else {
            None
        };
        let mut c = provider::command(provider, model, mode)?;
        if env::args().nth(2).as_deref() != Some("--preview") {
            let cli = provider::native("claude").map_err(|_| accounts::claude::SDK)?;
            accounts::dispatch::fixture(&cli, root, "claude").map_err(|_| accounts::claude::SDK)?;
        }
        c.env_clear()
            .env("ELECTRON_RUN_AS_NODE", "1")
            .env("USER", accounts::username()?);
        if !accounts::claude::native() {
            // 会话记录随尝试保存，重启后可续接。
            let home = match mode {
                provider::Mode::Native(n) => {
                    let home = n.tree.with_file_name("claude");
                    fs::create_dir_all(&home)?;
                    home
                }
                _ => dir.to_owned(),
            };
            c.env("CLAUDE_CONFIG_DIR", home);
        }
        if subscription {
            c.arg("subscription").env("PATH", "/usr/bin:/bin");
        } else {
            c.arg("key")
                .env("PATH", env::var("PATH")?)
                .env("ANTHROPIC_API_KEY", "fixture-not-a-credential");
        }
        if let provider::Mode::Native(n) = mode {
            c.arg(n.tree).arg(provider::GUIDE).args(n.resume);
        }
        (c, dispatch)
    };
    check()?;
    fs::create_dir(dir)?;
    if provider == "claude" && accounts::claude::native() {
        let home =
            PathBuf::from(env::var_os("HOME").ok_or(accounts::claude::LOGIN)?).canonicalize()?;
        if env::args().nth(2).as_deref() == Some("--isolated")
            && home
                != dir
                    .parent()
                    .ok_or(accounts::claude::LOGIN)?
                    .canonicalize()?
        {
            return Err(accounts::claude::LOGIN.into());
        }
        command.env("HOME", home);
    } else {
        command.env("HOME", dir);
    }
    if matches!(mode, provider::Mode::Native(_)) {
        provider::toolchain(&mut command)?;
    }
    check()?;
    Ok((
        command
            .process_group(0)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| -> Box<dyn std::error::Error> {
                if provider == "claude" {
                    accounts::claude::SDK.into()
                } else {
                    error.into()
                }
            })?,
        dispatch,
    ))
}

fn session_dir(root: &Path, key: &str) -> PathBuf {
    let first = root.join(format!("session-{key}"));
    if first.exists() {
        root.join(format!("session-{key}-{}", id()))
    } else {
        first
    }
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
    let dir = session_dir(root, &key);
    let pair = spawn(
        (db, &key),
        &dir,
        provider,
        model,
        provider::Mode::Analysis,
        || check().map(drop),
    )?;
    connect(pair, dir, key, digest, provider, model, question)
}
fn connect(
    (mut child, dispatch): (Child, Option<accounts::dispatch::Dispatch>),
    dir: PathBuf,
    key: String,
    digest: String,
    provider: &str,
    model: &str,
    question: &str,
) -> Result<Runner> {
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
            dispatch: dispatch.as_ref(),
            mode: provider::Mode::Analysis,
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
        if let Err(e) = result {
            let reason = e.to_string();
            let _ = tx.send(if accounts::dispatch::blocked(&reason) {
                json!({"kind":"blocked","reason":reason})
            } else {
                V::Null
            });
        }
    });
    Ok(Runner {
        direct: None,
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
    let (stage,model,p,t):(String,String,String,String)=db.query_row("select status,requested,project,coalesce(task_id,project) from analysis_run join model on id=binding_id where id=?",[key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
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
        self.pump_at(now())
    }

    // 时间参数只决定是否到期，授权和费用始终读取当前时钟。
    fn pump_at(&mut self, wake: i64) -> Result<()> {
        if let Some(r) = &mut self.runner {
            if r.direct.is_some() {
                let tx = self.db.transaction()?;
                let finished = direct::poll(r, &tx, &self.root)?;
                tx.commit()?;
                if finished {
                    self.runner = None;
                }
                return Ok(());
            }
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
                if msg["kind"] == "blocked" {
                    let reason = field(&msg, "reason", 512)?;
                    if !r.handed
                        && let Some(reset) = accounts::dispatch::reset_at(reason)
                    {
                        pause_quota(&tx, &r.key, &r.digest, reset)?;
                    } else {
                        mark(&tx, &r.key, "cancelled", reason)?;
                    }
                    finished = true;
                    break;
                }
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
            let next = self.db.query_row(
                "select id,provider,requested,question,(a.task_id is null and a.revision=0) or coalesce(a.revision=t.head_rev,0),a.status,
                   case when a.status='waiting' then json_extract(m.negative_proof,'$.digest') end
                 from analysis_run a left join task t on a.project=t.project_id and a.task_id=t.task_id
                 join model on id=binding_id join control c on c.project_id=a.project
                 join message m on m.message_id=a.id join turn u on u.turn_id=a.id
                 where (a.status='queued' or (a.status='waiting' and json_extract(m.negative_proof,'$.due')<=?1))
                 and m.delivery_state='queued' and u.provider_turn is null and u.state=a.status
                 and c.control_rev=(select max(control_rev) from control where project_id=a.project) and c.paused=0
                 order by created limit 1",
                [wake],
                |r| Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                )),
            ).optional()?;
            if let Some((key, provider, model, q, valid, stage, expected)) = next {
                let tx = self.db.transaction()?;
                if !valid {
                    mark(&tx, &key, "cancelled", "原任务修订已变，未发送")?;
                    tx.commit()?;
                    return Ok(());
                }
                let digest = match policy::check(&tx, &key, &stage, expected.as_deref()) {
                    Ok(value) => value,
                    Err(e) => {
                        mark(&tx, &key, "cancelled", &e.to_string())?;
                        tx.commit()?;
                        return Ok(());
                    }
                };
                if stage == "waiting" && provider == "claude" && !accounts::claude::enabled() {
                    mark(&tx, &key, "cancelled", accounts::claude::LOGIN)?;
                    tx.commit()?;
                    return Ok(());
                }
                if let Some(reason) = e3::blocked(&tx, &self.root, &provider, &model, &key)? {
                    mark(&tx, &key, "cancelled", &reason)?;
                    tx.execute("update message set negative_proof=? where message_id=? and delivery_state='cancelled'",params![reason,key])?;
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
            "select coalesce(task_id,project) from analysis_run where project=?1 and id=?2 and status='queued'",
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
    fn r5_codex_dispatch() -> Result<()> {
        let root = Temp(test_dir().join(id()));
        fs::create_dir(&root.0)?;
        if env::var("E0_TEST_PROVIDER").as_deref() != Ok("codex") {
            let made = std::process::Command::new("node")
                .args([
                    "-e",
                    "require('./tests/provider.cjs').fixture(process.argv[1],'codex')",
                ])
                .arg(&root.0)
                .status()?;
            assert!(made.success());
            // 仅依赖登录后保存的绑定，不能使用夹具旁的预置身份。
            fs::remove_file(root.0.join("codex.identity"))?;
            let status = std::process::Command::new(env::current_exe()?)
                .args([
                    "--exact",
                    "analysis::tests::r5_codex_dispatch",
                    "--nocapture",
                ])
                .env_clear()
                .env("TMPDIR", test_dir())
                .env("PATH", &root.0)
                .env("HOME", &root.0)
                .env("OPENAI_API_KEY", "synthetic")
                .env("ANTHROPIC_API_KEY", "synthetic")
                .env("ANTHROPIC_AUTH_TOKEN", "synthetic")
                .env("E0_TEST_PROVIDER", "codex")
                .status()?;
            assert!(status.success());
            return Ok(());
        }
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"离线"},"request":id()}),
        )?["id"]
            .clone();
        let task =
            app.call(&json!({"project":p,"cmd":"create","body":{"title":"离线"},"request":id()}))?
                ["id"]
                .clone();
        let (_guard, stop) = mpsc::channel();
        let login = accounts::sign_in(&root.0, &stop)?;
        assert_eq!(login["login"], true);
        assert!(!login.to_string().contains("mock@"));
        let status = || {
            let (_keep, stop) = mpsc::channel();
            accounts::bound_status(
                &root.0,
                stop,
                std::time::Instant::now() + Duration::from_secs(3),
            )
        };
        assert_eq!(status()?, login);
        let mut pending = json!({"project":p,"cmd":"ask","body":{"id":task,"rev":1,"question":"合成输入","provider":"codex","model":"fixture"},"request":id(),"preview":app.owner});
        let ticket = app.call(&pending)?["ticket"].clone();
        pending.as_object_mut().unwrap().remove("preview");
        pending["ticket"] = ticket;
        let changed = root.0.join("codex-account/changed");
        fs::write(&changed, "")?;
        assert_eq!(status().unwrap_err().to_string(), accounts::dispatch::LOGIN);
        accounts::sign_in(&root.0, &stop)?;
        assert_eq!(
            app.call(&pending).unwrap_err().to_string(),
            accounts::dispatch::LOGIN
        );
        fs::remove_file(&changed)?;
        accounts::sign_in(&root.0, &stop)?;
        let mut wait = json!({"project":p,"cmd":"ask","body":{"id":task,"rev":1,"question":"合成输入","provider":"codex","model":"resume"},"request":id(),"preview":app.owner});
        let ticket = app.call(&wait)?["ticket"].clone();
        wait.as_object_mut().unwrap().remove("preview");
        wait["ticket"] = ticket;
        let result = app.call(&wait)?;
        let history =
            json!({"project":p,"cmd":"history","body":{"id":task,"request":wait["request"]}});
        let drain = |app: &mut App| -> Result<()> {
            app.pump()?;
            let start = Instant::now();
            while app.runner.is_some() && start.elapsed() < Duration::from_secs(8) {
                thread::sleep(Duration::from_millis(15));
                app.pump()?;
            }
            assert!(app.runner.is_none());
            Ok(())
        };
        drain(&mut app)?;
        let row = app.call(&history)?[0].clone();
        assert_eq!(row["status"], "waiting");
        assert!(row["resetAt"].as_i64().unwrap() > now() + 60_000);
        drop(app);
        let mut app = App::open(root.0.clone())?;
        app.pump()?;
        assert!(app.runner.is_none());
        assert_eq!(app.call(&history)?[0], row);
        let mut retry = json!({"project":p,"cmd":"checkQuota","request":id(),"body":{"id":result["id"],"request":id(),"resetAt":row["resetAt"]}});
        assert!(app.call(&retry).is_err());
        retry["body"]["request"] = wait["request"].clone();
        fs::write(root.0.join("restored"), "")?;
        app.call(&retry)?;
        drain(&mut app)?;
        assert_eq!(app.call(&history)?[0]["delivery"], "completed");
        app.call(&retry)?;
        wait["preview"] = json!(app.owner);
        assert_eq!(app.call(&wait)?["cached"]["id"], result["id"]);
        let count: i64 = app.db.query_row(
            "select count(*) from decision_use where receipt_id=?",
            [result["receipt"].as_str()],
            |r| r.get(0),
        )?;
        assert_eq!(count, 1);
        for case in [
            "cancel", "revoked", "expired", "window", "account", "model", "auto",
        ] {
            fs::remove_file(root.0.join("restored"))?;
            wait["request"] = json!(id());
            let ticket = app.call(&wait)?["ticket"].clone();
            wait.as_object_mut().unwrap().remove("preview");
            wait["ticket"] = ticket;
            let key = app.call(&wait)?["id"].as_str().unwrap().to_owned();
            wait["preview"] = json!(app.owner);
            drain(&mut app)?;
            let history =
                json!({"project":p,"cmd":"history","body":{"id":task,"request":wait["request"]}});
            let row = app.call(&history)?[0].clone();
            let reset = row["resetAt"].as_i64().unwrap();
            app.pump_at(reset - 1)?;
            assert!(app.runner.is_none());
            fs::write(root.0.join("restored"), "")?;
            match case {
                "cancel" => {
                    app.call(
                        &json!({"project":p,"cmd":"interrupt","request":id(),"body":{"id":key}}),
                    )?;
                }
                "revoked" => policy::revoke(&app.db, &key)?,
                "expired" => {
                    app.db
                        .execute("update [grant] set expires_at=0 where target=?", [&key])?;
                }
                "model" => {
                    app.db.execute(
                        "update model set requested='fixture' where binding_id=?",
                        [&key],
                    )?;
                }
                "window" => fs::write(root.0.join("missing-window"), "")?,
                "account" => {
                    fs::write(&changed, "")?;
                    accounts::sign_in(&root.0, &stop)?;
                }
                _ => {}
            }
            app.pump_at(reset)?;
            drain(&mut app)?;
            let after = app.call(&history)?[0].clone();
            assert_eq!(
                after["delivery"],
                if case == "auto" {
                    "completed"
                } else {
                    "cancelled"
                },
                "{case}"
            );
            assert!(after["turn"].is_null() || case == "auto");
            if case == "window" {
                assert!(
                    after["blockedReason"]
                        .as_str()
                        .unwrap()
                        .contains("用量窗口")
                );
                fs::remove_file(root.0.join("missing-window"))?;
            }
            if case == "account" {
                assert_eq!(after["blockedReason"], accounts::dispatch::LOGIN);
                fs::remove_file(&changed)?;
                accounts::sign_in(&root.0, &stop)?;
            }
            assert!(app.call(&json!({"project":p,"cmd":"checkQuota","request":id(),"body":{"id":key,"request":wait["request"],"resetAt":reset}})).is_err());
        }
        app.pump()?;
        assert!(app.runner.is_none());
        for (model, status) in [
            ("fixture", "completed"),
            ("no-provider", "cancelled"),
            ("foreign-thread", "cancelled"),
            ("wrong-notice", "cancelled"),
            ("drift", "cancelled"),
            ("empty-quota", "waiting"),
            ("window-change", "cancelled"),
            ("mixed-limits", "cancelled"),
            ("late-limits", "cancelled"),
            ("matched-limits", "completed"),
            ("weekly", "completed"),
            ("weekly-native", "completed"),
            ("weekly-native-drift", "cancelled"),
            ("weekly-native-missing", "cancelled"),
            ("weekly-native-foreign", "cancelled"),
            ("weekly-native-forged", "cancelled"),
            ("weekly-lost", "cancelled"),
            ("weekly-forged", "cancelled"),
            ("weekly-account", "cancelled"),
            ("weekly-spend", "cancelled"),
            ("dual-change", "cancelled"),
            ("weekly-denied", "cancelled"),
            ("weekly-malformed", "cancelled"),
            ("weekly-change", "cancelled"),
            ("weekly-reached", "cancelled"),
            ("dual-denied", "cancelled"),
            ("api-key", "cancelled"),
            ("uncapped", "completed"),
            ("expired", "cancelled"),
            ("missing-window", "cancelled"),
            ("different-plan", "cancelled"),
            ("disconnect", "interrupted"),
        ] {
            let mut v = json!({"project":p,"cmd":"ask","body":{"id":task,"rev":1,"question":"合成输入","provider":"codex","model":model},"request":id(),"preview":app.owner});
            let ticket = app.call(&v)?["ticket"].clone();
            v.as_object_mut().unwrap().remove("preview");
            v["ticket"] = ticket;
            let result = app.call(&v)?;
            let key = field(&result, "id", 64)?;
            let dir = root.0.join(format!("session-{key}"));
            app.pump()?;
            let start = Instant::now();
            while app.runner.is_some() && start.elapsed() < Duration::from_secs(8) {
                thread::sleep(Duration::from_millis(15));
                app.pump()?;
            }
            let state: String =
                app.db
                    .query_row("select status from analysis_run where id=?", [key], |r| {
                        r.get(0)
                    })?;
            assert_eq!(state, status, "{model}");
            if status == "completed" {
                let answer: String = app.db.query_row(
                    "select answer from analysis_run join turn on turn_id=id where id=? and final_id is not null",
                    [key],
                    |r| r.get(0),
                )?;
                assert_eq!(answer, "最终回复");
            }
            assert_eq!(
                dir.join("sent").exists(),
                !matches!(status, "waiting" | "cancelled"),
                "{model}"
            );
            if status == "waiting" {
                let row = app.call(
                    &json!({"cmd":"history","project":p,"body":{"id":task,"request":v["request"]}}),
                )?;
                assert_eq!(row[0]["delivery"], "queued");
                assert!(
                    row[0]["blockedReason"]
                        .as_str()
                        .unwrap()
                        .contains("用量窗口")
                );
            }
            if status == "cancelled" {
                let delivery: String = app.db.query_row(
                    "select delivery_state from message where message_id=?",
                    [key],
                    |r| r.get(0),
                )?;
                assert_eq!(delivery, "cancelled");
                let proof: String = app.db.query_row(
                    "select negative_proof from message where message_id=?",
                    [key],
                    |r| r.get(0),
                )?;
                assert!(
                    proof.contains(match model {
                        "no-provider" | "foreign-thread" => "模型供应商",
                        "drift"
                        | "api-key"
                        | "wrong-notice"
                        | "weekly-native-drift"
                        | "weekly-native-missing"
                        | "weekly-native-foreign"
                        | "weekly-native-forged" => "登录或更换",
                        _ => "用量窗口",
                    }),
                    "{model} {proof}"
                );
            }
        }
        for (model, state) in [
            ("fixture", "completed"),
            ("uncapped", "completed"),
            ("weekly", "completed"),
            ("weekly-native", "completed"),
            ("weekly-native-drift", "cancelled"),
            ("weekly-native-forged", "cancelled"),
            ("weekly-empty", "queued"),
            ("weekly-change", "cancelled"),
            ("weekly-lost", "cancelled"),
            ("weekly-forged", "cancelled"),
            ("resume", "queued"),
            ("empty-quota", "queued"),
            ("disconnect", "unknown"),
        ] {
            if model == "resume" {
                fs::remove_file(root.0.join("restored"))?;
            }
            let mut call = |cmd: &str, body: V| {
                app.call(&json!({"project":p,"cmd":cmd,"request":id(),"body":body}))
            };
            let session = call(
                "openSession",
                json!({"provider":"codex","model":model,"id":task,"rev":1}),
            )?["session"]
                .clone();
            let part = call(
                "stagePart",
                json!({"session":session,"kind":"text","data":"合成输入"}),
            )?;
            let original = id();
            let msg=app.call(&json!({"project":p,"cmd":"queueMessage","body":{"session":session,"parts":[part["id"]]},"request":original}))?;
            let mut v = json!({"project":p,"cmd":"dispatchMessage","request":id(),"preview":app.owner,"body":{"session":session,"id":msg["id"],"revision":1}});
            let ticket = app.call(&v)?["ticket"].clone();
            v.as_object_mut().unwrap().remove("preview");
            v["ticket"] = ticket;
            app.call(&v)?;
            let start = Instant::now();
            while app.runner.is_some() && start.elapsed() < Duration::from_secs(8) {
                thread::sleep(Duration::from_millis(15));
                app.pump()?;
            }
            let delivery: String = app.db.query_row(
                "select delivery_state from message where message_id=?",
                [msg["id"].as_str()],
                |r| r.get(0),
            )?;
            assert_eq!(delivery, state, "{model}");
            if state == "queued" {
                let receipt=app.call(&json!({"project":p,"cmd":"messageReceipt","body":{"session":session,"request":original}}))?;
                assert!(receipt["resetAt"].as_i64().unwrap() > now());
                assert!(app.call(&json!({"project":p,"cmd":"dispatchMessage","request":id(),"body":v["body"]})).is_err());
                if model == "resume" {
                    fs::write(root.0.join("restored"), "")?;
                    v["request"] = json!(id());
                    v["preview"] = json!(app.owner);
                    v["ticket"] = app.call(&v)?["ticket"].clone();
                    v.as_object_mut().unwrap().remove("preview");
                    app.call(&v)?;
                    drain(&mut app)?;
                    let receipt=app.call(&json!({"project":p,"cmd":"messageReceipt","body":{"session":session,"request":original}}))?;
                    assert_eq!(receipt["state"], "completed");
                    continue;
                }
                app.call(
                    &json!({"project":p,"cmd":"cancelMessage","body":v["body"],"request":id()}),
                )?;
            }
        }
        drop(app);
        let mut again = App::open(root.0.clone())?;
        again.pump()?;
        assert!(again.runner.is_none());
        assert_eq!(
            fs::read_dir(&root.0)?
                .flatten()
                .filter(|d| d.path().join("sent").exists())
                .inspect(|d| assert_eq!(fs::read(d.path().join("sent")).unwrap(), b"1"))
                .count(),
            14 // 分析七次成功、直发五次成功，两条路径各一次断流。
        );
        Ok(())
    }
    #[test]
    fn both_providers_require_policy() -> Result<()> {
        let root = Temp(test_dir().join(id()));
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
        // 一端等待不占用八个活动名额，也不能阻塞另一端。
        for _ in 0..8 {
            let entry = ask(&mut app, "claude")?;
            let key = entry["id"].as_str().unwrap();
            let digest = policy::check(&app.db, key, "queued", None)?;
            mark(&app.db, key, "sending", "模拟预检")?;
            pause_quota(&app.db, key, &digest, now() + 60000)?;
        }
        let other = ask(&mut app, "codex")?;
        assert!(policy::check(&app.db, other["id"].as_str().unwrap(), "queued", None).is_ok());
        app.call(&json!({"project":p,"cmd":"interrupt","request":id(),"body":{"id":other["id"]}}))?;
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
