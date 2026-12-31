//! 官方 Agent SDK 的本机桥。每个 Query 拥有独立管道和进程组。
//! 只有身份、权限、模型和会话登记成功后才允许向官方客户端提交输入。
use crate::{
    db::*,
    native::{self, Outcome, Request},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};
fn executable(p: &Path) -> bool {
    p.is_absolute()
        && p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
pub(crate) fn official() -> Result<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/bin"))
    }
    dirs.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    dirs.iter()
        .map(|dir| dir.join("claude"))
        .find(|p| executable(p))
        .context("找不到本机 Claude Code 客户端")
}
fn program(input: &mut Value) -> Result<Command> {
    #[cfg(e0_replay_tests)]
    ensure!(
        env::var_os("E0_CLAUDE_BRIDGE").map(PathBuf::from)
            == Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude.cjs")),
        "离线复跑只能使用 Claude 协议替身"
    );
    #[cfg(debug_assertions)]
    if let Some(fixture) = env::var_os("E0_CLAUDE_BRIDGE") {
        ensure!(
            executable(Path::new(&fixture)),
            "指定的 Claude 替身不可执行"
        );
        return Ok(Command::new(fixture));
    }
    #[cfg(debug_assertions)]
    let (electron, script) = {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../desktop");
        (
            root.join("node_modules/electron/dist/Electron.app/Contents/MacOS/Electron"),
            root.join("runtime/claude.mjs"),
        )
    };
    #[cfg(not(debug_assertions))]
    let (electron, script) = {
        let current = env::current_exe()?;
        let resources = current.parent().context("找不到当前应用的资源")?;
        (
            resources.join("../MacOS/e0"),
            resources.join("runtime/claude.mjs"),
        )
    };
    ensure!(
        executable(&electron) && script.is_file(),
        "当前应用缺少 Claude SDK 桥或内置运行程序"
    );
    input["cli"] = json!(official()?);
    let mut command = Command::new(electron);
    command.arg(script).env("ELECTRON_RUN_AS_NODE", "1");
    Ok(command)
}

struct Bridge {
    client: native::Client,
    output: Receiver<Result<Value>>,
}

impl Bridge {
    fn open(mut input: Value, cancel: Option<&AtomicBool>) -> Result<Self> {
        let mut cmd = program(&mut input)?;
        let home = Path::new(required(&input, "home")?);
        ensure!(
            home.is_absolute() && home.ancestors().all(|p| !p.is_symlink()),
            "成员目录不能经过链接"
        );
        fs::create_dir_all(home)?;
        let mut dirs = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect::<Vec<_>>();
        for p in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/bin",
            "/usr/bin",
            "/usr/sbin",
            "/sbin",
        ] {
            if !dirs.contains(&PathBuf::from(p)) {
                dirs.push(p.into());
            }
        }
        // 订阅身份由官方客户端管理。既不读取钥匙串，也不把父进程的密钥带给工具。
        for k in [
            "NODE_OPTIONS",
            "ELECTRON_NO_ASAR",
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_CODE_USE_FOUNDRY",
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
            "CLAUDECODE",
            "CLAUDE_CODE_ENTRYPOINT",
            "CLAUDE_CODE_SESSION_ID",
        ] {
            cmd.env_remove(k);
        }
        cmd.env("PATH", env::join_paths(dirs)?)
            .current_dir(home)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let (client, stream) = native::Client::spawn(&mut cmd, Some(home), "claude", cancel)
            .context("无法启动 Claude 桥接程序")?;
        let (tx, output) = sync_channel(64);
        thread::spawn(move || {
            for line in BufReader::new(stream).lines() {
                let item = line.context("Claude 桥接输出中断").and_then(|line| {
                    serde_json::from_str(&line).context("Claude 桥接消息格式无效")
                });
                if tx.send(item).is_err() {
                    break;
                }
            }
        });
        let mut this = Self { client, output };
        this.send(&input)?;
        Ok(this)
    }
    fn send(&mut self, op: &Value) -> Result<()> {
        let pipe = self.client.input.as_mut().context("Claude 输入已关闭")?;
        serde_json::to_writer(&mut *pipe, op)?;
        pipe.write_all(b"\n")?;
        pipe.flush()?;
        Ok(())
    }
    fn read(&mut self) -> Result<Option<Value>> {
        match self.output.recv_timeout(Duration::from_millis(80)) {
            Ok(value) => Ok(Some(value?)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => bail!("Claude 桥接进程失联"),
        }
    }
    fn control(input: Value, expected: &str, cancel: Option<&AtomicBool>) -> Result<Value> {
        let mut process = Self::open(input, None)?;
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            ensure!(Instant::now() < deadline, "等待 Claude 客户端超时");
            if let Some(cancel) = cancel {
                process.client.check_probe(cancel)?;
            }
            if let Some(v) = process.read()? {
                if v["kind"] == "failed" {
                    bail!("{}", redact(field(&v, "message")))
                }
                ensure!(v["kind"] == expected, "Claude 回复类型与请求不符");
                return Ok(v);
            }
        }
    }
}
pub fn catalog() -> Result<Value> {
    probe_catalog(None)
}
pub(crate) fn probe_catalog(cancel: Option<Arc<AtomicBool>>) -> Result<Value> {
    let temp = tempfile::Builder::new()
        .prefix("e0-claude-catalog-")
        .tempdir()?;
    Bridge::control(
        json!({"op":"catalog","home":temp.path().canonicalize()?}),
        "catalog",
        cancel.as_deref(),
    )
}
pub fn delete(home: &Path, session: &str) -> Result<()> {
    ensure!(!session.is_empty(), "未指定 Claude 会话");
    let ack = Bridge::control(
        json!({"op":"delete","home":home,"session":session}),
        "deleted",
        None,
    )?;
    ensure!(ack["session"] == session, "没有收到目标会话的删除回执");
    Ok(())
}

pub fn run(
    req: Request,
    cancel: Arc<AtomicBool>,
    emit: impl FnMut(Value) -> Result<()>,
    mut call: impl FnMut(&str, &str, Value) -> Result<Value>,
) -> Result<Outcome> {
    run_mode(
        req,
        cancel,
        emit,
        |_, id, name, args| call(id, name, args),
        None,
    )
}

pub(crate) fn run_mode(
    req: Request,
    cancel: Arc<AtomicBool>,
    mut emit: impl FnMut(Value) -> Result<()>,
    mut call: impl FnMut(&crate::kernel::sandbox::Sandbox, &str, &str, Value) -> Result<Value>,
    role: Option<&str>,
) -> Result<Outcome> {
    let mut code = String::from("start_failed");
    let result = (|| -> Result<Outcome> {
        ensure!(!cancel.load(Ordering::Acquire), "回合已停止");
        let mut input = serde_json::to_value(&req)?;
        code = "sandbox".into();
        ensure!(
            req.home.is_absolute() && req.home.ancestors().all(|p| !p.is_symlink()),
            "成员目录不能经过链接"
        );
        fs::create_dir_all(&req.home)?;
        let sandbox = crate::kernel::sandbox::Sandbox::member(&req, false)?;
        input["command_sandbox"] = sandbox.claude();
        input["member_role"] = json!(role);
        input["op"] = json!("run");
        code = "start_failed".into();
        let mut bridge = Bridge::open(input, Some(&cancel))?;
        emit(
            json!({"kind":"work.resources","temporary":sandbox.directory(),"pid":bridge.client.pid(),"ledger":bridge.client.ledger()}),
        )?;
        let mut interrupted = None;
        let mut identity = String::new();
        let mut session = String::new();
        let mut turn = String::new();
        let mut usage = Value::Null;
        let mut deadline = Instant::now() + Duration::from_secs(80);
        loop {
            deadline += bridge.client.pause(&cancel)?;
            if cancel.load(Ordering::Acquire) && interrupted.is_none() {
                interrupted = Some(Instant::now());
                bridge.send(&json!({"op":"interrupt"}))?;
            }
            if let Some(start) = interrupted {
                ensure!(
                    start.elapsed() < Duration::from_secs(6),
                    "中断等待超时，正在回收本回合"
                )
            }
            ensure!(
                !session.is_empty() || Instant::now() < deadline,
                "Claude 会话初始化超时"
            );
            let Some(mut v) = bridge.read()? else {
                continue;
            };
            match required(&v, "kind")? {
                "identity" => {
                    ensure!(session.is_empty(), "Claude 身份返回次序不符");
                    code = "account_changed".into();
                    identity = required(&v, "identity")?.into();
                    ensure!(
                        req.identity.as_ref().is_none_or(|id| id == &identity),
                        "Claude 登录身份已变化，已保留原会话"
                    );
                    emit(clean(
                        json!({"kind":"identity","identity":identity,"limits":v["limits"]}),
                    ))?;
                    code = "start_failed".into();
                }
                "session" => {
                    ensure!(
                        !identity.is_empty() && session.is_empty(),
                        "未核对 Claude 身份或重复领取同一回合"
                    );
                    session = required(&v, "session")?.into();
                    ensure!(
                        req.session.as_ref().is_none_or(|prior| prior == &session),
                        "续接的 Claude 会话不符"
                    );
                    ensure!(
                        interrupted.is_none() && !cancel.load(Ordering::Acquire),
                        "工作已停止"
                    );
                    v["requested_model"] = json!(req.model);
                    v["requested_effort"] = json!(req.effort);
                    v["ephemeral"] = json!(req.ephemeral);
                    v["resumed"] = json!(req.session.is_some());
                    v["cwd"] = json!(req.cwd);
                    v["sandbox"] = json!({"type":"externalSandbox","networkAccess":if req.network {"enabled"} else {"restricted"}});
                    v["runtimes"] = json!(req.runtimes);
                    emit(clean(v))?;
                    ensure!(!cancel.load(Ordering::Acquire), "工作已停止");
                    code = "dispatch_unknown".into();
                    bridge.send(&json!({"op":"dispatch"}))?;
                }
                "accepted" => {
                    ensure!(
                        !session.is_empty() && v["session"] == session && turn.is_empty(),
                        "Claude 回合会话不符"
                    );
                    turn = required(&v, "turn")?.into();
                    code = "turn_unknown".into();
                    emit(clean(v))?;
                }
                "call" => {
                    let id = required(&v, "id")?;
                    let name = required(&v, "name")?;
                    let allowed = interrupted.is_none()
                        && !turn.is_empty()
                        && req.tools.iter().any(|t| t["name"] == name);
                    let reply = if allowed {
                        call(&sandbox, id, name, v["args"].clone())
                    } else {
                        Err(anyhow::anyhow!("本次会话未获准执行此操作"))
                    };
                    let response = match reply {
                        Ok(data) => json!({"op":"reply","id":id,"ok":true,"value":data}),
                        Err(e) => {
                            json!({"op":"reply","id":id,"ok":false,"error":redact(&e.to_string())})
                        }
                    };
                    bridge.send(&response)?;
                    if response["value"]["end_turn"] == true {
                        bridge.send(&json!({"op":"interrupt"}))?;
                        return Ok(Outcome {
                            identity,
                            session,
                            turn,
                            text: String::new(),
                            usage,
                        });
                    }
                }
                "receipt" | "usage" | "delta" | "compacted" | "limits" => {
                    ensure!(
                        !session.is_empty() && v["session"].as_str().is_none_or(|s| s == session),
                        "收到其他会话的回执"
                    );
                    if v["kind"] == "usage" {
                        usage = v["usage"].clone()
                    }
                    if v["kind"] == "delta" {
                        emit(v)?
                    } else {
                        emit(clean(v))?
                    }
                }
                "result" => {
                    ensure!(
                        !turn.is_empty()
                            && v["turn"] == turn
                            && v["session"] == session
                            && v["identity"] == identity,
                        "Claude 最终回执与在途回合不符"
                    );
                    ensure!(
                        interrupted.is_none() && !cancel.load(Ordering::Acquire),
                        "已停止的回合不再交付"
                    );
                    if usage.is_null() && !v["usage"].is_null() {
                        usage = clean(v["usage"].clone());
                        emit(json!({"kind":"usage","session":session,"turn":turn,"usage":usage}))?;
                    }
                    return Ok(Outcome {
                        identity,
                        session,
                        turn,
                        text: redact(field(&v, "text")),
                        usage,
                    });
                }
                "failed" => {
                    code = required(&v, "code")?.into();
                    bail!("{}", redact(field(&v, "message")))
                }
                _ => bail!("无法识别的 Claude 回执"),
            }
        }
    })();
    if let Err(error) = &result {
        if cancel.load(Ordering::Acquire) {
            code = "interrupted".into()
        }
        emit(clean(
            json!({"kind":"failed","code":code,"message":redact(&error.to_string())}),
        ))?;
    }
    result
}
