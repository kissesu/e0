// 账号指纹只在宿主内使用。隔离替身与预览共用同一套交接检查。
use super::*;

pub const CLI_LOGIN: &str =
    "Codex 未发送。请核对本机 Codex CLI 的 ChatGPT 登录和订阅额度后重试。不会改用 API Key。";

pub fn preview() -> bool {
    env::args().nth(2).as_deref() == Some("--preview")
}

// 已明确选择应用专属账号的用户，换号或撤权后不能静默切到终端账号。
pub fn uses_cli(root: &Path) -> bool {
    preview()
        && matches!(root.join("codex-identity").symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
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
        claude::LOGIN,
        claude::EXTRA,
        claude::COST,
        claude::RELOGIN,
    ];
    fixed.iter().any(|text| reason.contains(text))
}
// 账号正常，订阅额度不足或无法核实。
pub fn used_up(reason: &str) -> bool {
    [FULL, LIMIT, claude::EMPTY, claude::LIMIT, claude::SPENT]
        .iter()
        .any(|text| reason.contains(text))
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

pub struct Dispatch {
    cli_turn: Option<String>,
    root: PathBuf,
    account: String,
}
impl Dispatch {
    pub fn subscription(root: &Path, account: String) -> Self {
        Self {
            cli_turn: None,
            root: root.into(),
            account,
        }
    }
    // 仍是发出本次执行的那个 Claude 登录。只核对本机订阅登录。
    pub fn standing(&self) -> Option<bool> {
        if claude::native() {
            claude::standing(&self.account)
        } else {
            Some(true)
        }
    }
    pub fn watch_claude(&self) -> Option<claude::Watch> {
        claude::native().then(|| claude::Watch::start(self.account.clone()))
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
        let mut started = false;
        let mut rpc = |method: &str, params: V| -> Result<V> {
            let key = id();
            provider::write_frame(input, json!({"method":method,"id":key,"params":params}))?;
            let mut v = response(|| provider::frame(reader))?;
            // 只跳过当前线程的启动通知，限制帧数，带请求号或响应内容的帧必须单独校验。
            for _ in 0..8 {
                if ["id", "result", "error"]
                    .iter()
                    .any(|k| v.get(*k).is_some())
                {
                    break;
                }
                let p = &v["params"];
                match v["method"].as_str() {
                    Some("thread/started") if !started && p["thread"]["id"] == thread => {
                        started = true
                    }
                    Some("mcpServer/startupStatus/updated")
                        if p["threadId"] == thread
                            && field(p, "name", 128).is_ok()
                            && matches!(
                                p["status"].as_str(),
                                Some("starting" | "ready" | "failed" | "cancelled")
                            ) => {}
                    // 续接时先补发原线程的状态和累计用量，不影响账号核对。
                    Some("thread/status/changed" | "thread/tokenUsage/updated")
                        if p["threadId"] == thread => {}
                    _ => break,
                }
                v = response(|| provider::frame(reader))?;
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
        let account = rpc("account/read", json!({"refreshToken":false})).map_err(|_| LOGIN)?;
        let a = &account["account"];
        if a["type"] != "chatgpt" {
            return Err(LOGIN.into());
        }
        let result = rpc("account/rateLimits/read", json!({})).map_err(|_| LIMIT)?;
        let identity = identity(a, &result).ok_or(LOGIN)?;
        let binding = match &self.cli_turn {
            Some(turn) => hash(format!("{turn}:cli:{identity}")),
            None => identity,
        };
        if binding != self.account {
            return Err(LOGIN.into());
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
        let latest = rpc("account/rateLimits/read", json!({})).map_err(|_| LIMIT)?;
        if dispatch_limits(&latest, a)? != limits
            || latest.get("ordinaryUsageAllowed") != result.get("ordinaryUsageAllowed")
            || latest.get("accountId") != result.get("accountId")
        {
            return Err(LIMIT.into());
        }
        let last = rpc("account/read", json!({"refreshToken":false})).map_err(|_| LOGIN)?;
        if last["account"] != *a {
            return Err(LOGIN.into());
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
