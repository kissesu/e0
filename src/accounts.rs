// 账号查询只返回显示字段。登录绑定和派发前核验分别由 login 与 dispatch 处理。
use super::*;
pub mod claude;
pub mod dispatch;
mod login;
pub use login::Login;
#[cfg(test)]
pub(crate) use login::sign_in;
use std::{
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    time::Instant,
};

// 预览窗口只接受订阅内用量。账号查询只提供展示信息，不能充当发送证明。
pub fn subscription_block(provider: &str) -> Option<&'static str> {
    if matches!(provider, "codex" | "claude") || env::args().nth(2).as_deref() != Some("--preview")
    {
        return None;
    }
    Some("未知供应商，未发送")
}

type Reply = mpsc::SyncSender<(UnixStream, V)>;
struct Job {
    socket: UnixStream,
    deadline: Instant,
    stop: [mpsc::Receiver<()>; 3],
}
pub struct Queries {
    queue: mpsc::SyncSender<Job>,
    worker: thread::JoinHandle<()>,
    replies: Reply,
    active: Option<(V, V, [mpsc::Sender<()>; 3])>,
}
impl Queries {
    pub fn new(replies: Reply, root: PathBuf) -> Self {
        let (queue, rx) = mpsc::sync_channel::<Job>(1);
        let out = replies.clone();
        let worker = thread::spawn(move || {
            for job in rx {
                let [a, b, c] = job.stop;
                let data = thread::scope(|scope| {
                    let codex = scope.spawn(move || query("codex", a, job.deadline));
                    let app = root.join("codex-account").exists().then(|| {
                        scope.spawn(|| bound_status(&root, c, job.deadline).unwrap_or_default())
                    });
                    let claude = if claude::synthetic() {
                        V::Null
                    } else {
                        query("claude", b, job.deadline)
                    };
                    let mut data =
                        json!({"codex":codex.join().unwrap_or_default(),"claude":claude});
                    if dispatch::uses_cli(&root) {
                        data["codexSource"] = json!("cli");
                    }
                    if claude::synthetic() {
                        data.as_object_mut()
                            .unwrap()
                            .extend(claude::status(&root).as_object().unwrap().clone());
                    }
                    if let Some(worker) = app {
                        data["e0Codex"] = worker.join().unwrap_or_default();
                    }
                    data
                });
                let _ = out.try_send((job.socket, json!({"ok":true,"data":data})));
            }
        });
        Self {
            queue,
            worker,
            replies,
            active: None,
        }
    }
    pub fn start(&mut self, socket: UnixStream, v: &V) {
        let (a, x) = mpsc::channel();
        let (b, y) = mpsc::channel();
        let (d, z) = mpsc::channel();
        let job = Job {
            socket,
            deadline: Instant::now()
                + Duration::from_secs(if dispatch::preview() { 10 } else { 3 }),
            stop: [x, y, z],
        };
        match self.queue.try_send(job) {
            Ok(()) => {
                self.active = Some((v["project"].clone(), v["body"]["ticket"].clone(), [a, b, d]))
            }
            Err(e) => {
                let job = match e {
                    mpsc::TrySendError::Full(j) | mpsc::TrySendError::Disconnected(j) => j,
                };
                let _ = self
                    .replies
                    .try_send((job.socket, json!({"ok":false,"error":"查询繁忙"})));
            }
        }
    }
    pub fn shutdown(self) {
        drop(self.active);
        drop(self.queue);
        let _ = self.worker.join();
    }
    pub fn cancel(&mut self, v: &V) {
        if self
            .active
            .as_ref()
            .is_some_and(|(p, t, _)| p == &v["project"] && t == &v["body"]["ticket"])
        {
            self.active = None;
        }
    }
}

pub fn username() -> Result<String> {
    let mut record = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut found = std::ptr::null_mut();
    let mut buf = vec![0u8; 16384];
    // getpwuid_r 的结果引用调用者缓冲区，离开作用域前复制用户名。
    unsafe {
        let uid = libc::geteuid();
        if libc::getpwuid_r(
            uid,
            record.as_mut_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut found,
        ) != 0
            || found.is_null()
            || (*found).pw_uid != uid
            || (*found).pw_name.is_null()
        {
            return Err(claude::LOGIN.into());
        }
        let name = std::ffi::CStr::from_ptr((*found).pw_name).to_str()?;
        if name.trim().is_empty() {
            return Err(claude::LOGIN.into());
        }
        Ok(name.to_owned())
    }
}

fn program(name: &str) -> Result<Command> {
    let mut cmd = if name == "codex" {
        provider::command(name, "", provider::Mode::Analysis)?
    } else {
        let mut c = Command::new(provider::native("claude")?);
        c.args(["auth", "status", "--json"]);
        c
    };
    let home = PathBuf::from(env::var_os("HOME").ok_or("缺少用户目录")?).canonicalize()?;
    if cfg!(test) || env::args().nth(2).as_deref() != Some("--preview") {
        let tmp = env::temp_dir().canonicalize()?;
        let path = Path::new(cmd.get_program());
        let mut magic = [0; 2];
        fs::File::open(path)?.read_exact(&mut magic)?;
        if !home.starts_with(&tmp) || home == tmp || !path.starts_with(&tmp) || &magic != b"#!" {
            return Err("仅限临时目录夹具".into());
        }
    }
    cmd.env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .current_dir("/");
    if name == "claude" {
        cmd.env("USER", username()?);
    }
    Ok(cmd)
}

// 讨论使用 e0 单独登录的 Codex 账号目录。
pub(crate) fn app_home(command: &mut Command, root: &Path) -> Result<()> {
    login::configure(command, root)
}

// 账号查询在已校验的连接线程执行，避免网络等待占住业务库写者。
pub(crate) fn cli_identity() -> Result<String> {
    let (_cancel, stop) = mpsc::channel();
    Ok(format!("cli:{}", cli_query(stop)?.1))
}
// Codex 已明确回答，但登录方式是 API Key 等，不是 ChatGPT。
const OTHER_LOGIN: &str = "非 ChatGPT 账号";
// 返回可展示的状态和身份指纹。明确未登录或不是 ChatGPT 登录，与没有得到回答分开说明。
fn cli_query(stop: mpsc::Receiver<()>) -> Result<(V, String)> {
    let (send, receive) = mpsc::channel();
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = run_query(program("codex")?, true, stop, deadline, Some(send)).map_err(|e| {
        match e.to_string().as_str() {
            OTHER_LOGIN => dispatch::CLI_LOGIN,
            // 例如用户配置中有当前版本不再支持的设置，与网络无关。
            dispatch::UNSTARTED => dispatch::UNSTARTED,
            _ => dispatch::UNVERIFIED,
        }
    })?;
    if status["login"] != true {
        return Err(dispatch::CLI_LOGIN.into());
    }
    let identity = receive.try_recv().map_err(|_| dispatch::UNVERIFIED)?;
    Ok((status, identity))
}

fn query(name: &str, stop: mpsc::Receiver<()>, deadline: Instant) -> V {
    program(name)
        .and_then(|cmd| run(cmd, name == "codex", stop, deadline))
        .unwrap_or_default()
}

pub(crate) fn bound_status(root: &Path, stop: mpsc::Receiver<()>, deadline: Instant) -> Result<V> {
    let before = dispatch::pin(root);
    let (tx, rx) = mpsc::channel();
    let status = run_query(login::app_program(root)?, true, stop, deadline, Some(tx))?;
    if status["login"] == true {
        let observed = rx.try_recv()?;
        if before.as_ref() != Some(&observed) || dispatch::pin(root).as_ref() != Some(&observed) {
            return Err(dispatch::LOGIN.into());
        }
    }
    Ok(status)
}

fn run(command: Command, codex: bool, stop: mpsc::Receiver<()>, deadline: Instant) -> Result<V> {
    run_query(command, codex, stop, deadline, None)
}
fn run_query(
    mut command: Command,
    codex: bool,
    stop: mpsc::Receiver<()>,
    deadline: Instant,
    pin: Option<mpsc::Sender<String>>,
) -> Result<V> {
    let check = || -> Result<()> {
        if Instant::now() >= deadline || stop.try_recv() != Err(mpsc::TryRecvError::Empty) {
            return Err("已取消或超时".into());
        }
        Ok(())
    };
    check()?;
    let mut child = command
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = if codex {
            exchange_bound(input, output, || json!(id()), pin)
        } else {
            drop(input);
            read_claude_bound(output, pin)
        };
        let _ = tx.send(result.map_err(|e| e.to_string()));
    });
    let result = (|| -> Result<V> {
        loop {
            check()?;
            match rx.recv_timeout(Duration::from_millis(30)) {
                Ok(Ok(value)) => {
                    if !codex {
                        loop {
                            check()?;
                            if let Some(status) = child.try_wait()? {
                                if !(status.success()
                                    || status.code() == Some(1) && value["login"] == false)
                                {
                                    return Err("登录查询失败".into());
                                }
                                break;
                            }
                            thread::sleep(Duration::from_millis(10));
                        }
                    }
                    return Ok(value);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Ok(Err(e)) if e == OTHER_LOGIN || e == dispatch::UNSTARTED => return Err(e.into()),
                _ => return Err("账号响应无效".into()),
            }
        }
    })();
    if child.try_wait()?.is_none() {
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        child.wait()?;
    }
    result
}

const LIMIT: u64 = 65536;
#[cfg(test)]
fn read_claude(output: impl Read) -> Result<V> {
    read_claude_bound(output, None)
}
fn read_claude_bound(output: impl Read, pin: Option<mpsc::Sender<String>>) -> Result<V> {
    let mut bytes = Vec::new();
    output.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err("输出超限".into());
    }
    let v: V = serde_json::from_slice(&bytes)?;
    if let Some(tx) = pin {
        tx.send(claude::native_identity(&v)?)?;
    }
    let mut status = match (v["loggedIn"].as_bool(), v["authMethod"].as_str()) {
        (Some(false), None | Some("none")) => json!({"login":false}),
        (
            Some(true),
            Some("claude.ai" | "console" | "api_key" | "bedrock" | "vertex" | "foundry"),
        ) => json!({"login":true,"method":v["authMethod"],"plan":plan(&v["subscriptionType"])}),
        _ => return Err("无法确认登录类型".into()),
    };
    if claude::native()
        && let Ok(account) = claude::native_identity(&v)
    {
        status["binding"] = json!(&account[..12]);
    }
    Ok(status)
}
fn plan(v: &V) -> Option<&str> {
    v.as_str().filter(|s| {
        matches!(
            *s,
            "free"
                | "go"
                | "pro"
                | "plus"
                | "max"
                | "team"
                | "business"
                | "enterprise"
                | "edu"
                | "prolite"
        )
    })
}
fn window(v: &V) -> V {
    json!({"used":v["usedPercent"].as_f64().filter(|n|(0.0..=100.).contains(n)),
 "minutes":v["windowDurationMins"].as_u64().filter(|n|(1..=525600).contains(n)),
 "reset":v["resetsAt"].as_u64().filter(|n|(1..=253402300799).contains(n))})
}
fn init_params() -> V {
    json!({"clientInfo":{"name":"e0_preview","title":"e0","version":"2.0.0"},"capabilities":{"experimentalApi":false}})
}
pub(super) fn check_init(init: &V) -> Result<()> {
    if !init["userAgent"].as_str().is_some_and(|s| {
        s.starts_with("codex_cli_rs/") || s.starts_with("codex/") || s.starts_with("e0_preview/")
    }) {
        return Err("程序身份错误".into());
    }
    Ok(())
}
#[cfg(test)]
fn exchange(input: impl Write, output: impl Read, next_id: impl FnMut() -> V) -> Result<V> {
    exchange_bound(input, output, next_id, None)
}
// 只消费已知的异步状态通知和配置警告。带 id 的请求及异常帧交给原 RPC 校验拒绝。
pub fn response(mut next: impl FnMut() -> Result<V>) -> Result<V> {
    let mut states = 0;
    for _ in 0..=64 {
        let v = next()?;
        match v["method"].as_str() {
            Some("remoteControl/status/changed" | "account/updated") => states += 1,
            // 用户或仓库的配置有问题时发出，数量随配置而定，不影响账号和额度。
            Some("configWarning" | "deprecationNotice") => {}
            _ => return Ok(v),
        }
        if states > 8 {
            break;
        }
        if !v["params"].is_object()
            || ["id", "result", "error"]
                .iter()
                .any(|k| v.get(*k).is_some())
        {
            return Err("账号通知格式异常".into());
        }
    }
    Err("账号通知过多".into())
}

fn exchange_bound(
    mut input: impl Write,
    output: impl Read,
    mut next_id: impl FnMut() -> V,
    pin: Option<mpsc::Sender<String>>,
) -> Result<V> {
    let mut reader = BufReader::new(output.take(LIMIT));
    let mut initialized = false;
    let mut request = |method: &str, params: V| -> Result<V> {
        let id = next_id();
        if method == "account/read" && !initialized {
            initialized = true;
            provider::write_frame(&mut input, json!({"method":"initialized","params":{}}))?;
        }
        provider::write_frame(&mut input, json!({"id":id,"method":method,"params":params}))?;
        let mut v = response(|| provider::frame(&mut reader))?;
        if method == "account/rateLimits/read"
            && v["id"] == id
            && v["error"]["code"].is_i64()
            && v.get("result").is_none()
            && v.get("method").is_none()
        {
            return Ok(V::Null);
        }
        if v["id"] != id
            || v.get("method").is_some()
            || v.get("error").is_some()
            || !v["result"].is_object()
        {
            return Err("响应不匹配".into());
        }
        Ok(v["result"].take())
    };
    // 还没有应答就退出，是程序没有启动成功，不是没有查到。
    let init = request("initialize", init_params()).map_err(|e| {
        if provider::broken(e.as_ref()) {
            dispatch::UNSTARTED.into()
        } else {
            e
        }
    })?;
    check_init(&init)?;
    let account = request("account/read", json!({"refreshToken":false}))?;
    if account.get("account") == Some(&V::Null) {
        return Ok(json!({"login":false}));
    }
    let a = &account["account"];
    match a["type"].as_str() {
        Some("chatgpt") => {}
        Some(_) => return Err(OTHER_LOGIN.into()),
        None => return Err("账号类型缺失".into()),
    }
    let result = request("account/rateLimits/read", json!({}))?;
    let identity = dispatch::identity(a, &result).ok_or(dispatch::LOGIN)?;
    let limits = if result.is_null() {
        &V::Null
    } else {
        dispatch::codex_limits(&result)?
    };
    if !limits["planType"].is_null() && limits["planType"] != a["planType"] {
        return Err("额度身份不匹配".into());
    }
    if request("account/read", json!({"refreshToken":false}))?["account"] != *a {
        return Err(dispatch::LOGIN.into());
    }
    if let Some(tx) = pin {
        tx.send(identity)?;
    }
    Ok(
        json!({"login":true,"plan":plan(&a["planType"]),"primary":window(&limits["primary"]),"secondary":window(&limits["secondary"])}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read_codex(input: impl Write, output: impl Read) -> Result<V> {
        let mut i = 0;
        exchange(input, output, || {
            i += 1;
            json!(i)
        })
    }
    const FRAMES: &str = r#"{"id":1,"result":{"userAgent":"codex_cli_rs/0.179.0"}}
{"id":2,"result":{"account":{"type":"chatgpt","email":"private","planType":"plus"}}}
{"id":3,"result":{"rateLimits":{"limitId":"codex","planType":"plus","primary":{"usedPercent":0,"windowDurationMins":300,"resetsAt":1900000000},"credits":{"balance":"private"}}}}
"#;

    const LAST: &str = r#"{"id":4,"result":{"account":{"type":"chatgpt","email":"private","planType":"plus"}}}
"#;

    #[test]
    fn codex_identity() {
        let a = json!({"type":"chatgpt","email":"mock@invalid","planType":"prolite"});
        let mut explicit = a.clone();
        explicit["accountId"] = json!("offline");
        let quota = json!({"accountId":"offline","ordinaryUsageAllowed":true});
        let pin = dispatch::identity(&explicit, &quota).unwrap();
        assert_eq!(dispatch::identity(&a, &quota), Some(pin.clone()));
        assert_ne!(
            dispatch::identity(&a, &json!({"accountId":"changed"})),
            Some(pin)
        );
        assert_eq!(
            dispatch::identity(&explicit, &json!({"accountId":"changed"})),
            None
        );
        for id in [V::Null, json!(1), json!(" ")] {
            assert_eq!(dispatch::identity(&a, &json!({"accountId":id})), None);
        }
    }

    #[test]
    fn codex_notices() -> Result<()> {
        let notice = json!({"method":"account/updated","emittedAtMs":124,"params":{"authMode":"chatgpt","planType":"prolite"}});
        let remote = json!({"method":"remoteControl/status/changed","emittedAtMs":123,"params":{"status":"disabled"}});
        let replay = |events: String| {
            let limits = json!({"limitId":"codex","planType":"prolite","primary":{"usedPercent":85,"windowDurationMins":10080,"resetsAt":now()/1000+900},"secondary":null,"spendControlReached":false,"rateLimitReachedType":null});
            let result = json!({"ordinaryUsageAllowed":true,"accountId":"offline","rateLimits":limits,"rateLimitsByLimitId":{"codex":limits}});
            let account = json!({"account":{"type":"chatgpt","email":"mock@invalid","planType":"prolite","accountId":"offline"}});
            let data = format!(
                "{}\n{events}{}\n{}\n{}\n",
                FRAMES.lines().next().unwrap(),
                json!({"id":2,"result":account}),
                json!({"id":3,"result":result}),
                json!({"id":4,"result":account})
            );
            read_codex(Vec::new(), data.as_bytes())
        };
        let warning =
            json!({"method":"configWarning","params":{"summary":"配置无效","details":null}});
        let warnings = format!("{warning}\n").repeat(12);
        let status = replay(format!("{remote}\n{warnings}{notice}\n"))?;
        assert_eq!(status["plan"], "prolite");
        assert_eq!(status["primary"]["minutes"], 10080);
        for key in ["id", "result", "error"] {
            let mut bad = notice.clone();
            bad[key] = V::Null;
            assert!(replay(format!("{bad}\n")).is_err());
        }
        for bad in [
            format!("{notice}\n").repeat(9),
            format!(
                "{remote}\n{}",
                r#"{"method":"unknown","params":{}}
"#
            ),
            format!("{remote}\n{}\n", json!({"id":9,"result":{}})),
        ] {
            assert!(replay(bad).is_err());
        }
        Ok(())
    }
    #[test]
    fn r7_reject_mixed_quota() {
        for bad in [
            FRAMES.replace(
                r#""rateLimits":"#,
                r#""rateLimitsByLimitId":{"codex":{}},"rateLimits":"#,
            ) + LAST,
            FRAMES.to_owned()
                + r#"{"id":4,"result":{"account":{"type":"chatgpt","email":"other","planType":"plus"}}}"#,
        ] {
            assert!(read_codex(Vec::new(), bad.as_bytes()).is_err());
        }
    }

    #[test]
    fn protocol_and_redaction() -> Result<()> {
        let mut input = vec![];
        let v = read_codex(&mut input, (FRAMES.to_owned() + LAST).as_bytes())?;
        assert_eq!(
            v["primary"],
            json!({"used":0.0,"minutes":300,"reset":1900000000})
        );
        assert!(v["secondary"]["used"].is_null());
        assert!(!v.to_string().contains("private"));
        let calls: Vec<V> = String::from_utf8(input)?
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(calls.len(), 5);
        assert_eq!(
            calls[4],
            json!({"id":4,"method":"account/read","params":{"refreshToken":false}})
        );
        assert_eq!(calls[0]["method"], "initialize");
        assert_eq!(calls[1]["method"], "initialized");
        assert_eq!(
            calls[2],
            json!({"id":2,"method":"account/read","params":{"refreshToken":false}})
        );
        assert_eq!(
            calls[3],
            json!({"id":3,"method":"account/rateLimits/read","params":{}})
        );
        let v=read_claude(br#"{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"max","email":"private","sdk":true}"#.as_slice())?;
        assert_eq!(v, json!({"login":true,"method":"claude.ai","plan":"max"}));
        Ok(())
    }
    #[test]
    fn wrong_identity_replay_and_oversize() {
        assert!(exchange(Vec::new(), FRAMES.as_bytes(), || json!(id())).is_err());
        // 明确回答了其他登录方式，与回答无效分开。
        let read = |frames: String| {
            let result = read_codex(Vec::new(), (frames + LAST).as_bytes());
            result.unwrap_err().to_string()
        };
        assert_eq!(read(FRAMES.replace("chatgpt", "apiKey")), OTHER_LOGIN);
        assert_ne!(read(FRAMES.replace("\"chatgpt\"", "null")), OTHER_LOGIN);
        // 没有应答就退出，与应答之后中断分开。
        let cut = |data: &str| {
            read_codex(Vec::new(), data.as_bytes())
                .unwrap_err()
                .to_string()
        };
        assert_eq!(cut(""), dispatch::UNSTARTED);
        let first = format!("{}\n", FRAMES.lines().next().unwrap());
        assert_ne!(cut(&first), dispatch::UNSTARTED);
        for bad in [
            FRAMES.replace("chatgpt", "apiKey"),
            FRAMES.replace("codex_cli_rs", "foreign"),
            FRAMES.replace("\"codex\"", "\"other\""),
            FRAMES.replace("\"id\":3", "\"id\":2"),
            FRAMES.replace("\"id\":3", "\"method\":\"fake\",\"id\":3"),
            FRAMES.replace("private", &"x".repeat(65536)),
        ] {
            assert!(read_codex(Vec::new(), (bad + LAST).as_bytes()).is_err())
        }
        assert!(read_claude(br#"{"loggedIn":true,"authMethod":"fake"}"#.as_slice()).is_err());
        assert!(read_claude(vec![b' '; 65537].as_slice()).is_err());
    }
    #[test]
    fn no_account_or_quota_is_not_zero() -> Result<()> {
        let text = FRAMES.lines().take(2).collect::<Vec<_>>().join("\n") + "\n";
        let missing = text.clone() + "{\"id\":3,\"error\":{\"code\":-1}}\n";
        let v = read_codex(Vec::new(), (missing + LAST).as_bytes())?;
        assert_eq!(v["login"], true);
        assert!(v["primary"]["used"].is_null());
        let logout = FRAMES.lines().next().unwrap().to_string()
            + "\n{\"id\":2,\"result\":{\"account\":null}}\n";
        let mut input = vec![];
        assert_eq!(
            read_codex(&mut input, logout.as_bytes())?,
            json!({"login":false})
        );
        assert!(!String::from_utf8(input)?.contains("rateLimits"));
        Ok(())
    }
    #[test]
    fn process_deadline_and_cancel() {
        for cancel in [false, true] {
            let (tx, rx) = mpsc::channel();
            let mut cmd = Command::new("/bin/sleep");
            cmd.env_clear().arg("10");
            let start = Instant::now();
            if cancel {
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(60));
                    drop(tx);
                });
            }
            let limit = if cancel { 5_000 } else { 150 };
            assert!(run(cmd, false, rx, start + Duration::from_millis(limit)).is_err());
            assert!(start.elapsed() < Duration::from_secs(2));
        }
    }
    #[test]
    fn codex_interactive_fixture() -> Result<()> {
        let (_tx, rx) = mpsc::channel();
        let mut cmd = Command::new("/bin/sh");
        cmd.env_clear().arg("-c").arg(
            r#"
        reply(){
          IFS= read -r line || exit 1
          key=$(printf '%s' "$line" | /usr/bin/sed -E 's/.*"id":"([^"]+)".*/\1/')
          printf '{"id":"%s","result":%s}\n' "$key" "$1"
        }
        reply '{"userAgent":"e0_preview/2.0"}'
        IFS= read -r ready || exit 1
        reply '{"account":{"type":"chatgpt","planType":"plus","email":"private"}}'
        reply '{"rateLimits":{"limitId":"codex","primary":{"usedPercent":42}}}'
        reply '{"account":{"type":"chatgpt","planType":"plus","email":"private"}}'
        "#,
        );
        let result = run(cmd, true, rx, Instant::now() + Duration::from_secs(2))?;
        assert_eq!(result["primary"]["used"], 42.0);
        Ok(())
    }
    #[test]
    fn status_process_exit_checked() -> Result<()> {
        for exit in [0, 1] {
            let (_tx, rx) = mpsc::channel();
            let mut cmd = Command::new("/bin/sh");
            cmd.env_clear().arg("-c").arg(format!(
                "echo '{{\"loggedIn\":true,\"authMethod\":\"claude.ai\"}}'; exit {exit}"
            ));
            assert_eq!(
                run(cmd, false, rx, Instant::now() + Duration::from_secs(1)).is_ok(),
                exit == 0
            );
        }
        Ok(())
    }
}
