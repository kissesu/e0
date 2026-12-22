// 账号指纹只在宿主内使用。真实费用上限尚无证明源，模拟证明只来自临时脚本管道。
use super::*;

pub const LOGIN: &str = "Codex 未发送。请在设置中登录或更换 ChatGPT 账号，核对 Rota 身份后重新确认。已禁止 API Key 回退，不使用 OPENAI_API_KEY。";
pub const PROVIDER: &str =
    "Codex 未发送。模型供应商缺失或不一致，请核对官方程序及所选模型后重新确认。";
pub const COST: &str =
    "Codex 未发送。缺少本轮零额外费用上限和禁止扣除付费积分的可信证明，已禁止 API Key 回退。";
const LIMIT: &str = "Codex 未发送。订阅用量窗口缺失、已过期、已变化或额度不足，未核实零额外费用上限。请在设置查询额度，恢复后重新确认。";

// 只在身份和两档窗口都可核实时报告耗尽。恢复时间统一为毫秒。
const FULL: &str = "订阅用量窗口已耗尽，未发送。预计恢复时间（毫秒）";
pub fn exhausted(reset: i64) -> Box<dyn std::error::Error> {
    format!("{FULL}{reset}").into()
}
pub fn reset_at(reason: &str) -> Option<i64> {
    reason.strip_prefix(FULL)?.parse().ok()
}
pub fn blocked(reason: &str) -> bool {
    reset_at(reason).is_some()
        || matches!(
            reason,
            LOGIN
                | LIMIT
                | COST
                | PROVIDER
                | claude::LOGIN
                | claude::RUNTIME
                | claude::SDK
                | claude::COST
                | claude::EMPTY
                | claude::LIMIT
        )
}

pub fn identity(a: &V) -> Option<String> {
    if a["type"] != "chatgpt" {
        return None;
    }
    let email = field(a, "email", 512).ok()?;
    let plan = field(a, "planType", 64).ok()?;
    Some(hash(json!([email, plan, a["accountId"]]).to_string()))
}

pub fn fixture(path: &Path, root: &Path, name: &str) -> Result<()> {
    let tmp = env::temp_dir().canonicalize()?;
    let mut magic = [0; 2];
    if !(env::args().nth(2).as_deref() == Some("--isolated")
        || cfg!(test) && env::var("ROTA_TEST_PROVIDER").as_deref() == Ok(name))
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

pub struct Dispatch {
    root: PathBuf,
    account: String,
    mock: bool,
}
impl Dispatch {
    pub fn subscription(root: &Path, account: String) -> Self {
        Self {
            root: root.into(),
            account,
            mock: true,
        }
    }
    pub fn check_claude(&self, model: &str, ready: &V) -> Result<()> {
        claude::check(&self.root, &self.account, model, ready)
    }

    pub fn prepare(db: &Db, root: &Path, turn: &str) -> Result<(Self, Command)> {
        let mock = env::args().nth(2).as_deref() != Some("--preview");
        let mut cmd = if mock {
            let mut c = provider::command("codex", "", "")?;
            fixture(Path::new(c.get_program()), root, "codex")?;
            c.env_clear().env("PATH", "/usr/bin:/bin");
            c
        } else {
            program("codex")?
        };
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
            "web_search=\"disabled\"",
        ]);
        Ok((
            Self {
                root: root.into(),
                account,
                mock,
            },
            cmd,
        ))
    }

    pub fn verify(
        &self,
        reader: &mut impl BufRead,
        input: &mut impl Write,
        model: &str,
    ) -> Result<i64> {
        let start = now();
        let mut rpc = |method: &str, params: V| -> Result<V> {
            let key = id();
            provider::write_frame(input, json!({"method":method,"id":key,"params":params}))?;
            let mut v = provider::frame(reader)?;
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
        if identity(a).as_ref() != Some(&self.account) {
            return Err(LOGIN.into());
        }
        let result = rpc("account/rateLimits/read", json!({})).map_err(|_| LIMIT)?;
        let limits = codex_limits(&result)?;
        if limits["planType"] != a["planType"] {
            return Err(LIMIT.into());
        }
        let mut deadline = start + 5000;
        let mut reset = 0;
        for key in ["primary", "secondary"] {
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
        if !self.mock {
            return Err(COST.into());
        }
        let proof = rpc("fixture/subscription", json!({"model":model})).map_err(|_| COST)?;
        if proof["model"] != model
            || proof["account"] != *a
            || proof["limits"] != *limits
            || proof["extraCostCeiling"] != 0
            || proof["paidFallback"] != false
            || proof["useCredits"] != false
            || !proof["issued"]
                .as_i64()
                .is_some_and(|v| v >= start && v <= now())
        {
            return Err(COST.into());
        }
        let latest = rpc("account/rateLimits/read", json!({})).map_err(|_| LIMIT)?;
        if codex_limits(&latest)? != limits {
            return Err(LIMIT.into());
        }
        let last = rpc("account/read", json!({"refreshToken":false})).map_err(|_| LOGIN)?;
        if last["account"] != *a {
            return Err(LOGIN.into());
        }
        Ok(deadline.min(proof["expires"].as_i64().ok_or(COST)?))
    }
    pub fn current(&self, deadline: i64) -> Result<()> {
        if pin(&self.root).as_ref() != Some(&self.account) {
            return Err(LOGIN.into());
        }
        if now() >= deadline {
            return Err(COST.into());
        }
        Ok(())
    }
}
