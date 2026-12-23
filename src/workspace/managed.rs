// 受管回合。普通任务由两家官方客户端在独占工作树内执行，整个进程树受系统保护约束。
// 布局样例仍只允许宿主做一次固定写入。
use super::*;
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
    // 普通任务。为假时是内置布局样例。
    pub native: bool,
    // 本次尝试上一回合的会话，仅同一供应商和模型可续接。
    pub resume: Option<&'a str>,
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

// 回合没有完成，但本次执行的进程已确认全部退出，工作树可以继续使用。
#[derive(Debug)]
pub struct Stopped(pub String);
impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Stopped {}

const SHOWN: usize = 3000;
fn tail(text: &str) -> String {
    let skip = text.chars().count().saturating_sub(SHOWN);
    text.chars().skip(skip).collect()
}
fn head(text: &str, size: usize) -> String {
    text.chars().take(size).collect()
}

// 失败原因来自供应商，先对全文脱敏再截短。
fn stopped(e: Box<dyn std::error::Error>) -> Box<dyn std::error::Error> {
    Stopped(head(&policy::redact::redact(&e.to_string()), 600)).into()
}

// 分片到达的文字。凑满一行再脱敏，避免密钥被分片拆开后漏掉。
#[derive(Default)]
struct Lines {
    rest: String,
    rule: policy::redact::Redactor,
}
impl Lines {
    fn take(&mut self, all: bool) -> String {
        let end = if all {
            self.rest.len()
        } else {
            self.rest.rfind('\n').map_or(0, |n| n + 1)
        };
        let ready: String = self.rest.drain(..end).collect();
        self.rule.text(&ready)
    }
}
// 已开始、尚无结果的工具。输出只保留脱敏后的结尾。
struct Open {
    call: String,
    tool: String,
    lines: Lines,
    shown: String,
}
impl Open {
    fn new(call: &str, tool: &str) -> Self {
        Self {
            call: call.into(),
            tool: tool.into(),
            lines: Lines::default(),
            shown: String::new(),
        }
    }
    fn push(&mut self, text: &str) {
        self.lines.rest.push_str(text);
        self.shown += &self.lines.take(false);
        if self.shown.len() > 1 << 16 {
            self.shown = tail(&self.shown);
        }
    }
    fn finish(mut self) -> String {
        self.shown += &self.lines.take(true);
        tail(&self.shown)
    }
}
// 尚未写入记录的内容。
#[derive(Default)]
struct Trace {
    turn: String,
    text: Lines,
    deltas: u64,
    limits: u64,
    open: Vec<Open>,
}
impl Trace {
    fn deltas(&mut self, all: bool) -> Vec<V> {
        let ready: Vec<char> = self.text.take(all).chars().collect();
        ready
            .chunks(SHOWN)
            .map(|part| {
                self.deltas += 1;
                json!({"kind":"delta","seq":self.deltas,"text":part.iter().collect::<String>()})
            })
            .collect()
    }
    fn output(&mut self, call: &str, text: &str) -> Result<()> {
        self.open
            .iter_mut()
            .find(|v| v.call == call)
            .ok_or("工具缺开始记录")?
            .push(text);
        Ok(())
    }
    // 回合结束仍没有结果的工具按失败登记，保留已收到的输出。
    fn unfinished(&mut self) -> Vec<V> {
        self.open
            .drain(..)
            .map(|v| {
                json!({"kind":"tool","call":v.call,"tool":v.tool,"state":"failed","missing":true,
                    "output":v.finish()})
            })
            .collect()
    }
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

    // 同一尝试续接时换写者。上一写者须已登记退出，来历不明的凭证不能替换。
    fn take_over(&self, db: &Db, owned: &Path) -> Result<()> {
        let marker = owned.join("managed-writer");
        if marker.try_exists()? || marker.is_symlink() {
            let mut prior = String::new();
            let file = open(&marker, false)?;
            (&file).take(65).read_to_string(&mut prior)?;
            if !db
                .prepare(
                    "select 1 from process where process_id=? and attempt_id=? and state='exited'
                     and start_identity like 'executing:%'",
                )?
                .exists(params![prior, self.attempt])?
            {
                return Err("工作树由其他写者占用".into());
            }
            verify(&file, &marker, &prior)?;
            let next = owned.join(format!("managed-writer-{}", self.writer));
            write_new(next.clone(), self.writer)?;
            fs::rename(next, &marker)?;
        } else {
            write_new(marker, self.writer)?;
        }
        verify_writer(owned, self.attempt, self.writer)
    }
    fn claim(&self, db: &Db) -> Result<(String, String)> {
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
        let task = controller.split(':').nth(1).ok_or("任务缺失")?.to_owned();
        let parts = session::load_parts(
            &tx,
            self.root,
            self.project,
            self.session,
            self.message,
            self.revision,
        )?;
        if !self.native && (parts.len() != 1 || parts[0]["kind"] != "text") {
            return Err("布局演练仅支持单段文字".into());
        }
        let prompt = session::prompt(&parts)?;
        tx.commit()?;
        Ok((task, prompt))
    }

    pub fn run(&self, db: &Db) -> Result<()> {
        if let Some(reason) = e3::blocked(db, self.root, self.provider, self.model, self.message)? {
            return Err(reason.into());
        }
        let (task, prompt) = self.claim(db)?;
        let dir = self.root.join(format!("managed-{}", id()));
        let owned = self.root.join(self.attempt);
        let tree = owned.join("worker");
        let start = std::time::Instant::now();
        let check = || {
            // 真实任务的时长以租约为限，本人可随时停止。
            if !self.native && start.elapsed() >= Duration::from_secs(120) {
                return Err("受管回合超时".into());
            }
            self.check(db)
        };
        let mut trace = Trace::default();
        let stopped = |e| if self.native { stopped(e) } else { e };
        let mut run = || -> Result<()> {
            let guard = self
                .native
                .then(|| guard::Guard::new(self.attempt))
                .transpose()
                .map_err(stopped)?;
            let mode = match &guard {
                Some(guard) => {
                    self.take_over(db, &owned)?;
                    provider::Mode::Native(provider::Native {
                        guard,
                        tree: &tree,
                        resume: self.resume,
                    })
                }
                None => provider::Mode::Layout,
            };
            let (mut child, dispatch) = analysis::spawn(
                (db, self.message),
                &dir,
                self.provider,
                self.model,
                mode,
                check,
            )
            .map_err(stopped)?;
            let pid = child.id();
            let result = (|| {
                let reader =
                    BufReader::new(Pipe::new(child.stdout.take().ok_or("缺输出")?, &check)?);
                let input = Pipe::new(child.stdin.take().ok_or("缺输入")?, &check)?;
                let request = provider::Request {
                    dispatch: dispatch.as_ref(),
                    mode,
                    model: self.model,
                    prompt: &prompt,
                    dir: &dir,
                };
                self.exchange(db, &task, request, pid, &mut trace, reader, input)
            })();
            // 先终止独立进程组，再收割组长，避免遗漏仍持有管道的后代。
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
            let _ = child.kill();
            child.wait()?;
            // 工具可能启动过脱离进程组的后台进程。全部退出后才能交还工作树。
            if let Some(guard) = &guard {
                guard.stop()?;
            }
            result.map_err(stopped)
        };
        let result = run();
        if let Err(error) = &result {
            let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
            let state: String = tx.query_row(
                "select state from turn where turn_id=?",
                [self.message],
                |r| r.get(0),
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
                if kind == "interrupted" {
                    for e in trace.deltas(true).into_iter().chain(trace.unfinished()) {
                        self.fact(&tx, &task, &trace.turn, e)?;
                    }
                }
                let event = json!({"kind":kind,"reason":head(&reason, 400)});
                self.fact(&tx, &task, &trace.turn, event)?;
            }
            tx.commit()?;
        }
        result
    }

    // 所有事实都带同一组来源，重复回执按错误处理。
    fn fact(&self, tx: &Db, task: &str, turn: &str, mut e: V) -> Result<()> {
        let state: String = tx.query_row(
            "select delivery_state from message where message_id=?",
            [self.message],
            |r| r.get(0),
        )?;
        e["intent"] = json!(self.intent);
        e["revision"] = json!(self.revision);
        e["turn"] = if turn.is_empty() {
            V::Null
        } else {
            json!(turn)
        };
        e["attempt"] = json!(self.attempt);
        e["writer"] = json!(self.writer);
        if session::event(
            tx,
            task,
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
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn exchange(
        &self,
        db: &Db,
        task: &str,
        req: provider::Request<'_>,
        pid: u32,
        trace: &mut Trace,
        reader: impl BufRead,
        input: impl Write,
    ) -> Result<()> {
        let owned = self.root.join(self.attempt);
        let mut written = false;
        let record = |e: V, turn: &str| -> Result<()> {
            let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
            if e["kind"] != "tool" || e["state"] == "started" {
                self.check(&tx)?;
            }
            let accepted = e["kind"] == "accepted";
            self.fact(&tx, task, turn, e)?;
            if self.native && accepted {
                tx.execute("insert into intent select ?1,i.receipt_id,'reworkReceived',r.expected_state,?2,'done'
                 from intent r join intent i on i.intent_id=?3 where r.action='rework' and r.target=?4 and r.outcome='pending'",
                 params![format!("received-{}",self.attempt),self.attempt,self.intent,task])?;
                tx.execute("update intent set outcome='done' where action='rework' and target=? and outcome='pending'",[task])?;
            }
            tx.commit()?;
            Ok(())
        };
        let check = || self.check(db);
        let emit = |mut e: V| -> Result<()> {
            check()?;
            let kind = e["kind"].as_str().unwrap_or_default().to_owned();
            if kind == "accepted" && trace.turn.is_empty() {
                trace.turn = field(&e, "turn", 200)?.to_owned();
                return record(e, &trace.turn);
            }
            if trace.turn.is_empty() {
                return Err("缺少接收回执".into());
            }
            if self.native {
                return self.native_event(&owned, trace, &kind, e, &record);
            }
            match kind.as_str() {
                "invoke" if !written => {
                    let call = field(&e, "call", 128)?;
                    if e["call"] != call
                        || e["tool"] != "layout"
                        || e["args"] != json!({"lineY":90})
                    {
                        return Err("工具或参数越界".into());
                    }
                    let fact = |state: &str| {
                        record(
                            json!({"kind":"tool","call":call,"tool":e["tool"],"args":e["args"],"state":state}),
                            &trace.turn,
                        )
                    };
                    fact("started")?;
                    if let Err(error) = apply(&owned, self.attempt, self.writer, check) {
                        fact("failed")?;
                        return Err(error);
                    }
                    check()?;
                    fact("completed")?;
                    written = true;
                    return Ok(());
                }
                "delta" => {
                    trace.deltas += 1;
                    e["seq"] = json!(trace.deltas);
                }
                "final" if written => {
                    verify_writer(&owned, self.attempt, self.writer)?;
                    let path = owned.join("worker/layout.json");
                    verify(&open(&path, false)?, &path, AFTER)?;
                    check()?;
                }
                _ => return Err("受管事件错序".into()),
            }
            record(e, &trace.turn)
        };
        // 交出正文前向内核核对实际进程，未受保护时不发送。
        let mode = req.mode;
        let handoff = || -> Result<()> {
            check()?;
            if let provider::Mode::Native(n) = mode {
                let home = env::var_os("HOME").map(PathBuf::from);
                let temp = env::temp_dir();
                let mut places = vec![n.tree, temp.as_path()];
                places.extend(home.as_deref());
                n.guard.confirm(pid, &places)?;
            }
            check()
        };
        if self.provider == "codex" {
            provider::codex(req, reader, input, handoff, emit)
        } else {
            provider::claude(req, reader, input, handoff, emit)
        }
    }

    // 两家的工具事件已转成同一格式，这里只负责脱敏、截短和配对。上游不截短，否则跨过截断处的凭据认不出来。
    fn native_event(
        &self,
        owned: &Path,
        trace: &mut Trace,
        kind: &str,
        e: V,
        record: &dyn Fn(V, &str) -> Result<()>,
    ) -> Result<()> {
        use policy::redact::redact;
        if kind == "delta" {
            trace
                .text
                .rest
                .push_str(e["text"].as_str().ok_or("分片无效")?);
        }
        if kind == "output" {
            return trace.output(
                field(&e, "call", 128)?,
                e["text"].as_str().ok_or("工具输出无效")?,
            );
        }
        for part in trace.deltas(kind != "delta") {
            record(part, &trace.turn)?;
        }
        let next = match (kind, e["state"].as_str()) {
            ("delta", _) => return Ok(()),
            ("tool", Some("started")) => {
                let call = field(&e, "call", 128)?;
                let tool = field(&e, "tool", 128)?;
                let target = redact(e["target"].as_str().unwrap_or_default());
                let next = json!({"kind":"tool","call":call,"tool":tool,"target":head(&target, 400),"state":"started"});
                // 开始记录入库后才算打开，编号重复等被拒的调用不参与中断补记。
                record(next, &trace.turn)?;
                trace.open.push(Open::new(call, tool));
                return Ok(());
            }
            ("tool", Some(state @ ("completed" | "failed" | "denied"))) => {
                let call = field(&e, "call", 128)?;
                let at = trace
                    .open
                    .iter()
                    .position(|v| v.call == call)
                    .ok_or("工具缺开始记录或已有结果")?;
                let open = trace.open.remove(at);
                let tool = open.tool.clone();
                let output = e["output"]
                    .as_str()
                    .map_or_else(|| open.finish(), |v| tail(&redact(v)));
                json!({"kind":"tool","call":call,"tool":tool,"state":state,"output":output,"exit":e["exit"].as_i64()})
            }
            ("limit", _) => {
                trace.limits += 1;
                json!({"kind":"limit","n":trace.limits,"source":field(&e, "source", 20)?,"call":e["call"],
                    "text":head(&redact(e["text"].as_str().ok_or("限制说明无效")?), 1000)})
            }
            ("final", _) => {
                for part in trace.unfinished() {
                    record(part, &trace.turn)?;
                }
                verify_writer(owned, self.attempt, self.writer)?;
                let text = redact(field(&e, "text", 120000)?);
                let mut shown = head(&text, 16000);
                if shown.len() < text.len() {
                    shown += "\n（终稿过长，只保留开头）";
                }
                json!({"kind":"final","text":shown,"usage":e["usage"]})
            }
            _ => return Err("受管事件错序".into()),
        };
        record(next, &trace.turn)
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
    // 凭据跨过每一处长度上限。对象、限制、输出和失败原因都要先看完整内容再截短。
    #[test]
    fn credentials_across_cuts_stay_hidden() -> Result<()> {
        let word = "hunter";
        let cross = |cut: usize| {
            let filler = "x ".repeat((cut - 80) / 2);
            format!("{filler}https://me:{}@host.dev/a", word.repeat(20))
        };
        let tree = env::temp_dir();
        let guard = guard::Guard::new("test")?;
        let request = || provider::Request {
            dispatch: None,
            mode: provider::Mode::Native(provider::Native {
                guard: &guard,
                tree: &tree,
                resume: None,
            }),
            model: "fixture",
            prompt: "正文",
            dir: &tree,
        };
        let turn = ManagedTurn {
            root: &tree,
            native: true,
            resume: None,
            project: "",
            session: "",
            message: "",
            revision: 1,
            intent: "",
            provider: "",
            model: "",
            attempt: "",
            writer: "",
            control: 0,
            expires: 0,
            authorize: &|_, _| Ok(()),
        };
        for cut in [400, 600, 1000, 2000, SHOWN] {
            let text = cross(cut);
            let at = json!({"threadId":"t","turnId":"r"});
            let item = |method: &str, status: &str| {
                let mut p = at.clone();
                p["item"] = json!({"type":"commandExecution","id":"c","command":text,"status":status,"aggregatedOutput":text});
                json!({"method":method,"params":p})
            };
            let codex = [
                json!({"id":1,"result":{}}),
                json!({"id":2,"result":{"thread":{"id":"t"},"modelProvider":"openai","model":"fixture","approvalPolicy":"never","sandbox":{"type":"dangerFullAccess"}}}),
                json!({"id":3,"result":{"turn":{"id":"r"}}}),
                item("item/started", "inProgress"),
                item("item/completed", "declined"),
                json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"r","status":"failed","error":{"message":text}}}}),
            ];
            let claude = [
                json!({"kind":"ready"}),
                json!({"kind":"accepted","turn":"r","model":"fixture"}),
                json!({"kind":"tool","turn":"r","call":"c","tool":"Bash","target":text,"state":"started"}),
                json!({"kind":"limit","turn":"r","call":"c","text":text}),
                json!({"kind":"tool","turn":"r","call":"c","tool":"Bash","state":"denied","output":text}),
                json!({"kind":"failed","turn":"r","text":text}),
            ];
            for (name, frames) in [("codex", &codex), ("claude", &claude)] {
                let input = frames.iter().map(|v| format!("{v}\n")).collect::<String>();
                let saved = std::cell::RefCell::new(Vec::new());
                let record = |e: V, _: &str| -> Result<()> {
                    saved.borrow_mut().push(e);
                    Ok(())
                };
                let mut trace = Trace::default();
                let emit = |e: V| -> Result<()> {
                    let kind = e["kind"].as_str().unwrap_or_default().to_owned();
                    if kind == "accepted" {
                        return Ok(());
                    }
                    turn.native_event(&tree, &mut trace, &kind, e, &record)
                };
                let mut out = Vec::new();
                let result = if name == "codex" {
                    provider::codex(request(), input.as_bytes(), &mut out, || Ok(()), emit)
                } else {
                    provider::claude(request(), input.as_bytes(), &mut out, || Ok(()), emit)
                };
                let reason = stopped(result.unwrap_err()).to_string();
                assert!(reason.contains("回合未完成"), "{name} {reason}");
                let saved = saved.into_inner();
                assert_eq!(saved.len(), 3, "{name} {saved:?}");
                for shown in saved.iter().map(V::to_string).chain([reason]) {
                    assert!(!shown.contains(word), "{name} {cut} {shown}");
                    assert!(cut > 400 || shown.contains("【已隐去】"), "{name} {shown}");
                }
            }
        }
        Ok(())
    }
    // 没有汇总结果时用收到的分片。很长的输出只留结尾，凭据和私钥被分片拆开也不能露出后半段。
    #[test]
    fn long_output_is_hidden_before_it_is_cut() -> Result<()> {
        let word = "hunter";
        let edge = |side: &str| format!("-----{side} PRIVATE KEY{}", "-".repeat(5));
        for (text, end) in [
            (
                format!("https://me:{}@host.dev/a\n", word.repeat(20)),
                "https://【已隐去】@host.dev/a\n",
            ),
            (
                format!(
                    "{}\n{}{}\n完成",
                    edge("BEGIN"),
                    format!("{word}\n").repeat(200_000),
                    edge("END")
                ),
                "完成",
            ),
        ] {
            let mut trace = Trace::default();
            trace.open.push(Open::new("c", "Bash"));
            let text: Vec<char> = text.chars().collect();
            for part in text.chunks(if text.len() > 1000 { 8191 } else { 50 }) {
                trace.output("c", &part.iter().collect::<String>())?;
            }
            let shown = trace.unfinished();
            let shown = shown[0]["output"].as_str().ok_or("缺输出")?;
            assert!(!shown.contains(word) && shown.ends_with(end), "{shown}");
            assert!(shown.chars().count() <= SHOWN);
        }
        Ok(())
    }
    #[test]
    fn only_current_writer_once() -> Result<()> {
        let attempt = id();
        let root = Temp(test_dir().join(&attempt));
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
            let root = Temp(test_dir().join(&attempt));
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
