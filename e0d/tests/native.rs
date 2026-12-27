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

/// 在子进程指定替身，绝不把测试环境写进开发进程或本机 Codex 配置。
#[test]
fn codex_fixture() -> Result<()> {
    if let Some(dir) = env::var_os("E0_NATIVE_TEST_ROOT") {
        return fixture(Path::new(&dir));
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    prepare(&root)?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex.cjs");
    let output = Command::new(env::current_exe()?)
        .args(["--exact", "codex_fixture", "--nocapture"])
        .env("E0_NATIVE_TEST_ROOT", &root)
        .env("E0_CODEX_BIN", fixture)
        .env("CODEX_HOME", root.join("source"))
        .env("E0_FIXTURE_LOG", root.join("calls.jsonl"))
        .env_remove("E0_FIXTURE_MODEL")
        .env_remove("E0_FIXTURE_MODULE")
        .env_remove("E0_FIXTURE_QUOTA")
        .env_remove("E0_FIXTURE_TEXT")
        .output()?;
    ensure!(
        output.status.success(),
        "测试失败\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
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
        let scope = &p["config"]["permissions"][p["permissions"].as_str().unwrap()];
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
        assert!(p["permissions"].is_string());
        assert!(p.get("sandboxPolicy").is_none());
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
