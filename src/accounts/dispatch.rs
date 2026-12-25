// 账号指纹只在宿主内使用。隔离替身与预览共用同一套交接检查。
use super::*;

pub const CLI_LOGIN: &str =
    "Codex 未发送。请核对本机 Codex CLI 的 ChatGPT 登录和订阅额度后重试。不会改用 API Key。";

// 以下两种没有交出正文，原因不在账号本身。
pub const UNVERIFIED: &str = "Codex 未发送。核对登录和额度时，官方程序没有给出有效回答，可能是网络中断或客户端异常。请检查网络后重试。";
pub const UNSTARTED: &str = "Codex 未发送。官方程序没有启动成功或提前退出，可能是 Codex 配置中有当前版本不支持的设置。请在终端运行 codex 查看原因，处理后重试。";

// 以下发生在执行途中。工作树和会话都保留，处理后可在原任务继续。
pub const RELOGIN: &str = "Codex 登录已失效、已退出或已更换账号，本次执行已停止，工作树已保留。请重新登录 Codex，再回到原任务继续。不会改用 API Key";
pub const SPENT: &str = "Codex 订阅额度已用尽或受到限流，本次执行已停止，工作树已保留。请等额度恢复后回到原任务继续。不会改用 API Key 或付费额度";
pub const CUT: &str =
    "Codex 连接中断，本次执行已停止，工作树已保留。不会自动重发，在原任务继续时先与 Codex 对账";
pub const LOST: &str = "Codex 连接在返回接收回执之前中断，无法确认本轮是否已被接收。不会自动重发，在原任务继续时先与 Codex 对账";
pub(crate) fn spent(reset: Option<i64>) -> String {
    claude::until(SPENT, reset)
}

pub fn preview() -> bool {
    env::args().nth(2).as_deref() == Some("--preview")
}

// 已明确选择应用专属账号的用户，换号或撤权后不能静默切到终端账号。
pub fn uses_cli(root: &Path) -> bool {
    (preview() || terminal_fixture())
        && matches!(root.join("codex-identity").symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
}

// 用例用临时用户目录中的替身核对本机登录，正式服务不含这个入口。
fn terminal_fixture() -> bool {
    cfg!(test)
        && env::var("E0_TEST_PROVIDER").as_deref() == Ok("codex")
        && env::var("E0_TEST_CODEX_NATIVE").as_deref() == Ok("1")
}

pub const LOGIN: &str = "Codex 未发送。请在设置中登录或更换 ChatGPT 账号，核对 e0 身份后重试。已禁止 API Key 回退，不使用 OPENAI_API_KEY。";
pub const PROVIDER: &str = "Codex 未发送。模型供应商缺失或不一致，请核对官方程序及所选模型后重试。";
const LIMIT: &str =
    "Codex 未发送。订阅用量窗口缺失、已过期、已变化或额度不足。请在设置查询额度，恢复后重试。";

// 只在身份和已声明窗口都可核实时报告耗尽。恢复时间统一为毫秒。
const FULL: &str = "订阅用量窗口已耗尽，未发送。预计恢复时间（毫秒）";
pub fn exhausted(reset: i64) -> Box<dyn std::error::Error> {
    format!("{FULL}{reset}").into()
}
pub fn reset_at(reason: &str) -> Option<i64> {
    reason.strip_prefix(FULL)?.parse().ok()
}
// 需要本人在官方客户端或设置中处理账号。前面可能带有所在步骤的说明。
pub fn signed_out(reason: &str) -> bool {
    let fixed = [
        LOGIN,
        CLI_LOGIN,
        RELOGIN,
        claude::LOGIN,
        claude::EXTRA,
        claude::COST,
        claude::RELOGIN,
    ];
    fixed.iter().any(|text| reason.contains(text))
}
// 账号正常，订阅额度不足或无法核实。
pub fn used_up(reason: &str) -> bool {
    let fixed = [
        FULL,
        LIMIT,
        SPENT,
        claude::EMPTY,
        claude::LIMIT,
        claude::SPENT,
    ];
    fixed.iter().any(|text| reason.contains(text))
}
pub fn blocked(reason: &str) -> bool {
    reset_at(reason).is_some()
        || guard::blocked(reason)
        || reason == provider::LIMITED
        || matches!(
            reason,
            LOGIN
                | CLI_LOGIN
                | LIMIT
                | PROVIDER
                | UNVERIFIED
                | UNSTARTED
                | claude::LOGIN
                | claude::RUNTIME
                | claude::SDK
                | claude::EXTRA
                | claude::COST
                | claude::EMPTY
                | claude::LIMIT
        )
}

// 0.179 的 account/read 可缺少账号 ID。登录和派发必须从同一来源组合指纹。
pub(super) fn identity(a: &V, result: &V) -> Option<String> {
    if a["type"] != "chatgpt" {
        return None;
    }
    let email = field(a, "email", 512).ok()?;
    let plan = field(a, "planType", 64).ok()?;
    let id = match (a.get("accountId"), result.get("accountId")) {
        (Some(x), Some(y)) if x != y => return None,
        (Some(x), _) | (_, Some(x)) => {
            let id = x.as_str()?;
            if id.trim().is_empty() || id.len() > 512 {
                return None;
            }
            x
        }
        (None, None) if result.get("ordinaryUsageAllowed").is_some() => return None,
        (None, None) => &V::Null,
    };
    Some(hash(json!([email, plan, id]).to_string()))
}

pub fn fixture(path: &Path, root: &Path, name: &str) -> Result<()> {
    let tmp = env::temp_dir().canonicalize()?;
    let mut magic = [0; 2];
    if !(env::args().nth(2).as_deref() == Some("--isolated")
        || cfg!(test) && env::var("E0_TEST_PROVIDER").as_deref() == Ok(name))
        || root.canonicalize()?.parent() != Some(&tmp)
        || !path.starts_with(&tmp)
        || path.parent() == Some(&tmp)
    {
        return Err(LOGIN.into());
    }
    fs::File::open(path)?.read_exact(&mut magic)?;
    if &magic != b"#!" {
        return Err(LOGIN.into());
    }
    Ok(())
}

pub fn pin(root: &Path) -> Option<String> {
    let file = root.join("codex-identity");
    let file = if file.exists() || env::args().nth(2).as_deref() == Some("--preview") {
        file
    } else {
        let path = provider::native("codex").ok()?;
        fixture(&path, root, "codex").ok()?;
        path.with_extension("identity")
    };
    let meta = file.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() != 64 {
        return None;
    }
    fs::read_to_string(file)
        .ok()
        .filter(|s| s.bytes().all(|c| c.is_ascii_hexdigit()))
}

pub fn bind(db: &Db, p: &str, turn: &str, pin: &str) -> Result<()> {
    db.execute("insert into blob select ?1,?2,?3,?4,0,'codex-identity',1 where exists(select 1 from turn t join session s using(session_id) where t.turn_id=?3 and s.project_id=?2 and s.recipient='codex') on conflict(blob_id) do nothing",
        params![format!("codex:{turn}"),p,turn,hash(format!("{turn}:{pin}"))])?;
    Ok(())
}

// 执行由服务派发，提交时没有读取本机登录。发送之前在执行线程读取并绑定，正式发送的进程再核对同一账号。
pub fn attach(db: &Db, p: &str, turn: &str, check: &dyn Fn() -> Result<()>) -> Result<()> {
    let (cancel, stop) = mpsc::channel();
    let query = thread::spawn(move || cli_query(stop).map_err(|e| e.to_string()));
    while !query.is_finished() {
        // 本人停止时提前返回，通道随之关闭，查询进程也会结束。
        check()?;
        thread::sleep(Duration::from_millis(20));
    }
    drop(cancel);
    let (status, identity) = query.join().map_err(|_| UNVERIFIED)??;
    if !measured(&status) {
        return Err(UNVERIFIED.into());
    }
    bind(db, p, turn, &format!("cli:{identity}"))
}
// 额度没有返回时，账号编号可能缺失，由此得到的身份不能用来比较。
fn measured(status: &V) -> bool {
    status["primary"]["used"].is_number()
}

// 同一响应若还列出分桶额度，两处必须指向同一个 Codex 窗口。
pub(super) fn codex_limits(result: &V) -> Result<&V> {
    let limits = &result["rateLimits"];
    let buckets = &result["rateLimitsByLimitId"];
    if limits["limitId"] != "codex" || (!buckets.is_null() && buckets["codex"] != *limits) {
        return Err(LIMIT.into());
    }
    Ok(limits)
}

// 0.179.0 的普通用量许可属于整次响应。旧版双窗口可缺省，分桶不能授予许可。
fn dispatch_limits<'a>(result: &'a V, account: &V) -> Result<&'a V> {
    let limits = codex_limits(result)?;
    let allowed = result.get("ordinaryUsageAllowed");
    if limits["planType"] != account["planType"]
        || allowed.is_some_and(|v| v != true)
        || limits
            .get("ordinaryUsageAllowed")
            .is_some_and(|v| v != true)
        || limits
            .get("spendControlReached")
            .is_some_and(|v| v != false)
        || (limits.get("secondary") == Some(&V::Null) && allowed != Some(&V::Bool(true)))
    {
        return Err(LIMIT.into());
    }
    Ok(limits)
}

#[derive(Clone)]
pub struct Dispatch {
    codex: bool,
    cli_turn: Option<String>,
    root: PathBuf,
    account: String,
}
impl Dispatch {
    pub fn subscription(root: &Path, account: String) -> Self {
        Self {
            codex: false,
            cli_turn: None,
            root: root.into(),
            account,
        }
    }
    // 仍是发出本次执行的那个登录。得不到回答时不下结论。
    pub fn standing(&self) -> Option<bool> {
        if self.codex {
            self.codex_standing()
        } else if claude::native() {
            claude::standing(&self.account)
        } else {
            Some(true)
        }
    }
    fn codex_standing(&self) -> Option<bool> {
        let command = if self.cli() {
            program("codex")
        } else if pin(&self.root).as_ref() != Some(&self.account) {
            return Some(false);
        } else {
            login::app_program(&self.root)
        };
        let (_cancel, stop) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = match run_query(command.ok()?, true, stop, deadline, Some(tx)) {
            Ok(status) => status,
            // 中途改用 API Key 等方式登录，已不是原来的账号。
            Err(e) if e.to_string() == OTHER_LOGIN => return Some(false),
            Err(_) => return None,
        };
        if status["login"] == false {
            return Some(false);
        }
        let identity = rx.try_recv().ok().filter(|_| measured(&status))?;
        Some(self.binding(identity) == self.account)
    }
    fn binding(&self, identity: String) -> String {
        match &self.cli_turn {
            Some(turn) => hash(format!("{turn}:cli:{identity}")),
            None => identity,
        }
    }
    // 执行可能持续数小时，期间定期核对。Codex 每次都要联网查询，间隔长一些。
    pub fn watch(&self) -> Option<claude::Watch> {
        let (seconds, reason) = if self.codex {
            (60, RELOGIN)
        } else if claude::native() {
            (30, claude::RELOGIN)
        } else {
            return None;
        };
        let dispatch = self.clone();
        Some(claude::Watch::start(seconds, reason, move || {
            dispatch.standing()
        }))
    }
    // 本机登录和 e0 单独登录的处理位置不同。
    pub fn login(&self) -> &'static str {
        if self.cli() { CLI_LOGIN } else { LOGIN }
    }
    pub fn check_claude_receipt(&self) -> Result<()> {
        if claude::native() && claude::current().ok().as_ref() != Some(&self.account) {
            return Err("Claude 已交接，账号已变化或无法核对，请核查原会话，勿重复发送".into());
        }
        Ok(())
    }

    pub fn check_claude(&self, model: &str, ready: &V) -> Result<()> {
        claude::check(&self.root, &self.account, model, ready)
    }

    pub fn cli(&self) -> bool {
        self.cli_turn.is_some()
    }

    pub fn prepare(
        db: &Db,
        root: &Path,
        turn: &str,
        mode: provider::Mode<'_>,
    ) -> Result<(Self, Command)> {
        let mut cmd = provider::command("codex", "", mode)?;
        let search = if matches!(mode, provider::Mode::Native(_)) {
            "web_search=\"live\""
        } else {
            "web_search=\"disabled\""
        };
        if env::args().nth(2).as_deref() != Some("--preview") {
            fixture(&provider::native("codex")?, root, "codex")?;
        }
        cmd.env_clear().env("PATH", "/usr/bin:/bin");
        if uses_cli(root) {
            let digest: String = db.query_row(
                "select digest from blob where blob_id=? and owner_ref=? and kind='codex-identity'",
                params![format!("codex:{turn}"), turn],
                |r| r.get(0),
            )?;
            let home = PathBuf::from(env::var_os("HOME").ok_or(CLI_LOGIN)?).canonicalize()?;
            cmd.env("CODEX_HOME", home.join(".codex")).args([
                "--disable",
                "memories",
                "--disable",
                "multi_agent",
                "--disable",
                "multi_agent_v2",
                "-c",
                "model_provider=\"openai\"",
                "-c",
                "forced_login_method=\"chatgpt\"",
                "-c",
                "notify=[]",
                "-c",
                "project_doc_max_bytes=0",
                "-c",
                search,
                "-c",
                "skills.bundled.enabled=false",
            ]);
            return Ok((
                Self {
                    codex: true,
                    root: root.into(),
                    account: digest,
                    cli_turn: Some(turn.to_owned()),
                },
                cmd,
            ));
        }
        let account = pin(root).ok_or(LOGIN)?;
        if !db.prepare("select 1 from blob where blob_id=? and owner_ref=? and kind='codex-identity' and digest=?")?.exists(params![format!("codex:{turn}"),turn,hash(format!("{turn}:{account}"))])? {
            return Err(LOGIN.into());
        }
        login::configure(&mut cmd, root)?;
        let home = root.join("codex-account");
        for item in [
            "config.toml",
            "AGENTS.md",
            "AGENTS.override.md",
            "hooks.json",
            "skills",
            "plugins",
            "rules",
            "auth.json",
        ] {
            if !matches!(home.join(item).symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return Err(LOGIN.into());
            }
        }
        cmd.args([
            "-c",
            "model_provider=\"openai\"",
            "-c",
            "mcp_servers={}",
            "-c",
            search,
        ]);
        Ok((
            Self {
                codex: true,
                cli_turn: None,
                root: root.into(),
                account,
            },
            cmd,
        ))
    }

    pub fn verify(
        &self,
        reader: &mut impl BufRead,
        input: &mut impl Write,
        thread: &str,
    ) -> Result<i64> {
        let start = now();
        let login = self.login();
        // 通道中断和本人停止都不是账号问题，保留各自的原因。
        let fault = |e: Box<dyn std::error::Error>, known: &str| -> Box<dyn std::error::Error> {
            if provider::broken(e.as_ref()) {
                UNVERIFIED.into()
            } else if e.is::<std::io::Error>() || e.to_string() == UNVERIFIED {
                e
            } else {
                known.into()
            }
        };
        let mut rpc = |method: &str, params: V| -> Result<V> {
            let key = id();
            provider::write_frame(input, json!({"method":method,"id":key,"params":params}))?;
            let mut v = response(|| provider::frame(reader))?;
            // 跳过全局通知和当前线程的通知，限制帧数。其他线程的通知，以及带请求号或响应内容的帧必须单独校验。
            for _ in 0..64 {
                let p = &v["params"];
                let foreign = [&p["threadId"], &p["thread"]["id"]]
                    .iter()
                    .any(|id| !id.is_null() && **id != thread);
                if foreign
                    || !v["method"].is_string()
                    || ["id", "result", "error"]
                        .iter()
                        .any(|k| v.get(*k).is_some())
                {
                    break;
                }
                v = response(|| provider::frame(reader))?;
            }
            // 额度要联网读取，明确返回错误说明没有查到，不能当成额度不足。
            if v["id"] == key && v["error"].is_object() && method == "account/rateLimits/read" {
                return Err(UNVERIFIED.into());
            }
            if v["id"] != key
                || v.get("method").is_some()
                || v.get("error").is_some()
                || !v["result"].is_object()
            {
                return Err(LOGIN.into());
            }
            Ok(v["result"].take())
        };
        let read = json!({"refreshToken":false});
        let account = rpc("account/read", read.clone()).map_err(|e| fault(e, login))?;
        let a = &account["account"];
        if a["type"] != "chatgpt" {
            return Err(login.into());
        }
        let result = rpc("account/rateLimits/read", json!({})).map_err(|e| fault(e, LIMIT))?;
        let identity = identity(a, &result).ok_or(login)?;
        if self.binding(identity) != self.account {
            return Err(login.into());
        }
        let limits = dispatch_limits(&result, a)?;
        let mut deadline = start + 5000;
        let mut reset = 0;
        for key in ["primary", "secondary"] {
            if key == "secondary" && limits.get(key) == Some(&V::Null) {
                continue;
            }
            let w = window(&limits[key]);
            if w["minutes"].is_null() {
                return Err(LIMIT.into());
            }
            let end = w["reset"].as_i64().ok_or(LIMIT)? * 1000;
            if w["used"].as_f64().ok_or(LIMIT)? == 100. {
                reset = reset.max(end);
            }
            deadline = deadline.min(end);
        }
        if deadline <= now() {
            return Err(LIMIT.into());
        }
        if reset > 0 {
            return Err(exhausted(reset));
        }
        if !limits["rateLimitReachedType"].is_null() {
            return Err(LIMIT.into());
        }
        let latest = rpc("account/rateLimits/read", json!({})).map_err(|e| fault(e, LIMIT))?;
        if dispatch_limits(&latest, a)? != limits
            || latest.get("ordinaryUsageAllowed") != result.get("ordinaryUsageAllowed")
            || latest.get("accountId") != result.get("accountId")
        {
            return Err(LIMIT.into());
        }
        let last = rpc("account/read", read).map_err(|e| fault(e, login))?;
        if last["account"] != *a {
            return Err(login.into());
        }
        Ok(deadline)
    }
    pub fn current(&self, deadline: i64) -> Result<()> {
        if self.cli() {
            if !uses_cli(&self.root) {
                return Err(CLI_LOGIN.into());
            }
        } else if pin(&self.root).as_ref() != Some(&self.account) {
            return Err(LOGIN.into());
        }
        if now() >= deadline {
            return Err(LIMIT.into());
        }
        Ok(())
    }
}
