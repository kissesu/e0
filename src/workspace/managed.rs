// 宿主代写的工具每次尝试只允许一次，参数不能指定路径，普通任务只允许追加有界文字。
// 代写和官方客户端自带的工具都先经同一套动作规则判定并登记依据。
use super::*;
use policy::action::{Ask, Decision, Effect, Outcome, Scope};
use provider::event::{Event, Reply};
use std::os::unix::fs::{FileExt, OpenOptionsExt};

fn verify(file: &fs::File, path: &Path, expected: &str) -> Result<()> {
    let open = file.metadata()?;
    let current = path.symlink_metadata()?;
    if !open.is_file()
        || open.nlink() != 1
        || open.len() != expected.len() as u64
        || (open.dev(), open.ino()) != (current.dev(), current.ino())
    {
        return Err("文件已替换或存在额外链接".into());
    }
    let mut data = vec![0; expected.len()];
    file.read_exact_at(&mut data, 0)?;
    if data != expected.as_bytes() {
        return Err("文件内容已改变".into());
    }
    Ok(())
}

fn open(path: &Path, write: bool) -> Result<fs::File> {
    Ok(fs::OpenOptions::new()
        .read(true)
        .write(write)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?)
}

pub(crate) fn verify_writer(owned: &Path, attempt: &str, writer: &str) -> Result<()> {
    if owned.is_symlink() || owned.join("worker").is_symlink() {
        return Err("目录已替换".into());
    }
    for (name, value) in [("owner", attempt), ("managed-writer", writer)] {
        let path = owned.join(name);
        verify(&open(&path, false)?, &path, value)?;
    }
    Ok(())
}

pub(super) fn apply(
    owned: &Path,
    attempt: &str,
    writer: &str,
    mut check: impl FnMut() -> Result<()>,
) -> Result<()> {
    let worker = owned.join("worker");
    let owner = owned.join("owner");
    let marker = owned.join("managed-writer");
    let layout = worker.join("layout.json");
    let directory = || -> Result<()> {
        if writer.trim().is_empty()
            || attempt.trim().is_empty()
            || owned.file_name().and_then(|v| v.to_str()) != Some(attempt)
            || owned.is_symlink()
            || worker.is_symlink()
        {
            return Err("缺少执行写者或原工作区".into());
        }
        Ok(())
    };
    check()?;
    directory()?;
    let token = open(&owner, false)?;
    verify(&token, &owner, attempt)?;
    write_new(marker.clone(), writer)?;
    let claim = open(&marker, false)?;
    let file = open(&layout, true)?;
    let validate = |value| -> Result<()> {
        directory()?;
        verify(&token, &owner, attempt)?;
        verify(&claim, &marker, writer)?;
        verify(&file, &layout, value)
    };
    validate(BEFORE)?;
    check()?;
    validate(BEFORE)?;
    file.write_all_at(AFTER.as_bytes(), 0)?;
    file.sync_all()?;
    check()?;
    validate(AFTER)
}

// 仅供 Rust 宿主构造。授权回调必须绑定本次交接、尝试及写者，不能由供应商提供。
pub struct ManagedTurn<'a> {
    pub root: &'a Path,
    pub file: Option<&'a str>,
    pub project: &'a str,
    pub session: &'a str,
    pub message: &'a str,
    pub revision: i64,
    pub intent: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub attempt: &'a str,
    pub writer: &'a str,
    pub control: i64,
    pub expires: i64,
    pub authorize: &'a dyn Fn(&Db, &ManagedTurn<'_>) -> Result<()>,
}

// 子进程可能一直不读正文，或仅返回半帧。两个方向均须能中断。
struct Pipe<'a, T> {
    stream: T,
    check: &'a dyn Fn() -> Result<()>,
}
impl<'a, T: std::os::fd::AsRawFd> Pipe<'a, T> {
    fn new(stream: T, check: &'a dyn Fn() -> Result<()>) -> Result<Self> {
        let fd = stream.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self { stream, check })
    }
    fn transfer(
        &mut self,
        mut op: impl FnMut(&mut T) -> std::io::Result<usize>,
    ) -> std::io::Result<usize> {
        loop {
            (self.check)().map_err(|e| std::io::Error::other(e.to_string()))?;
            match op(&mut self.stream) {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(50))
                }
                result => return result,
            }
        }
    }
}
impl<T: Read + std::os::fd::AsRawFd> Read for Pipe<'_, T> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.transfer(|s| s.read(b))
    }
}
impl<T: Write + std::os::fd::AsRawFd> Write for Pipe<'_, T> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.transfer(|s| s.write(b))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

impl ManagedTurn<'_> {
    fn check(&self, db: &Db) -> Result<()> {
        policy::require(db)?;
        let (rev, _, paused) = board::control(db, self.project)?;
        if paused
            || rev != self.control
            || self.expires <= now()
            || !session::binding(db, self.project, self.session)?.2
        {
            return Err("回合或许可已失效".into());
        }
        let mut binding = db.prepare("select 1 from message m join turn t on t.turn_id=m.message_id and t.session_id=m.target_id
    join session s on s.session_id=t.session_id join model b using(binding_id)
    join intent i on i.target=m.message_id
    where m.project_id=?1 and m.target_id=?2 and m.message_id=?3 and m.revision=?4 and i.intent_id=?5
    and i.expected_state=cast(m.revision as text) and s.recipient=?6 and b.provider=?6 and b.requested=?7
    and i.action='sendManaged' and t.state=m.delivery_state and
    ((t.state='sending' and i.outcome='pending') or (t.state='accepted' and i.outcome='done'))")?;
        if !binding.exists(params![
            self.project,
            self.session,
            self.message,
            self.revision,
            self.intent,
            self.provider,
            self.model
        ])? {
            return Err("回合或许可已失效".into());
        }
        (self.authorize)(db, self)
    }

    fn append(&self, owned: &Path, name: &str, text: &str, db: &Db) -> Result<String> {
        let worker = owned.join("worker");
        let path = worker.join(name);
        let marker = owned.join("managed-writer");
        self.check(db)?;
        let repo = repository::binding(db, self.project)?.ok_or("缺仓库归属")?;
        if repository::exclusive(self.root, field(&repo, "path", 1024)?)? != repo
            || git(&worker, &["rev-parse", "HEAD"])? != repo["base"]
            || git(&worker, &["rev-parse", &format!("HEAD:{name}")])?
                != git(&worker, &["hash-object", "--no-filters", "--", name])?
        {
            return Err("工具写入前基线已变化".into());
        }
        clean(&worker)?;
        let file = open(&path, true)?;
        if file.metadata()?.len() > 60000 {
            return Err("目标文本过大".into());
        }
        let mut before = String::new();
        (&file).take(60001).read_to_string(&mut before)?;
        if before.contains('\0') {
            return Err("需要普通文本".into());
        }
        self.check(db)?;
        write_new(marker.clone(), self.writer)?;
        let claim = open(&marker, false)?;
        let validate = |value: &str| -> Result<()> {
            self.check(db)?;
            verify(&claim, &marker, self.writer)?;
            verify(&file, &path, value)
        };
        clean(&worker)?;
        validate(&before)?;
        let extra = format!("\n{text}\n");
        file.write_all_at(extra.as_bytes(), before.len() as u64)?;
        file.sync_all()?;
        before.push_str(&extra);
        validate(&before)?;
        Ok(before)
    }
    fn claim(&self, db: &Db) -> Result<((String, i64), String)> {
        if self.root.canonicalize()?.parent() != Some(env::temp_dir().canonicalize()?.as_path())
            || self.writer.trim().is_empty()
            || uuid::Uuid::parse_str(self.attempt)?.to_string() != self.attempt
        {
            return Err("缺少隔离尝试或写者".into());
        }
        analysis::selection(&json!({"model":self.model,"provider":self.provider}))?;
        let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
        let claimed=tx.execute(
            "update intent set action='sendManaged' where intent_id=? and action='sendFixture' and outcome='pending'",
            [self.intent],
        )?;
        if claimed != 1 {
            return Err("交接已消费".into());
        }
        self.check(&tx)?;
        let (controller, _, _) = session::binding(&tx, self.project, self.session)?;
        let mut bound = controller.split(':').skip(1);
        let task = bound.next().ok_or("任务缺失")?.to_owned();
        let revision = bound.next().ok_or("缺任务修订")?.parse()?;
        let parts = session::load_parts(
            &tx,
            self.root,
            self.project,
            self.session,
            self.message,
            self.revision,
        )?;
        if self.file.is_none() && (parts.len() != 1 || parts[0]["kind"] != "text") {
            return Err("布局演练仅支持单段文字".into());
        }
        let prompt = session::prompt(&parts)?;
        tx.commit()?;
        Ok(((task, revision), prompt))
    }

    // 暂停、撤权或到期后的请求也要登记拒绝依据，因此先判定再返回失效。
    fn decide(&self, db: &Db, task: &(String, i64), ask: &Ask) -> Result<Decision> {
        Scope {
            provider: self.provider,
            project: self.project,
            task: &task.0,
            revision: task.1,
            attempt: self.attempt,
            worktree: &self.root.join(self.attempt).join("worker"),
            control: self.control,
            expires: self.expires,
        }
        .decide(db, ask, self.check(db).is_ok())
    }

    pub fn run(&self, db: &Db) -> Result<()> {
        if let Some(reason) = e3::blocked(db, self.root, self.provider, self.model, self.message)? {
            return Err(reason.into());
        }
        let (task, prompt) = self.claim(db)?;
        let dir = self.root.join(format!("managed-{}", id()));
        let start = std::time::Instant::now();
        let check = || {
            if start.elapsed() >= Duration::from_secs(120) {
                return Err("受管回合超时".into());
            }
            self.check(db)
        };
        let run = || -> Result<()> {
            let (mut child, dispatch) = analysis::spawn(
                (db, self.message),
                &dir,
                self.provider,
                self.model,
                if self.file.is_some() {
                    "ordinary"
                } else {
                    "managed"
                },
                check,
            )?;
            let result = (|| {
                let reader =
                    BufReader::new(Pipe::new(child.stdout.take().ok_or("缺输出")?, &check)?);
                let input = Pipe::new(child.stdin.take().ok_or("缺输入")?, &check)?;
                self.exchange(db, &task, &prompt, (&dir, dispatch.as_ref()), reader, input)
            })();
            // 先终止独立进程组，再收割组长，避免遗漏仍持有管道的后代。
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.kill();
            child.wait()?;
            result
        };
        let result = run();
        if let Err(error) = &result {
            let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
            let (state, turn): (String, Option<String>) = tx.query_row(
                "select state,provider_turn from turn where turn_id=?",
                [self.message],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if matches!(state.as_str(), "sending" | "accepted") {
                let reason = error.to_string();
                let kind = if state == "sending" && accounts::dispatch::blocked(&reason) {
                    "blocked"
                } else if state == "sending" {
                    "unknown"
                } else {
                    "interrupted"
                };
                let mut event = json!({"kind":kind,"turn":turn,"attempt":self.attempt,"writer":self.writer,"intent":self.intent,"revision":self.revision});
                if kind == "blocked" {
                    event["reason"] = json!(reason);
                }
                session::event(
                    &tx,
                    &task.0,
                    self.model,
                    self.message,
                    &state,
                    &event,
                    "sendManaged",
                )?;
            }
            tx.commit()?;
        }
        result
    }

    fn exchange(
        &self,
        db: &Db,
        task: &(String, i64),
        prompt: &str,
        (dir, dispatch): (&Path, Option<&accounts::dispatch::Dispatch>),
        reader: impl BufRead,
        input: impl Write,
    ) -> Result<()> {
        let owned = self.root.join(self.attempt);
        let mut turn = String::new();
        let mut seq = 0;
        let mut written = false;
        let mut expected = AFTER.to_owned();
        let mut usage = V::Null;
        let mut output = std::collections::HashMap::<String, usize>::new();
        let record = |mut e: V, turn: &str| -> Result<()> {
            let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
            if e["kind"] != "tool" || e["state"] == "started" {
                self.check(&tx)?;
            }
            let state: String = tx.query_row(
                "select delivery_state from message where message_id=?",
                [self.message],
                |r| r.get(0),
            )?;
            e["intent"] = json!(self.intent);
            e["revision"] = json!(self.revision);
            e["turn"] = json!(turn);
            e["attempt"] = json!(self.attempt);
            e["writer"] = json!(self.writer);
            if session::event(
                &tx,
                &task.0,
                self.model,
                self.message,
                &state,
                &e,
                "sendManaged",
            )?["duplicate"]
                == true
            {
                return Err("重复回执".into());
            }
            if self.file.is_some() && e["kind"] == "accepted" {
                tx.execute("insert into intent select ?1,i.receipt_id,'reworkReceived',r.expected_state,?2,'done'
                 from intent r join intent i on i.intent_id=?3 where r.action='rework' and r.target=?4 and r.outcome='pending'",
                 params![format!("received-{}",self.attempt),self.attempt,self.intent,task.0])?;
                tx.execute("update intent set outcome='done' where action='rework' and target=? and outcome='pending'",[&task.0])?;
            }
            tx.commit()?;
            Ok(())
        };
        let check = || self.check(db);
        // 直接放行的动作只进判定日志。询问、拒绝和使用许可另记入回合，供界面及时提示。
        let decide = |ask: &Ask, turn: &str| -> Result<Decision> {
            let d = self.decide(db, task, ask)?;
            if d.verdict.outcome != Outcome::Allow || d.permit.is_some() {
                check()?;
                record(
                    json!({"kind":"approval","call":ask.call,"seq":d.seq,"action":d.verdict.kind,"target":d.verdict.target,
                        "state":d.verdict.outcome.name(),"rule":d.verdict.rule,"reason":d.verdict.reason}),
                    turn,
                )?;
            }
            Ok(d)
        };
        let target = self.file.unwrap_or("layout.json");
        let emit = |event: Event| -> Result<Reply> {
            if !matches!(event, Event::Invoke { .. } | Event::Approval(_)) {
                check()?;
            }
            if turn.is_empty() && !matches!(event, Event::Accepted { .. }) {
                return Err("缺少接收回执".into());
            }
            let e = match event {
                Event::Accepted { turn: t, model } if turn.is_empty() => {
                    turn = t;
                    field(&json!({"turn":turn}), "turn", 200)?;
                    json!({"kind":"accepted","model":model})
                }
                Event::Invoke { call, tool, args } if !written => {
                    if field(&json!({"call":call}), "call", 128)? != call
                        || if self.file.is_some() {
                            let text = field(&args, "text", 8192)?;
                            tool != "append_text" || args != json!({"text":text})
                        } else {
                            tool != "layout" || args != json!({"lineY":90})
                        }
                    {
                        return Err("工具或参数越界".into());
                    }
                    let ask = Ask::new(
                        &call,
                        None,
                        vec![Effect::Write(target.into())],
                        &json!([tool, args]),
                    );
                    let verdict = decide(&ask, &turn)?.verdict;
                    if verdict.outcome != Outcome::Allow {
                        return Err(verdict.reason.into());
                    }
                    let fact = |state: &str| {
                        record(
                            json!({"kind":"tool","call":call,"tool":tool,"args":args,"state":state}),
                            &turn,
                        )
                    };
                    fact("started")?;
                    let result = if let Some(name) = self.file {
                        self.append(&owned, name, field(&args, "text", 8192)?, db)
                            .map(|v| expected = v)
                    } else {
                        apply(&owned, self.attempt, self.writer, check)
                    };
                    if let Err(error) = result {
                        fact("failed")?;
                        return Err(error);
                    }
                    check()?;
                    fact("completed")?;
                    written = true;
                    return Ok(Reply::Done);
                }
                Event::Approval(ask) => {
                    let verdict = decide(&ask, &turn)?.verdict;
                    return Ok(if verdict.outcome == Outcome::Allow {
                        Reply::Allow
                    } else {
                        Reply::Deny(verdict.reason)
                    });
                }
                Event::Started { call, tool } => {
                    json!({"kind":"tool","call":call,"tool":tool,"state":"started"})
                }
                // 输出正文可能含凭据，只累计长度。
                Event::Output { call, bytes } => {
                    *output.entry(call).or_default() += bytes;
                    return Ok(Reply::Done);
                }
                Event::Ended { call, tool, state } => {
                    let bytes = output.remove(&call).unwrap_or(0);
                    json!({"kind":"tool","call":call,"tool":tool,"state":state,"output":bytes})
                }
                Event::Usage(value) => {
                    usage = value;
                    return Ok(Reply::Done);
                }
                Event::Text(text) => {
                    seq += 1;
                    json!({"kind":"delta","text":text,"seq":seq})
                }
                Event::Final(text) if written => {
                    verify_writer(&owned, self.attempt, self.writer)?;
                    let path = owned.join("worker").join(target);
                    verify(&open(&path, false)?, &path, &expected)?;
                    let mut e = json!({"kind":"final","text":text,"usage":usage});
                    if self.file.is_some() {
                        e["fileDigest"] = json!(hash(&expected));
                    }
                    check()?;
                    e
                }
                Event::Interrupted(reason) => return Err(reason.into()),
                _ => return Err("受管事件错序".into()),
            };
            record(e, &turn)?;
            Ok(Reply::Done)
        };
        let req = provider::Request {
            dispatch,
            managed: true,
            ordinary: self.file.is_some(),
            model: self.model,
            prompt,
            dir,
        };
        if self.provider == "codex" {
            provider::codex(req, reader, input, check, emit)
        } else {
            provider::claude(req, reader, input, check, emit)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn only_current_writer_once() -> Result<()> {
        let attempt = id();
        let root = Temp(env::temp_dir().join(&attempt));
        let dir = &root.0;
        fs::create_dir(dir)?;
        fs::create_dir(dir.join("worker"))?;
        fs::write(dir.join("owner"), &attempt)?;
        let file = dir.join("worker/layout.json");
        fs::write(&file, BEFORE)?;
        assert!(apply(dir, &attempt, "", || Ok(())).is_err());
        assert!(apply(dir, "其他尝试", "w", || Ok(())).is_err());
        assert!(apply(dir, &attempt, "旧写者", || Err("写者失效".into())).is_err());
        assert_eq!(fs::read_to_string(&file)?, BEFORE);
        apply(dir, &attempt, "w", || Ok(()))?;
        assert_eq!(fs::read_to_string(&file)?, AFTER);
        fs::write(&file, BEFORE)?;
        assert!(apply(dir, &attempt, "w", || Ok(())).is_err());
        assert!(apply(dir, &attempt, "第二写者", || Ok(())).is_err());
        assert_eq!(fs::read_to_string(&file)?, BEFORE);
        Ok(())
    }
    // 按需逐帧交付。空帧表示此刻由本人暂停项目，供应商随后仍继续请求。
    struct Script<'a> {
        rows: std::vec::IntoIter<V>,
        pause: &'a dyn Fn(),
    }
    impl Read for Script<'_> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let mut row = self.rows.next();
            if row.as_ref().is_some_and(V::is_null) {
                (self.pause)();
                row = self.rows.next();
            }
            let text = row.map_or_else(String::new, |v| format!("{v}\n"));
            out[..text.len()].copy_from_slice(text.as_bytes());
            Ok(text.len())
        }
    }
    fn codex_rows(tree: &Path, paused: bool) -> Vec<V> {
        let at = |method: &str, extra: V| {
            let mut params = json!({"threadId":"t","turnId":"r"});
            for (k, v) in extra.as_object().unwrap() {
                params[k] = v.clone();
            }
            json!({"method":method,"params":params})
        };
        let ask = |id: i64, method: &str, extra: V| {
            let mut row = at(method, extra);
            row["id"] = json!(id);
            row
        };
        let command = |state: &str, call: &str| {
            at(
                if state == "inProgress" {
                    "item/started"
                } else {
                    "item/completed"
                },
                json!({"item":{"type":"commandExecution","id":call,"status":state}}),
            )
        };
        let approve = |id: i64, call: &str, text: &str| {
            ask(
                id,
                "item/commandExecution/requestApproval",
                json!({"itemId":call,"command":format!("/bin/zsh -lc '{text}'"),"cwd":tree}),
            )
        };
        let change = json!([{"path":tree.join("new.txt"),"kind":{"type":"add"},"diff":"绝密正文"}]);
        let mut rows = vec![
            json!({"id":1,"result":{}}),
            json!({"id":2,"result":{"modelProvider":"openai","thread":{"id":"t"},"model":"fixture"}}),
            json!({"id":3,"result":{"turn":{"id":"r"}}}),
            command("inProgress", "c1"),
            approve(5, "c1", "git status"),
            at(
                "item/commandExecution/outputDelta",
                json!({"itemId":"c1","delta":"绝密输出"}),
            ),
            command("completed", "c1"),
            at(
                "item/started",
                json!({"item":{"type":"fileChange","id":"c2","status":"inProgress","changes":change}}),
            ),
            ask(
                6,
                "item/fileChange/requestApproval",
                json!({"itemId":"c2","grantRoot":null}),
            ),
            at(
                "item/completed",
                json!({"item":{"type":"fileChange","id":"c2","status":"completed","changes":change}}),
            ),
            command("inProgress", "c3"),
            approve(7, "c3", "git push"),
            command("declined", "c3"),
        ];
        if paused {
            rows.extend([
                command("inProgress", "c4"),
                V::Null,
                approve(8, "c4", "git status"),
            ]);
        }
        rows.extend([
            ask(
                9,
                "item/tool/call",
                json!({"tool":"layout","callId":"c5","arguments":{"lineY":90}}),
            ),
            at(
                "thread/tokenUsage/updated",
                json!({"tokenUsage":{"total":{"inputTokens":4,"cachedInputTokens":1,"outputTokens":2,"totalTokens":6}}}),
            ),
            at(
                "item/completed",
                json!({"item":{"type":"agentMessage","text":"最终回复"}}),
            ),
            json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"r","status":"completed"}}}),
        ]);
        rows
    }
    fn claude_rows(tree: &Path, paused: bool) -> Vec<V> {
        let native = |message: V| json!({"kind":"native","turn":"r","message":message});
        let start = |call: &str, tool: &str, input: &V| {
            native(
                json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":call,"name":tool,"input":input}]}}),
            )
        };
        let ask = |call: &str, tool: &str, input: &V| {
            native(
                json!({"type":"control_request","request_id":call,"request":{
                "subtype":"can_use_tool","tool_name":tool,"input":input,"tool_use_id":call}}),
            )
        };
        let end = |call: &str, text: &str, error: bool| {
            native(
                json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":call,"content":text,"is_error":error}]}}),
            )
        };
        let status = json!({"command":"git status"});
        let push = json!({"command":"git push"});
        let write = json!({"file_path":tree.join("new.txt"),"content":"绝密正文"});
        let mut rows = vec![
            json!({"kind":"ready"}),
            json!({"kind":"accepted","model":"fixture","turn":"r"}),
            start("c1", "Bash", &status),
            ask("c1", "Bash", &status),
            end("c1", "绝密输出", false),
            start("c2", "Write", &write),
            ask("c2", "Write", &write),
            end("c2", "", false),
            start("c3", "Bash", &push),
            ask("c3", "Bash", &push),
            end("c3", "", true),
        ];
        if paused {
            rows.extend([
                start("c4", "Bash", &status),
                V::Null,
                ask("c4", "Bash", &status),
            ]);
        }
        rows.extend([
            json!({"kind":"invoke","turn":"r","tool":"layout","call":"c5","args":{"lineY":90}}),
            json!({"kind":"proof","model":"fixture","turn":"r"}),
            json!({"kind":"final","turn":"r","text":"最终回复","usage":{"input_tokens":4,"output_tokens":2}}),
        ]);
        rows
    }
    // 输入两家的原始消息，经同一回合入口得到相同的事件、判定和回执。
    #[test]
    fn both_providers_share_events_and_stop_after_pause() -> Result<()> {
        for paused in [false, true] {
            let mut seen = Vec::new();
            for provider in ["codex", "claude"] {
                let root = Temp(
                    env::temp_dir()
                        .canonicalize()?
                        .join(format!("e0-turn-{}", id())),
                );
                fs::create_dir(&root.0)?;
                let mut app = App::open(root.0.clone())?;
                let mut call = |p: &V, cmd: &str, body: V| {
                    app.call(&json!({"project":p,"cmd":cmd,"body":body,"request":id()}))
                };
                let p = call(&json!("global"), "project", json!({"name":"回合"}))?["id"].clone();
                let t = call(&p, "create", json!({"title":"受管"}))?["id"].clone();
                let s = call(
                    &p,
                    "openSession",
                    json!({"id":t,"rev":1,"provider":provider,"model":"fixture"}),
                )?["session"]
                    .clone();
                let part = call(
                    &p,
                    "stagePart",
                    json!({"session":s,"kind":"text","data":"合成输入"}),
                )?;
                let queued = call(
                    &p,
                    "queueMessage",
                    json!({"session":s,"parts":[part["id"]]}),
                )?;
                let target = json!({"session":s,"id":queued["id"],"revision":1});
                let sent = call(&p, "dispatchMessage", target.clone())?;
                let attempt = id();
                let owned = root.0.join(&attempt);
                let tree = owned.join("worker");
                fs::create_dir_all(&tree)?;
                fs::write(owned.join("owner"), &attempt)?;
                fs::write(tree.join("layout.json"), BEFORE)?;
                fs::write(tree.join(".git"), "gitdir: /不存在\n")?;
                let project = p.as_str().unwrap();
                let turn = ManagedTurn {
                    root: &root.0,
                    file: None,
                    project,
                    session: s.as_str().unwrap(),
                    message: field(&queued, "id", 64)?,
                    revision: 1,
                    intent: field(&sent, "intent", 64)?,
                    provider,
                    model: "fixture",
                    attempt: &attempt,
                    writer: "写者",
                    control: board::control(&app.db, project)?.0,
                    expires: now() + 60_000,
                    authorize: &|_, _| Ok(()),
                };
                let (task, prompt) = turn.claim(&app.db)?;
                let pause = || {
                    app.db
                        .execute(
                            "insert into control select project_id,control_rev+1,pilot_enabled,1,'local' from control
                             where project_id=?1 and control_rev=(select max(control_rev) from control where project_id=?1)",
                            [project],
                        )
                        .unwrap();
                };
                let rows = if provider == "codex" {
                    codex_rows(&tree, paused)
                } else {
                    claude_rows(&tree, paused)
                };
                let script = Script {
                    rows: rows.into_iter(),
                    pause: &pause,
                };
                let mut out = Vec::new();
                let result = turn.exchange(
                    &app.db,
                    &task,
                    &prompt,
                    (&root.0, None),
                    BufReader::new(script),
                    &mut out,
                );
                assert_eq!(result.is_err(), paused, "{provider} {result:?}");
                assert_eq!(
                    fs::read_to_string(tree.join("layout.json"))?,
                    if paused { BEFORE } else { AFTER }
                );
                let replies = String::from_utf8(out)?
                    .lines()
                    .map(serde_json::from_str::<V>)
                    .collect::<std::result::Result<Vec<_>, _>>()?
                    .iter()
                    .filter_map(|v| match provider {
                        "codex" => v["result"]["decision"].as_str().map(|d| d == "accept"),
                        _ => v["ok"].as_bool().filter(|_| v["call"] != "c5"),
                    })
                    .collect::<Vec<_>>();
                let mut expected = vec![true, true, false];
                if paused {
                    expected.push(false);
                }
                assert_eq!(replies, expected, "{provider}");
                let events = rows_of(&app.db, turn.message)?;
                assert!(!events.to_string().contains("绝密"));
                let log = policy::action::read(&app.db, project, &json!({"id":t}))?["log"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| {
                        json!([
                            v["call"],
                            v["kind"],
                            v["target"],
                            v["outcome"],
                            v["rule"],
                            v["reason"]
                        ])
                    })
                    .collect::<Vec<_>>();
                if paused {
                    assert_eq!(log[0][4], "paused");
                    assert_eq!(log[0][3], "deny");
                } else {
                    assert_eq!(log.len(), 4);
                    assert_eq!(log[1][4], "push");
                }
                seen.push((events, log));
            }
            assert_eq!(seen[0], seen[1], "暂停 {paused}");
        }
        Ok(())
    }
    // 去掉每次运行都不同的标识和两家口径不同的用量，只比较事件本身。
    fn rows_of(db: &Db, message: &str) -> Result<V> {
        rows(
            db,
            "select json_remove(content_ref,'$.intent','$.attempt','$.writer','$.seq','$.usage') from chunk
             where turn_id=? and stream_id='facts' order by seq",
            [message],
        )
    }
    #[test]
    fn recheck_at_side_effect_and_completion() -> Result<()> {
        for case in [
            "替换",
            "符号链接",
            "硬链接",
            "换写者",
            "撤权",
            "到期",
            "篡改",
            "暂停",
            "替换归属",
        ] {
            let attempt = id();
            let root = Temp(env::temp_dir().join(&attempt));
            let dir = &root.0;
            fs::create_dir(dir)?;
            fs::create_dir(dir.join("worker"))?;
            fs::write(dir.join("owner"), &attempt)?;
            let file = dir.join("worker/layout.json");
            fs::write(&file, BEFORE)?;
            let spare = dir.join("副本");
            let mut count = 0;
            let result = apply(dir, &attempt, "w", || {
                count += 1;
                match (count, case) {
                    (2, "替换") => {
                        fs::rename(&file, &spare)?;
                        fs::write(&file, BEFORE)?;
                    }
                    (2, "符号链接") => {
                        fs::rename(&file, &spare)?;
                        symlink(&spare, &file)?;
                    }
                    (2, "硬链接") => fs::hard_link(&file, &spare)?,
                    (2, "换写者") => fs::write(dir.join("managed-writer"), "other")?,
                    (2, "替换归属") => {
                        fs::rename(dir.join("owner"), &spare)?;
                        fs::write(dir.join("owner"), &attempt)?;
                    }
                    (2, "撤权" | "暂停") | (3, "到期") => return Err("许可失效".into()),
                    (3, "篡改") => fs::write(&file, "外部修改")?,
                    _ => {}
                }
                Ok(())
            });
            assert!(result.is_err(), "{case}");
            assert_eq!(
                fs::read_to_string(&file)?,
                match case {
                    "到期" => AFTER,
                    "篡改" => "外部修改",
                    _ => BEFORE,
                }
            );
            assert!(apply(dir, &attempt, "w", || Ok(())).is_err());
        }
        Ok(())
    }
}
