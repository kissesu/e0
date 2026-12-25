// 本人登录和隔离证明分开读取，只有 SDK 初始化与当前登录一致才交接。
use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const LOGIN: &str = "Claude 未发送。请在本机 Claude Code 核对本人账号与方案，关闭额外用量后回设置重新查询，再重试。已禁止 API Key 回退。";
pub const RUNTIME: &str = "Claude 未发送。缺少 Claude Agent SDK 或 Electron 运行环境，请恢复完整应用包（含 runtime/claude.mjs）后重试。";
pub const SDK: &str = "Claude 未发送。SDK 初始化或资格核验失败，请检查官方 Claude Code、应用内 SDK 桥与订阅资格后重试。";
pub const EXTRA: &str = "Claude 未发送。无法确认额外用量已关闭，请在官方客户端关闭额外用量后重新核对。已禁止 API Key 回退。";
pub const COST: &str = "Claude 未发送。费用缺报或存在额外用量，请关闭额外用量并核实零费用上限与禁用付费回退后重试。已禁止 API Key 回退。";
pub const EMPTY: &str =
    "Claude 未发送。订阅额度已用尽，恢复时间未知（窗口额度缺报）。请在设置重新查询后重试。";
pub const LIMIT: &str =
    "Claude 未发送。额度缺报或证明已过期，请等待额度恢复，在设置重新查询后重试。";

// 以下两种发生在执行途中。工作树和会话都保留，处理后可在原任务继续。
pub const RELOGIN: &str = "Claude 登录已失效、已退出或已更换账号，本次执行已停止，工作树已保留。请在本机 Claude Code 重新登录，再回到原任务继续。不会改用 API Key";
pub const SPENT: &str = "Claude 订阅额度已用尽或受到限流，本次执行已停止，工作树已保留。请等额度恢复后回到原任务继续。不会改用 API Key 或额外付费用量";
pub(crate) fn spent(reset: Option<i64>) -> String {
    until(SPENT, reset)
}
// 两家共用。只写仍在将来的恢复时间。
pub(super) fn until(text: &str, reset: Option<i64>) -> String {
    match reset.filter(|n| *n > now()) {
        Some(n) => format!("{text}。预计恢复时间 {}", clock(n)),
        None => text.into(),
    }
}
// 本机时区的月、日、时、分。
fn clock(ms: i64) -> String {
    let seconds: libc::time_t = ms / 1000;
    let mut parts = std::mem::MaybeUninit::<libc::tm>::uninit();
    let done = unsafe { libc::localtime_r(&seconds, parts.as_mut_ptr()) };
    if done.is_null() {
        return "未知".into();
    }
    let t = unsafe { parts.assume_init() };
    format!(
        "{}月{}日 {:02}:{:02}",
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min
    )
}

pub fn native() -> bool {
    match env::args().nth(2).as_deref() {
        Some("--preview") => true,
        Some("--isolated") => env::var("E0_TEST_CLAUDE_NATIVE").as_deref() == Ok("1"),
        _ => {
            cfg!(test)
                && env::var("E0_TEST_PROVIDER").as_deref() == Ok("claude")
                && env::var("E0_TEST_CLAUDE_NATIVE").as_deref() == Ok("1")
        }
    }
}
pub fn enabled() -> bool {
    native() || synthetic()
}
pub fn synthetic() -> bool {
    if native() {
        return false;
    }
    (env::args().nth(2).as_deref() == Some("--isolated")
        || cfg!(test) && env::var("E0_TEST_PROVIDER").as_deref() == Ok("claude"))
        && env::var("E0_TEST_CLAUDE_SUBSCRIPTION").as_deref() == Ok("1")
}

fn read(root: &Path) -> Result<V> {
    let path = root.join("claude-fixture.json");
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > 8192 {
        return Err(COST.into());
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn identity(v: &V) -> Result<String> {
    let a = &v["account"];
    if v["provider"] != "claude"
        || a["apiProvider"] != "firstParty"
        || a["tokenSource"] != "claude.ai"
        || !a["apiKeySource"].is_null()
        || !matches!(a["subscriptionType"].as_str(), Some("pro" | "max"))
        || field(a, "email", 256).is_err()
        || field(a, "organization", 128).is_err()
    {
        return Err(LOGIN.into());
    }
    Ok(hash(a.to_string()))
}

fn fingerprint(a: &V, org: &str) -> Result<String> {
    let email = field(a, "email", 256)?;
    let organization = field(a, org, 256)?;
    let plan = field(a, "subscriptionType", 32)?;
    if !matches!(plan, "pro" | "max") {
        return Err(LOGIN.into());
    }
    Ok(hash(json!([email, organization, plan]).to_string()))
}

fn no_key(a: &V) -> bool {
    a["apiKeySource"].is_null() || a["apiKeySource"] == "none"
}

pub(super) fn native_identity(v: &V) -> Result<String> {
    if v["loggedIn"] != true
        || v["authMethod"] != "claude.ai"
        || v["apiProvider"] != "firstParty"
        || !no_key(v)
    {
        return Err(LOGIN.into());
    }
    fingerprint(v, "orgName")
}

pub(super) fn current() -> Result<String> {
    let (_cancel, stop) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    run_query(
        program("claude")?,
        false,
        stop,
        Instant::now() + Duration::from_secs(3),
        Some(tx),
    )?;
    Ok(rx.try_recv()?)
}

// 执行途中再次核对。明确退出登录或换号为否，超时等得不到回答的情况不下结论。
pub(super) fn standing(account: &str) -> Option<bool> {
    let (_cancel, stop) = mpsc::channel();
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = run_query(program("claude").ok()?, false, stop, deadline, None).ok()?;
    Some(status["login"] == true && status["binding"].as_str() == account.get(..12))
}

// 两家共用。执行可能持续数小时，另开线程定期核对登录，不阻塞回合。连续两次都明确不符才算退出或换号。
pub struct Watch {
    reason: &'static str,
    lost: Arc<AtomicBool>,
    _stop: mpsc::Sender<()>,
}
impl Watch {
    pub(super) fn start(
        seconds: u64,
        reason: &'static str,
        standing: impl Fn() -> Option<bool> + Send + 'static,
    ) -> Self {
        let every = Duration::from_secs(if cfg!(test) { 1 } else { seconds });
        let lost = Arc::<AtomicBool>::default();
        let (stop, ended) = mpsc::channel::<()>();
        let flag = lost.clone();
        thread::spawn(move || {
            let wait = |time| ended.recv_timeout(time) == Err(mpsc::RecvTimeoutError::Timeout);
            while wait(every) {
                if standing() == Some(false)
                    && wait(Duration::from_secs(1))
                    && standing() == Some(false)
                {
                    flag.store(true, Ordering::Release);
                    return;
                }
            }
        });
        Self {
            reason,
            lost,
            _stop: stop,
        }
    }
    pub fn check(&self) -> Result<()> {
        if self.lost.load(Ordering::Acquire) {
            return Err(self.reason.into());
        }
        Ok(())
    }
}

pub fn pin(root: &Path) -> String {
    if native() {
        return current().unwrap_or_default();
    }
    read(root).and_then(|v| identity(&v)).unwrap_or_default()
}

pub fn bind(db: &Db, p: &str, turn: &str, pin: &str) -> Result<()> {
    db.execute("insert into blob select ?1,?2,?3,?4,0,'claude-identity',1 where exists(select 1 from turn t join session s using(session_id) where t.turn_id=?3 and s.project_id=?2 and s.recipient='claude') on conflict(blob_id) do nothing",
        params![format!("claude:{turn}"),p,turn,hash(format!("{turn}:{pin}"))])?;
    Ok(())
}

pub fn prepare(db: &Db, root: &Path, turn: &str, model: &str) -> Result<String> {
    let account = if native() {
        current().map_err(|_| LOGIN)?
    } else {
        let v = read(root).map_err(|_| COST)?;
        let account = identity(&v)?;
        verify(&v, &account, model, now())?;
        account
    };
    if !db.prepare("select 1 from blob where blob_id=? and owner_ref=? and kind='claude-identity' and digest=?")?.exists(params![format!("claude:{turn}"),turn,hash(format!("{turn}:{account}"))])?{
        return Err(LOGIN.into());
    }
    Ok(account)
}

fn verify(v: &V, account: &str, model: &str, time: i64) -> Result<()> {
    if identity(v)? != account {
        return Err(LOGIN.into());
    }
    if v["sdk"] != true || v["model"] != model || model.is_empty() {
        return Err(SDK.into());
    }
    if v["extraUsage"] != false || v["paidFallback"] != false || v["extraCostCeiling"] != 0 {
        return Err(COST.into());
    }
    let issued = v["issued"].as_i64().ok_or(LIMIT)?;
    let expires = v["expires"].as_i64().ok_or(LIMIT)?;
    if issued > time
        || issued < time - 180000
        || expires <= time
        || expires > issued + 180000
        || v["remaining"].as_u64().is_none()
    {
        return Err(LIMIT.into());
    }
    if v["remaining"] == 0 {
        return Err(EMPTY.into());
    }
    Ok(())
}

pub fn check(root: &Path, account: &str, model: &str, ready: &V) -> Result<()> {
    if ready["kind"] != "ready" {
        return Err(SDK.into());
    }
    if native() {
        if current().map_err(|_| LOGIN)? != account {
            return Err(LOGIN.into());
        }
        return check_native(account, ready);
    }
    let v = read(root).map_err(|_| COST)?;
    if ready["account"] != v["account"] {
        return Err(LOGIN.into());
    }
    let time = now();
    verify(&v, account, model, time)?;
    windows(ready, time, false)
}

fn check_native(account: &str, ready: &V) -> Result<()> {
    // 原生客户端返回方案代号，SDK 的账号字段可能是展示名称。用量接口必须独立印证。
    let mut normalized;
    let ready = match (
        ready["account"]["subscriptionType"].as_str(),
        ready["plan"].as_str(),
    ) {
        (Some("Claude Pro"), Some("pro")) | (Some("Claude Max"), Some("max")) => {
            normalized = ready.clone();
            normalized["account"]["subscriptionType"] = ready["plan"].clone();
            &normalized
        }
        _ => ready,
    };
    let a = &ready["account"];
    if a["apiProvider"] != "firstParty"
        || a.get("tokenSource").is_some_and(|s| s != "claude.ai")
        || !no_key(a)
        || fingerprint(a, "organization").map_err(|_| LOGIN)? != account
    {
        return Err(LOGIN.into());
    }
    windows(ready, now(), true)
}

fn windows(ready: &V, time: i64, personal: bool) -> Result<()> {
    if ready["plan"] != ready["account"]["subscriptionType"] || ready["available"] != true {
        return Err(SDK.into());
    }
    if ready["extraUsage"] != false {
        return Err(if personal { EXTRA } else { COST }.into());
    }
    let mut windows = vec![&ready["primary"], &ready["secondary"]];
    if personal {
        if !ready["scoped"].is_null() {
            windows.extend(ready["scoped"].as_array().ok_or(LIMIT)?);
        }
        for key in ["oauth", "opus", "sonnet"] {
            if !ready[key].is_null() {
                windows.push(&ready[key]);
            }
        }
    } else if ready["scoped"] != json!([])
        || ["oauth", "opus", "sonnet"]
            .iter()
            .any(|key| !ready[*key].is_null())
    {
        return Err(LIMIT.into());
    }
    let mut reset = 0;
    for (index, w) in windows.into_iter().enumerate() {
        // SDK 的空闲五小时窗口没有恢复时间，周窗口仍须完整有效。
        if personal
            && index == 0
            && w["used"].as_f64() == Some(0.)
            && w.get("reset") == Some(&V::Null)
        {
            continue;
        }
        let end = w["reset"].as_i64().ok_or(LIMIT)?;
        if !w["used"]
            .as_f64()
            .is_some_and(|n| (0.0..=100.0).contains(&n))
            || end <= time
            || end > 253402300799999
        {
            return Err(LIMIT.into());
        }
        if w["used"].as_f64() == Some(100.) {
            reset = reset.max(end);
        }
    }
    if reset > 0 {
        return Err(dispatch::exhausted(reset));
    }
    Ok(())
}

pub fn status(root: &Path) -> V {
    let Ok(v) = read(root) else {
        return json!({"claudeCheck":COST});
    };
    let Ok(account) = identity(&v) else {
        return json!({"claudeCheck":LOGIN});
    };
    let check = match verify(&v, &account, v["model"].as_str().unwrap_or_default(), now()) {
        Ok(()) => format!(
            "离线模拟 · SDK 有资格 · 剩余 {} · 额外用量关闭 · 零额外费用（发送前仍需 SDK 复核）",
            v["remaining"]
        ),
        Err(e) => e.to_string(),
    };
    json!({"claude":{"login":true,"method":"claude.ai","plan":v["account"]["subscriptionType"]},"claudeCheck":check,"claudeExpires":v["expires"].as_i64()})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn proof() -> V {
        json!({"provider":"claude","account":{"email":"mock@invalid","organization":"offline","subscriptionType":"max","apiProvider":"firstParty","tokenSource":"claude.ai"},"sdk":true,"model":"fixture","extraUsage":false,"paidFallback":false,"extraCostCeiling":0,"issued":now(),"expires":now()+60000,"remaining":1})
    }
    #[test]
    fn claude_idle() -> Result<()> {
        let account = native_identity(
            &json!({"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","email":"mock@invalid","orgName":"offline","subscriptionType":"pro"}),
        )?;
        let ready = json!({"kind":"ready","account":{"apiProvider":"firstParty","email":"mock@invalid","organization":"offline","subscriptionType":"pro"},"plan":"pro","available":true,"extraUsage":false,"primary":{"used":0,"reset":null},"secondary":{"used":4,"reset":now()+60000},"scoped":[]});
        check_native(&account, &ready)?;
        let mut display = ready.clone();
        display["account"]["subscriptionType"] = json!("Claude Pro");
        check_native(&account, &display)?;
        display["plan"] = json!("max");
        assert!(check_native(&account, &display).is_err());
        display["account"]["subscriptionType"] = json!("Claude Max");
        assert!(check_native(&account, &display).is_err());
        for (key, value) in [
            ("tokenSource", json!("api_key")),
            ("tokenSource", V::Null),
            ("email", json!("changed")),
            ("organization", json!("other")),
            ("apiKeySource", json!("env")),
            ("apiProvider", json!("other")),
        ] {
            let mut bad = ready.clone();
            bad["account"][key] = value;
            assert!(check_native(&account, &bad).is_err());
        }
        for (key, value) in [
            ("primary", json!({"used":1,"reset":null})),
            ("primary", json!({"used":0})),
            ("primary", json!({"used":0,"reset":-1})),
            ("secondary", ready["primary"].clone()),
            ("scoped", json!([ready["primary"]])),
            ("available", json!(false)),
            ("extraUsage", json!(true)),
        ] {
            let mut bad = ready.clone();
            bad[key] = value;
            assert!(check_native(&account, &bad).is_err());
        }
        Ok(())
    }
    #[test]
    fn r9_native_login() -> Result<()> {
        if !native() {
            let root = Temp(test_dir().join(id()));
            fs::create_dir(&root.0)?;
            assert!(
                Command::new("node")
                    .args([
                        "-e",
                        "require('./tests/provider.cjs').fixture(process.argv[1],'claude')"
                    ])
                    .arg(&root.0)
                    .status()?
                    .success()
            );
            assert!(
                Command::new(env::current_exe()?)
                    .args(["--exact", "accounts::claude::tests::r9_native_login"])
                    .env_clear()
                    .env("TMPDIR", test_dir())
                    .env("HOME", &root.0)
                    .env("PATH", &root.0)
                    .env("E0_TEST_PROVIDER", "claude")
                    .env("E0_TEST_CLAUDE_NATIVE", "1")
                    .env("ANTHROPIC_API_KEY", "synthetic")
                    .status()?
                    .success()
            );
            return Ok(());
        }
        let root = PathBuf::from(env::var_os("HOME").unwrap()).canonicalize()?;
        assert_eq!(
            root.parent(),
            Some(env::temp_dir().canonicalize()?.as_path())
        );
        let account = current()?;
        let (_tx, rx) = mpsc::channel();
        let status = query("claude", rx, Instant::now() + Duration::from_secs(3));
        assert_eq!(status["binding"], account[..12]);
        assert!(!status.to_string().contains("mock@"));
        let window = json!({"used":12,"reset":now()+60000});
        let ready = json!({"kind":"ready","account":proof()["account"],"plan":"max","available":true,"extraUsage":false,"primary":window,"secondary":window});
        check(&root, &account, "fixture", &ready)?;
        for key in [
            "organization",
            "email",
            "tokenSource",
            "apiProvider",
            "apiKeySource",
            "subscriptionType",
        ] {
            let mut bad = ready.clone();
            bad["account"][key] = json!("other");
            assert!(check_native(&account, &bad).is_err());
        }
        let mut no_api_key = ready.clone();
        no_api_key["account"]["apiKeySource"] = json!("none");
        check_native(&account, &no_api_key)?;
        let mut bad = ready.clone();
        bad["extraUsage"] = json!(true);
        assert!(check_native(&account, &bad).is_err());
        let mut full = ready.clone();
        full["oauth"] = json!({"used":100,"reset":now()+60000});
        assert!(
            dispatch::reset_at(&check_native(&account, &full).unwrap_err().to_string()).is_some()
        );
        let dispatch = dispatch::Dispatch::subscription(&root, account.clone());
        dispatch.check_claude_receipt()?;
        for flag in ["changed", "revoked"] {
            fs::write(root.join(flag), "")?;
            assert!(check(&root, &account, "fixture", &ready).is_err());
            assert!(dispatch.check_claude_receipt().is_err());
            fs::remove_file(root.join(flag))?;
        }
        check(&root, &account, "fixture", &ready)
    }

    #[test]
    fn subscription_evidence() -> Result<()> {
        let v = proof();
        let pin = identity(&v)?;
        let check = |v: &V| verify(v, &pin, "fixture", now());
        check(&v)?;
        for k in v.as_object().unwrap().keys() {
            let mut missing = v.clone();
            missing.as_object_mut().unwrap().remove(k);
            assert!(check(&missing).is_err(), "{k}");
        }
        for (key, value) in [
            ("model", json!("other")),
            ("provider", json!("codex")),
            ("sdk", json!(false)),
            ("paidFallback", json!(true)),
            ("extraUsage", json!(true)),
            ("extraCostCeiling", json!(1)),
            ("remaining", json!(0)),
            ("expires", json!(now())),
            ("issued", json!(now() + 30000)),
        ] {
            let mut invalid = v.clone();
            invalid[key] = value;
            assert!(check(&invalid).is_err(), "{key}");
        }
        for (key, value) in [
            ("email", "other@invalid"),
            ("apiProvider", "gateway"),
            ("apiKeySource", "env"),
            ("subscriptionType", "free"),
            ("tokenSource", "api_key"),
        ] {
            let mut invalid = v.clone();
            invalid["account"][key] = json!(value);
            assert!(check(&invalid).is_err(), "{key}");
        }
        Ok(())
    }
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn subscription_handoff() -> Result<()> {
        let root = Temp(test_dir().join(id()));
        fs::create_dir(&root.0)?;
        let file = root.0.join("claude-fixture.json");
        let v = proof();
        fs::write(&file, v.to_string())?;
        let account = pin(&root.0);
        assert!(!status(&root.0).to_string().contains("mock@"));
        let dispatch = dispatch::Dispatch::subscription(&root.0, account);
        for case in [
            "startup",
            "account",
            "sdk-extra",
            "sdk-expired",
            "sdk-full",
            "sdk-missing",
            "sdk-scoped",
            "pause",
            "expired",
            "changed",
            "extra",
            "missing",
            "ok",
        ] {
            fs::write(&file, v.to_string())?;
            let window = json!({"used":0,"reset":now()+60000});
            let mut ready = json!({"kind":"ready","account":v["account"],"available":true,"plan":"max","extraUsage":false,"primary":window,"secondary":window,"scoped":[]});
            match case {
                "sdk-extra" => ready["extraUsage"] = json!(true),
                "sdk-expired" => ready["primary"]["reset"] = json!(now()),
                "sdk-full" => {
                    ready["primary"]["used"] = json!(100);
                    ready["primary"]["reset"] = json!(now() + 90000);
                    ready["secondary"]["used"] = json!(100);
                }
                "sdk-missing" => ready["primary"] = V::Null,
                "sdk-scoped" => ready["scoped"] = json!([window]),
                _ => {}
            }
            if case == "startup" {
                ready = json!({"kind":"invalid"});
            }
            if case == "account" {
                ready["account"]["email"] = json!("other@invalid");
            }
            let frames = format!("{ready}\n");
            let mut output = Vec::new();
            let mut grants = 0;
            let request = provider::Request {
                dispatch: Some(&dispatch),
                model: "fixture",
                mode: provider::Mode::Analysis,
                prompt: "合成输入",
                dir: &root.0,
            };
            let result = provider::claude(
                request,
                frames.as_bytes(),
                &mut output,
                || {
                    grants += 1;
                    let mut after = v.clone();
                    match case {
                        "pause" => return Err("已暂停".into()),
                        "expired" => after["expires"] = json!(now()),
                        "changed" => after["account"]["email"] = json!("other@invalid"),
                        "extra" => after["extraUsage"] = json!(true),
                        "missing" => {
                            fs::remove_file(&file)?;
                            return Ok(());
                        }
                        _ => {}
                    }
                    fs::write(&file, after.to_string())?;
                    Ok(())
                },
                |_| panic!("无终稿不能交付"),
            );
            assert!(result.is_err());
            if case == "sdk-full" {
                assert_eq!(
                    dispatch::reset_at(&result.unwrap_err().to_string()),
                    ready["primary"]["reset"].as_i64()
                );
            }
            assert_eq!(
                grants,
                usize::from(!matches!(case, "startup" | "account") && !case.starts_with("sdk-"))
            );
            assert_eq!(!output.is_empty(), case == "ok", "{case}");
        }
        Ok(())
    }

    #[test]
    fn subscription_queue() -> Result<()> {
        let root = Temp(test_dir().join(id()));
        fs::create_dir(&root.0)?;
        if !enabled() {
            // 用临时安装布局验证缺桥时的回执，不启动 Electron。
            let bin = root.0.join("Resources/app/runtime/bin");
            fs::create_dir_all(&bin)?;
            fs::create_dir(root.0.join("MacOS"))?;
            let electron = root.0.join("MacOS/Electron");
            fs::write(&electron, "#!/bin/sh\nexit 1\n")?;
            fs::set_permissions(electron, fs::Permissions::from_mode(0o700))?;
            let exe = bin.join("e0d");
            fs::copy(env::current_exe()?, &exe)?;
            let status = Command::new(exe)
                .args(["--exact", "accounts::claude::tests::subscription_queue"])
                .env_clear()
                .env("HOME", &root.0)
                .env("TMPDIR", test_dir())
                .env("PATH", &root.0)
                .env("E0_TEST_PROVIDER", "claude")
                .env("E0_TEST_CLAUDE_SUBSCRIPTION", "1")
                .env("ANTHROPIC_API_KEY", "fixture-not-a-credential")
                .status()?;
            assert!(status.success());
            return Ok(());
        }
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","request":id(),"body":{"name":"离线"}}),
        )?["id"]
            .clone();
        let task =
            app.call(&json!({"project":p,"cmd":"create","request":id(),"body":{"title":"费用"}}))?
                ["id"]
                .clone();
        let file = root.0.join("claude-fixture.json");
        for case in [
            "missing", "changed", "extra", "expired", "startup", "bridge",
        ] {
            let mut v = proof();
            if case != "missing" {
                fs::write(&file, v.to_string())?;
            }
            let ask = json!({"project":p,"cmd":"ask","owner":app.owner,"request":id(),"body":{"id":task,"rev":1,"provider":"claude","model":"fixture","question":"合成输入"}});
            let result = app.call(&ask)?;
            let key = field(&result, "id", 64)?;
            let expected = match case {
                "changed" => {
                    v["account"]["email"] = json!("other@invalid");
                    LOGIN
                }
                "extra" => {
                    v["extraUsage"] = json!(true);
                    COST
                }
                "expired" => {
                    v["expires"] = json!(now());
                    LIMIT
                }
                "startup" => SDK,
                "bridge" => {
                    let dir = PathBuf::from(env::var_os("PATH").unwrap()).canonicalize()?;
                    assert_eq!(
                        dir.parent(),
                        Some(env::temp_dir().canonicalize()?.as_path())
                    );
                    fs::hard_link(dir.join("MacOS/Electron"), dir.join("claude"))?;
                    RUNTIME
                }
                _ => COST,
            };
            if case != "missing" {
                fs::write(&file, v.to_string())?;
            }
            app.pump()?;
            assert!(app.runner.is_none());
            assert!(!root.0.join(format!("session-{key}")).exists());
            let row = app.call(&json!({"project":p,"cmd":"history","body":{"id":task}}))?;
            assert_eq!(row[0]["blockedReason"], expected, "{case}");
            // 启动前就被挡下：本轮中断，消息记为未发送。
            assert_eq!(row[0]["status"], "interrupted", "{case}");
            assert_eq!(row[0]["delivery"], "cancelled");
            let board = app.call(&json!({"project":p,"cmd":"read","body":{}}))?;
            assert_eq!(
                board["tasks"][0]["notice"],
                json!({"cause":cause::of(expected),"text":expected}),
                "{case}"
            );
        }
        drop(app);
        let mut reopened = App::open(root.0.clone())?;
        reopened.pump()?;
        let history = reopened.call(&json!({"project":p,"cmd":"history","body":{"id":task}}))?;
        assert_eq!(history.as_array().unwrap().len(), 6);
        assert!(
            history
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["blockedReason"] == RUNTIME)
        );
        assert!(
            history
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v["delivery"] == "cancelled" && v["turn"].is_null())
        );
        Ok(())
    }
}
