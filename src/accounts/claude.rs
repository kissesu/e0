// 仅限隔离实例的合成证明。真实登录状态不授予 SDK 或计费许可。
use super::*;

pub const LOGIN: &str = "Claude 未发送。请在本机 Claude Code 核对本人账号与方案，回设置重新查询，再确认原问题。已禁止 API Key 回退。";
pub const RUNTIME: &str = "Claude 未发送。缺少 Claude Agent SDK 或 Electron 运行环境，请恢复完整应用包（含 runtime/claude.mjs）后重新确认。";
pub const SDK: &str = "Claude 未发送。SDK 初始化或资格核验失败，请检查官方 Claude Code、应用内 SDK 桥与订阅资格后重新确认。";
pub const COST: &str = "Claude 未发送。费用缺报或存在额外用量，请关闭额外用量并核实零费用上限与禁用付费回退后重新确认。已禁止 API Key 回退。";
pub const EMPTY: &str =
    "Claude 未发送。订阅额度已用尽，恢复时间未知（窗口额度缺报）。请在设置重新查询后确认。";
pub const LIMIT: &str =
    "Claude 未发送。额度缺报或证明已过期，请等待额度恢复，在设置重新查询并确认。";

pub fn enabled() -> bool {
    (env::args().nth(2).as_deref() == Some("--isolated")
        || cfg!(test) && env::var("ROTA_TEST_PROVIDER").as_deref() == Ok("claude"))
        && env::var("ROTA_TEST_CLAUDE_SUBSCRIPTION").as_deref() == Ok("1")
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

pub fn pin(root: &Path) -> String {
    read(root).and_then(|v| identity(&v)).unwrap_or_default()
}

pub fn bind(db: &Db, p: &str, turn: &str, pin: &str) -> Result<()> {
    db.execute("insert into blob select ?1,?2,?3,?4,0,'claude-identity',1 where exists(select 1 from turn t join session s using(session_id) where t.turn_id=?3 and s.project_id=?2 and s.recipient='claude') on conflict(blob_id) do nothing",
        params![format!("claude:{turn}"),p,turn,hash(format!("{turn}:{pin}"))])?;
    Ok(())
}

pub fn prepare(db: &Db, root: &Path, turn: &str, model: &str) -> Result<String> {
    let v = read(root).map_err(|_| COST)?;
    let account = identity(&v)?;
    if !db.prepare("select 1 from blob where blob_id=? and owner_ref=? and kind='claude-identity' and digest=?")?.exists(params![format!("claude:{turn}"),turn,hash(format!("{turn}:{account}"))])?{
        return Err(LOGIN.into());
    }
    verify(&v, &account, model, now())?;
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
    let v = read(root).map_err(|_| COST)?;
    if ready["account"] != v["account"] {
        return Err(LOGIN.into());
    }
    let time = now();
    verify(&v, account, model, time)?;
    if ready["plan"] != v["account"]["subscriptionType"] || ready["available"] != true {
        return Err(SDK.into());
    }
    if ready["extraUsage"] != false {
        return Err(COST.into());
    }
    // 当前仅支持明确无模型专属窗口的合成方案。
    if ready["scoped"] != json!([])
        || ["oauth", "opus", "sonnet"]
            .iter()
            .any(|key| !ready[*key].is_null())
    {
        return Err(LIMIT.into());
    }
    let mut reset = 0;
    for key in ["primary", "secondary"] {
        let w = &ready[key];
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
        let root = Temp(env::temp_dir().join(id()));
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
                managed: false,
                ordinary: false,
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
        let root = Temp(env::temp_dir().join(id()));
        fs::create_dir(&root.0)?;
        if !enabled() {
            // 用临时安装布局验证缺桥时的回执，不启动 Electron。
            let bin = root.0.join("Resources/app/runtime/bin");
            fs::create_dir_all(&bin)?;
            fs::create_dir(root.0.join("MacOS"))?;
            let electron = root.0.join("MacOS/Electron");
            fs::write(&electron, "#!/bin/sh\nexit 1\n")?;
            fs::set_permissions(electron, fs::Permissions::from_mode(0o700))?;
            let exe = bin.join("rotad");
            fs::copy(env::current_exe()?, &exe)?;
            let status = Command::new(exe)
                .args(["--exact", "accounts::claude::tests::subscription_queue"])
                .env_clear()
                .env("HOME", &root.0)
                .env("TMPDIR", env::temp_dir())
                .env("PATH", &root.0)
                .env("ROTA_TEST_PROVIDER", "claude")
                .env("ROTA_TEST_CLAUDE_SUBSCRIPTION", "1")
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
            "missing", "ticket", "changed", "extra", "expired", "startup", "bridge",
        ] {
            let mut v = proof();
            if case != "missing" {
                fs::write(&file, v.to_string())?;
            }
            let mut ask = json!({"project":p,"cmd":"ask","preview":app.owner,"request":id(),"body":{"id":task,"rev":1,"provider":"claude","model":"fixture","question":"合成输入"}});
            let ticket = app.call(&ask)?["ticket"].clone();
            ask.as_object_mut().unwrap().remove("preview");
            ask["ticket"] = ticket;
            if case == "ticket" {
                v["account"]["email"] = json!("other@invalid");
                fs::write(&file, v.to_string())?;
                assert_eq!(app.call(&ask).unwrap_err().to_string(), LOGIN);
                continue;
            }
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
            assert_eq!(row[0]["delivery"], "cancelled");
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
