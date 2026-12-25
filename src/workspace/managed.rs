// 受管回合。普通任务由两家官方客户端在独占工作树内执行，整个进程树受系统保护约束。
use super::*;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::time::Instant;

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

// 仅供 Rust 宿主构造。授权回调必须绑定本次交接、尝试及写者，不能由供应商提供。
pub struct ManagedTurn<'a> {
    pub root: &'a Path,
    // 本次尝试上一回合的会话，仅同一供应商和模型可续接。
    pub resume: Option<&'a str>,
    pub prior: provider::Prior<'a>,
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
    // 租约到期时间。供应商仍有进展时由 extend 延长，长任务不会因总时长被中断。
    pub expires: Cell<i64>,
    pub extend: &'a dyn Fn(&Db) -> Result<i64>,
    pub authorize: &'a dyn Fn(&Db, &ManagedTurn<'_>) -> Result<()>,
}

// 长时间没有新记录时写一次心跳，说明正在进行哪一步。
const BEAT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 60 });
struct Pulse {
    start: Instant,
    // 上次写入记录、收到供应商消息和延长租约的时间。
    shown: Cell<Instant>,
    heard: Cell<Instant>,
    renewed: Cell<Instant>,
    note: RefCell<String>,
    doing: RefCell<Vec<(String, String, Instant)>>,
}
fn span(time: Duration) -> String {
    match time.as_secs() {
        n @ 0..60 => format!("{n} 秒"),
        n => format!("{} 分钟", n / 60),
    }
}
impl Pulse {
    fn new() -> Self {
        let start = Instant::now();
        Self {
            start,
            shown: start.into(),
            heard: start.into(),
            renewed: start.into(),
            note: RefCell::default(),
            doing: RefCell::default(),
        }
    }
    // 收到供应商的任何消息都算进展。
    fn hear(&self, note: &str) {
        self.heard.set(Instant::now());
        *self.note.borrow_mut() = note.to_owned();
    }
    fn step(&self, e: &V) {
        let call = e["call"].as_str().unwrap_or_default();
        let mut doing = self.doing.borrow_mut();
        if e["state"] == "started" {
            let target = policy::redact::redact(e["target"].as_str().unwrap_or_default());
            let target = head(target.lines().next().unwrap_or_default(), 80);
            let name = format!("{} · {target}", e["tool"].as_str().unwrap_or_default());
            doing.push((call.into(), name, Instant::now()));
        } else {
            doing.retain(|v| v.0 != call);
        }
    }
    fn text(&self, provider: &str) -> String {
        let note = self.note.borrow();
        let now = if !note.is_empty() {
            head(&policy::redact::redact(&note), 200)
        } else if let Some((_, name, since)) = self.doing.borrow().last() {
            format!("仍在运行 {name} · 已 {}", span(since.elapsed()))
        } else {
            let who = if provider == "codex" {
                "Codex"
            } else {
                "Claude"
            };
            format!(
                "正在等待 {who} 回应 · 已 {}",
                span(self.heard.get().elapsed())
            )
        };
        format!("{now} · 本次执行共 {}", span(self.start.elapsed()))
    }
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
    // 正文即将交给的会话。收不到接收回执时随中断原因保存，之后可回到同一会话。
    thread: String,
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
        // 先看本人是否已停止，避免暂停后读到的控制状态被当成许可失效。
        (self.authorize)(db, self)?;
        policy::require(db)?;
        let (rev, paused) = board::control(db, self.project)?;
        if paused
            || rev != self.control
            || self.expires.get() <= now()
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
        Ok(())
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
        // 数据目录在服务启动时已核对，普通窗口和隔离实例走同一条路径。
        if self.writer.trim().is_empty()
            || uuid::Uuid::parse_str(self.attempt)?.to_string() != self.attempt
        {
            return Err("缺少尝试或写者".into());
        }
        analysis::selection(&json!({"model":self.model,"provider":self.provider}))?;
        let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
        let claimed=tx.execute(
            "update intent set action='sendManaged' where intent_id=? and action='handoff' and outcome='pending'",
            [self.intent],
        )?;
        if claimed != 1 {
            return Err("交接已消费".into());
        }
        self.check(&tx)?;
        let (controller, _, _) = session::binding(&tx, self.project, self.session)?;
        let task = controller.split(':').nth(1).ok_or("任务缺失")?.to_owned();
        let prompt = session::prompt(
            &tx,
            self.root,
            self.project,
            self.session,
            self.message,
            self.revision,
        )?;
        tx.commit()?;
        Ok((task, prompt))
    }

    pub fn run(&self, db: &Db) -> Result<()> {
        let (task, prompt) = self.claim(db)?;
        let dir = self.root.join(format!("managed-{}", id()));
        let owned = self.root.join(self.attempt);
        let tree = owned.join("worker");
        // 只要仍有进展就不限总时长，本人可随时停止。
        let check = || self.check(db);
        let pulse = Pulse::new();
        let mut trace = Trace::default();
        let mut run = || -> Result<()> {
            let guard = guard::Guard::new(self.attempt).map_err(stopped)?;
            self.take_over(db, &owned)?;
            let mode = provider::Mode::Native(provider::Native {
                guard: &guard,
                tree: &tree,
                resume: self.resume,
                prior: self.prior,
            });
            if self.provider == "codex" && accounts::dispatch::uses_cli(self.root) {
                accounts::dispatch::attach(db, self.project, self.message, &check)
                    .map_err(stopped)?;
            }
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
            let watch = dispatch
                .as_ref()
                .and_then(accounts::dispatch::Dispatch::watch);
            let live = || -> Result<()> {
                check()?;
                if let Some(watch) = &watch {
                    watch.check()?;
                }
                if pulse.shown.get().elapsed() >= BEAT {
                    pulse.shown.set(Instant::now());
                    let text = pulse.text(self.provider);
                    session::beat(db, self.project, &task, self.message, &text)?;
                }
                Ok(())
            };
            let result = (|| {
                let reader =
                    BufReader::new(Pipe::new(child.stdout.take().ok_or("缺输出")?, &live)?);
                let input = Pipe::new(child.stdin.take().ok_or("缺输入")?, &live)?;
                let request = provider::Request {
                    dispatch: dispatch.as_ref(),
                    mode,
                    model: self.model,
                    prompt: &prompt,
                    dir: &dir,
                };
                self.exchange(db, &task, request, pid, (&mut trace, &pulse), reader, input)
            })();
            // 先终止独立进程组，再收割组长，避免遗漏仍持有管道的后代。
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
            let _ = child.kill();
            child.wait()?;
            // 工具可能启动过脱离进程组的后台进程。全部退出后才能交还工作树。
            guard.stop()?;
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
                let mut event = json!({"kind":kind,"reason":head(&reason, 400)});
                if kind == "unknown" && !trace.thread.is_empty() {
                    event["thread"] = json!(trace.thread);
                }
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
        if session::event(tx, task, self.model, self.message, &state, &e)?["duplicate"] == true {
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
        (trace, pulse): (&mut Trace, &Pulse),
        reader: impl BufRead,
        input: impl Write,
    ) -> Result<()> {
        let owned = self.root.join(self.attempt);
        let record = |e: V, turn: &str| -> Result<()> {
            let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
            if e["kind"] != "tool" || e["state"] == "started" {
                self.check(&tx)?;
            }
            let accepted = e["kind"] == "accepted";
            self.fact(&tx, task, turn, e)?;
            pulse.shown.set(Instant::now());
            if accepted {
                tx.execute("insert into intent select ?1,i.receipt_id,'reworkReceived',r.expected_state,?2,'done'
                 from intent r join intent i on i.intent_id=?3 where r.action='rework' and r.target=?4 and r.outcome='pending'",
                 params![format!("received-{}",self.attempt),self.attempt,self.intent,task])?;
                tx.execute("update intent set outcome='done' where action='rework' and target=? and outcome='pending'",[task])?;
            }
            tx.commit()?;
            Ok(())
        };
        let check = || self.check(db);
        let emit = |e: V| -> Result<()> {
            check()?;
            let kind = e["kind"].as_str().unwrap_or_default().to_owned();
            pulse.hear(e["text"].as_str().filter(|_| kind == "alive").unwrap_or(""));
            if pulse.renewed.get().elapsed() >= BEAT {
                pulse.renewed.set(Instant::now());
                self.expires.set((self.extend)(db)?);
            }
            if kind == "alive" {
                return Ok(());
            }
            if kind == "thread" {
                trace.thread = field(&e, "thread", 200)?.to_owned();
                return Ok(());
            }
            if kind == "accepted" && trace.turn.is_empty() {
                trace.turn = field(&e, "turn", 200)?.to_owned();
                return record(e, &trace.turn);
            }
            if trace.turn.is_empty() {
                return Err("缺少接收回执".into());
            }
            if kind == "tool" {
                pulse.step(&e);
            }
            self.native_event(&owned, trace, &kind, e, &record)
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
            ("reconciled", _) => {
                let text = redact(e["text"].as_str().ok_or("对账结果无效")?);
                json!({"kind":"reconciled","text":head(&text, 1000)})
            }
            // 供应商报告的实际模型和未完成回合的用量，原样登记。
            ("model" | "usage", _) => e,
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
                prior: provider::Prior::default(),
            }),
            model: "fixture",
            prompt: "正文",
            dir: &tree,
        };
        let turn = ManagedTurn {
            root: &tree,
            resume: None,
            prior: provider::Prior::default(),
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
            expires: 0.into(),
            extend: &|_| Ok(0),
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
                json!({"id":2,"result":{"thread":{"id":"t"},"modelProvider":"openai","model":"fixture","approvalPolicy":"on-request","sandbox":{"type":"dangerFullAccess"}}}),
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
                    if matches!(kind.as_str(), "accepted" | "thread") {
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
}
