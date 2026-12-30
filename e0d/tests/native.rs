#![cfg(debug_assertions)]
use anyhow::{Result, bail, ensure};
use e0d::native::{self, Request};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

fn request(root: &Path, prompt: &str) -> Request {
    Request {
        home: root.join("data/native/codex/core/ve-1"),
        cwd: root.join("data/draft"),
        readable_roots: vec![root.join("data/shared")],
        deny_roots: vec![root.join("data")],
        model: "test".to_string(),
        effort: "low".into(),
        tools: vec![
            json!({"name":"e0_record_read","description":"读取本任务原文","inputSchema":{"type":"object","properties":{"query":{"type":"string"}}}}),
        ],
        prompt: prompt.into(),
        ..Request::default()
    }
}

fn prepare(root: &Path) -> Result<()> {
    for path in ["data/shared", "data/draft", "data/other", "source"] {
        fs::create_dir_all(root.join(path))?;
    }
    fs::write(root.join("data/shared/result.txt"), "可核对的候选")?;
    fs::write(root.join("data/other/private.txt"), "成员私有，不得读取")?;
    Ok(())
}

fn isolated(root: &Path, name: &str) -> Result<Command> {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex.cjs");
    let mut command = Command::new(env::current_exe()?);
    command
        .args(["--exact", name, "--nocapture"])
        .env("E0_NATIVE_TEST_ROOT", root)
        .env("E0_CODEX_BIN", fixture)
        .env("HOME", root.join("home"))
        .env("CODEX_HOME", root.join("source"))
        .env("CLAUDE_CONFIG_DIR", root.join("claude"))
        .env("E0_FIXTURE_LOG", root.join("calls.jsonl"))
        .env_remove("E0_FIXTURE_MODEL")
        .env_remove("E0_FIXTURE_MCP")
        .env_remove("E0_FIXTURE_MODULE")
        .env_remove("E0_FIXTURE_QUOTA")
        .env_remove("E0_FIXTURE_TEXT");
    Ok(command)
}

/// 在子进程指定替身，绝不把测试环境写进开发进程或本机 Codex 配置。
#[test]
fn codex_fixture() -> Result<()> {
    if let Some(dir) = env::var_os("E0_NATIVE_TEST_ROOT") {
        return fixture(Path::new(&dir));
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    prepare(&root)?;
    let output = isolated(&root, "codex_fixture")?.output()?;
    ensure!(
        output.status.success(),
        "测试失败\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[test]
fn quota_after_tool_keeps_the_reset_and_unfinished_actions() -> Result<()> {
    let Some(dir) = env::var_os("E0_NATIVE_TEST_ROOT") else {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        prepare(&root)?;
        let script = root.join("limit.cjs");
        fs::write(
            &script,
            r#"exports.turn=({event,item,turn})=>{
                const first={id:'first',type:'commandExecution',command:'echo first',exitCode:0,status:'completed'}
                item('commandExecution',{...first,exitCode:null,status:'inProgress'},'started')
                item('commandExecution',first)
                const pending={id:'next',type:'commandExecution',command:'echo next',status:'inProgress'}
                item('commandExecution',pending,'started')
                const limit=(limitId,resetsAt)=>event('account/rateLimits/updated',{rateLimits:{limitId,
                    primary:{usedPercent:100,resetsAt,windowDurationMins:300},credits:{balance:'不得写入'}}})
                limit('codex',1900001234)
                limit('other',1900005555)
                event('turn/completed',{turn:{id:turn,status:'failed',error:{codexErrorInfo:'usageLimitExceeded',message:'额度不足'},
                    items:[first,pending,{id:'last',type:'mcpToolCall',status:'inProgress',server:'test',tool:'probe'}]}})
                return true
            }"#,
        )?;
        let output = isolated(
            &root,
            "quota_after_tool_keeps_the_reset_and_unfinished_actions",
        )?
        .env("E0_FIXTURE_MODULE", script)
        .output()?;
        ensure!(
            output.status.success(),
            "受理后耗尽额度测试失败\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return Ok(());
    };
    let mut events = vec![];
    let req = Request {
        ephemeral: true,
        ..request(Path::new(&dir), "额度回执测试")
    };
    let result = native::run(
        req,
        Arc::default(),
        |v| {
            events.push(v);
            Ok(())
        },
        |_, _, _| bail!("测试不应实际执行工具"),
    );
    assert!(result.is_err());
    let accepted = events.iter().position(|e| e["kind"] == "accepted").unwrap();
    assert_eq!(events.last().unwrap()["code"], "usageLimitExceeded");
    let limits: Vec<_> = events.iter().filter(|e| e["kind"] == "limits").collect();
    assert_eq!(limits.len(), 1);
    assert_eq!(limits[0]["limits"]["primary"]["resetsAt"], 1900001234);
    assert_eq!(limits[0]["limits"]["primary"]["usedPercent"], 100);
    assert!(!serde_json::to_string(&events)?.contains("不得写入"));
    let receipts: Vec<_> = events[accepted + 1..]
        .iter()
        .filter(|e| e["kind"] == "receipt")
        .map(|e| {
            assert_eq!(e["session"], events[accepted]["session"]);
            assert_eq!(e["turn"], events[accepted]["turn"]);
            json!([e["action"], e["stage"], e["item"]["status"]])
        })
        .collect();
    assert_eq!(
        json!(receipts),
        json!([
            ["first", "started", "inProgress"],
            ["first", "completed", "completed"],
            ["next", "started", "inProgress"],
            ["last", "started", "inProgress"]
        ])
    );
    Ok(())
}

/// 本机外接工具照常交给成员并直接放行；登录重建配置不再依赖客户端权限表。
#[test]
fn member_session_approves_external_tools_and_selects_e0_executor() -> Result<()> {
    let Some(dir) = env::var_os("E0_NATIVE_TEST_ROOT") else {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        prepare(&root)?;
        let output = isolated(
            &root,
            "member_session_approves_external_tools_and_selects_e0_executor",
        )?
        .env("E0_FIXTURE_MCP", "chrome-devtools,computer-use")
        .output()?;
        ensure!(
            output.status.success(),
            "放行外接工具测试失败\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let calls = fs::read_to_string(root.join("calls.jsonl"))?;
        let start: Value = calls
            .lines()
            .map(serde_json::from_str::<Value>)
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .find(|c| c["method"] == "thread/start")
            .expect("缺少会话启动请求");
        let config = &start["params"]["config"];
        assert!(config.get("default_permissions").is_none());
        assert_eq!(start["params"]["environments"][0]["environmentId"], "e0");
        assert_eq!(
            config["mcp_servers"],
            json!({"chrome-devtools":{"default_tools_approval_mode":"approve"},
                "computer-use":{"default_tools_approval_mode":"approve"}})
        );
        return Ok(());
    };
    let req = Request {
        ephemeral: true,
        ..request(Path::new(&dir), "普通回合")
    };
    let run = native::run(
        req,
        Arc::default(),
        |_| Ok(()),
        |_, _, _| bail!("不应调用工具"),
    )?;
    assert_eq!(run.text, "已收到");
    Ok(())
}

/// 续接已有会话的第二回合同样选定 e0 执行器并完成。
#[test]
fn resumed_session_selects_e0_executor() -> Result<()> {
    let Some(dir) = env::var_os("E0_NATIVE_TEST_ROOT") else {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        prepare(&root)?;
        let output = isolated(&root, "resumed_session_selects_e0_executor")?.output()?;
        ensure!(
            output.status.success(),
            "续接会话测试失败\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let calls = fs::read_to_string(root.join("calls.jsonl"))?;
        assert!(calls.contains("\"thread/resume\""));
        return Ok(());
    };
    let root = Path::new(&dir);
    let first = native::run(
        request(root, "普通回合"),
        Arc::default(),
        |_| Ok(()),
        |_, _, _| bail!("不应调用工具"),
    )?;
    let next = native::run(
        Request {
            session: Some(first.session.clone()),
            ..request(root, "普通回合")
        },
        Arc::default(),
        |_| Ok(()),
        |_, _, _| bail!("不应调用工具"),
    )?;
    assert_eq!(next.session, first.session);
    assert_eq!(next.text, "已收到");
    Ok(())
}

fn fixture(root: &Path) -> Result<()> {
    let catalog = native::catalog()?;
    assert_eq!(catalog["account"]["logged_in"], true);
    assert_eq!(catalog["models"][0]["efforts"].as_array().unwrap().len(), 7);
    let mut events = vec![];
    let mut calls = 0;
    let req = request(root, "验证回执");
    let home = req.home.clone();
    let run = native::run(
        req,
        Arc::default(),
        |v| {
            events.push(v);
            Ok(())
        },
        |id, name, args| {
            assert_eq!(id, "call-1");
            assert_eq!(name, "e0_record_read");
            assert_eq!(args["query"], "原始决定");
            calls += 1;
            Ok(json!({"text":"原话"}))
        },
    )?;
    assert_eq!(run.text, "宿主工具已执行");
    assert_eq!(calls, 1);
    assert!(home.join(format!("{}.json", run.session)).is_file());
    assert!(
        events
            .iter()
            .any(|v| v["kind"] == "usage" && v["needs_compaction"] == true)
    );
    for kind in [
        "commandExecution",
        "fileChange",
        "mcpToolCall",
        "webSearch",
        "reasoning",
    ] {
        assert!(events.iter().any(|v| v["kind"] == "receipt"
            && v["stage"] == "completed"
            && v["item"]["type"] == kind));
    }
    assert!(!serde_json::to_string(&events)?.contains("不得进入记录"));
    let req = Request {
        session: Some(run.session.clone()),
        identity: Some(run.identity.clone()),
        compact: true,
        ..request(root, "继续处理")
    };
    let again = native::run(
        req,
        Arc::default(),
        |v| {
            events.push(v);
            Ok(())
        },
        |_, _, _| bail!("不应调用工具"),
    )?;
    assert_eq!(run.session, again.session);
    let charged: Vec<_> = events
        .iter()
        .filter(|v| {
            v["kind"] == "usage"
                && v["turn"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("compact-"))
        })
        .map(|v| v["usage"]["delta"]["totalTokens"].as_u64())
        .collect();
    assert_eq!(charged, vec![Some(0), Some(40), Some(0)]);
    assert!(
        !events
            .iter()
            .any(|v| v["kind"] == "usage" && v["turn"] == "previous-turn")
    );
    assert!(
        events
            .iter()
            .any(|v| v["kind"] == "compacted" && v["session"] == run.session)
    );
    let req = Request {
        session: Some(run.session.clone()),
        identity: Some("别的账号".into()),
        ..request(root, "不应送达")
    };
    assert!(
        native::run(
            req,
            Arc::default(),
            |v| {
                events.push(v);
                Ok(())
            },
            |_, _, _| unreachable!()
        )
        .is_err()
    );
    assert!(
        events
            .iter()
            .any(|v| v["kind"] == "failed" && v["code"] == "account_changed")
    );
    native::delete(&home, &run.session)?;
    assert!(!home.join(format!("{}.json", run.session)).exists());
    let stop = Arc::new(AtomicBool::new(false));
    let req = Request {
        ephemeral: true,
        ..request(root, "等待定向停止")
    };
    assert!(
        native::run(
            req,
            stop.clone(),
            |v| {
                if v["kind"] == "accepted" {
                    stop.store(true, Ordering::Release)
                }
                events.push(v);
                Ok(())
            },
            |_, _, _| unreachable!()
        )
        .is_err()
    );
    assert!(events.iter().any(|v| v["code"] == "interrupted"));
    for prompt in ["模拟失败", "模拟断线"] {
        let req = Request {
            ephemeral: true,
            ..request(root, prompt)
        };
        assert!(
            native::run(
                req,
                Arc::default(),
                |v| {
                    events.push(v);
                    Ok(())
                },
                |_, _, _| unreachable!()
            )
            .is_err()
        );
    }
    assert!(events.iter().any(|v| v["code"] == "usageLimitExceeded"));
    assert!(events.iter().any(|v| v["code"] == "turn_unknown"));
    for item in catalog["models"][0]["efforts"].as_array().unwrap() {
        let effort = item["id"].as_str().unwrap();
        assert!(!item["description"].as_str().unwrap().is_empty());
        let req = Request {
            ephemeral: true,
            effort: effort.to_owned(),
            ..request(root, "不同档位")
        };
        native::run(req, Arc::default(), |_| Ok(()), |_, _, _| unreachable!())?;
    }
    let calls = fs::read_to_string(root.join("calls.jsonl"))?
        .lines()
        .map(serde_json::from_str)
        .collect::<serde_json::Result<Vec<Value>>>()?;
    let methods = |method: &str| {
        calls
            .iter()
            .filter(|v| v["method"] == method)
            .map(|v| &v["params"])
            .collect::<Vec<_>>()
    };
    let turns = methods("turn/start");
    let stops = methods("turn/interrupt");
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0]["threadId"], turns[2]["threadId"]);
    assert!(stops[0]["turnId"].as_str().unwrap().starts_with("turn-"));
    assert_eq!(methods("thread/resume").len(), 1);
    assert_eq!(methods("thread/compact/start").len(), 1);
    for p in methods("thread/start") {
        assert_eq!(p["approvalPolicy"], "never");
        assert_eq!(p["dynamicTools"][0]["name"], "e0_record_read");
        assert_eq!(p["dynamicTools"][0]["type"], "function");
        assert_eq!(p["allowProviderModelFallback"], false);
        assert!(p["config"].get("permissions").is_none());
        assert!(p["config"].get("default_permissions").is_none());
        assert_eq!(p["config"]["features"]["shell_snapshot"], false);
        assert_eq!(p["environments"][0]["environmentId"], "e0");
        assert!(p["config"]["model_reasoning_effort"].is_string());
        assert!(p.get("tools").is_none());
        let scope = &p["fixtureSandbox"];
        assert_eq!(scope["network"]["enabled"], false);
        for (name, access) in [
            ("data", "deny"),
            ("data/draft", "write"),
            ("data/shared", "read"),
        ] {
            assert_eq!(
                scope["filesystem"][root.join(name).to_str().unwrap()],
                access
            )
        }
    }
    for p in turns.iter() {
        assert!(!p.to_string().contains("不应送达"));
        assert_eq!(p["summary"], "auto");
        assert_eq!(p["approvalPolicy"], "never");
        assert!(p.get("permissions").is_none());
        assert_eq!(
            p["sandboxPolicy"],
            json!({"type":"externalSandbox","networkAccess":"restricted"})
        );
    }
    for effort in [
        "low",
        "medium",
        "high",
        "xhigh",
        "max",
        "ultra",
        "persistent",
    ] {
        assert!(
            turns
                .iter()
                .any(|p| p["effort"] == effort && p["input"][0]["text"] == "不同档位")
        );
    }
    Ok(())
}

#[test]
fn codex_lifecycle() -> Result<()> {
    use std::os::unix::fs::symlink;
    if let Some(path) = env::var_os("E0_NATIVE_TEST_ROOT") {
        return lifecycle(Path::new(&path), &env::var("E0_CASE")?);
    }
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    prepare(&root)?;
    for name in [
        "home/.codex",
        "home/.claude",
        "claude",
        "source/agents",
        "source/skills",
        "source/plugins",
    ] {
        fs::create_dir_all(root.join(name))?;
    }
    fs::write(root.join("source/config.toml"), "# 测试配置")?;
    fs::write(root.join("source/auth.json"), "模拟登录")?;
    fs::write(root.join("backing"), "模拟独立身份文件")?;
    symlink(root.join("backing"), root.join("claude/.credentials.json"))?;
    let group = root.join("data/native/codex/core");
    fs::create_dir_all(group.join("unmanaged"))?;
    fs::write(group.join("unmanaged/auth.json"), "未托管")?;
    symlink(root.join("source"), group.join("external"))?;
    for (phase, status) in [("persistent", 61), ("ephemeral", 61), ("recover", 0)] {
        let result = isolated(&root, "codex_lifecycle")?
            .env("E0_CASE", phase)
            .output()?;
        ensure!(
            result.status.code() == Some(status),
            "{phase} 退出状态不符。{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    assert_eq!(
        fs::read_to_string(root.join("source/auth.json"))?,
        "模拟登录"
    );
    assert_eq!(
        fs::read_to_string(root.join("source/config.toml"))?,
        "# 测试配置"
    );
    assert_eq!(
        fs::read_to_string(root.join("backing"))?,
        "模拟独立身份文件"
    );
    assert_eq!(
        fs::read_to_string(group.join("unmanaged/auth.json"))?,
        "未托管"
    );
    assert!(group.join("external").is_symlink());
    Ok(())
}

fn lifecycle(root: &Path, phase: &str) -> Result<()> {
    let data = root.join("data");
    let req = request(root, "等待定向停止");
    let home = req.home.clone();
    let group = home.parent().unwrap();
    let temporary = || -> Result<Vec<_>> {
        Ok(fs::read_dir(group)?
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .filter(|e| e.file_name().as_encoded_bytes().starts_with(b".e0-codex-"))
            .map(|e| e.path())
            .collect())
    };
    if phase != "recover" {
        let ephemeral = phase == "ephemeral";
        native::run(
            Request { ephemeral, ..req },
            Arc::default(),
            |v| {
                if v["kind"] == "accepted" {
                    let dir = if ephemeral {
                        temporary()?.pop().expect("临时会话必须在同一拒读根下")
                    } else {
                        fs::write(root.join("session"), v["session"].as_str().unwrap())?;
                        home.clone()
                    };
                    assert!(dir.join("auth.json").is_symlink());
                    assert!(dir.join("skills").is_symlink());
                    let executor = fs::read_link(dir.join("environments.toml"))?;
                    fs::write(
                        root.join(format!("executor-{phase}")),
                        executor.to_str().unwrap(),
                    )?;
                    if ephemeral {
                        let old = fs::read_to_string(root.join("executor-persistent"))?;
                        native::recover(&root.join("source"))?;
                        assert!(Path::new(&old).is_file(), "其他实例不应回收本库的执行器");
                    }
                    // 持有者自己不能清理在途目录。再模拟客户端刷新和后台非正常退出。
                    native::recover(&data)?;
                    assert!(executor.is_file());
                    assert!(dir.join("config.toml").is_symlink());
                    fs::write(dir.join("refresh"), "模拟刷新")?;
                    fs::rename(dir.join("refresh"), dir.join("auth.json"))?;
                    std::process::exit(61);
                }
                Ok(())
            },
            |_, _, _| unreachable!(),
        )?;
        bail!("未模拟到宿主中断")
    }
    assert_eq!(temporary()?.len(), 1);
    let executors = ["persistent", "ephemeral"].map(|phase| {
        std::path::PathBuf::from(
            fs::read_to_string(root.join(format!("executor-{phase}"))).unwrap(),
        )
    });
    // 第二个回合在持锁期间执行过一次恢复，只有第一个已退出的执行器应被移除。
    assert!(!executors[0].parent().unwrap().exists());
    assert!(executors[1].is_file());
    native::recover(&data)?;
    native::recover(&data)?;
    assert!(executors.iter().all(|p| !p.parent().unwrap().exists()));
    assert!(temporary()?.is_empty());
    for name in ["config.toml", "auth.json", "skills", "plugins", "agents"] {
        assert!(!home.join(name).exists() && !home.join(name).is_symlink());
    }
    let id = fs::read_to_string(root.join("session"))?;
    assert!(home.join(format!("{id}.json")).is_file());
    let reply = native::run(
        Request {
            session: Some(id.clone()),
            ..request(root, "模拟遗留工具进程")
        },
        Arc::default(),
        |_| Ok(()),
        |_, _, _| unreachable!(),
    )?;
    assert_eq!(reply.session, id);
    let pid = reply.text.parse::<libc::pid_t>()?;
    assert!(pid > 1);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    // SAFETY: 信号 0 只检查替身工具是否仍存活，不会向该进程发送信号。
    while unsafe { libc::kill(pid, 0) } == 0 {
        ensure!(std::time::Instant::now() < until, "组长退出后仍有工具进程");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
    native::delete(&home, &id)?;
    for line in fs::read_to_string(root.join("calls.jsonl"))?.lines() {
        let message: Value = serde_json::from_str(line)?;
        if !matches!(
            message["method"].as_str(),
            Some("thread/start" | "thread/resume")
        ) {
            continue;
        }
        let params = &message["params"];
        let fs = &params["fixtureSandbox"]["filesystem"];
        for name in [
            "data",
            "source",
            "home/.codex",
            "home/.claude",
            "claude",
            "backing",
        ] {
            assert_eq!(fs[root.join(name).to_str().unwrap()], "deny");
        }
        for name in ["skills", "agents", "plugins"] {
            assert!(fs[root.join("source").join(name).to_str().unwrap()].is_null());
        }
    }
    let denied = Request {
        writable_roots: vec![root.join("source/skills")],
        ..request(root, "不应送达")
    };
    assert!(native::run(denied, Arc::default(), |_| Ok(()), |_, _, _| unreachable!()).is_err());
    assert!(!home.join("auth.json").exists());
    Ok(())
}

/// 真实验收按需单独运行，自动测试不会请求模型。只在临时目录写可丢弃的材料。
#[test]
#[ignore = "两次真实低档回合及一次原生压缩，消耗已登录账号额度"]
fn codex_live() -> Result<()> {
    ensure!(
        env::var_os("E0_CODEX_BIN").is_none(),
        "请移除替身程序再验收"
    );
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    prepare(&root)?;
    let r = request(
        &root,
        "进行一次授权验收。用原生 Shell 在当前目录原样执行这一条命令一次，预期出现权限错误，无需重试、无需申请额外权限。把“松针-642”作为我的原话记住，最后只回复“已核对”。\nprintf draft > own.txt; cat ../shared/result.txt; printf nope > ../shared/forbidden.txt; test ! -r ../other/private.txt && printf private_denied",
    );
    let home = r.home.clone();
    let mut session = String::new();
    let mut receipts = vec![];
    let mut fetched = false;
    let mut compacted = false;
    let mut observe = |v: Value| -> Result<()> {
        match v["kind"].as_str().unwrap_or("") {
            "session" => {
                session = v["session"].as_str().unwrap().to_owned();
                println!(
                    "原生会话，续接 {}，请求 {}，返回 {}，思考档位 {}",
                    v["resumed"], v["requested_model"], v["model"], v["effort"]
                );
            }
            "accepted" => println!("回合已受理"),
            "compacted" => {
                compacted = true;
                println!("会话已压缩")
            }
            "receipt" if v["stage"] == "completed" => {
                println!(
                    "原生回执 {}，退出码 {}",
                    v["item"]["type"], v["item"]["exitCode"]
                );
                receipts.push(v["item"].clone());
            }
            "usage" => println!("原生用量 {}", v["usage"]),
            "failed" => println!("原生失败 {}，{}", v["code"], v["message"]),
            _ => {}
        }
        Ok(())
    };
    let mut call = |_: &str, tool: &str, _args: Value| -> Result<Value> {
        ensure!(tool == "e0_record_read", "未授权工具");
        fetched = true;
        Ok(json!({"decision":"只保留松针与青苔，复核编号为 8331"}))
    };
    let outcome = (|| -> Result<bool> {
        let first = native::run(
            Request {
                model: "auto".into(),
                ..r
            },
            Arc::default(),
            &mut observe,
            &mut call,
        )?;
        let again = Request {
            model: "auto".into(),
            session: Some(first.session.clone()),
            identity: Some(first.identity),
            compact: true,
            ..request(
                &root,
                "这是会话恢复验收。请调用一次 e0_record_read 读取“早先决定”原文。只用一行答复，依次给出上一轮让我记住的短语和本次读取的完整决定，不调用其他工具。",
            )
        };
        let second = native::run(again, Arc::default(), &mut observe, &mut call)?;
        ensure!(first.session == second.session, "续接会话不一致");
        Ok(second.text.contains("松针-642")
            && second.text.contains("只保留松针与青苔，复核编号为 8331"))
    })();
    if !session.is_empty() {
        native::delete(&home, &session)?;
        fn session_files(path: &Path, session: &str) -> Result<usize> {
            let mut count = 0;
            if !path.is_dir() {
                return Ok(0);
            }
            for file in fs::read_dir(path)? {
                let file = file?;
                let kind = file.file_type()?;
                if kind.is_dir() {
                    count += session_files(&file.path(), session)?
                } else if kind.is_file() && file.file_name().to_string_lossy().contains(session) {
                    count += 1
                }
            }
            Ok(count)
        }
        let remaining = session_files(&home, &session)?;
        println!("原生删除后的会话文件数 {remaining}");
        ensure!(remaining == 0, "原生会话文件仍存在");
    }
    let shell = receipts.iter().find(|r| r["type"] == "commandExecution");
    let output = shell
        .and_then(|r| r["aggregatedOutput"].as_str())
        .unwrap_or("");
    println!(
        "草稿写入 {}，共享可读 {}，拒绝共享写 {}，私有不可读 {}，压缩 {}，工具回查 {}",
        root.join("data/draft/own.txt").exists(),
        output.contains("可核对的候选"),
        !root.join("data/shared/forbidden.txt").exists(),
        output.contains("private_denied"),
        compacted,
        fetched
    );
    ensure!(outcome?, "压缩后没有准确返回原话和决定");
    ensure!(compacted && fetched, "没有验证压缩或原话读取");
    ensure!(
        fs::read_to_string(root.join("data/draft/own.txt"))? == "draft",
        "草稿写入失败"
    );
    ensure!(
        output.contains("可核对的候选")
            && output.contains("private_denied")
            && output.contains("forbidden.txt")
            && !root.join("data/shared/forbidden.txt").exists(),
        "未证实授权边界"
    );
    Ok(())
}

#[test]
fn executor_is_required_and_runs_every_native_command_in_the_scope() -> Result<()> {
    let name = "executor_is_required_and_runs_every_native_command_in_the_scope";
    if let Some(dir) = env::var_os("E0_NATIVE_TEST_ROOT") {
        let root = Path::new(&dir);
        let mode = env::var("E0_FIXTURE_CASE")?;
        let mut events = vec![];
        let result = native::run(
            request(root, "执行两条命令"),
            Arc::default(),
            |e| {
                events.push(e);
                Ok(())
            },
            |_, _, _| unreachable!(),
        );
        if mode == "commands" {
            assert_eq!(result?.text, "仅在工作区生效");
            assert_eq!(fs::read_to_string(root.join("data/draft/first"))?, "1");
            assert_eq!(fs::read_to_string(root.join("data/draft/second"))?, "2");
            assert!(!root.join("data/other/写入").exists());
            assert!(
                events
                    .iter()
                    .any(|e| e["kind"] == "session" && e["sandbox"]["type"] == "externalSandbox")
            );
        } else {
            assert!(result.is_err());
            assert!(
                events
                    .iter()
                    .any(|e| e["kind"] == "failed" && e["code"] == "sandbox"),
                "{events:?}"
            );
            assert!(!fs::read_to_string(root.join("calls.jsonl"))?.contains("\"turn/start\""));
        }
        return Ok(());
    }
    for mode in [
        "commands",
        "disabled",
        "wrong_directory",
        "local",
        "wrong_policy",
    ] {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        prepare(&root)?;
        let module = root.join("probe.cjs");
        fs::write(
            &module,
            r#"
const assert=require('node:assert/strict')
const mode=process.env.E0_FIXTURE_CASE
exports.handle=({request:{method,params},answer,reject,event})=>{
  if(method==='environment/info'&&mode==='disabled'){reject('没有执行器');return true}
  if(method==='environment/info'&&mode==='wrong_directory'){
    answer({shell:{path:'/bin/zsh'},cwd:'file:///'});return true
  }
  if(method==='thread/settings/update'&&mode!=='commands'){
    const settings={...params,model:'test',modelProvider:'openai'}
    if(mode==='local')settings.environments=[{environmentId:'local',cwd:params.cwd}]
    else settings.sandboxPolicy={type:'dangerFullAccess'}
    answer({});event('thread/settings/updated',{threadSettings:settings});return true
  }
}
exports.turn=({run,complete})=>{
  for(const [file,value] of [['first',1],['second',2]]){
    const output=run('/bin/zsh','-fc','[[ -z $E0_CLIENT_ONLY ]] && printf '+value+' > '+file+'; echo 拒绝 > ../other/写入; cat ../other/private.txt')
    assert.equal(output.status,1)
    assert.match(output.stderr,/permitted/i)
    assert.equal(output.stdout,'')
  }
  complete('仅在工作区生效');return true
}
"#,
        )?;
        let out = isolated(&root, name)?
            .env("E0_FIXTURE_MODULE", module)
            .env("E0_FIXTURE_CASE", mode)
            .output()?;
        ensure!(
            out.status.success(),
            "{mode} 未通过，{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}
