//! 官方 Codex App Server 0.180.0，协议依据本机 generate-ts --experimental。
//! 持久的是成员会话，进程可随回合退出。所有外部效果只看原生回执。
pub use crate::kernel::sandbox::Runtimes;
mod catalog;
mod events;
pub(crate) mod home;
use crate::kernel::native_policy as policy;
mod process;
mod transport;

/// 只在桌面明确点击时执行。登录回调、凭据保管与刷新全程交给官方客户端。
pub fn login(provider: &str) -> anyhow::Result<()> {
    use std::{env, os::unix::process::CommandExt, path::PathBuf, process::Command};
    let (program, args): (PathBuf, &[&str]) = match provider {
        "codex" => (transport::locate()?, &["login"]),
        "claude" => {
            #[cfg(debug_assertions)]
            let client = env::var_os("E0_CLAUDE_BRIDGE").map(PathBuf::from);
            #[cfg(not(debug_assertions))]
            let client: Option<PathBuf> = None;
            let path = if let Some(path) = client {
                path
            } else {
                crate::claude::official()?
            };
            (path, &["auth", "login", "--claudeai"])
        }
        _ => anyhow::bail!("未知的本机客户端"),
    };
    anyhow::ensure!(
        program.is_absolute() && program.is_file(),
        "请先安装官方客户端"
    );
    let mut command = Command::new(&program);
    // Finder 启动时 PATH 可能不包含客户端和它依赖的 Node。
    let mut dirs: Vec<PathBuf> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .collect();
    dirs.extend([
        program.parent().unwrap().to_owned(),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        "/usr/bin".into(),
        "/bin".into(),
    ]);
    command.args(args).env("PATH", env::join_paths(dirs)?);
    if let Some(home) = env::var_os("HOME") {
        command.current_dir(home);
    }
    for name in [
        "NODE_OPTIONS",
        "ELECTRON_NO_ASAR",
        "ELECTRON_RUN_AS_NODE",
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "OPENAI_BASE_URL",
        "CODEX_THREAD_ID",
        "CODEX_SQLITE_HOME",
        "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_SESSION_ID",
    ] {
        command.env_remove(name);
    }
    crate::kernel::egress::configure(&mut command, provider, None)?;
    Err(command.exec().into())
}

use crate::db::{clean, redact};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
pub(crate) use process::Client;
pub(crate) use process::commands;
pub(crate) use process::release_client;
pub use process::verify_released;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use transport::Server;

pub fn recover(data: &Path) -> Result<()> {
    process::recover(data)?;
    home::recover(data)?;
    crate::kernel::sandbox::recover(data)
}

#[derive(Default, Clone, serde::Serialize)]
pub struct Request {
    pub home: PathBuf,
    pub cwd: PathBuf,
    pub writable_roots: Vec<PathBuf>,
    pub readable_roots: Vec<PathBuf>,
    pub deny_roots: Vec<PathBuf>,
    pub network: bool,
    pub runtimes: Runtimes,
    pub session: Option<String>,
    pub identity: Option<String>,
    pub model: String,
    pub effort: String,
    pub prompt: String,
    pub images: Vec<PathBuf>,
    pub tools: Vec<Value>,
    pub ephemeral: bool,
    pub compact: bool,
}

#[derive(Debug)]
pub struct Outcome {
    pub session: String,
    pub turn: String,
    pub text: String,
    pub usage: Value,
    pub identity: String,
}

pub fn catalog() -> Result<Value> {
    probe_catalog(None)
}

pub(crate) fn probe_catalog(cancel: Option<Arc<AtomicBool>>) -> Result<Value> {
    let mut server = Server::connect_probe(cancel)?;
    catalog::catalog(&mut server, false)
}

pub(crate) fn isolated_identity(home: &Path) -> Result<Value> {
    let version = transport::version(home)?;
    let mut server = Server::connect_mode(Some(home), true)?;
    let info = catalog::catalog(&mut server, true)?;
    let account = &info["account"];
    Ok(
        json!({"provider":"codex","logged_in":account["logged_in"],"identity":account["identity"],
        "plan":account["plan"],"version":version,"limits":info["limits"],"models":info["models"]}),
    )
}

pub fn delete(home: &Path, session: &str) -> Result<()> {
    ensure!(!session.is_empty(), "缺少要删除的原生会话编号");
    let mut server = Server::connect_mode(Some(home), false)?;
    if let Err(err) = server.rpc("thread/delete", json!({"threadId":session}))
        && !missing(&err)
    {
        return Err(err);
    }
    Ok(())
}

fn missing(error: &anyhow::Error) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    text.contains("thread not found")
        || text.contains("no rollout found for thread id")
        || text.contains("thread does not exist")
}

pub(crate) fn image_input(path: &Path) -> Result<Value> {
    let bytes = fs::read(path).context("读取图片原件失败")?;
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        bail!("未识别的图片，不能交给模型")
    };
    // 只提交本条消息实际选中的图片，不向模型开放媒体库。
    Ok(json!({"type":"image","url":format!("data:{mime};base64,{}",STANDARD.encode(bytes))}))
}

pub fn run(
    req: Request,
    cancel: Arc<AtomicBool>,
    emit: impl FnMut(Value) -> Result<()>,
    call: impl FnMut(&str, &str, Value) -> Result<Value>,
) -> Result<Outcome> {
    let mut call = call;
    run_mode(
        req,
        cancel,
        emit,
        |_, id, name, args| call(id, name, args),
        false,
        None,
    )
}

pub(crate) fn run_mode(
    req: Request,
    cancel: Arc<AtomicBool>,
    mut emit: impl FnMut(Value) -> Result<()>,
    mut call: impl FnMut(&crate::kernel::sandbox::Sandbox, &str, &str, Value) -> Result<Value>,
    isolated: bool,
    role: Option<&str>,
) -> Result<Outcome> {
    let mut code = String::from("native_error");
    let result = (|| -> Result<Outcome> {
        ensure!(!cancel.load(Ordering::Acquire), "工作已停止");
        let temp = if req.ephemeral {
            Some(home::temporary(&req.home)?)
        } else {
            None
        };
        let mut req = req;
        if let Some(dir) = &temp {
            req.home = dir.path().to_owned()
        }
        code = "sandbox".into();
        let home = home::Home::attach(&req.home, isolated)?;
        let scope = policy::Policy::new(&req, isolated)?;
        let binary = transport::locate()?;
        home.bind_executor(&scope.sandbox.codex(&binary, role)?)?;
        let mut server = Server::open(Some(home), isolated, None, Some(cancel.clone()))?;
        emit(
            json!({"kind":"work.resources","temporary":scope.sandbox.directory(),"pid":server.client.pid(),"ledger":server.client.ledger()}),
        )?;
        let executor = server
            .rpc("environment/info", json!({"environmentId":"e0"}))
            .context("无法启动 e0 沙箱内的 Codex 命令执行器")?;
        scope.verify_executor(&executor)?;
        let info = catalog::catalog(&mut server, true)?;
        emit(json!({"kind":"catalogue","value":crate::api::catalog_summary("codex",&info)}))?;
        code = "not_logged_in".into();
        let identity = info["account"]["identity"]
            .as_str()
            .context("请先在本机 Codex 登录 ChatGPT 账号")?
            .to_owned();
        code = "account_changed".into();
        ensure!(
            req.identity.as_ref().is_none_or(|prior| prior == &identity),
            "登录身份已变化，已保留原会话，待核对后继续"
        );
        emit(json!({"kind":"identity","identity":identity,"limits":info["limits"]}))?;
        code = "quota".into();
        if isolated {
            ensure!(
                info["limits"]["ordinary"] == true,
                "无法确认研究区可用的订阅额度，未提交回合"
            );
            ensure!(
                !catalog::exhausted(&info["limits"]),
                "研究区订阅额度已用尽，未提交回合"
            );
        }
        code = "model_unavailable".into();
        let selected = catalog::select(&info, &req.model, &req.effort)?;
        let model = selected["id"].as_str().context("模型缺少原生标识")?;
        let effort = if req.effort.is_empty() {
            selected["default_effort"]
                .as_str()
                .context("模型缺少默认思考档位")?
        } else {
            &req.effort
        };
        let supports_images = selected["inputs"]
            .as_array()
            .is_some_and(|list| list.iter().any(|m| m == "image"));
        let mut input = vec![json!({"type":"text","text":req.prompt,"text_elements":[]})];
        if supports_images {
            for path in &req.images {
                input.push(image_input(path)?)
            }
        } else if !req.images.is_empty() {
            input[0]["text"] = json!(format!(
                "{}\n当前模型不支持图片，图片仅已保存，未交给模型。",
                req.prompt
            ))
        }
        ensure!(!cancel.load(Ordering::Acquire), "工作已停止");
        let resumed = req.session.is_some();
        code = if resumed {
            "resume_failed"
        } else {
            "start_failed"
        }
        .into();
        // 本机为客户端配置的外接工具照常可用。审批设为从不询问时，未放行的调用会被直接拒绝。
        let config = server.rpc(
            "config/read",
            json!({"excludeOrigins":true,"cwd":scope.sandbox.cwd}),
        )?;
        let external: Vec<String> = config["config"]["mcp_servers"]
            .as_object()
            .map(|servers| {
                servers
                    .iter()
                    .filter(|(_, s)| s["enabled"] != false)
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        if isolated {
            code = "sandbox".into();
            ensure!(
                external.is_empty(),
                "研究区客户端仍配置了外接工具，未提交回合"
            );
        }
        let mut params = scope.thread_params(&req, model, effort, &external)?;
        if role.is_some() {
            let features = &mut params["config"]["features"];
            features["shell_tool"] = false.into();
            features["unified_exec"] = false.into();
        }
        if role == Some("co") {
            params["config"]["web_search"] = "disabled".into();
            for server in external {
                params["config"]["mcp_servers"][server] = json!({"enabled":false});
            }
        }
        let thread = server
            .rpc(
                if resumed {
                    "thread/resume"
                } else {
                    "thread/start"
                },
                params,
            )
            .inspect_err(|err| {
                if resumed && missing(err) {
                    code = "session_missing".into()
                }
            })?;
        let session = thread["thread"]["id"]
            .as_str()
            .context("Codex 未返回会话号")?
            .to_owned();
        ensure!(
            req.session.as_ref().is_none_or(|s| s == &session),
            "原生客户端续接到了其他会话"
        );
        ensure!(
            thread["thread"]["ephemeral"] == req.ephemeral,
            "原生会话持久化设置不符"
        );
        code = "sandbox".into();
        let settings = server.update_settings(&session, scope.settings(&session))?;
        scope.verify_settings(&settings, model)?;
        if isolated {
            ensure!(
                thread["reasoningEffort"] == effort,
                "实验实际推理强度与冻结条件不符"
            );
            emit(scope.evidence(&req))?;
        }
        emit(
            json!({"kind":"session","session":session,"model":thread["model"],"effort":thread["reasoningEffort"],
                    "ephemeral":req.ephemeral,"resumed":resumed,"sandbox":scope.policy,"runtimes":req.runtimes,
                    "profile":scope.id,"cwd":scope.sandbox.cwd,"requested_model":req.model,"requested_effort":req.effort}),
        )?;
        let mut invoke = |id: &str, name: &str, args: Value| call(&scope.sandbox, id, name, args);
        let mut stream = events::Stream::new(
            &session,
            &identity,
            &req.tools,
            &cancel,
            &mut emit,
            &mut invoke,
            &mut code,
        );
        if req.compact && resumed {
            server.rpc("thread/compact/start", json!({"threadId":session}))?;
            stream.collect(&mut server, None, isolated)?;
        }
        ensure!(!cancel.load(Ordering::Acquire), "工作已停止");
        stream.set_code("dispatch_unknown");
        let accepted = server.rpc(
            "turn/start",
            json!({
                "threadId":session,"input":input,"approvalPolicy":"never","model":model,
                "cwd":scope.sandbox.cwd,"runtimeWorkspaceRoots":[scope.sandbox.cwd],"sandboxPolicy":scope.policy,
                "environments":scope.environments,
                "effort":effort,"summary":"auto"
            }),
        )?;
        let turn = accepted["turn"]["id"]
            .as_str()
            .context("Codex 未确认回合标识")?
            .to_owned();
        stream.publish(json!({"kind":"accepted","session":session,"turn":turn,
            "images":if supports_images{req.images.len()}else{0},"model":model,"effort":effort}))?;
        let (text, usage) = stream.collect(&mut server, Some(&turn), isolated)?;
        Ok(Outcome {
            session,
            turn,
            text,
            usage,
            identity,
        })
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
